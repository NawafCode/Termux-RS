//! Operating System Command (OSC), iTerm2 image (OSC 1337) and APC handlers.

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

use crate::emulator::iterm_image::ITermImage;
use crate::emulator::machine::TerminalEmulator;
use crate::emulator::state::EscapeState;
use crate::screen::{text_style, MAX_BITMAP_SIZE};

impl TerminalEmulator {
    /// Receives a code point while in the `EscapeState::Apc` state.
    pub(super) fn receive_apc(&mut self, b: u32) {
        match b {
            27 => self.continue_sequence(EscapeState::ApcEsc),
            _ => {
                if !self.collect_terminal_control_args(b) {
                    return;
                }
            }
        }
    }

    /// Receives a code point while in the `EscapeState::ApcEsc` state.
    pub(super) fn receive_apc_esc(&mut self, b: u32) {
        match b {
            b if b == '\\' as u32 => {
                // doApc() - no APC commands are supported.
            }
            _ => {
                // The ESC character was not followed by a \, so insert the
                // ESC and the current character in the arg buffer.
                if !self.collect_terminal_control_args(27) {
                    return;
                }
                if !self.collect_terminal_control_args(b) {
                    return;
                }
                self.continue_sequence(EscapeState::Apc);
            }
        }
    }

    /// Receives a code point while in the `EscapeState::Osc` state.
    pub(super) fn receive_osc(&mut self, b: u32) {
        match b {
            7 => {
                // Bell.
                self.do_osc("\u{0007}");
                self.clear_osc_type_variables();
            }
            27 => {
                // Escape.
                self.continue_sequence(EscapeState::OscEsc);
            }
            _ => {
                if !self.collect_terminal_control_args(b) {
                    return;
                }
                if self.osc_type == -1 {
                    self.set_osc_type_variables();
                }
            }
        }
    }

    /// Collects the printable ASCII at the start of `buffer` while in the
    /// `EscapeState::Osc` state, and returns its length. Returns 0 if
    /// [`Self::receive_osc`] has to take the first byte.
    pub(super) fn collect_osc_run(&mut self, buffer: &[u8]) -> usize {
        let free = self
            .terminal_control_args_max_length
            .saturating_sub(self.terminal_control_args.len());
        let buffer = &buffer[..buffer.len().min(free)];
        let mut run = &buffer[..super::simd::scan_printable_ascii(buffer)];
        if self.osc_type == -1 {
            // The type, which can change the maximum length, is looked for from the
            // first colon on.
            if let Some(colon) = run.iter().position(|&b| b == b':') {
                run = &run[..=colon];
            }
        }
        let Ok(text) = std::str::from_utf8(run) else {
            return 0;
        };
        self.terminal_control_args.push_str(text);
        if self.osc_type == -1 && run.last() == Some(&b':') {
            self.set_osc_type_variables();
        }
        run.len()
    }

    /// Receives a code point while in the `EscapeState::OscEsc` state.
    pub(super) fn receive_osc_esc(&mut self, b: u32) {
        match b {
            b if b == '\\' as u32 => {
                self.do_osc("\u{001B}\\");
                self.clear_osc_type_variables();
            }
            _ => {
                // The ESC character was not followed by a \, so insert the
                // ESC and the current character in the arg buffer.
                if !self.collect_terminal_control_args(27) {
                    return;
                }
                if !self.collect_terminal_control_args(b) {
                    return;
                }
                self.continue_sequence(EscapeState::Osc);
            }
        }
    }

    /// Sets the OSC type variables once the `ESC ] type ;` prefix has been
    /// received.
    fn set_osc_type_variables(&mut self) {
        if self.osc_type >= 0 {
            return;
        }
        if !self.terminal_control_args.contains(':') {
            return;
        }

        let mut value = -1;
        for b in self.terminal_control_args.chars() {
            if b == ';' {
                self.osc_type = value;
                break;
            } else if b.is_ascii_digit() {
                value = if value < 0 { 0 } else { value * 10 } + (b as i32 - '0' as i32);
            } else {
                self.osc_type = -2; // Unknown sequence.
                return;
            }
        }

        if self.osc_type >= 0 {
            match self.osc_type {
                52 => {
                    // Android has a ~100KB limit for binder transactions,
                    // including clipboard.
                    self.terminal_control_args_max_length = 100 * 1024 + 10;
                }
                1337 => {
                    // iTerm image command sends the base64 encoded image, do
                    // not run complex logic for each byte and ignore CR/LF
                    // received inside it (the payload may be split into
                    // chunks).
                    self.ignore_crlf_for_osc = true;
                    // Expect a large amount of data for the image bytes:
                    // `imgcat` splits image bytes into 200-byte chunks when
                    // sending with `FilePart=` commands, and the full image
                    // may be up to the max bitmap size.
                    self.terminal_control_args_max_length = MAX_BITMAP_SIZE as usize + 150;
                    self.ensure_terminal_control_args_capacity(256);
                }
                _ => {}
            }
        }
    }

