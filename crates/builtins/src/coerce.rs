//! ECMAScript type coercion operations.
//!
//! Implements the abstract operations `ToPrimitive`, `ToBoolean`, `ToNumber`,
//! `ToString`, abstract equality (`==`), strict equality (`===`), and the
//! abstract relational comparison (`<`).

use rjs_core::JsValue;

use crate::number::{number_to_string, to_number};

/// Hint for the [`to_primitive`] operation indicating the preferred type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToPrimitiveHint {
    /// No preference (behaves like `Number` for most types).
    Default,
    /// Prefer a numeric result.
    Number,
    /// Prefer a string result.
    String,
}

/// Convert a [`JsValue`] to a boolean per the ECMAScript `ToBoolean` operation.
///
/// The following values are falsy: `false`, `0`, `-0`, `NaN`, `""`, `null`, `undefined`.
/// All other values are truthy.
///
/// # Examples
///
/// ```
/// use rjs_core::JsValue;
/// use rjs_builtins::coerce::to_boolean;
///
/// assert!(!to_boolean(&JsValue::FALSE));
/// assert!(!to_boolean(&JsValue::new_int(0)));
/// assert!(!to_boolean(&JsValue::NULL));
/// assert!(!to_boolean(&JsValue::UNDEFINED));
/// assert!(to_boolean(&JsValue::TRUE));
/// assert!(to_boolean(&JsValue::new_int(1)));
/// assert!(to_boolean(&JsValue::new_float64(3.14)));
/// ```
pub fn to_boolean(val: &JsValue) -> bool {
    if let Some(b) = val.as_bool() {
        return b;
    }
    if let Some(i) = val.as_int() {
        return i != 0;
    }
    if let Some(f) = val.as_float64() {
        return f != 0.0 && !f.is_nan();
    }
    if val.is_null() || val.is_undefined() {
        return false;
    }
    // Strings: would need to check for empty string, which requires runtime.
    // For string pointers, we treat as truthy (non-empty strings).
    // Objects are always truthy.
    true
}

/// Convert a [`JsValue`] to a numeric [`JsValue`] per the ECMAScript `ToNumber` operation.
///
/// Returns a `JsValue` that is either an `Int` or `Float64`.
///
/// # Examples
///
/// ```
/// use rjs_core::JsValue;
/// use rjs_builtins::coerce::to_number_value;
///
/// let result = to_number_value(&JsValue::TRUE);
/// assert_eq!(result.as_int(), Some(1));
/// ```
pub fn to_number_value(val: &JsValue) -> JsValue {
    if val.is_number() {
        return *val;
    }
    let n = to_number(val);
    // Try to store as int if it fits
    if n.is_finite() && n.trunc() == n {
        let i = n as i64;
        if (i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&i) {
            return JsValue::new_int(i as i32);
        }
    }
    JsValue::new_float64(n)
}

/// Convert a [`JsValue`] to a string per the ECMAScript `ToString` operation.
///
/// # Examples
///
/// ```
/// use rjs_core::JsValue;
/// use rjs_builtins::coerce::to_string;
///
/// assert_eq!(to_string(&JsValue::new_int(42)), "42");
/// assert_eq!(to_string(&JsValue::TRUE), "true");
/// assert_eq!(to_string(&JsValue::NULL), "null");
/// assert_eq!(to_string(&JsValue::UNDEFINED), "undefined");
/// ```
pub fn to_string(val: &JsValue) -> String {
    if let Some(i) = val.as_int() {
        return i.to_string();
    }
    if let Some(f) = val.as_float64() {
        return number_to_string(f);
    }
    if let Some(b) = val.as_bool() {
        return if b { "true" } else { "false" }.into();
    }
    if val.is_null() {
        return "null".into();
    }
    if val.is_undefined() {
        return "undefined".into();
    }
    // Objects would call ToPrimitive(hint: String) which requires runtime.
    // Strings would need pointer dereferencing.
    "[object Object]".into()
}

