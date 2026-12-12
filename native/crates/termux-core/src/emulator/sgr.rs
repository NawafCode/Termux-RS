//! Select Graphic Rendition (SGR) attribute and color handler.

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
use crate::screen::text_style;

impl TerminalEmulator {
    /// Select Graphic Rendition (SGR).
    pub(super) fn select_graphic_rendition(&mut self) {
        let arg_index = usize::min(self.arg_index, self.args.len() - 1);
        let mut i = 0usize;
        while i <= arg_index {
            // Skip leading sub parameters.
            if self.args_sub_params_bitset & (1 << i) != 0 {
                i += 1;
                continue;
            }

            let mut code = self.get_arg(i, 0, false);
            if code < 0 {
                if self.arg_index > 0 {
                    i += 1;
                    continue;
                } else {
                    code = 0;
                }
            }
            if code == 0 {
                // Reset.
                self.fore_color = text_style::COLOR_INDEX_FOREGROUND;
                self.back_color = text_style::COLOR_INDEX_BACKGROUND;
                self.effect = 0;
            } else if code == 1 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_BOLD;
            } else if code == 2 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_DIM;
            } else if code == 3 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_ITALIC;
            } else if code == 4 {
                if i + 1 <= arg_index && self.args_sub_params_bitset & (1 << (i + 1)) != 0 {
                    // Sub parameter (kitty underlines).
                    i += 1;
                    if self.args[i] == 0 {
                        self.effect &= !text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
                    } else {
                        self.effect |= text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
                    }
                } else {
                    self.effect |= text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
                }
            } else if code == 5 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_BLINK;
            } else if code == 7 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_INVERSE;
            } else if code == 8 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_INVISIBLE;
            } else if code == 9 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_STRIKETHROUGH;
            } else if code == 10 || code == 11 {
                // Exit/enter alt charset (TERM=linux) - ignore.
            } else if code == 22 {
                // Normal color or intensity, neither bright, bold nor faint.
                self.effect &=
                    !(text_style::CHARACTER_ATTRIBUTE_BOLD | text_style::CHARACTER_ATTRIBUTE_DIM);
            } else if code == 23 {
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_ITALIC;
            } else if code == 24 {
                // Underline: none.
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
            } else if code == 25 {
                // Blink: none.
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_BLINK;
            } else if code == 27 {
                // Image: positive.
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_INVERSE;
            } else if code == 28 {
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_INVISIBLE;
            } else if code == 29 {
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_STRIKETHROUGH;
            } else if (30..=37).contains(&code) {
                self.fore_color = code - 30;
            } else if code == 38 || code == 48 || code == 58 {
                // Extended set foreground(38)/background(48)/underline(58)
                // color.
                if i + 2 > arg_index {
                    i += 1;
                    continue;
                }
                let first_arg = self.args[i + 1];
                if first_arg == 2 {
                    if i + 4 > arg_index {
                        log::warn!("Too few CSI{code};2 RGB arguments");
                    } else {
                        let red = self.get_arg(i + 2, 0, false);
                        let green = self.get_arg(i + 3, 0, false);
                        let blue = self.get_arg(i + 4, 0, false);

                        if !(0..=255).contains(&red)
                            || !(0..=255).contains(&green)
                            || !(0..=255).contains(&blue)
                        {
                            log::warn!("Invalid RGB: {red},{green},{blue}");
                        } else {
                            let argb_color =
                                (0xff_00_00_00u32 as i32) | (red << 16) | (green << 8) | blue;
                            match code {
                                38 => self.fore_color = argb_color,
                                48 => self.back_color = argb_color,
                                _ => self.underline_color = argb_color,
                            }
                        }
                        i += 4; // "2;P_r;P_g;P_r"
                    }
                } else if first_arg == 5 {
                    let color = self.get_arg(i + 2, 0, false);
                    i += 2; // "5;P_s"
                    if color >= 0 && color < text_style::NUM_INDEXED_COLORS {
                        match code {
                            38 => self.fore_color = color,
                            48 => self.back_color = color,
                            _ => self.underline_color = color,
                        }
                    }
                } else {
                    log::warn!("Invalid ISO-8613-3 SGR first argument: {first_arg}");
                }
            } else if code == 39 {
                // Set default foreground color.
                self.fore_color = text_style::COLOR_INDEX_FOREGROUND;
            } else if (40..=47).contains(&code) {
                // Set background color.
                self.back_color = code - 40;
            } else if code == 49 {
                // Set default background color.
                self.back_color = text_style::COLOR_INDEX_BACKGROUND;
            } else if code == 59 {
                // Set default underline color.
                self.underline_color = text_style::COLOR_INDEX_FOREGROUND;
            } else if (90..=97).contains(&code) {
                // Bright foreground colors (aixterm codes).
                self.fore_color = code - 90 + 8;
            } else if (100..=107).contains(&code) {
                // Bright background color (aixterm codes).
                self.back_color = code - 100 + 8;
            }
            i += 1;
        }
    }
}
