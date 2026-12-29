//! Current terminal colors — port of `TerminalColors.java` and the default
//! color scheme of `TerminalColorScheme.java`.

use super::color_scheme_defaults::DEFAULT_COLORSCHEME;
use crate::conversions::parse_int;
use crate::screen::text_style::{
    COLOR_INDEX_BACKGROUND, COLOR_INDEX_CURSOR, COLOR_INDEX_FOREGROUND, NUM_INDEXED_COLORS,
};

const COLOR_COUNT: usize = NUM_INDEXED_COLORS as usize;

/// Sets `colors` to the defaults and then to the keys and values of `colors.properties`.
///
/// Without a `cursor` entry, the cursor gets a color that is visible on the background.
/// An invalid entry ends the update, and the entries before it stay.
pub fn update_color_scheme<'a>(
    colors: &mut [i32; COLOR_COUNT],
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<(), String> {
    *colors = DEFAULT_COLORSCHEME;
    let mut has_cursor = false;
    for (key, value) in entries {
        let invalid_key = || format!("IllegalArgumentException: Invalid property: '{key}'");
        let index = match key {
            "foreground" => COLOR_INDEX_FOREGROUND,
            "background" => COLOR_INDEX_BACKGROUND,
            "cursor" => {
                has_cursor = true;
                COLOR_INDEX_CURSOR
            }
            _ => key
                .strip_prefix("color")
                .and_then(parse_int)
                .ok_or_else(invalid_key)?,
        };
        let color = TerminalColors::parse(value).ok_or_else(|| {
            format!("IllegalArgumentException: Property '{key}' has invalid color: '{value}'")
        })?;
        *usize::try_from(index)
            .ok()
            .and_then(|index| colors.get_mut(index))
            .ok_or_else(invalid_key)? = color;
    }
    if !has_cursor {
        let background = colors[COLOR_INDEX_BACKGROUND as usize];
        if let Some(color) = cursor_color_for_background(background) {
            colors[COLOR_INDEX_CURSOR as usize] = color;
        }
    }
    Ok(())
}

/// White for a dark and black for a bright background. `None` for black, on which the
/// cursor keeps its color.
pub fn cursor_color_for_background(background: i32) -> Option<i32> {
    match TerminalColors::perceived_brightness(background) {
        0 => None,
        1..130 => Some(0xFFFF_FFFF_u32 as i32),
        _ => Some(0xFF00_0000_u32 as i32),
    }
}

/// Current terminal colors (if different from default).
pub struct TerminalColors {
    /// The current terminal colors, normally set from the color theme, but
    /// possibly set dynamically with the OSC 4 control sequence.
    pub current_colors: [i32; NUM_INDEXED_COLORS as usize],
}

impl Default for TerminalColors {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalColors {
    /// Creates a new instance with default colors from the theme.
    pub fn new() -> Self {
        let mut colors = Self {
            current_colors: [0; NUM_INDEXED_COLORS as usize],
        };
        colors.reset();
        colors
    }

    /// Resets a particular indexed color with the default color from the
    /// color theme.
    pub fn reset_index(&mut self, index: i32) {
        self.current_colors[index as usize] = DEFAULT_COLORSCHEME[index as usize];
    }

    /// The default color at `index` from the color theme.
    pub fn default_color(index: i32) -> i32 {
        DEFAULT_COLORSCHEME[index as usize]
    }

    /// The complete default color table from the color theme.
    pub fn default_colors() -> &'static [i32; NUM_INDEXED_COLORS as usize] {
        &DEFAULT_COLORSCHEME
    }

    /// Resets all indexed colors with the default color from the color theme.
    pub fn reset(&mut self) {
        self.current_colors.copy_from_slice(&DEFAULT_COLORSCHEME);
    }

    /// Tries to parse a color from a text parameter into a specified index.
    pub fn try_parse_color(&mut self, into_index: i32, text_parameter: &str) {
        if let Some(color) = Self::parse(text_parameter) {
            self.current_colors[into_index as usize] = color;
        }
    }

    /// Parses a color according to XParseColor
    /// (http://manpages.ubuntu.com/manpages/intrepid/man3/XQueryColor.3.html).
    ///
    /// Supports `#RGB`, `#RRGGBB`, `#RRRGGGBBB`, `#RRRRGGGGBBBB` and
    /// `rgb:<red>/<green>/<blue>` specifications.
    pub fn parse(text: &str) -> Option<i32> {
        let chars: Vec<char> = text.chars().collect();
        let (skip_initial, skip_between);
        if chars.first() == Some(&'#') {
            skip_initial = 1;
            skip_between = 0;
        } else if text.starts_with("rgb:") {
            skip_initial = 4;
            skip_between = 1;
        } else {
            return None;
        }

        let chars_for_colors = chars.len().checked_sub(skip_initial + 2 * skip_between)?;
        if chars_for_colors % 3 != 0 {
            return None; // Unequal lengths.
        }
        let component_length = chars_for_colors / 3;
        let mult = 255.0 / ((2f64).powi((component_length * 4) as i32) - 1.0);

        let mut current_position = skip_initial;
        let r_string: String = chars[current_position..current_position + component_length]
            .iter()
            .collect();
        current_position += component_length + skip_between;
        let g_string: String = chars[current_position..current_position + component_length]
            .iter()
            .collect();
        current_position += component_length + skip_between;
        let b_string: String = chars[current_position..current_position + component_length]
            .iter()
            .collect();

        let r = (i32::from_str_radix(&r_string, 16).ok()? as f64 * mult) as i32;
        let g = (i32::from_str_radix(&g_string, 16).ok()? as f64 * mult) as i32;
        let b = (i32::from_str_radix(&b_string, 16).ok()? as f64 * mult) as i32;

        Some((0xFFu32 << 24) as i32 | r << 16 | g << 8 | b)
    }

