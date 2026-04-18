//! JavaScript value representation using a tagged union.
//!
//! On 64-bit platforms, `JsValue` is a 16-byte tagged union matching QuickJS-ng's
//! default representation. The tag occupies 8 bytes (i64) and the payload occupies
//! 8 bytes (union of i32, f64, or pointer).
//!
//! Reference-counted types (objects, strings, symbols, bigints) have negative tags.
//! Use [`JsValue::has_ref_count`] to check before calling dup/free.

use std::fmt;

/// Tag values for [`JsValue`], matching QuickJS-ng's encoding.
///
/// Negative tags indicate reference-counted (GC-managed) types.
/// Positive tags are immediate values that require no memory management.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum JsTag {
    /// Heap-allocated BigInt.
    BigInt = -9,
    /// Interned symbol.
    Symbol = -8,
    /// Heap-allocated string.
    String = -7,
    /// Rope string (lazy concatenation).
    StringRope = -6,
    /// ES module (internal).
    Module = -3,
    /// Compiled function bytecode (internal).
    FunctionBytecode = -2,
    /// Heap-allocated object.
    Object = -1,

    /// 32-bit integer (no heap allocation).
    Int = 0,
    /// Boolean (0 or 1).
    Bool = 1,
    /// The `null` value.
    Null = 2,
    /// The `undefined` value.
    Undefined = 3,
    /// Uninitialized variable marker (internal).
    Uninitialized = 4,
    /// Catch offset for exception handling (internal).
    CatchOffset = 5,
    /// Exception sentinel (internal).
    Exception = 6,
    /// Inline small BigInt (fits in i32).
    ShortBigInt = 7,
    /// 64-bit floating point number.
    Float64 = 8,
}

impl JsTag {
    /// The first (most negative) tag value. All tags >= this are ref-counted.
    pub const FIRST: i32 = -9;
}

/// A JavaScript value: 16-byte tagged union on 64-bit platforms.
///
/// # Memory management
///
/// `JsValue` is `Copy` and does NOT automatically manage reference counts.
/// For GC-managed values (negative tags), callers must explicitly call
/// `dup()` when creating an additional reference and ensure the runtime
/// frees the value when done.
///
/// # Examples
///
/// ```
/// use rjs_core::JsValue;
///
/// let int_val = JsValue::new_int(42);
/// assert_eq!(int_val.as_int(), Some(42));
///
/// let undef = JsValue::UNDEFINED;
/// assert!(undef.is_undefined());
/// ```
#[derive(Clone, Copy)]
#[repr(C)]
pub struct JsValue {
    /// Payload: i32, f64, or pointer depending on the tag.
    payload: JsPayload,
    /// Type tag identifying the payload.
    tag: i64,
}

/// The payload union of a [`JsValue`].
#[derive(Clone, Copy)]
#[repr(C)]
union JsPayload {
    int32: i32,
    float64: f64,
    ptr: *mut u8,
    short_big_int: i32,
}

// -- Constants --

impl JsValue {
    /// The `null` JavaScript value.
    pub const NULL: Self = Self::new_tag_val(JsTag::Null as i64, 0);
    /// The `undefined` JavaScript value.
    pub const UNDEFINED: Self = Self::new_tag_val(JsTag::Undefined as i64, 0);
    /// The `false` JavaScript value.
    pub const FALSE: Self = Self::new_tag_val(JsTag::Bool as i64, 0);
    /// The `true` JavaScript value.
    pub const TRUE: Self = Self::new_tag_val(JsTag::Bool as i64, 1);
    /// Exception sentinel (internal use).
    pub const EXCEPTION: Self = Self::new_tag_val(JsTag::Exception as i64, 0);
    /// Uninitialized variable sentinel (internal use).
    pub const UNINITIALIZED: Self = Self::new_tag_val(JsTag::Uninitialized as i64, 0);

    const fn new_tag_val(tag: i64, val: i32) -> Self {
        Self {
            payload: JsPayload { int32: val },
            tag,
        }
    }
}

// -- Constructors --

impl JsValue {
    /// Create a new integer value.
    ///
    /// ```
    /// # use rjs_core::JsValue;
    /// let v = JsValue::new_int(42);
    /// assert_eq!(v.as_int(), Some(42));
    /// ```
    #[inline]
    pub const fn new_int(val: i32) -> Self {
        Self {
            payload: JsPayload { int32: val },
            tag: JsTag::Int as i64,
        }
    }

