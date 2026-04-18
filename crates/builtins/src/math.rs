//! JavaScript `Math` object methods and constants.
//!
//! Provides all standard `Math` static methods (`abs`, `ceil`, `floor`, `round`,
//! `random`, etc.) and constants (`PI`, `E`, `LN2`, etc.) per the ECMAScript
//! specification.

use crate::number::to_int32;

/// The mathematical constant pi.
pub const PI: f64 = std::f64::consts::PI;
/// Euler's number e.
pub const E: f64 = std::f64::consts::E;
/// Natural logarithm of 2.
pub const LN2: f64 = std::f64::consts::LN_2;
/// Natural logarithm of 10.
pub const LN10: f64 = std::f64::consts::LN_10;
/// Base-2 logarithm of e.
pub const LOG2E: f64 = std::f64::consts::LOG2_E;
/// Base-10 logarithm of e.
pub const LOG10E: f64 = std::f64::consts::LOG10_E;
/// Square root of 2.
pub const SQRT2: f64 = std::f64::consts::SQRT_2;
/// Square root of 1/2 (i.e. 1/sqrt(2)).
pub const SQRT1_2: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Return the absolute value of `x` (equivalent to `Math.abs`).
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::abs;
///
/// assert_eq!(abs(-5.0), 5.0);
/// assert_eq!(abs(5.0), 5.0);
/// ```
#[inline]
pub fn abs(x: f64) -> f64 {
    x.abs()
}

/// Return the smallest integer greater than or equal to `x` (equivalent to `Math.ceil`).
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::ceil;
///
/// assert_eq!(ceil(4.1), 5.0);
/// assert_eq!(ceil(-4.1), -4.0);
/// ```
#[inline]
pub fn ceil(x: f64) -> f64 {
    x.ceil()
}

/// Return the largest integer less than or equal to `x` (equivalent to `Math.floor`).
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::floor;
///
/// assert_eq!(floor(4.9), 4.0);
/// assert_eq!(floor(-4.1), -5.0);
/// ```
#[inline]
pub fn floor(x: f64) -> f64 {
    x.floor()
}

/// Round `x` to the nearest integer per JavaScript rules (equivalent to `Math.round`).
///
/// JavaScript rounds `.5` toward positive infinity, unlike Rust's default banker's rounding.
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::round;
///
/// assert_eq!(round(2.5), 3.0);
/// assert_eq!(round(-2.5), -2.0);
/// assert_eq!(round(2.4), 2.0);
/// ```
pub fn round(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return x;
    }
    // JavaScript rounds 0.5 up, so floor(x + 0.5) matches the spec
    // except for negative numbers where -0.5 rounds to -0
    let r = (x + 0.5).floor();
    // Handle the -0 case: if x is between -0.5 (exclusive) and 0 (exclusive),
    // result should be -0.0
    if r == 0.0 && x < 0.0 { -0.0 } else { r }
}

/// Truncate `x` toward zero (equivalent to `Math.trunc`).
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::trunc;
///
/// assert_eq!(trunc(4.9), 4.0);
/// assert_eq!(trunc(-4.9), -4.0);
/// ```
#[inline]
pub fn trunc(x: f64) -> f64 {
    x.trunc()
}

/// Return the square root of `x` (equivalent to `Math.sqrt`).
#[inline]
pub fn sqrt(x: f64) -> f64 {
    x.sqrt()
}

/// Return the cube root of `x` (equivalent to `Math.cbrt`).
#[inline]
pub fn cbrt(x: f64) -> f64 {
    x.cbrt()
}

/// Return `x` raised to the power `y` (equivalent to `Math.pow`).
#[inline]
pub fn pow(x: f64, y: f64) -> f64 {
    x.powf(y)
}

/// Return the smallest of the given values (equivalent to `Math.min`).
///
/// Returns `Infinity` for an empty slice. Returns `NaN` if any argument is `NaN`.
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::min;
///
/// assert_eq!(min(&[3.0, 1.0, 2.0]), 1.0);
/// assert_eq!(min(&[]), f64::INFINITY);
/// assert!(min(&[1.0, f64::NAN]).is_nan());
/// ```
pub fn min(args: &[f64]) -> f64 {
    if args.is_empty() {
        return f64::INFINITY;
    }
    let mut result = args[0];
    for &val in &args[1..] {
        if val.is_nan() {
            return f64::NAN;
        }
        // Handle -0 < +0
        if val < result || (val == 0.0 && result == 0.0 && val.is_sign_negative()) {
            result = val;
        }
    }
    if result.is_nan() {
        return f64::NAN;
    }
    result
}

