//! Device Control String (DCS) and Sixel sequence handlers.

#![allow(
    clippy::needless_return,
    clippy::manual_range_contains,
    clippy::manual_range_patterns,
    clippy::nonminimal_bool,
    clippy::manual_strip,
    clippy::needless_late_init,
    clippy::absurd_extreme_comparisons,
    clippy::int_plus_one,
    clippy::manual_memcpy
)]

use crate::emulator::machine::TerminalEmulator;
use crate::emulator::sixel::SIXEL_MAX_REPEAT;
use crate::emulator::state::{
    DECSET_BIT_APPLICATION_CURSOR_KEYS, DECSET_BIT_APPLICATION_KEYPAD, SIXEL_ARGS_INITIAL_CAPACITY,
};

impl TerminalEmulator {
    /// Processes a byte received while in the DCS state.
    pub(super) fn do_dcs(&mut self, b: u32) {
        // End of DCS if string terminator ST `ESC \` received.
        //
        // If sixel continuation after sixel start and a Color Introducer `#`,
        // Graphics Repeat Introducer `!` or Raster Attributes `"` command is
        // received, then process any previous commands: the current byte is
        // re-collected below as the start of the next command.
        //
        // We wait till at least `terminal_control_args_max_length / 2`
        // commands string has been received. The divide by 2 is done since if
        // near the max length, a new command starts and it does not end
        // before the max length, then terminal control args overflow error
        // would occur.
        //
        // If the first command has been fully received, then we run it
        // immediately in case it is the Raster Attributes command containing
        // the "rough" horizontal and vertical size of image, which is used to
        // set the capacity of the `terminal_control_args` buffer and also
        // resize the bitmap, so that memory allocations are avoided if
        // possible.
        let args_length = self.terminal_control_args.chars().count();
        let sixel_part = self.dcs_sixel
            && (b == '#' as u32 || b == '!' as u32 || b == '"' as u32)
            && (args_length >= self.terminal_control_args_max_length / 2
                || (args_length > 1 && self.sixel_command_part_num == 1));

        if (self.dcs_esc && b == '\\' as u32) || sixel_part {
            let dcs = self.terminal_control_args.clone();

            // Request Selection or Setting (DECRQSS) `DCS $ q P t ST`.
            if dcs.starts_with("$q") {
                if dcs == "$q\"p" {
                    // DECSCL, conformance level.
                    let csi_string = "64;1\"p";
                    self.write_string(&format!("\u{001B}P1$r{csi_string}\u{001B}\\"));
                } else {
                    log::warn!("Unrecognized DECRQSS string: '{dcs}'");
                }
            } else if dcs.starts_with("+q") {
                // Request Termcap/Terminfo String.
                for part in dcs[2..].split(';') {
                    if part.len() % 2 == 0 {
                        let mut trans = String::new();
                        let mut valid = true;
                        for i in (0..part.len()).step_by(2) {
                            match u8::from_str_radix(&part[i..i + 2], 16) {
                                Ok(value) => trans.push(value as char),
                                Err(_) => {
                                    valid = false;
                                    break;
                                }
                            }
                        }
                        if !valid {
                            log::error!("Invalid device termcap/terminfo encoded name \"{part}\"");
                            continue;
                        }

                        let response_value = match trans.as_str() {
                            "Co" | "colors" => Some("256".to_string()),
                            "TN" | "name" => Some("xterm".to_string()),
                            _ => crate::emulator::key_handler::get_code_from_termcap(
                                &trans,
                                self.is_decset_internal_bit_set(DECSET_BIT_APPLICATION_CURSOR_KEYS),
                                self.is_decset_internal_bit_set(DECSET_BIT_APPLICATION_KEYPAD),
                            ),
                        };

                        match response_value {
                            None => {
                                match trans.as_str() {
                                    "%1" | "&8" => {} // Help/Undo keys - ignore.
                                    _ => log::warn!("Unhandled termcap/terminfo name: '{trans}'"),
                                }
                                // Respond with invalid request.
                                self.write_string(&format!("\u{001B}P0+r{part}\u{001B}\\"));
                            }
                            Some(value) => {
                                let mut hex_encoded = String::new();
                                for c in value.chars() {
                                    hex_encoded.push_str(&format!("{:02X}", c as u32));
                                }
                                self.write_string(&format!(
                                    "\u{001B}P1+r{part}={hex_encoded}\u{001B}\\"
                                ));
                            }
                        }
                    } else {
                        log::error!("Invalid device termcap/terminfo name of odd length: {part}");
                    }
                }
            } else if self.dcs_sixel {
                // Sixel Device Control String
                // `DCS q s..s ST` or `DCS P1; P2; P3; q s..s ST`.
                self.sixel_command_part_num += 1;

                let is_valid_dcs = self.process_sixel_dcs(&dcs);

                if !is_valid_dcs {
                    self.clear_terminal_control_args();
                    self.clear_dcs_type_variables();
                    self.finish_sequence();
                    return;
                }

                if self.dcs_esc && b == '\\' as u32 {
                    let (cursor_col, cursor_row, cell_width, cell_height) = (
                        self.cursor_col,
                        self.cursor_row,
                        self.cell_width_pixels,
                        self.cell_height_pixels,
                    );
                    let mut n = self.screen_mut().sixel_end(
                        cursor_col,
                        cursor_row,
                        cell_width,
                        cell_height,
                    );
                    while n > 0 {
                        self.do_linefeed();
                        n -= 1;
                    }
                } else {
                    self.dcs_esc = false;

                    // Clear DCS args buffer to receive further new input in
                    // an empty buffer.
                    self.clear_terminal_control_args();

                    // Increase capacity to the expected capacity if a Raster
                    // Attributes command was sent with the image width and
                    // height, or to the default initial capacity.
                    if let Some(capacity) = self.sixel_args_capacity {
                        self.ensure_terminal_control_args_capacity(capacity);
                    }

                    // If `b` is a Color Introducer `#`, Graphics Repeat
                    // Introducer `!` or Raster Attributes `"` command, then
                    // add it to the buffer and wait for more input as further
                    // arguments need to be received for its command before it
                    // can be processed.
                    if !self.collect_terminal_control_args(b) {
                        return;
                    }
                    return;
                }
            } else {
                log::warn!("Unrecognized device control string: {dcs}");
            }

            // Clear DCS args buffer and variables and finish sequence.
            self.clear_terminal_control_args();
            self.clear_dcs_type_variables();
            self.finish_sequence();
        } else {
            self.dcs_esc = false;
            if !self.collect_terminal_control_args(b) {
                return;
            }

            if self.dcs_check_if_sixel && !self.dcs_sixel {
                // Check if `DCS q` or `DCS P1; P2; P3; q` received from Sixel
                // Device Control String. If received, wait for more input
                // after `q`.
                if b == 'q' as u32 {
                    self.start_if_sixel_dcs();
                } else if b == ';' as u32 || (b'0' as u32..=b'9' as u32).contains(&b) {
                    // Ignore.
                } else {
                    self.dcs_check_if_sixel = false;
                }
            }
        }
    }