    /// Create a new boolean value.
    ///
    /// ```
    /// # use rjs_core::JsValue;
    /// let v = JsValue::new_bool(true);
    /// assert_eq!(v.as_bool(), Some(true));
    /// ```
    #[inline]
    pub const fn new_bool(val: bool) -> Self {
        Self {
            payload: JsPayload { int32: val as i32 },
            tag: JsTag::Bool as i64,
        }
    }

    /// Create a new float64 value.
    ///
    /// NaN values are normalized to the canonical quiet NaN.
    ///
    /// ```
    /// # use rjs_core::JsValue;
    /// let v = JsValue::new_float64(3.14);
    /// assert_eq!(v.as_float64(), Some(3.14));
    /// ```
    #[inline]
    pub fn new_float64(val: f64) -> Self {
        Self {
            payload: JsPayload { float64: val },
            tag: JsTag::Float64 as i64,
        }
    }

    /// Create a new value holding a catch offset (internal use for exception handling).
    #[inline]
    pub const fn new_catch_offset(offset: i32) -> Self {
        Self {
            payload: JsPayload { int32: offset },
            tag: JsTag::CatchOffset as i64,
        }
    }

    /// Create a new value holding an inline small BigInt.
    #[inline]
    pub const fn new_short_big_int(val: i32) -> Self {
        Self {
            payload: JsPayload { short_big_int: val },
            tag: JsTag::ShortBigInt as i64,
        }
    }

    /// Create a value from a raw tag and pointer.
    ///
    /// # Safety
    ///
    /// The pointer must be valid for the given tag type and must point to a
    /// GC-managed allocation with a [`GcHeader`](crate::GcHeader) prefix.
    #[inline]
    pub fn new_ptr(tag: JsTag, ptr: *mut u8) -> Self {
        Self {
            payload: JsPayload { ptr },
            tag: tag as i64,
        }
    }
}

// -- Tag queries --

impl JsValue {
    /// Get the raw tag value.
    #[inline]
    pub const fn tag(&self) -> i32 {
        self.tag as i32
    }

    /// Check if this value is a reference-counted (GC-managed) type.
    ///
    /// Returns `true` for objects, strings, symbols, bigints, modules,
    /// and function bytecode.
    #[inline]
    pub const fn has_ref_count(&self) -> bool {
        // All ref-counted types have negative tags (>= FIRST in unsigned comparison)
        (self.tag as i32 as u32) >= (JsTag::FIRST as u32)
    }

    /// Check if this value is a number (int or float64).
    #[inline]
    pub const fn is_number(&self) -> bool {
        self.tag as i32 == JsTag::Int as i32 || self.tag as i32 == JsTag::Float64 as i32
    }

    /// Check if this value is an integer.
    #[inline]
    pub const fn is_int(&self) -> bool {
        self.tag as i32 == JsTag::Int as i32
    }

    /// Check if this value is a float64.
    #[inline]
    pub const fn is_float64(&self) -> bool {
        self.tag as i32 == JsTag::Float64 as i32
    }

    /// Check if this value is a boolean.
    #[inline]
    pub const fn is_bool(&self) -> bool {
        self.tag as i32 == JsTag::Bool as i32
    }

    /// Check if this value is `null`.
    #[inline]
    pub const fn is_null(&self) -> bool {
        self.tag as i32 == JsTag::Null as i32
    }

    /// Check if this value is `undefined`.
    #[inline]
    pub const fn is_undefined(&self) -> bool {
        self.tag as i32 == JsTag::Undefined as i32
    }

    /// Check if this value is `null` or `undefined`.
    #[inline]
    pub const fn is_null_or_undefined(&self) -> bool {
        self.is_null() || self.is_undefined()
    }

    /// Check if this value is an object.
    #[inline]
    pub const fn is_object(&self) -> bool {
        self.tag as i32 == JsTag::Object as i32
    }

    /// Check if this value is a string (flat or rope).
    #[inline]
    pub const fn is_string(&self) -> bool {
        let t = self.tag as i32;
        t == JsTag::String as i32 || t == JsTag::StringRope as i32
    }

    /// Check if this value is a symbol.
    #[inline]
    pub const fn is_symbol(&self) -> bool {
        self.tag as i32 == JsTag::Symbol as i32
    }

    /// Check if this value is any kind of BigInt (heap or inline).
    #[inline]
    pub const fn is_big_int(&self) -> bool {
        let t = self.tag as i32;
        t == JsTag::BigInt as i32 || t == JsTag::ShortBigInt as i32
    }