    /// Clears the OSC type variables.
    pub(super) fn clear_osc_type_variables(&mut self) {
        self.osc_type = -1;
        self.ignore_crlf_for_osc = false;
    }

    /// Handles an OSC (Set Text Parameters) command.
    fn do_osc(&mut self, bell_or_string_terminator: &str) {
        // Parse the leading `value` of `value;...` without copying the args:
        // the args may hold a large iTerm image payload.
        let mut value = -1;
        let mut text_parameter_start = 0usize;
        let mut has_semicolon = false;
        for (index, b) in self.terminal_control_args.char_indices() {
            if b == ';' {
                text_parameter_start = index + 1;
                has_semicolon = true;
                break;
            } else if b.is_ascii_digit() {
                value = if value < 0 { 0 } else { value * 10 } + (b as i32 - '0' as i32);
            } else {
                self.unknown_sequence(b as u32);
                self.finish_sequence();
                return;
            }
        }

        if value == 1337 {
            self.do_osc_1337();
            return;
        }

        let args = self.terminal_control_args.clone();
        let text_parameter = if has_semicolon {
            &args[text_parameter_start..]
        } else {
            ""
        };

        match value {
            0 | 1 | 2 => {
                // Change icon name and/or window title.
                self.set_title(Some(text_parameter.to_string()));
            }
            4 => {
                // OSC 4 ; c ; spec - change color number c.
                let mut color_index = -1;
                let mut parsing_pair_start: i32 = -1;
                let mut i = 0usize;
                loop {
                    let end_of_input = i == text_parameter.len();
                    let b = if end_of_input {
                        ';'
                    } else {
                        text_parameter.chars().nth(i).unwrap_or(';')
                    };
                    if b == ';' {
                        if parsing_pair_start < 0 {
                            parsing_pair_start = (i + 1) as i32;
                        } else {
                            if !(0..=255).contains(&color_index) {
                                self.unknown_sequence(b as u32);
                                self.finish_sequence();
                                return;
                            }
                            let spec = &text_parameter
                                [parsing_pair_start as usize..i.min(text_parameter.len())];
                            self.colors.try_parse_color(color_index, spec);
                            self.session.on_colors_changed();
                            color_index = -1;
                            parsing_pair_start = -1;
                        }
                    } else if parsing_pair_start >= 0 {
                        // We have passed a color index and are now going
                        // through the color spec.
                    } else if b.is_ascii_digit() {
                        color_index = if color_index < 0 { 0 } else { color_index * 10 }
                            + (b as i32 - '0' as i32);
                    } else {
                        self.unknown_sequence(b as u32);
                        self.finish_sequence();
                        return;
                    }
                    if end_of_input {
                        break;
                    }
                    i += 1;
                }
            }
            10 | 11 | 12 => {
                // Set foreground/background/cursor color.
                let mut special_index = text_style::COLOR_INDEX_FOREGROUND + (value - 10);
                let mut last_semi_index = 0usize;
                let mut char_index = 0usize;
                loop {
                    let end_of_input = char_index == text_parameter.len();
                    let b = text_parameter.chars().nth(char_index);
                    if end_of_input || b == Some(';') {
                        let color_spec =
                            &text_parameter[last_semi_index..char_index.min(text_parameter.len())];
                        if color_spec == "?" {
                            // Report current color in the same format xterm
                            // and gnome-terminal do.
                            let rgb = self.colors.current_colors[special_index as usize];
                            let r = (65535 * ((rgb & 0x00FF_0000u32 as i32) >> 16)) / 255;
                            let g = (65535 * ((rgb & 0x0000_FF00) >> 8)) / 255;
                            let b = (65535 * (rgb & 0x0000_00FF)) / 255;
                            self.write_string(&format!(
                                "\u{001B}]{value};rgb:{r:04x}/{g:04x}/{b:04x}{bell_or_string_terminator}"
                            ));
                        } else {
                            self.colors.try_parse_color(special_index, color_spec);
                            self.session.on_colors_changed();
                        }
                        special_index += 1;
                        if end_of_input
                            || special_index > text_style::COLOR_INDEX_CURSOR
                            || char_index + 1 >= text_parameter.len()
                        {
                            break;
                        }
                        char_index += 1;
                        last_semi_index = char_index;
                        continue;
                    }
                    char_index += 1;
                }
            }
            52 => {
                // Manipulate Selection Data. Skip the optional first
                // selection parameter(s).
                if let Some(start_index) = text_parameter.find(';') {
                    let encoded = &text_parameter[start_index + 1..];
                    match base64_decode(encoded) {
                        Some(decoded) => {
                            if let Ok(text) = String::from_utf8(decoded) {
                                self.session.on_copy_text_to_clipboard(text);
                            }
                        }
                        None => {
                            log::error!(
                                "OSC Manipulate selection, invalid string '{text_parameter}'"
                            );
                        }
                    }
                }
            }
            104 => {
                // 104;c - Reset Color Number c.
                if text_parameter.is_empty() {
                    self.colors.reset();
                    self.session.on_colors_changed();
                } else {
                    let mut last_index = 0usize;
                    let mut char_index = 0usize;
                    loop {
                        let end_of_input = char_index == text_parameter.len();
                        let b = text_parameter.chars().nth(char_index);
                        if end_of_input || b == Some(';') {
                            let value_str =
                                &text_parameter[last_index..char_index.min(text_parameter.len())];
                            if let Ok(color_to_reset) = value_str.parse::<i32>() {
                                self.colors.reset_index(color_to_reset);
                                self.session.on_colors_changed();
                            }
                            if end_of_input {
                                break;
                            }
                            char_index += 1;
                            last_index = char_index;
                            continue;
                        }
                        char_index += 1;
                    }
                }
            }
            110 | 111 | 112 => {
                // Reset foreground/background/cursor color.
                self.colors
                    .reset_index(text_style::COLOR_INDEX_FOREGROUND + (value - 110));
                self.session.on_colors_changed();
            }
            119 => {
                // Reset highlight color - not supported.
            }
            1337 => {
                // iTerm image protocol. Handled by `do_osc_1337` before the
                // args are copied above, so this arm is never reached.
                unreachable!();
            }
            _ => self.unknown_parameter(value),
        }

        // Free the image from memory if an incomplete `MultipartFile` command
        // was received without a `FileEnd`. The image cannot be cleared in
        // `clear_osc_type_variables()` as sequential OSC commands are
        // received for `MultipartFile` commands, and the image is required
        // to be set until the final `FileEnd` command is received.
        if self.iterm_image.is_some() && value != 1337 {
            self.iterm_image = None;
        }

        self.finish_sequence();
    }