/// Return the largest of the given values (equivalent to `Math.max`).
///
/// Returns `-Infinity` for an empty slice. Returns `NaN` if any argument is `NaN`.
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::max;
///
/// assert_eq!(max(&[3.0, 1.0, 2.0]), 3.0);
/// assert_eq!(max(&[]), f64::NEG_INFINITY);
/// assert!(max(&[1.0, f64::NAN]).is_nan());
/// ```
pub fn max(args: &[f64]) -> f64 {
    if args.is_empty() {
        return f64::NEG_INFINITY;
    }
    let mut result = args[0];
    for &val in &args[1..] {
        if val.is_nan() {
            return f64::NAN;
        }
        // Handle +0 > -0
        if val > result || (val == 0.0 && result == 0.0 && val.is_sign_positive()) {
            result = val;
        }
    }
    if result.is_nan() {
        return f64::NAN;
    }
    result
}

/// Return a pseudo-random number in `[0, 1)` (equivalent to `Math.random`).
///
/// Uses a simple xorshift64 PRNG seeded from a thread-local state. This is
/// not cryptographically secure.
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::random;
///
/// let r = random();
/// assert!((0.0..1.0).contains(&r));
/// ```
pub fn random() -> f64 {
    use std::cell::Cell;

    thread_local! {
        static STATE: Cell<u64> = const { Cell::new(0xDEAD_BEEF_CAFE_BABE) };
    }

    STATE.with(|cell| {
        let mut s = cell.get();
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        cell.set(s);
        // Map to [0, 1) by using the upper 53 bits
        (s >> 11) as f64 / (1u64 << 53) as f64
    })
}

/// Return the sign of `x` (equivalent to `Math.sign`).
///
/// Returns `1.0` for positive, `-1.0` for negative, `0.0` for `+0`, `-0.0` for `-0`,
/// and `NaN` for `NaN`.
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::sign;
///
/// assert_eq!(sign(5.0), 1.0);
/// assert_eq!(sign(-5.0), -1.0);
/// assert_eq!(sign(0.0), 0.0);
/// assert!(sign(f64::NAN).is_nan());
/// ```
pub fn sign(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x == 0.0 {
        return x; // preserves -0
    }
    if x > 0.0 { 1.0 } else { -1.0 }
}

/// Count leading zeros in the 32-bit representation (equivalent to `Math.clz32`).
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::clz32;
///
/// assert_eq!(clz32(1.0), 31.0);
/// assert_eq!(clz32(0.0), 32.0);
/// ```
pub fn clz32(x: f64) -> f64 {
    let n = to_int32(x) as u32;
    f64::from(n.leading_zeros())
}

/// 32-bit integer multiplication (equivalent to `Math.imul`).
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::imul;
///
/// assert_eq!(imul(2.0, 3.0), 6.0);
/// ```
pub fn imul(x: f64, y: f64) -> f64 {
    let a = to_int32(x);
    let b = to_int32(y);
    f64::from(a.wrapping_mul(b))
}

/// Round to the nearest 32-bit float (equivalent to `Math.fround`).
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::fround;
///
/// assert_eq!(fround(1.337), f64::from(1.337_f32));
/// ```
#[inline]
pub fn fround(x: f64) -> f64 {
    #[allow(clippy::cast_possible_truncation)]
    let f = x as f32;
    f64::from(f)
}

/// Natural logarithm (equivalent to `Math.log`).
#[inline]
pub fn log(x: f64) -> f64 {
    x.ln()
}

/// Base-2 logarithm (equivalent to `Math.log2`).
#[inline]
pub fn log2(x: f64) -> f64 {
    x.log2()
}

/// Base-10 logarithm (equivalent to `Math.log10`).
#[inline]
pub fn log10(x: f64) -> f64 {
    x.log10()
}