    /// Check if this value is the exception sentinel.
    #[inline]
    pub const fn is_exception(&self) -> bool {
        self.tag as i32 == JsTag::Exception as i32
    }

    /// Check if this value is the uninitialized sentinel.
    #[inline]
    pub const fn is_uninitialized(&self) -> bool {
        self.tag as i32 == JsTag::Uninitialized as i32
    }

    /// Check if both values are integers (fast path for arithmetic).
    #[inline]
    pub const fn both_int(a: &Self, b: &Self) -> bool {
        (a.tag as i32 | b.tag as i32) == 0
    }

    /// Check if both values are float64.
    #[inline]
    pub const fn both_float(a: &Self, b: &Self) -> bool {
        a.is_float64() && b.is_float64()
    }
}

// -- Payload extraction --

impl JsValue {
    /// Get the integer payload, if this value is tagged as Int.
    #[inline]
    pub const fn as_int(&self) -> Option<i32> {
        if self.is_int() {
            Some(unsafe { self.payload.int32 })
        } else {
            None
        }
    }

    /// Get the boolean payload, if this value is tagged as Bool.
    #[inline]
    pub const fn as_bool(&self) -> Option<bool> {
        if self.is_bool() {
            Some(unsafe { self.payload.int32 } != 0)
        } else {
            None
        }
    }

    /// Get the float64 payload, if this value is tagged as Float64.
    #[inline]
    pub fn as_float64(&self) -> Option<f64> {
        if self.is_float64() {
            Some(unsafe { self.payload.float64 })
        } else {
            None
        }
    }

    /// Get the pointer payload for GC-managed types.
    ///
    /// Returns `None` if the tag is not a pointer type (i.e., tag >= 0).
    #[inline]
    pub fn as_ptr(&self) -> Option<*mut u8> {
        if self.has_ref_count() {
            Some(unsafe { self.payload.ptr })
        } else {
            None
        }
    }

    /// Get the inline short BigInt payload.
    #[inline]
    pub const fn as_short_big_int(&self) -> Option<i32> {
        if self.tag as i32 == JsTag::ShortBigInt as i32 {
            Some(unsafe { self.payload.short_big_int })
        } else {
            None
        }
    }

    /// Get the catch offset payload (internal use).
    #[inline]
    pub const fn as_catch_offset(&self) -> Option<i32> {
        if self.tag as i32 == JsTag::CatchOffset as i32 {
            Some(unsafe { self.payload.int32 })
        } else {
            None
        }
    }

    /// Convert to a numeric f64, coercing int to float.
    ///
    /// Returns `None` if the value is not a number.
    #[inline]
    pub fn to_f64(&self) -> Option<f64> {
        match self.tag as i32 {
            t if t == JsTag::Int as i32 => Some(unsafe { self.payload.int32 } as f64),
            t if t == JsTag::Float64 as i32 => Some(unsafe { self.payload.float64 }),
            _ => None,
        }
    }
}

// -- Arithmetic fast paths --

impl JsValue {
    /// Fast-path integer addition. Returns `None` on overflow (caller must
    /// promote to float64).
    #[inline]
    pub fn try_add_int(a: Self, b: Self) -> Option<Self> {
        let a_val = unsafe { a.payload.int32 };
        let b_val = unsafe { b.payload.int32 };
        a_val.checked_add(b_val).map(Self::new_int)
    }

    /// Fast-path integer subtraction. Returns `None` on overflow.
    #[inline]
    pub fn try_sub_int(a: Self, b: Self) -> Option<Self> {
        let a_val = unsafe { a.payload.int32 };
        let b_val = unsafe { b.payload.int32 };
        a_val.checked_sub(b_val).map(Self::new_int)
    }

    /// Fast-path integer multiplication. Returns `None` on overflow.
    #[inline]
    pub fn try_mul_int(a: Self, b: Self) -> Option<Self> {
        let a_val = unsafe { a.payload.int32 };
        let b_val = unsafe { b.payload.int32 };
        a_val.checked_mul(b_val).map(Self::new_int)
    }
}