    /// Clears the DCS type variables — port of
    /// `TerminalEmulator.clearDcsTypeVariables()`.
    pub(super) fn clear_dcs_type_variables(&mut self) {
        self.dcs_esc = false;
        self.dcs_sixel = false;
        self.dcs_check_if_sixel = true;
        self.sixel_command_part_num = 0;
        self.sixel_args_capacity = None;
        self.screen_mut().sixel_clear();
    }

    /// Starts a sixel DCS if the collected args match `q` or
    /// `P1; P2; P3; q` — port of `TerminalEmulator.startIfSixelDcs()`.
    fn start_if_sixel_dcs(&mut self) {
        if self.get_sixel_dcs_setup_args(0).is_some() {
            self.dcs_sixel = true;
            self.dcs_check_if_sixel = false;
            self.sixel_command_part_num = 1;

            // Do not actually increase capacity yet, as it will be increased
            // after the first command has been received, which is checked to
            // see if it is a Raster Attributes command with the image width
            // and height to calculate the expected capacity.
            self.sixel_args_capacity = Some(SIXEL_ARGS_INITIAL_CAPACITY);

            // The `P1; P2; P3;` arguments are ignored as they are not
            // supported currently (if ever).
            self.screen_mut().sixel_start(100, 100);
            self.clear_terminal_control_args();
        }
    }

    /// Port of `TerminalEmulator.getSixelDcsSetupArgs()`.
    fn get_sixel_dcs_setup_args(&mut self, index: usize) -> Option<[i32; 3]> {
        let mut args = [0i32; 3];

        let chars: Vec<char> = self.terminal_control_args.chars().collect();
        if index < chars.len() && chars[index] == 'q' {
            return Some(args);
        }

        let mut arg = 0usize;
        let mut inc_arg = false;
        let mut i = index;
        while i < chars.len() {
            let ch = chars[i];
            if ch.is_ascii_digit() {
                if inc_arg {
                    arg += 1;
                    inc_arg = false;
                }
                args[arg] = args[arg]
                    .wrapping_mul(10)
                    .wrapping_add(ch as i32 - '0' as i32);
                if args[arg] < 0 {
                    // Overflow.
                    break;
                }
                i += 1;
            } else if ch == ';' {
                i += 1;

                if arg == 2 {
                    if i < chars.len() {
                        if chars[i] == 'q' {
                            return Some(args);
                        } else {
                            // Must be some other command, so no need to check
                            // again.
                            self.dcs_check_if_sixel = false;
                        }
                    }
                    break;
                }

                inc_arg = true;
            } else if ch == 'q' {
                // If optional parameters `P1`, `P2` or `P3` are not all
                // passed, or a parameter did not end with a `;`, but is
                // followed by `q`.
                return Some(args);
            } else {
                break;
            }
        }

        None
    }

