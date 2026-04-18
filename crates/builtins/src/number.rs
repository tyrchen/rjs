//! JavaScript number conversion and operations.
//!
//! Implements `ToNumber`, `ToInt32`, `ToUint32`, and other numeric operations
//! per the ECMAScript specification. Also provides `parseInt`, `parseFloat`,
//! and `Number.prototype` methods like `toFixed` and `toString(radix)`.

use rjs_core::{JsError, JsValue};

/// The maximum safe integer in JavaScript: 2^53 - 1.
pub const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// The minimum safe integer in JavaScript: -(2^53 - 1).
pub const MIN_SAFE_INTEGER: f64 = -9_007_199_254_740_991.0;

/// JavaScript `Number.EPSILON`: the smallest difference between two representable numbers.
pub const EPSILON: f64 = f64::EPSILON;

/// JavaScript `Number.MAX_VALUE`.
pub const MAX_VALUE: f64 = f64::MAX;

/// JavaScript `Number.MIN_VALUE`: the smallest positive representable number.
pub const MIN_VALUE: f64 = 5e-324;

/// Convert any [`JsValue`] to an `f64` following the ECMAScript `ToNumber` abstract operation.
///
/// # Conversion rules
///
/// - `undefined` -> `NaN`
/// - `null` -> `+0`
/// - `true` -> `1`, `false` -> `0`
/// - `Int` -> the integer value as `f64`
/// - `Float64` -> the float value
/// - Strings and objects are not handled here (requires runtime context); returns `NaN`.
///
/// # Examples
///
/// ```
/// use rjs_core::JsValue;
/// use rjs_builtins::number::to_number;
///
/// assert_eq!(to_number(&JsValue::NULL), 0.0);
/// assert!(to_number(&JsValue::UNDEFINED).is_nan());
/// assert_eq!(to_number(&JsValue::TRUE), 1.0);
/// assert_eq!(to_number(&JsValue::new_int(42)), 42.0);
/// ```
pub fn to_number(val: &JsValue) -> f64 {
    if let Some(i) = val.as_int() {
        return i as f64;
    }
    if let Some(f) = val.as_float64() {
        return f;
    }
    if let Some(b) = val.as_bool() {
        return if b { 1.0 } else { 0.0 };
    }
    if val.is_null() {
        return 0.0;
    }
    // undefined, objects, strings without runtime context -> NaN
    f64::NAN
}

/// Convert an `f64` to a 32-bit signed integer per ECMAScript `ToInt32`.
///
/// This performs modular wrapping: the value is taken modulo 2^32 and then
/// interpreted as a signed 32-bit integer.
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::to_int32;
///
/// assert_eq!(to_int32(42.9), 42);
/// assert_eq!(to_int32(-42.9), -42);
/// assert_eq!(to_int32(f64::NAN), 0);
/// assert_eq!(to_int32(f64::INFINITY), 0);
/// assert_eq!(to_int32(4294967296.0), 0); // 2^32 wraps to 0
/// ```
pub fn to_int32(val: f64) -> i32 {
    if val.is_nan() || val.is_infinite() || val == 0.0 {
        return 0;
    }
    let n = val.trunc();
    let int32_bit = n.rem_euclid(4_294_967_296.0);
    let result = int32_bit as u32;
    result as i32
}

/// Convert an `f64` to a 32-bit unsigned integer per ECMAScript `ToUint32`.
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::to_uint32;
///
/// assert_eq!(to_uint32(42.9), 42);
/// assert_eq!(to_uint32(-1.0), 4294967295);
/// assert_eq!(to_uint32(f64::NAN), 0);
/// ```
pub fn to_uint32(val: f64) -> u32 {
    if val.is_nan() || val.is_infinite() || val == 0.0 {
        return 0;
    }
    let n = val.trunc();
    let uint32_bit = n.rem_euclid(4_294_967_296.0);
    uint32_bit as u32
}

/// Convert an `f64` to an integer or infinity per ECMAScript `ToIntegerOrInfinity`.
///
/// Returns `0.0` for `NaN`, otherwise truncates toward zero. Infinities pass through.
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::to_integer_or_infinity;
///
/// assert_eq!(to_integer_or_infinity(f64::NAN), 0.0);
/// assert_eq!(to_integer_or_infinity(3.7), 3.0);
/// assert_eq!(to_integer_or_infinity(-3.7), -3.0);
/// assert_eq!(to_integer_or_infinity(f64::INFINITY), f64::INFINITY);
/// ```
pub fn to_integer_or_infinity(val: f64) -> f64 {
    if val.is_nan() || val == 0.0 {
        return 0.0;
    }
    if val.is_infinite() {
        return val;
    }
    val.trunc()
}