/// Convert a [`JsValue`] to a primitive value per the ECMAScript `ToPrimitive` operation.
///
/// For primitive values, this is an identity operation. For objects, it would
/// invoke `valueOf()` or `toString()` depending on the hint, but that requires
/// runtime context. Currently returns the value as-is for non-object types and
/// `NaN` for objects (as a number hint fallback).
///
/// # Examples
///
/// ```
/// use rjs_core::JsValue;
/// use rjs_builtins::coerce::{to_primitive, ToPrimitiveHint};
///
/// let val = JsValue::new_int(42);
/// assert_eq!(to_primitive(&val, ToPrimitiveHint::Number), val);
/// ```
pub fn to_primitive(val: &JsValue, hint: ToPrimitiveHint) -> JsValue {
    // Primitives return themselves
    if !val.is_object() {
        return *val;
    }
    // Objects would need runtime to call valueOf/toString.
    // Return NaN or undefined depending on hint as a fallback.
    match hint {
        ToPrimitiveHint::String => JsValue::UNDEFINED,
        ToPrimitiveHint::Number | ToPrimitiveHint::Default => JsValue::new_float64(f64::NAN),
    }
}

/// Perform the abstract equality comparison (`==`) per ECMAScript.
///
/// This implements the recursive type-coercing equality algorithm. Note that
/// full support for objects and strings requires runtime context.
///
/// # Examples
///
/// ```
/// use rjs_core::JsValue;
/// use rjs_builtins::coerce::abstract_eq;
///
/// assert!(abstract_eq(&JsValue::new_int(1), &JsValue::TRUE));
/// assert!(abstract_eq(&JsValue::new_int(0), &JsValue::FALSE));
/// assert!(abstract_eq(&JsValue::NULL, &JsValue::UNDEFINED));
/// assert!(!abstract_eq(&JsValue::new_int(1), &JsValue::new_int(2)));
/// ```
pub fn abstract_eq(a: &JsValue, b: &JsValue) -> bool {
    // Same type: use strict equality
    if same_type(a, b) {
        return strict_eq(a, b);
    }

    // null == undefined (and vice versa)
    if (a.is_null() && b.is_undefined()) || (a.is_undefined() && b.is_null()) {
        return true;
    }

    // Number == Boolean: convert boolean to number
    if a.is_number() && b.is_bool() {
        let b_num = to_number(b);
        return abstract_eq(a, &JsValue::new_float64(b_num));
    }
    if a.is_bool() && b.is_number() {
        let a_num = to_number(a);
        return abstract_eq(&JsValue::new_float64(a_num), b);
    }

    // Bool == anything: convert bool to number first
    if a.is_bool() {
        let a_num = to_number(a);
        return abstract_eq(&JsValue::new_float64(a_num), b);
    }
    if b.is_bool() {
        let b_num = to_number(b);
        return abstract_eq(a, &JsValue::new_float64(b_num));
    }

    // Int == Float64 comparison
    if a.is_int()
        && b.is_float64()
        && let (Some(ai), Some(bf)) = (a.as_int(), b.as_float64())
    {
        return (ai as f64) == bf;
    }
    if a.is_float64()
        && b.is_int()
        && let (Some(af), Some(bi)) = (a.as_float64(), b.as_int())
    {
        return af == (bi as f64);
    }

    false
}

/// Perform the strict equality comparison (`===`) per ECMAScript.
///
/// No type coercion is performed. Values must be the same type and value.
///
/// # Examples
///
/// ```
/// use rjs_core::JsValue;
/// use rjs_builtins::coerce::strict_eq;
///
/// assert!(strict_eq(&JsValue::new_int(42), &JsValue::new_int(42)));
/// assert!(!strict_eq(&JsValue::new_int(1), &JsValue::TRUE));
/// assert!(strict_eq(&JsValue::new_int(0), &JsValue::new_float64(0.0)));
/// ```
pub fn strict_eq(a: &JsValue, b: &JsValue) -> bool {
    if !same_type(a, b) {
        // Special case: Int and Float64 are both "number" type in JS
        if a.is_number() && b.is_number() {
            return match (a.to_f64(), b.to_f64()) {
                (Some(af), Some(bf)) => af == bf,
                _ => false,
            };
        }
        return false;
    }

    if let (Some(ai), Some(bi)) = (a.as_int(), b.as_int()) {
        return ai == bi;
    }
    if let (Some(af), Some(bf)) = (a.as_float64(), b.as_float64()) {
        // NaN !== NaN
        return af == bf;
    }
    if let (Some(ab), Some(bb)) = (a.as_bool(), b.as_bool()) {
        return ab == bb;
    }
    if a.is_null() && b.is_null() {
        return true;
    }
    if a.is_undefined() && b.is_undefined() {
        return true;
    }
    // For reference types (objects, strings), compare by identity
    if a.has_ref_count() && b.has_ref_count() {
        return a.as_ptr() == b.as_ptr();
    }
    false
}

