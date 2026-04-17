//! JavaScript string type with Latin1/UTF-16 dual representation.
//!
//! JavaScript strings are sequences of 16-bit code units. When all code units
//! fit in a single byte (0x00..0xFF), the string is stored as Latin1 (`Vec<u8>`)
//! to save memory. Otherwise, it uses UTF-16 (`Vec<u16>`).
//!
//! `JsString` is a GC-managed type: it contains a [`GcHeader`] and implements
//! the [`GcThing`] trait for integration with the garbage collector.

use std::{
    fmt,
    hash::{Hash, Hasher},
};

use crate::gc::{GcHeader, GcObjType, GcThing};

/// The internal storage representation of a JavaScript string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsStringKind {
    /// All code units are in 0x00..0xFF; stored compactly as bytes.
    Latin1(Vec<u8>),
    /// At least one code unit exceeds 0xFF; stored as UTF-16 code units.
    Utf16(Vec<u16>),
}

/// A GC-managed JavaScript string.
///
/// Stores string data in either Latin1 or UTF-16 encoding, chosen automatically
/// based on the content. Latin1 is used when all code points fit in a single byte,
/// reducing memory usage for ASCII and Latin1 text.
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
///
/// let s = JsString::from("hello");
/// assert_eq!(s.len(), 5);
/// assert_eq!(s.to_rust_string(), "hello");
/// assert!(s.eq_str("hello"));
/// ```
pub struct JsString {
    header: GcHeader,
    kind: JsStringKind,
    hash: u32,
}

impl JsString {
    /// Create a new `JsString` from a string kind and precomputed hash.
    fn new_with_hash(kind: JsStringKind, hash: u32) -> Self {
        Self {
            header: GcHeader::new(GcObjType::JsString),
            kind,
            hash,
        }
    }

    /// Create a new empty `JsString`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsString;
    ///
    /// let s = JsString::empty();
    /// assert!(s.is_empty());
    /// assert_eq!(s.len(), 0);
    /// ```
    pub fn empty() -> Self {
        Self::new_with_hash(JsStringKind::Latin1(Vec::new()), hash_bytes(&[]))
    }

    /// Construct a `JsString` from a sequence of UTF-16 code units.
    ///
    /// The input may contain lone surrogates, which are preserved. If every
    /// code unit fits in Latin1 (`<= 0xFF`), the resulting string is stored
    /// compactly; otherwise UTF-16 storage is used.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsString;
    ///
    /// let s = JsString::from_code_units(&[0x41, 0xD83D, 0xDE00]);
    /// assert_eq!(s.len(), 3);
    /// ```
    pub fn from_code_units(units: &[u16]) -> Self {
        let mut needs_utf16 = false;
        for &u in units {
            if u > 0xFF {
                needs_utf16 = true;
                break;
            }
        }
        if needs_utf16 {
            let hash = hash_u16_slice(units);
            Self::new_with_hash(JsStringKind::Utf16(units.to_vec()), hash)
        } else {
            let data: Vec<u8> = units.iter().map(|&u| u as u8).collect();
            let hash = hash_bytes(&data);
            Self::new_with_hash(JsStringKind::Latin1(data), hash)
        }
    }

    /// Return the number of code units (not bytes) in this string.
    ///
    /// This matches JavaScript's `String.prototype.length`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsString;
    ///
    /// let s = JsString::from("abc");
    /// assert_eq!(s.len(), 3);
    /// ```
    #[inline]
    pub fn len(&self) -> usize {
        match &self.kind {
            JsStringKind::Latin1(v) => v.len(),
            JsStringKind::Utf16(v) => v.len(),
        }
    }