/// Check if an `f64` is `NaN` (equivalent to `Number.isNaN`).
///
/// Unlike the global `isNaN`, this does not coerce the argument.
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::is_nan;
///
/// assert!(is_nan(f64::NAN));
/// assert!(!is_nan(0.0));
/// assert!(!is_nan(f64::INFINITY));
/// ```
#[inline]
pub fn is_nan(val: f64) -> bool {
    val.is_nan()
}

/// Check if an `f64` is finite (equivalent to `Number.isFinite`).
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::is_finite;
///
/// assert!(is_finite(42.0));
/// assert!(!is_finite(f64::NAN));
/// assert!(!is_finite(f64::INFINITY));
/// ```
#[inline]
pub fn is_finite(val: f64) -> bool {
    val.is_finite()
}

/// Check if an `f64` is an integer (equivalent to `Number.isInteger`).
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::is_integer;
///
/// assert!(is_integer(42.0));
/// assert!(is_integer(-0.0));
/// assert!(!is_integer(42.5));
/// assert!(!is_integer(f64::NAN));
/// ```
#[inline]
pub fn is_integer(val: f64) -> bool {
    val.is_finite() && val.trunc() == val
}

/// Check if an `f64` is a safe integer (equivalent to `Number.isSafeInteger`).
///
/// A safe integer is an integer whose absolute value is at most 2^53 - 1.
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::is_safe_integer;
///
/// assert!(is_safe_integer(42.0));
/// assert!(!is_safe_integer(9007199254740992.0)); // 2^53
/// assert!(!is_safe_integer(42.5));
/// ```
#[inline]
pub fn is_safe_integer(val: f64) -> bool {
    is_integer(val) && val.abs() <= MAX_SAFE_INTEGER
}

/// Format an `f64` with a fixed number of decimal digits (equivalent to
/// `Number.prototype.toFixed`).
///
/// # Errors
///
/// Returns [`JsError::Range`] if `digits` is greater than 100.
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::to_fixed;
///
/// assert_eq!(to_fixed(3.14159, 2).unwrap(), "3.14");
/// assert_eq!(to_fixed(3.0, 2).unwrap(), "3.00");
/// ```
pub fn to_fixed(val: f64, digits: u32) -> Result<String, JsError> {
    if digits > 100 {
        return Err(JsError::Range(
            "toFixed() digits argument must be between 0 and 100".into(),
        ));
    }
    if val.is_nan() {
        return Ok("NaN".into());
    }
    if val.is_infinite() {
        return if val > 0.0 {
            Ok("Infinity".into())
        } else {
            Ok("-Infinity".into())
        };
    }
    Ok(format!("{val:.prec$}", prec = digits as usize))
}

/// Convert an `f64` to a string in the given radix (equivalent to
/// `Number.prototype.toString(radix)`).
///
/// # Errors
///
/// Returns [`JsError::Range`] if `radix` is not in the range 2..=36.
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::to_string_radix;
///
/// assert_eq!(to_string_radix(255.0, 16).unwrap(), "ff");
/// assert_eq!(to_string_radix(10.0, 2).unwrap(), "1010");
/// assert_eq!(to_string_radix(-10.0, 16).unwrap(), "-a");
/// ```
pub fn to_string_radix(val: f64, radix: u32) -> Result<String, JsError> {
    if !(2..=36).contains(&radix) {
        return Err(JsError::Range(
            "toString() radix must be between 2 and 36".into(),
        ));
    }
    if radix == 10 {
        return Ok(number_to_string(val));
    }
    if val.is_nan() {
        return Ok("NaN".into());
    }
    if val.is_infinite() {
        return if val > 0.0 {
            Ok("Infinity".into())
        } else {
            Ok("-Infinity".into())
        };
    }
    if val == 0.0 {
        return Ok("0".into());
    }

    let negative = val < 0.0;
    let abs_val = val.abs();

    // Handle integer part
    let int_part = abs_val.trunc() as u64;
    let frac_part = abs_val - abs_val.trunc();

    let mut result = integer_to_radix_string(int_part, radix);

    // Handle fractional part if present
    if frac_part > 0.0 {
        result.push('.');
        let mut frac = frac_part;
        // Limit fractional digits to avoid infinite loops
        for _ in 0..52 {
            frac *= f64::from(radix);
            let digit = frac.trunc() as u32;
            result.push(radix_digit(digit));
            frac -= frac.trunc();
            if frac < 1e-15 {
                break;
            }
        }
    }

    if negative {
        result.insert(0, '-');
    }
    Ok(result)
}

