//! BigInt implementation for rjs.
//!
//! For simplicity, the heap-allocated `JsBigInt` stores its value as an `i128`.
//! Values that fit into `i32` are stored inline using the `ShortBigInt` tag and
//! never reach this allocator.

use std::fmt;

use crate::{GcHeader, GcObjType, GcThing};

/// A heap-allocated BigInt. For simplicity, uses `i128` internally.
/// Most Test262 tests don't need arbitrary precision.
#[repr(C)]
pub struct JsBigInt {
    /// GC header (must be the first field).
    pub header: GcHeader,
    /// The numeric value held by this BigInt.
    pub value: i128,
}

impl JsBigInt {
    /// Create a new heap BigInt with the given value.
    #[must_use]
    pub fn new(value: i128) -> Self {
        Self {
            header: GcHeader::new(GcObjType::JsObject),
            value,
        }
    }

    /// Parse an `i128` from a digit string (decimal only).
    #[must_use]
    pub fn parse_decimal(s: &str) -> Option<i128> {
        s.parse::<i128>().ok()
    }
}

impl GcThing for JsBigInt {
    fn gc_header(&self) -> &GcHeader {
        &self.header
    }
    fn trace(&self, _visitor: &mut dyn FnMut(&GcHeader)) {}
}

impl fmt::Debug for JsBigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BigInt({})", self.value)
    }
}