    /// Check if this string is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsString;
    ///
    /// assert!(JsString::empty().is_empty());
    /// assert!(!JsString::from("x").is_empty());
    /// ```
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Get the code unit at the given index, or `None` if out of bounds.
    ///
    /// Returns the 16-bit code unit value, matching JavaScript's `charCodeAt`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsString;
    ///
    /// let s = JsString::from("abc");
    /// assert_eq!(s.char_at(0), Some(0x61)); // 'a'
    /// assert_eq!(s.char_at(3), None);
    /// ```
    #[inline]
    pub fn char_at(&self, index: usize) -> Option<u16> {
        match &self.kind {
            JsStringKind::Latin1(v) => v.get(index).map(|&b| u16::from(b)),
            JsStringKind::Utf16(v) => v.get(index).copied(),
        }
    }

    /// Concatenate this string with another, returning a new `JsString`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsString;
    ///
    /// let a = JsString::from("hello");
    /// let b = JsString::from(" world");
    /// let c = a.concat(&b);
    /// assert_eq!(c.to_rust_string(), "hello world");
    /// ```
    pub fn concat(&self, other: &Self) -> Self {
        match (&self.kind, &other.kind) {
            (JsStringKind::Latin1(a), JsStringKind::Latin1(b)) => {
                let mut result = Vec::with_capacity(a.len() + b.len());
                result.extend_from_slice(a);
                result.extend_from_slice(b);
                let hash = hash_bytes(&result);
                Self::new_with_hash(JsStringKind::Latin1(result), hash)
            }
            _ => {
                let mut result = Vec::with_capacity(self.len() + other.len());
                self.append_utf16_to(&mut result);
                other.append_utf16_to(&mut result);
                let hash = hash_u16_slice(&result);
                Self::new_with_hash(JsStringKind::Utf16(result), hash)
            }
        }
    }

    /// Extract a substring by code unit indices `[start..end)`.
    ///
    /// If `start >= end` or `start >= len`, returns an empty string.
    /// `end` is clamped to `len`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsString;
    ///
    /// let s = JsString::from("hello world");
    /// let sub = s.slice(0, 5);
    /// assert_eq!(sub.to_rust_string(), "hello");
    /// ```
    pub fn slice(&self, start: usize, end: usize) -> Self {
        let len = self.len();
        let end = end.min(len);
        if start >= end {
            return Self::empty();
        }
        match &self.kind {
            JsStringKind::Latin1(v) => {
                let data = v[start..end].to_vec();
                let hash = hash_bytes(&data);
                Self::new_with_hash(JsStringKind::Latin1(data), hash)
            }
            JsStringKind::Utf16(v) => {
                let data = v[start..end].to_vec();
                let hash = hash_u16_slice(&data);
                Self::new_with_hash(JsStringKind::Utf16(data), hash)
            }
        }
    }

    /// Find the first occurrence of `needle` in this string, starting from
    /// code unit index `from`.
    ///
    /// Returns `None` if not found.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsString;
    ///
    /// let s = JsString::from("hello world");
    /// assert_eq!(s.index_of(&JsString::from("world"), 0), Some(6));
    /// assert_eq!(s.index_of(&JsString::from("xyz"), 0), None);
    /// ```
    pub fn index_of(&self, needle: &Self, from: usize) -> Option<usize> {
        let haystack_len = self.len();
        let needle_len = needle.len();

        if needle_len == 0 {
            return if from <= haystack_len {
                Some(from)
            } else {
                None
            };
        }

        if needle_len > haystack_len {
            return None;
        }

        let last_possible = haystack_len - needle_len;
        (from..=last_possible).find(|&i| self.region_matches(i, needle))
    }

    /// Compare this `JsString` with a Rust `&str` for equality.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsString;
    ///
    /// let s = JsString::from("hello");
    /// assert!(s.eq_str("hello"));
    /// assert!(!s.eq_str("world"));
    /// ```
    pub fn eq_str(&self, s: &str) -> bool {
        match &self.kind {
            JsStringKind::Latin1(v) => {
                // Each char in s must be a single-byte code point matching v
                let mut idx = 0;
                for ch in s.chars() {
                    let code = ch as u32;
                    if code > 0xFF || idx >= v.len() || v[idx] != code as u8 {
                        return false;
                    }
                    idx += 1;
                }
                idx == v.len()
            }
            JsStringKind::Utf16(v) => {
                let encoded: Vec<u16> = s.encode_utf16().collect();
                v == &encoded
            }
        }
    }