/// Convert an `f64` to a string following the ECMAScript `Number::toString()` algorithm.
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::number_to_string;
///
/// assert_eq!(number_to_string(0.0), "0");
/// assert_eq!(number_to_string(-0.0), "0");
/// assert_eq!(number_to_string(42.0), "42");
/// assert_eq!(number_to_string(f64::NAN), "NaN");
/// assert_eq!(number_to_string(f64::INFINITY), "Infinity");
/// assert_eq!(number_to_string(f64::NEG_INFINITY), "-Infinity");
/// ```
pub fn number_to_string(val: f64) -> String {
    if val.is_nan() {
        return "NaN".into();
    }
    if val.is_infinite() {
        return if val > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    // Handle -0
    if val == 0.0 {
        return "0".into();
    }
    // For integers that fit in i64, use integer formatting (avoids trailing ".0")
    if val.trunc() == val && val.abs() < 1e18 {
        #[allow(clippy::cast_possible_truncation)]
        let i = val as i64;
        return i.to_string();
    }
    // General case: use Rust's default float formatting, which matches ES closely
    // but strip trailing zeros from the fractional part
    format!("{val}")
}

/// Parse a string to an integer with an optional radix (equivalent to global `parseInt`).
///
/// If `radix` is `None` or `0`, the radix is auto-detected:
/// - `0x`/`0X` prefix -> base 16
/// - Otherwise -> base 10
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::parse_int;
///
/// assert_eq!(parse_int("42", None), 42.0);
/// assert_eq!(parse_int("0xFF", None), 255.0);
/// assert_eq!(parse_int("111", Some(2)), 7.0);
/// assert!(parse_int("hello", None).is_nan());
/// assert_eq!(parse_int("  42  ", None), 42.0);
/// ```
pub fn parse_int(s: &str, radix: Option<u32>) -> f64 {
    let s = s.trim_start();
    if s.is_empty() {
        return f64::NAN;
    }

    let (negative, s) = match s.as_bytes().first() {
        Some(b'+') => (false, &s[1..]),
        Some(b'-') => (true, &s[1..]),
        _ => (false, s),
    };

    let (radix, s) = match radix {
        Some(0) | None => {
            if s.len() >= 2 && s.as_bytes()[0] == b'0' && (s.as_bytes()[1] | 0x20) == b'x' {
                (16u32, &s[2..])
            } else {
                (10u32, s)
            }
        }
        Some(16) => {
            if s.len() >= 2 && s.as_bytes()[0] == b'0' && (s.as_bytes()[1] | 0x20) == b'x' {
                (16, &s[2..])
            } else {
                (16, s)
            }
        }
        Some(r) => {
            if !(2..=36).contains(&r) {
                return f64::NAN;
            }
            (r, s)
        }
    };

    let mut result: f64 = 0.0;
    let mut any_digits = false;
    for &b in s.as_bytes() {
        let digit = match b {
            b'0'..=b'9' => u32::from(b - b'0'),
            b'a'..=b'z' => u32::from(b - b'a') + 10,
            b'A'..=b'Z' => u32::from(b - b'A') + 10,
            _ => break,
        };
        if digit >= radix {
            break;
        }
        any_digits = true;
        result = result * f64::from(radix) + f64::from(digit);
    }

    if !any_digits {
        return f64::NAN;
    }
    if negative { -result } else { result }
}

/// Parse a string to a floating-point number (equivalent to global `parseFloat`).
///
/// # Examples
///
/// ```
/// use rjs_builtins::number::parse_float;
///
/// assert_eq!(parse_float("3.14"), 3.14);
/// assert_eq!(parse_float("  42  "), 42.0);
/// assert_eq!(parse_float("Infinity"), f64::INFINITY);
/// assert!(parse_float("hello").is_nan());
/// assert_eq!(parse_float("3.14abc"), 3.14);
/// ```
pub fn parse_float(s: &str) -> f64 {
    let s = s.trim_start();
    if s.is_empty() {
        return f64::NAN;
    }

    // Handle Infinity / -Infinity
    if s.starts_with("Infinity") {
        return f64::INFINITY;
    }
    if s.starts_with("-Infinity") {
        return f64::NEG_INFINITY;
    }
    if s.starts_with("+Infinity") {
        return f64::INFINITY;
    }

    // Find the longest prefix that looks like a float
    let mut end = 0;
    let bytes = s.as_bytes();
    let len = bytes.len();

    // Optional sign
    if end < len && (bytes[end] == b'+' || bytes[end] == b'-') {
        end += 1;
    }

    // Digits before decimal point
    while end < len && bytes[end].is_ascii_digit() {
        end += 1;
    }

    // Optional decimal point + digits
    if end < len && bytes[end] == b'.' {
        end += 1;
        while end < len && bytes[end].is_ascii_digit() {
            end += 1;
        }
    }

    // Optional exponent
    if end < len && (bytes[end] == b'e' || bytes[end] == b'E') {
        let saved = end;
        end += 1;
        if end < len && (bytes[end] == b'+' || bytes[end] == b'-') {
            end += 1;
        }
        if end < len && bytes[end].is_ascii_digit() {
            while end < len && bytes[end].is_ascii_digit() {
                end += 1;
            }
        } else {
            end = saved; // Not a valid exponent, backtrack
        }
    }

    let candidate = &s[..end];
    if candidate.is_empty() || candidate == "+" || candidate == "-" || candidate == "." {
        return f64::NAN;
    }

    candidate.parse::<f64>().unwrap_or(f64::NAN)
}

/// Convert an integer to a string in the given radix.
fn integer_to_radix_string(mut val: u64, radix: u32) -> String {
    if val == 0 {
        return "0".into();
    }
    let mut chars = Vec::with_capacity(64);
    while val > 0 {
        let digit = (val % u64::from(radix)) as u32;
        chars.push(radix_digit(digit));
        val /= u64::from(radix);
    }
    chars.reverse();
    chars.into_iter().collect()
}

/// Return the character for a digit value (0-35).
fn radix_digit(digit: u32) -> char {
    if digit < 10 {
        (b'0' + digit as u8) as char
    } else {
        (b'a' + (digit - 10) as u8) as char
    }
}

#[cfg(test)]
#[allow(clippy::approx_constant)]
mod tests {
    use super::*;

    #[test]
    fn test_should_convert_js_values_to_number() {
        assert_eq!(to_number(&JsValue::new_int(42)), 42.0);
        assert_eq!(to_number(&JsValue::new_float64(3.14)), 3.14);
        assert_eq!(to_number(&JsValue::TRUE), 1.0);
        assert_eq!(to_number(&JsValue::FALSE), 0.0);
        assert_eq!(to_number(&JsValue::NULL), 0.0);
        assert!(to_number(&JsValue::UNDEFINED).is_nan());
    }

    #[test]
    fn test_should_convert_to_int32() {
        assert_eq!(to_int32(42.9), 42);
        assert_eq!(to_int32(-42.9), -42);
        assert_eq!(to_int32(0.0), 0);
        assert_eq!(to_int32(-0.0), 0);
        assert_eq!(to_int32(f64::NAN), 0);
        assert_eq!(to_int32(f64::INFINITY), 0);
        assert_eq!(to_int32(f64::NEG_INFINITY), 0);
        assert_eq!(to_int32(4_294_967_296.0), 0); // 2^32
        assert_eq!(to_int32(4_294_967_297.0), 1); // 2^32 + 1
        assert_eq!(to_int32(-1.0), -1);
    }

    #[test]
    fn test_should_convert_to_uint32() {
        assert_eq!(to_uint32(42.9), 42);
        assert_eq!(to_uint32(-1.0), 4_294_967_295);
        assert_eq!(to_uint32(f64::NAN), 0);
        assert_eq!(to_uint32(f64::INFINITY), 0);
        assert_eq!(to_uint32(0.0), 0);
    }

    #[test]
    fn test_should_convert_to_integer_or_infinity() {
        assert_eq!(to_integer_or_infinity(f64::NAN), 0.0);
        assert_eq!(to_integer_or_infinity(0.0), 0.0);
        assert_eq!(to_integer_or_infinity(3.7), 3.0);
        assert_eq!(to_integer_or_infinity(-3.7), -3.0);
        assert_eq!(to_integer_or_infinity(f64::INFINITY), f64::INFINITY);
        assert_eq!(to_integer_or_infinity(f64::NEG_INFINITY), f64::NEG_INFINITY);
    }

    #[test]
    fn test_should_check_is_nan() {
        assert!(is_nan(f64::NAN));
        assert!(!is_nan(0.0));
        assert!(!is_nan(f64::INFINITY));
    }

    #[test]
    fn test_should_check_is_finite() {
        assert!(is_finite(42.0));
        assert!(is_finite(0.0));
        assert!(!is_finite(f64::NAN));
        assert!(!is_finite(f64::INFINITY));
    }

    #[test]
    fn test_should_check_is_integer() {
        assert!(is_integer(42.0));
        assert!(is_integer(-0.0));
        assert!(is_integer(0.0));
        assert!(!is_integer(42.5));
        assert!(!is_integer(f64::NAN));
        assert!(!is_integer(f64::INFINITY));
    }

    #[test]
    fn test_should_check_is_safe_integer() {
        assert!(is_safe_integer(42.0));
        assert!(is_safe_integer(MAX_SAFE_INTEGER));
        assert!(is_safe_integer(MIN_SAFE_INTEGER));
        assert!(!is_safe_integer(9_007_199_254_740_992.0));
        assert!(!is_safe_integer(42.5));
    }

    #[test]
    fn test_should_format_to_fixed() {
        assert_eq!(to_fixed(3.14159, 2).as_deref(), Ok("3.14"));
        assert_eq!(to_fixed(3.0, 2).as_deref(), Ok("3.00"));
        assert_eq!(to_fixed(0.0, 0).as_deref(), Ok("0"));
        assert_eq!(to_fixed(f64::NAN, 2).as_deref(), Ok("NaN"));
        assert_eq!(to_fixed(f64::INFINITY, 2).as_deref(), Ok("Infinity"));
        assert!(to_fixed(1.0, 101).is_err());
    }

    #[test]
    fn test_should_convert_to_string_radix() {
        assert_eq!(to_string_radix(255.0, 16).as_deref(), Ok("ff"));
        assert_eq!(to_string_radix(10.0, 2).as_deref(), Ok("1010"));
        assert_eq!(to_string_radix(-10.0, 16).as_deref(), Ok("-a"));
        assert_eq!(to_string_radix(0.0, 16).as_deref(), Ok("0"));
        assert_eq!(to_string_radix(f64::NAN, 16).as_deref(), Ok("NaN"));
        assert!(to_string_radix(1.0, 1).is_err());
        assert!(to_string_radix(1.0, 37).is_err());
    }

    #[test]
    fn test_should_format_number_to_string() {
        assert_eq!(number_to_string(0.0), "0");
        assert_eq!(number_to_string(-0.0), "0");
        assert_eq!(number_to_string(42.0), "42");
        assert_eq!(number_to_string(-42.0), "-42");
        assert_eq!(number_to_string(f64::NAN), "NaN");
        assert_eq!(number_to_string(f64::INFINITY), "Infinity");
        assert_eq!(number_to_string(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(number_to_string(3.14), "3.14");
    }

    #[test]
    fn test_should_parse_int_basic() {
        assert_eq!(parse_int("42", None), 42.0);
        assert_eq!(parse_int("  42  ", None), 42.0);
        assert_eq!(parse_int("-42", None), -42.0);
        assert_eq!(parse_int("+42", None), 42.0);
        assert_eq!(parse_int("0xFF", None), 255.0);
        assert_eq!(parse_int("0XFF", None), 255.0);
        assert_eq!(parse_int("111", Some(2)), 7.0);
        assert!(parse_int("hello", None).is_nan());
        assert!(parse_int("", None).is_nan());
    }

    #[test]
    fn test_should_parse_int_stops_at_invalid_char() {
        assert_eq!(parse_int("42abc", None), 42.0);
        assert_eq!(parse_int("42.5", None), 42.0);
    }

    #[test]
    fn test_should_parse_float_basic() {
        assert_eq!(parse_float("3.14"), 3.14);
        assert_eq!(parse_float("  42  "), 42.0);
        assert_eq!(parse_float("-3.14"), -3.14);
        assert_eq!(parse_float("1e10"), 1e10);
        assert_eq!(parse_float("Infinity"), f64::INFINITY);
        assert_eq!(parse_float("-Infinity"), f64::NEG_INFINITY);
        assert!(parse_float("hello").is_nan());
        assert!(parse_float("").is_nan());
    }

    #[test]
    fn test_should_parse_float_stops_at_invalid_char() {
        assert_eq!(parse_float("3.14abc"), 3.14);
    }
}