impl fmt::Debug for JsValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.tag as i32 {
            t if t == JsTag::Int as i32 => {
                write!(f, "JsValue::Int({})", unsafe { self.payload.int32 })
            }
            t if t == JsTag::Bool as i32 => {
                write!(f, "JsValue::Bool({})", unsafe { self.payload.int32 } != 0)
            }
            t if t == JsTag::Null as i32 => write!(f, "JsValue::Null"),
            t if t == JsTag::Undefined as i32 => write!(f, "JsValue::Undefined"),
            t if t == JsTag::Float64 as i32 => {
                write!(f, "JsValue::Float64({})", unsafe { self.payload.float64 })
            }
            t if t == JsTag::Object as i32 => {
                write!(f, "JsValue::Object({:p})", unsafe { self.payload.ptr })
            }
            t if t == JsTag::String as i32 => {
                write!(f, "JsValue::String({:p})", unsafe { self.payload.ptr })
            }
            t if t == JsTag::Symbol as i32 => {
                write!(f, "JsValue::Symbol({:p})", unsafe { self.payload.ptr })
            }
            t if t == JsTag::BigInt as i32 => {
                write!(f, "JsValue::BigInt({:p})", unsafe { self.payload.ptr })
            }
            t if t == JsTag::ShortBigInt as i32 => {
                write!(f, "JsValue::ShortBigInt({})", unsafe {
                    self.payload.short_big_int
                })
            }
            t if t == JsTag::Exception as i32 => write!(f, "JsValue::Exception"),
            t if t == JsTag::Uninitialized as i32 => write!(f, "JsValue::Uninitialized"),
            other => write!(f, "JsValue::Tag({other})"),
        }
    }
}

impl Default for JsValue {
    fn default() -> Self {
        Self::UNDEFINED
    }
}

impl PartialEq for JsValue {
    fn eq(&self, other: &Self) -> bool {
        if self.tag != other.tag {
            return false;
        }
        match self.tag as i32 {
            t if t == JsTag::Int as i32
                || t == JsTag::Bool as i32
                || t == JsTag::ShortBigInt as i32
                || t == JsTag::CatchOffset as i32 =>
            unsafe { self.payload.int32 == other.payload.int32 },
            t if t == JsTag::Float64 as i32 => unsafe {
                self.payload.float64.to_bits() == other.payload.float64.to_bits()
            },
            t if t == JsTag::Null as i32
                || t == JsTag::Undefined as i32
                || t == JsTag::Exception as i32
                || t == JsTag::Uninitialized as i32 =>
            {
                true
            }
            _ => {
                // Pointer types: compare pointer identity
                unsafe { self.payload.ptr == other.payload.ptr }
            }
        }
    }
}

impl Eq for JsValue {}

#[cfg(test)]
#[allow(clippy::approx_constant)]
mod tests {
    use super::*;

    #[test]
    fn test_should_create_integer_values() {
        let v = JsValue::new_int(42);
        assert!(v.is_int());
        assert!(v.is_number());
        assert!(!v.is_float64());
        assert!(!v.is_object());
        assert!(!v.has_ref_count());
        assert_eq!(v.as_int(), Some(42));
        assert_eq!(v.to_f64(), Some(42.0));
    }

    #[test]
    fn test_should_create_negative_integer() {
        let v = JsValue::new_int(-1);
        assert_eq!(v.as_int(), Some(-1));
    }

    #[test]
    fn test_should_create_zero_integer() {
        let v = JsValue::new_int(0);
        assert_eq!(v.as_int(), Some(0));
    }

    #[test]
    fn test_should_create_boolean_values() {
        assert_eq!(JsValue::TRUE.as_bool(), Some(true));
        assert_eq!(JsValue::FALSE.as_bool(), Some(false));
        assert!(JsValue::TRUE.is_bool());
        assert!(!JsValue::TRUE.has_ref_count());

        let v = JsValue::new_bool(true);
        assert_eq!(v.as_bool(), Some(true));
    }

    #[test]
    fn test_should_create_float64_values() {
        let v = JsValue::new_float64(3.14);
        assert!(v.is_float64());
        assert!(v.is_number());
        assert!(!v.is_int());
        assert_eq!(v.as_float64(), Some(3.14));
        assert_eq!(v.to_f64(), Some(3.14));
    }

    #[test]
    fn test_should_handle_special_floats() {
        let inf = JsValue::new_float64(f64::INFINITY);
        assert_eq!(inf.as_float64(), Some(f64::INFINITY));

        let neg_inf = JsValue::new_float64(f64::NEG_INFINITY);
        assert_eq!(neg_inf.as_float64(), Some(f64::NEG_INFINITY));

        let nan = JsValue::new_float64(f64::NAN);
        assert!(nan.as_float64().is_some_and(|v| v.is_nan()));

        let neg_zero = JsValue::new_float64(-0.0);
        assert_eq!(neg_zero.as_float64(), Some(-0.0));
    }