    /// Convert this string to a Rust `String` (UTF-8).
    ///
    /// Invalid surrogate pairs are replaced with U+FFFD.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsString;
    ///
    /// let s = JsString::from("hello");
    /// assert_eq!(s.to_rust_string(), "hello");
    /// ```
    pub fn to_rust_string(&self) -> String {
        match &self.kind {
            JsStringKind::Latin1(v) => v.iter().map(|&b| b as char).collect(),
            JsStringKind::Utf16(v) => String::from_utf16_lossy(v),
        }
    }

    /// Get the precomputed hash value for this string.
    ///
    /// This is used for atom table integration and property lookup.
    #[inline]
    pub fn hash_value(&self) -> u32 {
        self.hash
    }

    /// Get a reference to the underlying string kind.
    #[inline]
    pub fn kind(&self) -> &JsStringKind {
        &self.kind
    }

    /// Append all code units of this string as UTF-16 to the given buffer.
    fn append_utf16_to(&self, buf: &mut Vec<u16>) {
        match &self.kind {
            JsStringKind::Latin1(v) => buf.extend(v.iter().map(|&b| u16::from(b))),
            JsStringKind::Utf16(v) => buf.extend_from_slice(v),
        }
    }

    /// Check if `needle` matches this string starting at code unit `offset`.
    fn region_matches(&self, offset: usize, needle: &Self) -> bool {
        let needle_len = needle.len();
        if offset + needle_len > self.len() {
            return false;
        }
        for i in 0..needle_len {
            // char_at is safe here because we checked bounds above
            if self.char_at(offset + i) != needle.char_at(i) {
                return false;
            }
        }
        true
    }
}

impl GcThing for JsString {
    fn gc_header(&self) -> &GcHeader {
        &self.header
    }

    fn trace(&self, _visitor: &mut dyn FnMut(&GcHeader)) {
        // Strings have no GC-managed children
    }
}

impl Clone for JsString {
    fn clone(&self) -> Self {
        Self {
            header: GcHeader::new(GcObjType::JsString),
            kind: self.kind.clone(),
            hash: self.hash,
        }
    }
}

impl PartialEq for JsString {
    fn eq(&self, other: &Self) -> bool {
        if self.hash != other.hash {
            return false;
        }
        self.kind == other.kind
    }
}

impl Eq for JsString {}

impl Hash for JsString {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash.hash(state);
    }
}

impl From<&str> for JsString {
    fn from(s: &str) -> Self {
        let mut needs_utf16 = false;
        for ch in s.chars() {
            if ch as u32 > 0xFF {
                needs_utf16 = true;
                break;
            }
        }

        if needs_utf16 {
            let data: Vec<u16> = s.encode_utf16().collect();
            let hash = hash_u16_slice(&data);
            Self::new_with_hash(JsStringKind::Utf16(data), hash)
        } else {
            let data: Vec<u8> = s.chars().map(|c| c as u8).collect();
            let hash = hash_bytes(&data);
            Self::new_with_hash(JsStringKind::Latin1(data), hash)
        }
    }
}

impl From<String> for JsString {
    fn from(s: String) -> Self {
        Self::from(s.as_str())
    }
}

impl fmt::Debug for JsString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JsString")
            .field("kind", &self.kind)
            .field("len", &self.len())
            .field("hash", &self.hash)
            .finish()
    }
}

impl fmt::Display for JsString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_rust_string())
    }
}

