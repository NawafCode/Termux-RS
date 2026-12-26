//! The Rust port of the calculations on preferences.

#![forbid(unsafe_code)]

/// Port of `defaultFontSizes` (`src/main/java/reference/PreferencesReference.java`).
///
/// Returns the default, minimum and maximum font size for a display on which a
/// density independent pixel has the given size.
pub fn default_font_sizes(dip_in_pixels: f64) -> Result<Vec<i64>, String> {
    // Java computes in `float`. Casts saturate and turn NaN into 0 in both languages.
    let dip = dip_in_pixels as f32;
    // Keeps the text visible when the user zooms out by mistake.
    let min = (4.0 * dip) as i32;
    // `Math.round()` rounds halves up, unlike `f32::round()`.
    let rounded = (f64::from(12.0 * dip) + 0.5).floor() as i32;
    // Sizes change in steps of two.
    let default = if rounded % 2 == 1 {
        rounded - 1
    } else {
        rounded
    };
    Ok(vec![default.into(), min.into(), 256])
}

/// Port of `changedFontSize` (`src/main/java/reference/PreferencesReference.java`).
///
/// `min` wins when the limits are the wrong way round.
pub fn changed_font_size(
    font_size: i64,
    increase: bool,
    min: i64,
    max: i64,
) -> Result<i64, String> {
    let step = if increase { 2 } else { -2 };
    let size = (font_size as i32).wrapping_add(step);
    Ok(i64::from(size).min(max).max(min))
}

#[cfg(test)]
mod tests {
    use super::{changed_font_size, default_font_sizes};

    #[test]
    fn default_size_is_even() {
        assert_eq!(default_font_sizes(1.0).unwrap(), [12, 4, 256]);
        assert_eq!(default_font_sizes(2.625).unwrap(), [32, 10, 256]);
        assert_eq!(default_font_sizes(2.75).unwrap(), [32, 11, 256]);
    }

    #[test]
    fn size_stays_within_the_limits() {
        assert_eq!(changed_font_size(32, true, 10, 256), Ok(34));
        assert_eq!(changed_font_size(256, true, 10, 256), Ok(256));
        assert_eq!(changed_font_size(11, false, 10, 256), Ok(10));
        assert_eq!(changed_font_size(5, false, 10, 1), Ok(10));
    }
}
