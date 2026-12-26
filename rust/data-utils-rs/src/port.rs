//! The Rust port of the conversions in `DataUtils`.

#![forbid(unsafe_code)]

use std::fmt::Write;
use std::num::IntErrorKind;

use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

/// Port of `getFloatFromString` (`src/main/java/reference/DataUtilsReference.java`).
pub fn get_float_from_string(value: String, def: f64) -> Result<f64, String> {
    // Java computes in `float`.
    Ok(parse_float(&value).unwrap_or(def as f32).into())
}

/// `Float.parseFloat`, which differs from Rust in spaces, suffixes, the names
/// of the special values and hexadecimal numbers.
pub fn parse_float(text: &str) -> Option<f32> {
    let (negative, number) = split_sign(text.trim_matches(|c| c <= ' '));
    let digits = number.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(number);
    let magnitude = if number == "NaN" {
        f32::NAN
    } else if number == "Infinity" {
        f32::INFINITY
    } else if let Some(hex) = digits.strip_prefix("0x").or(digits.strip_prefix("0X")) {
        parse_hex_float(hex)?
    } else if digits.starts_with(|c: char| c == '.' || c.is_ascii_digit()) {
        digits.parse().ok()?
    } else {
        return None;
    };
    Some(if negative { -magnitude } else { magnitude })
}

/// Returns whether the number is negative, and the number without its sign.
fn split_sign(text: &str) -> (bool, &str) {
    match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    }
}

/// Parses `1.8p3`, the part after `0x`.
fn parse_hex_float(text: &str) -> Option<f32> {
    let (digits, exponent) = text.split_once(['p', 'P'])?;
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    // An exponent too large for `i64` decides the result whatever the digits are.
    let exponent = match exponent.parse::<i64>() {
        Ok(exponent) => exponent.clamp(-1 << 40, 1 << 40),
        Err(error) if *error.kind() == IntErrorKind::PosOverflow => 1 << 40,
        Err(error) if *error.kind() == IntErrorKind::NegOverflow => -1 << 40,
        Err(_) => return None,
    };

    // Keep up to 52 bits. The lowest one also remembers dropped digits, so that
    // only the conversion to `f32` rounds: until then the value is exact.
    let mut mantissa: u64 = 0;
    let mut scale: i64 = -4 * fraction.len() as i64;
    for c in whole.chars().chain(fraction.chars()) {
        let digit = u64::from(c.to_digit(16)?);
        if mantissa >> 48 == 0 {
            mantissa = mantissa << 4 | digit;
        } else {
            mantissa |= u64::from(digit != 0);
            scale += 4;
        }
    }
    let exponent = (exponent + scale).clamp(-900, 900) as i32;
    Some((mantissa as f64 * 2f64.powi(exponent)) as f32)
}

/// Port of `getIntFromString` (`src/main/java/reference/DataUtilsReference.java`).
pub fn get_int_from_string(value: String, def: i64) -> Result<i64, String> {
    Ok(parse_int(&value).map_or(def, i64::from))
}

/// `Integer.parseInt`, which takes the decimal digits of every script.
pub fn parse_int(text: &str) -> Option<i32> {
    let (negative, digits) = split_sign(text);
    if digits.is_empty() {
        return None;
    }
    let mut value: i64 = 0;
    for c in digits.chars() {
        value = value * 10 + i64::from(decimal_digit(c)?);
        if value > i64::from(i32::MAX) + 1 {
            return None;
        }
    }
    i32::try_from(if negative { -value } else { value }).ok()
}

/// `Character.digit(char, 10)`. A `char` holds no digits beyond U+FFFF.
fn decimal_digit(c: char) -> Option<u32> {
    if c.is_ascii() {
        return c.to_digit(10);
    }
    let is_digit = |code: u32| {
        char::from_u32(code).is_some_and(|c| c.general_category() == GeneralCategory::DecimalNumber)
    };
    let code = c as u32;
    if code > 0xffff || !is_digit(code) {
        return None;
    }
    // Digits come in runs of ten that start with zero.
    (0..10).take_while(|back| is_digit(code - back)).last()
}

/// Port of `bytesToHex` (`src/main/java/reference/DataUtilsReference.java`).
pub fn bytes_to_hex(bytes: Vec<i64>) -> Result<String, String> {
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Java bytes are signed. Writing to a `String` cannot fail.
        let _ = write!(hex, "{:02X}", byte as u8);
    }
    Ok(hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_follow_java() {
        for (text, expected) in [
            (" 1.5\0", Some(1.5)),
            ("1f", Some(1.0)),
            ("5.D", Some(5.0)),
            ("-Infinity", Some(f32::NEG_INFINITY)),
            ("0x1.8p1f", Some(3.0)),
            ("0x1.0000010001p0", Some(f32::from_bits(0x3f80_0001))),
            ("0x1.000001p0", Some(1.0)),
            ("0x1p-150", Some(0.0)),
            ("0x1.8p-149", Some(f32::from_bits(2))),
            ("0x1p128", Some(f32::INFINITY)),
            ("0x0p99999999999999999999", Some(0.0)),
            ("0x1", None),
            ("0x.p1", None),
            ("inf", None),
            ("+-1", None),
            ("1_0", None),
            ("\u{a0}1", None),
            ("١", None),
            ("", None),
        ] {
            assert_eq!(parse_float(text), expected, "{text:?}");
        }
        assert!(parse_float("+NaN").is_some_and(f32::is_nan));
    }

    #[test]
    fn integers_follow_java() {
        for (text, expected) in [
            ("+5", Some(5)),
            ("-2147483648", Some(i32::MIN)),
            ("2147483648", None),
            ("-١٢", Some(-12)),
            ("９", Some(9)),
            ("𝟙", None),
            (" 1", None),
            ("-", None),
            ("", None),
        ] {
            assert_eq!(parse_int(text), expected, "{text:?}");
        }
    }

    #[test]
    fn hex_uses_unsigned_bytes() {
        assert_eq!(bytes_to_hex(vec![0, 127, -128, -1]).unwrap(), "007F80FF");
    }
}