/// FNV-1a hash over a byte slice.
fn hash_bytes(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in data {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// FNV-1a hash over a u16 slice, hashing each u16 as two bytes (LE).
fn hash_u16_slice(data: &[u16]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &unit in data {
        let lo = (unit & 0xFF) as u8;
        let hi = (unit >> 8) as u8;
        h ^= u32::from(lo);
        h = h.wrapping_mul(0x0100_0193);
        h ^= u32::from(hi);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_create_from_str() {
        let s = JsString::from("hello");
        assert_eq!(s.len(), 5);
        assert!(!s.is_empty());
        assert!(matches!(s.kind(), JsStringKind::Latin1(_)));
    }

    #[test]
    fn test_should_create_from_string() {
        let s = JsString::from(String::from("hello"));
        assert_eq!(s.to_rust_string(), "hello");
    }

    #[test]
    fn test_should_create_empty_string() {
        let s = JsString::empty();
        assert!(s.is_empty());
        assert_eq!(s.len(), 0);
        assert_eq!(s.to_rust_string(), "");
    }

    #[test]
    fn test_should_use_utf16_for_non_latin1_chars() {
        let s = JsString::from("\u{4e16}\u{754c}"); // "世界"
        assert!(matches!(s.kind(), JsStringKind::Utf16(_)));
        assert_eq!(s.len(), 2);
        assert_eq!(s.to_rust_string(), "世界");
    }

    #[test]
    fn test_should_handle_latin1_range() {
        // Characters 0x80-0xFF should still be Latin1
        let s = JsString::from("\u{00e9}"); // é (U+00E9)
        assert!(matches!(s.kind(), JsStringKind::Latin1(_)));
        assert_eq!(s.len(), 1);
        assert_eq!(s.char_at(0), Some(0xe9));
    }

    #[test]
    fn test_should_return_char_at_index() {
        let s = JsString::from("abc");
        assert_eq!(s.char_at(0), Some(0x61));
        assert_eq!(s.char_at(1), Some(0x62));
        assert_eq!(s.char_at(2), Some(0x63));
        assert_eq!(s.char_at(3), None);
    }

    #[test]
    fn test_should_return_char_at_utf16() {
        let s = JsString::from("\u{4e16}"); // "世" = 0x4E16
        assert_eq!(s.char_at(0), Some(0x4e16));
        assert_eq!(s.char_at(1), None);
    }

    #[test]
    fn test_should_concat_latin1_strings() {
        let a = JsString::from("hello");
        let b = JsString::from(" world");
        let c = a.concat(&b);
        assert_eq!(c.to_rust_string(), "hello world");
        assert!(matches!(c.kind(), JsStringKind::Latin1(_)));
    }

    #[test]
    fn test_should_concat_mixed_encodings() {
        let a = JsString::from("hello ");
        let b = JsString::from("\u{4e16}\u{754c}");
        let c = a.concat(&b);
        assert_eq!(c.to_rust_string(), "hello 世界");
        assert!(matches!(c.kind(), JsStringKind::Utf16(_)));
    }

    #[test]
    fn test_should_slice_latin1() {
        let s = JsString::from("hello world");
        let sub = s.slice(0, 5);
        assert_eq!(sub.to_rust_string(), "hello");

        let sub2 = s.slice(6, 11);
        assert_eq!(sub2.to_rust_string(), "world");
    }

    #[test]
    fn test_should_slice_utf16() {
        let s = JsString::from("\u{4e16}\u{754c}\u{4f60}\u{597d}"); // "世界你好"
        let sub = s.slice(0, 2);
        assert_eq!(sub.to_rust_string(), "世界");
    }

    #[test]
    fn test_should_return_empty_for_invalid_slice() {
        let s = JsString::from("hello");
        assert!(s.slice(5, 3).is_empty());
        assert!(s.slice(10, 20).is_empty());
    }

    #[test]
    fn test_should_clamp_slice_end() {
        let s = JsString::from("hello");
        let sub = s.slice(0, 100);
        assert_eq!(sub.to_rust_string(), "hello");
    }

    #[test]
    fn test_should_index_of_found() {
        let s = JsString::from("hello world");
        assert_eq!(s.index_of(&JsString::from("world"), 0), Some(6));
        assert_eq!(s.index_of(&JsString::from("hello"), 0), Some(0));
        assert_eq!(s.index_of(&JsString::from("o"), 0), Some(4));
        assert_eq!(s.index_of(&JsString::from("o"), 5), Some(7));
    }

    #[test]
    fn test_should_index_of_not_found() {
        let s = JsString::from("hello world");
        assert_eq!(s.index_of(&JsString::from("xyz"), 0), None);
        assert_eq!(s.index_of(&JsString::from("hello"), 1), None);
    }

    #[test]
    fn test_should_index_of_empty_needle() {
        let s = JsString::from("hello");
        assert_eq!(s.index_of(&JsString::empty(), 0), Some(0));
        assert_eq!(s.index_of(&JsString::empty(), 3), Some(3));
        assert_eq!(s.index_of(&JsString::empty(), 5), Some(5));
        assert_eq!(s.index_of(&JsString::empty(), 6), None);
    }

    #[test]
    fn test_should_eq_str() {
        let s = JsString::from("hello");
        assert!(s.eq_str("hello"));
        assert!(!s.eq_str("world"));
        assert!(!s.eq_str("hell"));
        assert!(!s.eq_str("helloo"));
    }

    #[test]
    fn test_should_eq_str_utf16() {
        let s = JsString::from("\u{4e16}\u{754c}");
        assert!(s.eq_str("世界"));
        assert!(!s.eq_str("hello"));
    }

    #[test]
    fn test_should_compare_equal_strings() {
        let a = JsString::from("hello");
        let b = JsString::from("hello");
        assert_eq!(a, b);
    }

    #[test]
    fn test_should_compare_unequal_strings() {
        let a = JsString::from("hello");
        let b = JsString::from("world");
        assert_ne!(a, b);
    }

    #[test]
    fn test_should_display_string() {
        let s = JsString::from("hello");
        assert_eq!(format!("{s}"), "hello");
    }

    #[test]
    fn test_should_debug_string() {
        let s = JsString::from("hi");
        let dbg = format!("{s:?}");
        assert!(dbg.contains("JsString"));
        assert!(dbg.contains("len"));
    }

    #[test]
    fn test_should_hash_consistently() {
        let a = JsString::from("hello");
        let b = JsString::from("hello");
        assert_eq!(a.hash_value(), b.hash_value());
    }

    #[test]
    fn test_should_implement_gc_thing() {
        let s = JsString::from("test");
        assert_eq!(s.gc_header().ref_count(), 1);
        assert_eq!(s.gc_header().obj_type(), GcObjType::JsString);
    }

    #[test]
    fn test_should_clone_with_fresh_header() {
        let s = JsString::from("test");
        s.gc_header().inc_ref();
        let cloned = s.clone();
        // Cloned gets a fresh header with ref_count=1
        assert_eq!(cloned.gc_header().ref_count(), 1);
        assert_eq!(cloned.to_rust_string(), "test");
    }

    #[test]
    fn test_should_handle_surrogate_pairs_in_utf16() {
        // Emoji U+1F600 = surrogate pair D83D DE00
        let s = JsString::from("\u{1F600}");
        assert!(matches!(s.kind(), JsStringKind::Utf16(_)));
        assert_eq!(s.len(), 2); // Two UTF-16 code units
        assert_eq!(s.char_at(0), Some(0xD83D));
        assert_eq!(s.char_at(1), Some(0xDE00));
    }

    #[test]
    fn test_should_convert_lossy_from_lone_surrogates() {
        // Manually create a string with a lone surrogate
        let kind = JsStringKind::Utf16(vec![0xD800, 0x0041]); // lone surrogate + 'A'
        let hash = hash_u16_slice(&[0xD800, 0x0041]);
        let s = JsString::new_with_hash(kind, hash);
        let rust_str = s.to_rust_string();
        // The lone surrogate is replaced with U+FFFD
        assert!(rust_str.contains('\u{FFFD}'));
        assert!(rust_str.contains('A'));
    }
}