/// Return `ln(1 + x)` (equivalent to `Math.log1p`).
#[inline]
pub fn log1p(x: f64) -> f64 {
    x.ln_1p()
}

/// Return `e^x` (equivalent to `Math.exp`).
#[inline]
pub fn exp(x: f64) -> f64 {
    x.exp()
}

/// Return `e^x - 1` (equivalent to `Math.expm1`).
#[inline]
pub fn expm1(x: f64) -> f64 {
    x.exp_m1()
}

/// Sine (equivalent to `Math.sin`).
#[inline]
pub fn sin(x: f64) -> f64 {
    x.sin()
}

/// Cosine (equivalent to `Math.cos`).
#[inline]
pub fn cos(x: f64) -> f64 {
    x.cos()
}

/// Tangent (equivalent to `Math.tan`).
#[inline]
pub fn tan(x: f64) -> f64 {
    x.tan()
}

/// Arcsine (equivalent to `Math.asin`).
#[inline]
pub fn asin(x: f64) -> f64 {
    x.asin()
}

/// Arccosine (equivalent to `Math.acos`).
#[inline]
pub fn acos(x: f64) -> f64 {
    x.acos()
}

/// Arctangent (equivalent to `Math.atan`).
#[inline]
pub fn atan(x: f64) -> f64 {
    x.atan()
}

/// Two-argument arctangent (equivalent to `Math.atan2`).
#[inline]
pub fn atan2(y: f64, x: f64) -> f64 {
    y.atan2(x)
}

/// Hyperbolic sine (equivalent to `Math.sinh`).
#[inline]
pub fn sinh(x: f64) -> f64 {
    x.sinh()
}

/// Hyperbolic cosine (equivalent to `Math.cosh`).
#[inline]
pub fn cosh(x: f64) -> f64 {
    x.cosh()
}

/// Hyperbolic tangent (equivalent to `Math.tanh`).
#[inline]
pub fn tanh(x: f64) -> f64 {
    x.tanh()
}

/// Inverse hyperbolic sine (equivalent to `Math.asinh`).
#[inline]
pub fn asinh(x: f64) -> f64 {
    x.asinh()
}

/// Inverse hyperbolic cosine (equivalent to `Math.acosh`).
#[inline]
pub fn acosh(x: f64) -> f64 {
    x.acosh()
}

/// Inverse hyperbolic tangent (equivalent to `Math.atanh`).
#[inline]
pub fn atanh(x: f64) -> f64 {
    x.atanh()
}

/// Euclidean distance (square root of sum of squares) (equivalent to `Math.hypot`).
///
/// Returns `0.0` for an empty slice. Returns `Infinity` if any argument is infinite.
///
/// # Examples
///
/// ```
/// use rjs_builtins::math::hypot;
///
/// assert_eq!(hypot(&[3.0, 4.0]), 5.0);
/// assert_eq!(hypot(&[]), 0.0);
/// ```
pub fn hypot(args: &[f64]) -> f64 {
    if args.is_empty() {
        return 0.0;
    }
    // If any argument is infinite, return Infinity
    if args.iter().any(|x| x.is_infinite()) {
        return f64::INFINITY;
    }
    // If any argument is NaN, return NaN
    if args.iter().any(|x| x.is_nan()) {
        return f64::NAN;
    }
    // Use the built-in hypot for 2 args, otherwise compute manually
    if args.len() == 2 {
        return args[0].hypot(args[1]);
    }
    // Scale to avoid overflow/underflow
    let max_abs = args.iter().map(|x| x.abs()).fold(0.0f64, f64::max);
    if max_abs == 0.0 {
        return 0.0;
    }
    let sum: f64 = args.iter().map(|x| (x / max_abs).powi(2)).sum();
    max_abs * sum.sqrt()
}

#[cfg(test)]
#[allow(clippy::approx_constant)]
mod tests {
    use super::*;

    #[test]
    fn test_should_compute_abs() {
        assert_eq!(abs(-5.0), 5.0);
        assert_eq!(abs(5.0), 5.0);
        assert_eq!(abs(0.0), 0.0);
    }

    #[test]
    fn test_should_compute_ceil() {
        assert_eq!(ceil(4.1), 5.0);
        assert_eq!(ceil(-4.1), -4.0);
        assert_eq!(ceil(4.0), 4.0);
    }