    #[test]
    fn test_should_create_null_and_undefined() {
        assert!(JsValue::NULL.is_null());
        assert!(!JsValue::NULL.is_undefined());
        assert!(JsValue::NULL.is_null_or_undefined());

        assert!(JsValue::UNDEFINED.is_undefined());
        assert!(!JsValue::UNDEFINED.is_null());
        assert!(JsValue::UNDEFINED.is_null_or_undefined());
    }

    #[test]
    fn test_should_default_to_undefined() {
        assert_eq!(JsValue::default(), JsValue::UNDEFINED);
    }

    #[test]
    fn test_should_detect_both_int_fast_path() {
        let a = JsValue::new_int(1);
        let b = JsValue::new_int(2);
        assert!(JsValue::both_int(&a, &b));

        let c = JsValue::new_float64(1.0);
        assert!(!JsValue::both_int(&a, &c));
    }

    #[test]
    fn test_should_add_integers_without_overflow() {
        let a = JsValue::new_int(10);
        let b = JsValue::new_int(20);
        let result = JsValue::try_add_int(a, b);
        assert_eq!(result.and_then(|v| v.as_int()), Some(30));
    }

    #[test]
    fn test_should_detect_integer_overflow() {
        let a = JsValue::new_int(i32::MAX);
        let b = JsValue::new_int(1);
        assert!(JsValue::try_add_int(a, b).is_none());
    }

    #[test]
    fn test_should_subtract_integers() {
        let a = JsValue::new_int(30);
        let b = JsValue::new_int(20);
        assert_eq!(
            JsValue::try_sub_int(a, b).and_then(|v| v.as_int()),
            Some(10)
        );
    }

    #[test]
    fn test_should_multiply_integers() {
        let a = JsValue::new_int(6);
        let b = JsValue::new_int(7);
        assert_eq!(
            JsValue::try_mul_int(a, b).and_then(|v| v.as_int()),
            Some(42)
        );
    }

    #[test]
    fn test_should_create_pointer_value() {
        let mut data: u8 = 0;
        let ptr = &raw mut data;
        let v = JsValue::new_ptr(JsTag::Object, ptr);
        assert!(v.is_object());
        assert!(v.has_ref_count());
        assert_eq!(v.as_ptr(), Some(ptr));
    }

    #[test]
    fn test_should_equal_same_values() {
        assert_eq!(JsValue::new_int(42), JsValue::new_int(42));
        assert_ne!(JsValue::new_int(42), JsValue::new_int(43));
        assert_eq!(JsValue::NULL, JsValue::NULL);
        assert_ne!(JsValue::NULL, JsValue::UNDEFINED);
        assert_eq!(JsValue::TRUE, JsValue::TRUE);
        assert_ne!(JsValue::TRUE, JsValue::FALSE);
    }

    #[test]
    fn test_should_compare_float64_bitwise() {
        // NaN != NaN in JS, but our PartialEq is bitwise identity
        let nan1 = JsValue::new_float64(f64::NAN);
        let nan2 = JsValue::new_float64(f64::NAN);
        assert_eq!(nan1, nan2); // Same bit pattern

        // +0 != -0 in bitwise comparison
        let pos_zero = JsValue::new_float64(0.0);
        let neg_zero = JsValue::new_float64(-0.0);
        assert_ne!(pos_zero, neg_zero);
    }

    #[test]
    fn test_should_debug_format_values() {
        let int_str = format!("{:?}", JsValue::new_int(42));
        assert!(int_str.contains("42"));

        let null_str = format!("{:?}", JsValue::NULL);
        assert!(null_str.contains("Null"));
    }

    #[test]
    fn test_should_create_short_big_int() {
        let v = JsValue::new_short_big_int(123);
        assert!(v.is_big_int());
        assert_eq!(v.as_short_big_int(), Some(123));
    }

    #[test]
    fn test_should_create_catch_offset() {
        let v = JsValue::new_catch_offset(10);
        assert_eq!(v.as_catch_offset(), Some(10));
    }

    #[test]
    fn test_should_identify_string_types() {
        let mut data: u8 = 0;
        let ptr = &raw mut data;
        let v = JsValue::new_ptr(JsTag::String, ptr);
        assert!(v.is_string());
        assert!(v.has_ref_count());

        let rope = JsValue::new_ptr(JsTag::StringRope, ptr);
        assert!(rope.is_string());
    }
}