/// Perform the abstract relational comparison (`<`) per ECMAScript.
///
/// Returns `Some(true)` if `a < b`, `Some(false)` if `a >= b`, and `None`
/// if the result is undefined (e.g., comparing with `NaN`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsValue;
/// use rjs_builtins::coerce::abstract_relational;
///
/// assert_eq!(abstract_relational(&JsValue::new_int(1), &JsValue::new_int(2)), Some(true));
/// assert_eq!(abstract_relational(&JsValue::new_int(2), &JsValue::new_int(1)), Some(false));
/// assert_eq!(abstract_relational(&JsValue::new_float64(f64::NAN), &JsValue::new_int(1)), None);
/// ```
pub fn abstract_relational(a: &JsValue, b: &JsValue) -> Option<bool> {
    let a_num = to_number(a);
    let b_num = to_number(b);

    if a_num.is_nan() || b_num.is_nan() {
        return None;
    }

    Some(a_num < b_num)
}

/// Check if two values have the same ECMAScript type tag.
///
/// Note: Int and Float64 are different tags but both are "number" in JS.
fn same_type(a: &JsValue, b: &JsValue) -> bool {
    a.tag() == b.tag()
}

#[cfg(test)]
#[allow(clippy::approx_constant)]
mod tests {
    use super::*;

    #[test]
    fn test_should_coerce_to_boolean() {
        assert!(!to_boolean(&JsValue::FALSE));
        assert!(to_boolean(&JsValue::TRUE));
        assert!(!to_boolean(&JsValue::new_int(0)));
        assert!(to_boolean(&JsValue::new_int(1)));
        assert!(to_boolean(&JsValue::new_int(-1)));
        assert!(!to_boolean(&JsValue::new_float64(0.0)));
        assert!(!to_boolean(&JsValue::new_float64(-0.0)));
        assert!(!to_boolean(&JsValue::new_float64(f64::NAN)));
        assert!(to_boolean(&JsValue::new_float64(1.0)));
        assert!(!to_boolean(&JsValue::NULL));
        assert!(!to_boolean(&JsValue::UNDEFINED));
    }

    #[test]
    fn test_should_coerce_to_number_value() {
        assert_eq!(to_number_value(&JsValue::TRUE).as_int(), Some(1));
        assert_eq!(to_number_value(&JsValue::FALSE).as_int(), Some(0));
        assert_eq!(to_number_value(&JsValue::NULL).as_int(), Some(0));
        assert_eq!(to_number_value(&JsValue::new_int(42)).as_int(), Some(42));
        let nan_result = to_number_value(&JsValue::UNDEFINED);
        assert!(nan_result.as_float64().is_some_and(|f| f.is_nan()));
    }

    #[test]
    fn test_should_coerce_to_string() {
        assert_eq!(to_string(&JsValue::new_int(42)), "42");
        assert_eq!(to_string(&JsValue::new_int(-1)), "-1");
        assert_eq!(to_string(&JsValue::new_float64(3.14)), "3.14");
        assert_eq!(to_string(&JsValue::TRUE), "true");
        assert_eq!(to_string(&JsValue::FALSE), "false");
        assert_eq!(to_string(&JsValue::NULL), "null");
        assert_eq!(to_string(&JsValue::UNDEFINED), "undefined");
        assert_eq!(to_string(&JsValue::new_float64(f64::NAN)), "NaN");
        assert_eq!(to_string(&JsValue::new_float64(f64::INFINITY)), "Infinity");
    }