    /// The perceived brightness of the color based on its RGB components.
    ///
    /// https://www.nbdtech.com/Blog/archive/2008/04/27/Calculating-the-Perceived-Brightness-of-a-Color.aspx
    ///
    /// Returns a value between 0-255.
    pub fn perceived_brightness(color: i32) -> i32 {
        let red = ((color >> 16) & 0xFF) as f64;
        let green = ((color >> 8) & 0xFF) as f64;
        let blue = (color & 0xFF) as f64;

        (red * red * 0.241 + green * green * 0.691 + blue * blue * 0.068)
            .sqrt()
            .floor() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex_shorthand() {
        assert_eq!(Some(0xFF_00_00_FFu32 as i32), TerminalColors::parse("#00F"));
        assert_eq!(Some(0xFF_FF_FF_00u32 as i32), TerminalColors::parse("#FF0"));
        assert_eq!(
            Some(0xFF_12_34_56u32 as i32),
            TerminalColors::parse("#123456")
        );
        assert_eq!(Some(0xFF_00_00_00u32 as i32), TerminalColors::parse("#000"));
    }

    #[test]
    fn parse_rgb_specification() {
        assert_eq!(
            Some(0xFF_FF_00_00u32 as i32),
            TerminalColors::parse("rgb:ff/00/00")
        );
        assert_eq!(
            Some(0xFF_FF_00_00u32 as i32),
            TerminalColors::parse("rgb:f/0/0")
        );
    }

    #[test]
    fn parse_invalid() {
        assert_eq!(None, TerminalColors::parse(""));
        assert_eq!(None, TerminalColors::parse("#12"));
        assert_eq!(None, TerminalColors::parse("red"));
        assert_eq!(None, TerminalColors::parse("rgb:00/11"));
        // Too short for its separators.
        assert_eq!(None, TerminalColors::parse("rgb:"));
        assert_eq!(None, TerminalColors::parse("rgb:x"));
        assert_eq!(None, TerminalColors::parse("#"));
    }

    fn updated(entries: &[(&str, &str)]) -> ([i32; COLOR_COUNT], Result<(), String>) {
        let mut colors = [0; COLOR_COUNT];
        let result = update_color_scheme(&mut colors, entries.iter().copied());
        (colors, result)
    }

    #[test]
    fn scheme_starts_with_the_defaults() {
        assert_eq!((DEFAULT_COLORSCHEME, Ok(())), updated(&[]));
    }

    #[test]
    fn scheme_takes_named_and_numbered_colors() {
        let (colors, result) = updated(&[
            ("foreground", "#010203"),
            ("background", "#ffffff"),
            ("color0", "#040506"),
            ("color255", "rgb:0/8/f"),
        ]);
        assert_eq!(Ok(()), result);
        assert_eq!(0xFF01_0203_u32 as i32, colors[256]);
        assert_eq!(-1, colors[257]);
        // Black on a bright background.
        assert_eq!(0xFF00_0000_u32 as i32, colors[258]);
        assert_eq!(0xFF04_0506_u32 as i32, colors[0]);
        assert_eq!(0xFF00_88FF_u32 as i32, colors[255]);
    }

    #[test]
    fn scheme_keeps_the_cursor_of_the_user() {
        let (colors, _) = updated(&[("cursor", "#123456"), ("background", "#ffffff")]);
        assert_eq!(0xFF12_3456_u32 as i32, colors[258]);
    }

    #[test]
    fn scheme_reports_invalid_entries_and_keeps_those_before() {
        for key in ["colour1", "color", "colorx", "color259", "color-1"] {
            let (colors, result) = updated(&[("color1", "#123456"), (key, "#000000")]);
            assert_eq!(
                Err(format!(
                    "IllegalArgumentException: Invalid property: '{key}'"
                )),
                result
            );
            assert_eq!(0xFF12_3456_u32 as i32, colors[1]);
        }
        assert_eq!(
            Err("IllegalArgumentException: Property 'color1' has invalid color: 'red'".to_owned()),
            updated(&[("color1", "red")]).1
        );
    }

    #[test]
    fn resets_to_defaults() {
        let mut colors = TerminalColors::new();
        colors.try_parse_color(5, "#00FF00");
        assert_eq!(colors.current_colors[5], 0xFF00_FF00u32 as i32);
        colors.reset();
        assert_eq!(colors.current_colors[5], DEFAULT_COLORSCHEME[5]);
    }
}