    /// Handles an iTerm `OSC 1337` command — port of the corresponding part
    /// of `TerminalEmulator.doOsc()`.
    ///
    /// - https://iterm2.com/documentation-images.html
    /// - https://iterm2.com/documentation-escape-codes.html
    fn do_osc_1337(&mut self) {
        let args_chars: Vec<char> = self.terminal_control_args.chars().collect();
        let args_length = args_chars.len();
        let prefix_end = usize::min(19, args_length);
        let control_command_prefix: String = args_chars[5..prefix_end].iter().collect();

        if control_command_prefix.starts_with("File=")
            || control_command_prefix.starts_with("MultipartFile=")
            || control_command_prefix.starts_with("FilePart=")
            || control_command_prefix == "FileEnd"
        {
            let mut i_term_image: Option<ITermImage> = None;
            let mut osc_args_cleared = false;

            // `File = [optional arguments] : base-64 encoded file contents ^G`
            if control_command_prefix.starts_with("File=") {
                if self.iterm_image.is_some() {
                    log::warn!(
                        "A new iTerm 'File' command received while already processing a 'MultipartFile' command"
                    );
                    self.iterm_image = None; // Unset old image.
                }

                let mut image = ITermImage::new(false);
                let (cell_width, columns, cell_height, rows) = (
                    self.cell_width_pixels(),
                    self.columns(),
                    self.cell_height_pixels(),
                    self.rows(),
                );
                let index =
                    image.read_arguments(cell_width, columns, cell_height, rows, &args_chars, 10);
                if index < 10 || !image.read_image(&args_chars, index as usize) {
                    // The image is dropped.
                } else {
                    // Free the image data from memory held in the osc command
                    // arguments as it is no longer needed.
                    self.clear_terminal_control_args();
                    osc_args_cleared = true;
                    if image.decode_image() {
                        i_term_image = Some(image);
                    }
                }
            }
            // `MultipartFile = [optional arguments] ^G`
            else if control_command_prefix.starts_with("MultipartFile=") {
                if self.iterm_image.is_some() {
                    log::warn!(
                        "A new iTerm 'MultipartFile' command received while already processing a 'MultipartFile' command"
                    );
                    self.iterm_image = None; // Unset old image.
                }

                let mut image = ITermImage::new(true);
                let (cell_width, columns, cell_height, rows) = (
                    self.cell_width_pixels(),
                    self.columns(),
                    self.cell_height_pixels(),
                    self.rows(),
                );
                if image.read_arguments(cell_width, columns, cell_height, rows, &args_chars, 19)
                    >= 19
                {
                    self.iterm_image = Some(image);
                }
            }
            // `FilePart = base64 encoded file contents ^G`
            else if control_command_prefix.starts_with("FilePart=") {
                let mut invalid = false;
                match self.iterm_image.as_mut() {
                    None => {
                        // Java returns from `doOsc()` here without finishing
                        // the sequence, which is preserved for parity.
                        log::error!(
                            "An iTerm 'FilePart' command received without a 'MultipartFile' command preceding it"
                        );
                        return;
                    }
                    Some(image) => {
                        if !image.read_image(&args_chars, 14) {
                            invalid = true;
                        }
                    }
                }
                if invalid {
                    self.iterm_image = None;
                }
            }
            // `FileEnd ^G`
            else {
                let mut image = match self.iterm_image.take() {
                    None => {
                        // Java returns from `doOsc()` here without finishing
                        // the sequence, which is preserved for parity.
                        log::error!(
                            "An iTerm 'FileEnd' command received without a 'MultipartFile' command preceding it"
                        );
                        return;
                    }
                    Some(image) => image,
                };
                if !image.set_multipart_image_read() || !image.decode_image() {
                    // The image is dropped.
                } else {
                    i_term_image = Some(image);
                }
            }

            // Free image data from memory held in the osc command arguments
            // as it is no longer needed.
            if !osc_args_cleared {
                self.clear_terminal_control_args();
            }

            if let Some(image) = i_term_image {
                // Display the image inline in the terminal.
                if image.is_inline() {
                    let (cursor_col, cursor_row, cell_width, cell_height) = (
                        self.cursor_col,
                        self.cursor_row,
                        self.cell_width_pixels,
                        self.cell_height_pixels,
                    );
                    if let Some(decoded) = image.decoded_image() {
                        let mut cursor_delta = self.screen_mut().add_terminal_bitmap_for_image(
                            decoded,
                            cursor_col,
                            cursor_row,
                            cell_width,
                            cell_height,
                            image.width(),
                            image.height(),
                            image.should_preserve_aspect_ratio(),
                        );

                        let mut col = cursor_delta.1 + self.cursor_col;
                        if col < self.columns - 1 {
                            cursor_delta.0 -= 1;
                        } else {
                            col = 0;
                        }
                        while cursor_delta.0 > 0 {
                            self.do_linefeed();
                            cursor_delta.0 -= 1;
                        }
                        self.cursor_col = col;
                    }
                }
                // Saving files in the downloads folder is not supported
                // currently.
            }
        } else if control_command_prefix.starts_with("ReportCellSize") {
            self.write_string(&format!(
                "\u{001B}1337;ReportCellSize={};{}\u{0007}",
                self.cell_height_pixels(),
                self.cell_width_pixels()
            ));
            self.iterm_image = None;
        } else {
            // Free the image from memory for any non `MultipartFile=`
            // related commands.
            self.iterm_image = None;
        }

        self.finish_sequence();
    }
}

/// Decodes base64 with the Java `Base64.DEFAULT` semantics (tolerates CR/LF,
/// ignores padding errors where Java would).
fn base64_decode(input: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    // Java's DEFAULT decoder ignores line separators.
    let filtered: String = input.chars().filter(|&c| c != '\r' && c != '\n').collect();
    base64::engine::general_purpose::STANDARD
        .decode(filtered)
        .ok()
}