    /// Port of `TerminalEmulator.processSixelDcs()`.
    fn process_sixel_dcs(&mut self, dcs: &str) -> bool {
        let chars: Vec<char> = dcs.chars().collect();
        let mut index = 0;

        let mut repeat = 1;
        let mut is_valid_dcs = true;

        while index < chars.len() {
            let ch = chars[index];

            if ('?'..='~').contains(&ch) || ch == '$' || ch == '-' {
                // Sixel data characters are in the range of `?` (0x3F) to
                // `~` (0x7E). Graphics Carriage Return `$`. Graphics New
                // Line `-`.
                self.screen_mut().sixel_read_data(ch as u32, repeat);
                index += 1;
                repeat = 1;
            } else if ch == '#' {
                // Color Introducer `#`.
                index += 1; // Consume '#'.

                let mut color: i32 = 0;
                while index < chars.len() {
                    let c = chars[index];
                    if c.is_ascii_digit() {
                        color = color.wrapping_mul(10).wrapping_add(c as i32 - '0' as i32);
                        if color < 0 {
                            // Overflow.
                            log::error!(
                                "The sixel color command Pc value overflow at index {index} of sixel input"
                            );
                            is_valid_dcs = false;
                            break;
                        }
                        index += 1;
                    } else {
                        break;
                    }
                }

                if color > 255 {
                    log::error!(
                        "The sixel color command Pc value {color} is not between 0-255 at index {index} of sixel input"
                    );
                    is_valid_dcs = false;
                    break;
                }

                if !is_valid_dcs {
                    break;
                }

                // Basic Colors `# Pc`.
                if index == chars.len() || chars[index] != ';' {
                    self.screen_mut().sixel_set_color(color);
                } else {
                    // HLS or RGB Colors `# Pc; Pu; Px; Py; Pz`.
                    index += 1; // Consume ';'.

                    let mut args = [0i32; 4];
                    let mut arg = 0usize;
                    let mut inc_arg = false;
                    while index < chars.len() {
                        let c = chars[index];
                        if c.is_ascii_digit() {
                            if inc_arg {
                                arg += 1;
                                inc_arg = false;
                            }
                            args[arg] = args[arg]
                                .wrapping_mul(10)
                                .wrapping_add(c as i32 - '0' as i32);
                            if args[arg] < 0 {
                                // Overflow.
                                log::error!(
                                    "The sixel non-basic color command value overflow at index {index} of sixel input"
                                );
                                is_valid_dcs = false;
                                break;
                            }
                        } else if c == ';' {
                            if arg == 3 {
                                // Pz must not end with a ';'.
                                log::error!(
                                    "The sixel non-basic color command Pz value {} must not end with a semicolon ';' at index {index} of sixel input",
                                    args[3]
                                );
                                is_valid_dcs = false;
                                break;
                            }
                            inc_arg = true;
                        } else {
                            break;
                        }
                        index += 1;
                    }

                    if !is_valid_dcs {
                        break;
                    }

                    for (i, &value) in args.iter().enumerate() {
                        if i == 0 {
                            // Pu must equal 1 or 2.
                            if value != 1 && value != 2 {
                                log::error!(
                                    "The sixel non-basic color command Pu value {value} is not 1 or 2 at index {index} of sixel input"
                                );
                                is_valid_dcs = false;
                                break;
                            }
                        } else {
                            let mut limit = 100;
                            if args[0] == 1 && i == 1 {
                                limit = 360;
                            }
                            if value < 0 || value > limit {
                                log::error!(
                                    "The sixel non-basic color command value {value} is not between 0-{limit} at index {index} of sixel input"
                                );
                                is_valid_dcs = false;
                                break;
                            }
                        }
                    }

                    if is_valid_dcs && arg == 3 {
                        // If the complete spec is received and is valid.
                        if args[0] == 2 {
                            // Only RGB is supported.
                            self.screen_mut()
                                .sixel_set_rgb_color(color, args[1], args[2], args[3]);
                        } else if args[0] == 1 {
                            // HLS is not supported.
                            log::error!(
                                "The sixel non-basic color command Pu value {} is not supported at index {index} of sixel input",
                                args[0]
                            );
                            self.screen_mut().sixel_ignore();
                            break;
                        }
                    } else {
                        if is_valid_dcs {
                            log::error!(
                                "The sixel non-basic color command expected 4 arguments at index {index} of sixel input"
                            );
                        }
                        is_valid_dcs = false;
                        break;
                    }
                }
            } else if ch == '!' {
                // Graphics Repeat Introducer `! Pn character`.
                index += 1; // Consume '!'.

                repeat = 0;
                while index < chars.len() {
                    let c = chars[index];
                    if c.is_ascii_digit() {
                        repeat = repeat.wrapping_mul(10).wrapping_add(c as i32 - '0' as i32);
                        if repeat < 0 {
                            // Overflow.
                            log::error!(
                                "The sixel repeat command Pn value overflow at index {index} of sixel input"
                            );
                            is_valid_dcs = false;
                            break;
                        }
                        index += 1;
                    } else {
                        break;
                    }
                }

                if repeat > SIXEL_MAX_REPEAT {
                    log::error!(
                        "The sixel repeat command Pn value {repeat} is greater than max repeat value {SIXEL_MAX_REPEAT} at index {index} of sixel input"
                    );
                    self.screen_mut().sixel_ignore();
                    break;
                }

                if !is_valid_dcs {
                    break;
                }
            } else if ch == '"' {
                // Raster Attributes `" Pan; Pad; Ph; Pv`.
                index += 1; // Consume '"'.

                let mut args = [0i32; 4];
                let mut arg = 0usize;
                let mut inc_arg = false;
                while index < chars.len() {
                    let c = chars[index];
                    if c.is_ascii_digit() {
                        if inc_arg {
                            arg += 1;
                            inc_arg = false;
                        }
                        args[arg] = args[arg]
                            .wrapping_mul(10)
                            .wrapping_add(c as i32 - '0' as i32);
                        if args[arg] < 0 {
                            // Overflow.
                            log::error!(
                                "The sixel raster command value overflow at index {index} of sixel input"
                            );
                            is_valid_dcs = false;
                            break;
                        }
                    } else if c == ';' {
                        if arg == 3 {
                            // Pv must not end with a ';'.
                            log::error!(
                                "The sixel raster command Pv value {} must not end with a semicolon ';' at index {index} of sixel input",
                                args[3]
                            );
                            is_valid_dcs = false;
                            break;
                        }
                        inc_arg = true;
                    } else {
                        break;
                    }
                    index += 1;
                }

                if is_valid_dcs && arg == 3 {
                    // If the complete spec is received and is valid.
                    //
                    // Raster pixel aspect ratio is not supported currently.
                    // The raster "rough" horizontal and vertical size of the
                    // image may be sent at the start of the sixel data string,
                    // like done by `img2sixel`, so resize the sixel bitmap at
                    // start instead of having to keep resizing as more sixel
                    // data is received.
                    let sixel_width = args[2]; // `Ph`.
                    let sixel_height = args[3]; // `Pv`.
                    if sixel_width > 0 && sixel_height > 0 {
                        // 2% extra for sixel commands/parameters in addition
                        // to image data.
                        let sixel_args_expected_length =
                            (sixel_width as f64 * sixel_height as f64 * 1.02) as i64;
                        // If sixel commands are too long, they are divided
                        // into parts, and if a new command starts near
                        // `max_length / 2`, it could contain image data for
                        // 1 pixel line of image width, so add that.
                        let sixel_args_parts_expected_length =
                            (((self.terminal_control_args_max_length / 2) as f64
                                + sixel_width as f64)
                                * 1.02) as i64;
                        let sixel_args_expected_capacity =
                            i64::min(sixel_args_parts_expected_length, sixel_args_expected_length);
                        if sixel_args_expected_capacity > SIXEL_ARGS_INITIAL_CAPACITY as i64 {
                            self.sixel_args_capacity = Some(sixel_args_expected_capacity as usize);
                        }

                        self.screen_mut().sixel_resize(sixel_width, sixel_height);
                    }
                } else {
                    if is_valid_dcs {
                        log::error!(
                            "The sixel raster command expected 4 arguments at index {index} of sixel input"
                        );
                    }
                    is_valid_dcs = false;
                    break;
                }
            } else if ch == ' ' || ch == '\t' || ch == '\n' || ch == '\u{000C}' || ch == '\r' {
                index += 1;
            } else {
                // Invalid character.
                log::error!("Invalid character '{ch}' at index {index} of sixel input");
                is_valid_dcs = false;
                break;
            }
        }

        is_valid_dcs
    }
}