    #[test]
    fn test_should_compute_floor() {
        assert_eq!(floor(4.9), 4.0);
        assert_eq!(floor(-4.1), -5.0);
    }

    #[test]
    fn test_should_compute_round_js_style() {
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(2.4), 2.0);
        assert_eq!(round(-2.6), -3.0);
        assert!(round(f64::NAN).is_nan());
        assert_eq!(round(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn test_should_compute_trunc() {
        assert_eq!(trunc(4.9), 4.0);
        assert_eq!(trunc(-4.9), -4.0);
    }

    #[test]
    fn test_should_compute_sqrt() {
        assert_eq!(sqrt(4.0), 2.0);
        assert!(sqrt(-1.0).is_nan());
    }

    #[test]
    fn test_should_compute_pow() {
        assert_eq!(pow(2.0, 10.0), 1024.0);
        assert_eq!(pow(3.0, 0.0), 1.0);
    }

    #[test]
    fn test_should_compute_min() {
        assert_eq!(min(&[3.0, 1.0, 2.0]), 1.0);
        assert_eq!(min(&[]), f64::INFINITY);
        assert!(min(&[1.0, f64::NAN]).is_nan());
    }

    #[test]
    fn test_should_compute_max() {
        assert_eq!(max(&[3.0, 1.0, 2.0]), 3.0);
        assert_eq!(max(&[]), f64::NEG_INFINITY);
        assert!(max(&[1.0, f64::NAN]).is_nan());
    }

    #[test]
    fn test_should_compute_random_in_range() {
        for _ in 0..100 {
            let r = random();
            assert!((0.0..1.0).contains(&r), "random() = {r} out of range");
        }
    }

    #[test]
    fn test_should_compute_sign() {
        assert_eq!(sign(5.0), 1.0);
        assert_eq!(sign(-5.0), -1.0);
        assert_eq!(sign(0.0), 0.0);
        assert!(sign(f64::NAN).is_nan());
    }

    #[test]
    fn test_should_compute_clz32() {
        assert_eq!(clz32(1.0), 31.0);
        assert_eq!(clz32(0.0), 32.0);
        assert_eq!(clz32(1000.0), 22.0);
    }

    #[test]
    fn test_should_compute_imul() {
        assert_eq!(imul(2.0, 3.0), 6.0);
        assert_eq!(imul(-1.0, 8.0), -8.0);
    }

    #[test]
    fn test_should_compute_fround() {
        assert_eq!(fround(0.0), 0.0);
        assert_eq!(fround(1.0), 1.0);
        // fround should round to 32-bit float precision
        let result = fround(1.337);
        assert!((result - f64::from(1.337_f32)).abs() < f64::EPSILON);
    }

    #[test]
    fn test_should_compute_log_functions() {
        assert!((log(E) - 1.0).abs() < 1e-10);
        assert!((log2(8.0) - 3.0).abs() < 1e-10);
        assert!((log10(1000.0) - 3.0).abs() < 1e-10);
    }

    #[test]
    fn test_should_compute_exp() {
        assert!((exp(0.0) - 1.0).abs() < 1e-10);
        assert!((exp(1.0) - E).abs() < 1e-10);
    }

    #[test]
    fn test_should_compute_trig_functions() {
        assert!((sin(0.0)).abs() < 1e-10);
        assert!((cos(0.0) - 1.0).abs() < 1e-10);
        assert!((tan(0.0)).abs() < 1e-10);
    }

    #[test]
    fn test_should_compute_hypot() {
        assert_eq!(hypot(&[3.0, 4.0]), 5.0);
        assert_eq!(hypot(&[]), 0.0);
        assert_eq!(hypot(&[5.0]), 5.0);
        assert_eq!(hypot(&[f64::INFINITY, 1.0]), f64::INFINITY);
        assert!(hypot(&[f64::NAN, 1.0]).is_nan());
    }

    #[test]
    fn test_should_have_correct_constants() {
        assert!((PI - 3.141_592_653_589_793).abs() < 1e-15);
        assert!((E - 2.718_281_828_459_045).abs() < 1e-15);
    }
}