    #[test]
    fn test_should_convert_to_primitive() {
        let int_val = JsValue::new_int(42);
        assert_eq!(to_primitive(&int_val, ToPrimitiveHint::Number), int_val);

        let null_val = JsValue::NULL;
        assert_eq!(to_primitive(&null_val, ToPrimitiveHint::Default), null_val);
    }

    #[test]
    fn test_should_abstract_eq_same_types() {
        assert!(abstract_eq(&JsValue::new_int(42), &JsValue::new_int(42)));
        assert!(!abstract_eq(&JsValue::new_int(1), &JsValue::new_int(2)));
        assert!(abstract_eq(&JsValue::NULL, &JsValue::NULL));
    }

    #[test]
    fn test_should_abstract_eq_null_undefined() {
        assert!(abstract_eq(&JsValue::NULL, &JsValue::UNDEFINED));
        assert!(abstract_eq(&JsValue::UNDEFINED, &JsValue::NULL));
    }

    #[test]
    fn test_should_abstract_eq_number_boolean() {
        assert!(abstract_eq(&JsValue::new_int(1), &JsValue::TRUE));
        assert!(abstract_eq(&JsValue::new_int(0), &JsValue::FALSE));
        assert!(!abstract_eq(&JsValue::new_int(2), &JsValue::TRUE));
    }

    #[test]
    fn test_should_abstract_eq_int_float() {
        assert!(abstract_eq(
            &JsValue::new_int(42),
            &JsValue::new_float64(42.0)
        ));
        assert!(!abstract_eq(
            &JsValue::new_int(42),
            &JsValue::new_float64(42.5)
        ));
    }

    #[test]
    fn test_should_strict_eq_same_values() {
        assert!(strict_eq(&JsValue::new_int(42), &JsValue::new_int(42)));
        assert!(strict_eq(&JsValue::TRUE, &JsValue::TRUE));
        assert!(strict_eq(&JsValue::NULL, &JsValue::NULL));
        assert!(strict_eq(&JsValue::UNDEFINED, &JsValue::UNDEFINED));
    }

    #[test]
    fn test_should_strict_eq_different_types() {
        assert!(!strict_eq(&JsValue::new_int(1), &JsValue::TRUE));
        assert!(!strict_eq(&JsValue::NULL, &JsValue::UNDEFINED));
    }

    #[test]
    fn test_should_strict_eq_number_types() {
        // Int and Float64 are both "number" in JS
        assert!(strict_eq(
            &JsValue::new_int(42),
            &JsValue::new_float64(42.0)
        ));
    }

    #[test]
    fn test_should_strict_eq_nan_not_equal() {
        assert!(!strict_eq(
            &JsValue::new_float64(f64::NAN),
            &JsValue::new_float64(f64::NAN)
        ));
    }

    #[test]
    fn test_should_relational_compare_numbers() {
        assert_eq!(
            abstract_relational(&JsValue::new_int(1), &JsValue::new_int(2)),
            Some(true)
        );
        assert_eq!(
            abstract_relational(&JsValue::new_int(2), &JsValue::new_int(1)),
            Some(false)
        );
        assert_eq!(
            abstract_relational(&JsValue::new_int(1), &JsValue::new_int(1)),
            Some(false)
        );
    }

    #[test]
    fn test_should_relational_compare_nan_returns_none() {
        assert_eq!(
            abstract_relational(&JsValue::new_float64(f64::NAN), &JsValue::new_int(1)),
            None
        );
        assert_eq!(
            abstract_relational(&JsValue::new_int(1), &JsValue::new_float64(f64::NAN)),
            None
        );
    }

    #[test]
    fn test_should_relational_compare_booleans() {
        assert_eq!(
            abstract_relational(&JsValue::FALSE, &JsValue::TRUE),
            Some(true)
        );
    }

    #[test]
    fn test_should_verify_to_primitive_hint_debug() {
        let hint = ToPrimitiveHint::Default;
        let debug_str = format!("{hint:?}");
        assert!(debug_str.contains("Default"));
    }
}
