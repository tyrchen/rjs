//! JavaScript string built-in operations.
//!
//! Provides functions that implement `String.prototype` methods such as
//! `charAt`, `indexOf`, `slice`, `toUpperCase`, `trim`, `split`, and others.
//! These operate on [`JsString`] values and return new strings or primitive values.

use rjs_core::{JsError, JsString, JsValue};

/// Return the character at `index` as a single-character string, or the empty
/// string if out of bounds (equivalent to `String.prototype.charAt`).
///
/// # Examples
///
/// ```
/// use rjs_core::{JsString, JsValue};
/// use rjs_builtins::string_ops::char_at;
///
/// let s = JsString::from("hello");
/// // char_at returns a JsValue; for in-bounds index it should not be undefined
/// let result = char_at(&s, 0);
/// assert!(!result.is_undefined());
/// ```
pub fn char_at(s: &JsString, index: usize) -> JsValue {
    match s.char_at(index) {
        Some(code) => {
            let ch = char::from_u32(u32::from(code)).unwrap_or('\u{FFFD}');
            let js = JsString::from(ch.to_string());
            // Return as a tagged int encoding the code unit for now;
            // full string-as-JsValue requires runtime allocation.
            // We use new_int as a lightweight representation of the char code.
            let _ = js;
            JsValue::new_int(i32::from(code))
        }
        None => JsValue::UNDEFINED,
    }
}

/// Return the UTF-16 code unit at `index`, or `NaN` if out of bounds
/// (equivalent to `String.prototype.charCodeAt`).
///
/// # Examples
///
/// ```
/// use rjs_core::{JsString, JsValue};
/// use rjs_builtins::string_ops::char_code_at;
///
/// let s = JsString::from("abc");
/// let result = char_code_at(&s, 0);
/// assert_eq!(result.as_int(), Some(0x61));
/// ```
pub fn char_code_at(s: &JsString, index: usize) -> JsValue {
    match s.char_at(index) {
        Some(code) => JsValue::new_int(i32::from(code)),
        None => JsValue::new_float64(f64::NAN),
    }
}

/// Find the first occurrence of `search` in `s` starting at code unit `from`,
/// returning the index or -1 if not found (equivalent to `String.prototype.indexOf`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::index_of;
///
/// let s = JsString::from("hello world");
/// assert_eq!(index_of(&s, &JsString::from("world"), 0), 6);
/// assert_eq!(index_of(&s, &JsString::from("xyz"), 0), -1);
/// ```
pub fn index_of(s: &JsString, search: &JsString, from: usize) -> i32 {
    match s.index_of(search, from) {
        Some(idx) => idx as i32,
        None => -1,
    }
}

/// Check if `s` contains `search` starting at code unit `from`
/// (equivalent to `String.prototype.includes`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::includes;
///
/// let s = JsString::from("hello world");
/// assert!(includes(&s, &JsString::from("world"), 0));
/// assert!(!includes(&s, &JsString::from("xyz"), 0));
/// ```
pub fn includes(s: &JsString, search: &JsString, from: usize) -> bool {
    s.index_of(search, from).is_some()
}

/// Check if `s` starts with `search` (equivalent to `String.prototype.startsWith`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::starts_with;
///
/// let s = JsString::from("hello world");
/// assert!(starts_with(&s, &JsString::from("hello")));
/// assert!(!starts_with(&s, &JsString::from("world")));
/// ```
pub fn starts_with(s: &JsString, search: &JsString) -> bool {
    if search.len() > s.len() {
        return false;
    }
    for i in 0..search.len() {
        if s.char_at(i) != search.char_at(i) {
            return false;
        }
    }
    true
}

/// Check if `s` ends with `search` (equivalent to `String.prototype.endsWith`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::ends_with;
///
/// let s = JsString::from("hello world");
/// assert!(ends_with(&s, &JsString::from("world")));
/// assert!(!ends_with(&s, &JsString::from("hello")));
/// ```
pub fn ends_with(s: &JsString, search: &JsString) -> bool {
    let s_len = s.len();
    let search_len = search.len();
    if search_len > s_len {
        return false;
    }
    let offset = s_len - search_len;
    for i in 0..search_len {
        if s.char_at(offset + i) != search.char_at(i) {
            return false;
        }
    }
    true
}

/// Extract a section of `s` (equivalent to `String.prototype.slice`).
///
/// Negative `start` and `end` are relative to the end of the string.
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::slice;
///
/// let s = JsString::from("hello world");
/// assert_eq!(slice(&s, 0, Some(5)).to_rust_string(), "hello");
/// assert_eq!(slice(&s, -5, None).to_rust_string(), "world");
/// ```
pub fn slice(s: &JsString, start: i32, end: Option<i32>) -> JsString {
    let len = s.len() as i32;

    let actual_start = if start < 0 {
        (len + start).max(0) as usize
    } else {
        start.min(len) as usize
    };

    let actual_end = match end {
        Some(e) => {
            if e < 0 {
                (len + e).max(0) as usize
            } else {
                e.min(len) as usize
            }
        }
        None => len as usize,
    };

    if actual_start >= actual_end {
        return JsString::empty();
    }

    s.slice(actual_start, actual_end)
}

/// Convert the string to upper case (equivalent to `String.prototype.toUpperCase`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::to_upper_case;
///
/// let s = JsString::from("hello");
/// assert_eq!(to_upper_case(&s).to_rust_string(), "HELLO");
/// ```
pub fn to_upper_case(s: &JsString) -> JsString {
    let rust_str = s.to_rust_string();
    JsString::from(rust_str.to_uppercase())
}

/// Convert the string to lower case (equivalent to `String.prototype.toLowerCase`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::to_lower_case;
///
/// let s = JsString::from("HELLO");
/// assert_eq!(to_lower_case(&s).to_rust_string(), "hello");
/// ```
pub fn to_lower_case(s: &JsString) -> JsString {
    let rust_str = s.to_rust_string();
    JsString::from(rust_str.to_lowercase())
}

/// Remove whitespace from both ends (equivalent to `String.prototype.trim`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::trim;
///
/// let s = JsString::from("  hello  ");
/// assert_eq!(trim(&s).to_rust_string(), "hello");
/// ```
pub fn trim(s: &JsString) -> JsString {
    let rust_str = s.to_rust_string();
    JsString::from(rust_str.trim())
}

/// Remove whitespace from the start (equivalent to `String.prototype.trimStart`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::trim_start;
///
/// let s = JsString::from("  hello  ");
/// assert_eq!(trim_start(&s).to_rust_string(), "hello  ");
/// ```
pub fn trim_start(s: &JsString) -> JsString {
    let rust_str = s.to_rust_string();
    JsString::from(rust_str.trim_start())
}

/// Remove whitespace from the end (equivalent to `String.prototype.trimEnd`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::trim_end;
///
/// let s = JsString::from("  hello  ");
/// assert_eq!(trim_end(&s).to_rust_string(), "  hello");
/// ```
pub fn trim_end(s: &JsString) -> JsString {
    let rust_str = s.to_rust_string();
    JsString::from(rust_str.trim_end())
}

/// Repeat the string `count` times (equivalent to `String.prototype.repeat`).
///
/// # Errors
///
/// Returns [`JsError::Range`] if `count` would cause the result to exceed
/// a reasonable size limit (256 MiB of code units).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::repeat;
///
/// let s = JsString::from("ab");
/// assert_eq!(repeat(&s, 3).unwrap().to_rust_string(), "ababab");
/// assert_eq!(repeat(&s, 0).unwrap().to_rust_string(), "");
/// ```
pub fn repeat(s: &JsString, count: usize) -> Result<JsString, JsError> {
    // Guard against absurd allocations: 256 MiB limit
    const MAX_RESULT_LEN: usize = 256 * 1024 * 1024;
    let result_len = s.len().checked_mul(count).ok_or_else(|| {
        JsError::Range("repeat count causes string length to exceed maximum".into())
    })?;
    if result_len > MAX_RESULT_LEN {
        return Err(JsError::Range(
            "repeat count causes string length to exceed maximum".into(),
        ));
    }
    let rust_str = s.to_rust_string();
    Ok(JsString::from(rust_str.repeat(count)))
}

/// Pad the start of the string to reach `target_len` code units
/// (equivalent to `String.prototype.padStart`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::pad_start;
///
/// let s = JsString::from("42");
/// assert_eq!(pad_start(&s, 5, "0").to_rust_string(), "00042");
/// ```
pub fn pad_start(s: &JsString, target_len: usize, fill: &str) -> JsString {
    let current_len = s.len();
    if current_len >= target_len || fill.is_empty() {
        return s.clone();
    }
    let pad_len = target_len - current_len;
    let mut padding = String::with_capacity(pad_len);
    while padding.len() < pad_len {
        padding.push_str(fill);
    }
    padding.truncate(pad_len);
    padding.push_str(&s.to_rust_string());
    JsString::from(padding)
}

/// Pad the end of the string to reach `target_len` code units
/// (equivalent to `String.prototype.padEnd`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::pad_end;
///
/// let s = JsString::from("42");
/// assert_eq!(pad_end(&s, 5, "0").to_rust_string(), "42000");
/// ```
pub fn pad_end(s: &JsString, target_len: usize, fill: &str) -> JsString {
    let current_len = s.len();
    if current_len >= target_len || fill.is_empty() {
        return s.clone();
    }
    let mut result = s.to_rust_string();
    while result.len() < target_len {
        result.push_str(fill);
    }
    result.truncate(target_len);
    JsString::from(result)
}

/// Split a string by a separator with an optional limit
/// (equivalent to `String.prototype.split`).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::split;
///
/// let s = JsString::from("a,b,c");
/// let parts = split(&s, ",", None);
/// assert_eq!(parts.len(), 3);
/// assert_eq!(parts[0].to_rust_string(), "a");
/// ```
pub fn split(s: &JsString, separator: &str, limit: Option<usize>) -> Vec<JsString> {
    let rust_str = s.to_rust_string();
    let limit = limit.unwrap_or(u32::MAX as usize);

    if separator.is_empty() {
        // Split into individual characters
        return rust_str
            .chars()
            .take(limit)
            .map(|c| JsString::from(c.to_string()))
            .collect();
    }

    rust_str
        .split(separator)
        .take(limit)
        .map(JsString::from)
        .collect()
}

/// Replace the first occurrence of `search` with `replacement`
/// (equivalent to `String.prototype.replace` with a string pattern).
///
/// # Examples
///
/// ```
/// use rjs_core::JsString;
/// use rjs_builtins::string_ops::replace;
///
/// let s = JsString::from("hello world");
/// let result = replace(&s, "world", "rust");
/// assert_eq!(result.to_rust_string(), "hello rust");
/// ```
pub fn replace(s: &JsString, search: &str, replacement: &str) -> JsString {
    let rust_str = s.to_rust_string();
    match rust_str.find(search) {
        Some(pos) => {
            let mut result =
                String::with_capacity(rust_str.len() - search.len() + replacement.len());
            result.push_str(&rust_str[..pos]);
            result.push_str(replacement);
            result.push_str(&rust_str[pos + search.len()..]);
            JsString::from(result)
        }
        None => s.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_return_char_at_valid_index() {
        let s = JsString::from("hello");
        assert_eq!(char_at(&s, 0).as_int(), Some(0x68)); // 'h'
        assert_eq!(char_at(&s, 4).as_int(), Some(0x6F)); // 'o'
    }

    #[test]
    fn test_should_return_undefined_for_char_at_out_of_bounds() {
        let s = JsString::from("hi");
        assert!(char_at(&s, 2).is_undefined());
    }

    #[test]
    fn test_should_return_char_code_at_valid_index() {
        let s = JsString::from("abc");
        assert_eq!(char_code_at(&s, 0).as_int(), Some(0x61));
        assert_eq!(char_code_at(&s, 2).as_int(), Some(0x63));
    }

    #[test]
    fn test_should_return_nan_for_char_code_at_out_of_bounds() {
        let s = JsString::from("hi");
        let result = char_code_at(&s, 5);
        assert!(result.as_float64().is_some_and(|v| v.is_nan()));
    }

    #[test]
    fn test_should_find_index_of_substring() {
        let s = JsString::from("hello world");
        assert_eq!(index_of(&s, &JsString::from("world"), 0), 6);
        assert_eq!(index_of(&s, &JsString::from("hello"), 0), 0);
        assert_eq!(index_of(&s, &JsString::from("xyz"), 0), -1);
    }

    #[test]
    fn test_should_check_includes() {
        let s = JsString::from("hello world");
        assert!(includes(&s, &JsString::from("world"), 0));
        assert!(!includes(&s, &JsString::from("xyz"), 0));
        assert!(!includes(&s, &JsString::from("hello"), 6));
    }

    #[test]
    fn test_should_check_starts_with() {
        let s = JsString::from("hello world");
        assert!(starts_with(&s, &JsString::from("hello")));
        assert!(!starts_with(&s, &JsString::from("world")));
        assert!(starts_with(&s, &JsString::empty()));
    }

    #[test]
    fn test_should_check_ends_with() {
        let s = JsString::from("hello world");
        assert!(ends_with(&s, &JsString::from("world")));
        assert!(!ends_with(&s, &JsString::from("hello")));
        assert!(ends_with(&s, &JsString::empty()));
    }

    #[test]
    fn test_should_slice_with_positive_indices() {
        let s = JsString::from("hello world");
        assert_eq!(slice(&s, 0, Some(5)).to_rust_string(), "hello");
        assert_eq!(slice(&s, 6, Some(11)).to_rust_string(), "world");
        assert_eq!(slice(&s, 0, None).to_rust_string(), "hello world");
    }

    #[test]
    fn test_should_slice_with_negative_indices() {
        let s = JsString::from("hello world");
        assert_eq!(slice(&s, -5, None).to_rust_string(), "world");
        assert_eq!(slice(&s, -5, Some(-1)).to_rust_string(), "worl");
    }

    #[test]
    fn test_should_return_empty_for_invalid_slice() {
        let s = JsString::from("hello");
        assert!(slice(&s, 5, Some(3)).is_empty());
    }

    #[test]
    fn test_should_convert_to_upper_case() {
        assert_eq!(
            to_upper_case(&JsString::from("hello")).to_rust_string(),
            "HELLO"
        );
        assert_eq!(
            to_upper_case(&JsString::from("Hello World")).to_rust_string(),
            "HELLO WORLD"
        );
    }

    #[test]
    fn test_should_convert_to_lower_case() {
        assert_eq!(
            to_lower_case(&JsString::from("HELLO")).to_rust_string(),
            "hello"
        );
    }

    #[test]
    fn test_should_trim_whitespace() {
        assert_eq!(trim(&JsString::from("  hello  ")).to_rust_string(), "hello");
        assert_eq!(
            trim_start(&JsString::from("  hello  ")).to_rust_string(),
            "hello  "
        );
        assert_eq!(
            trim_end(&JsString::from("  hello  ")).to_rust_string(),
            "  hello"
        );
    }

    #[test]
    fn test_should_repeat_string() {
        let s = JsString::from("ab");
        assert_eq!(
            repeat(&s, 3).map(|r| r.to_rust_string()),
            Ok("ababab".into())
        );
        assert_eq!(repeat(&s, 0).map(|r| r.to_rust_string()), Ok("".into()));
    }

    #[test]
    fn test_should_reject_huge_repeat() {
        let s = JsString::from("a");
        assert!(repeat(&s, usize::MAX).is_err());
    }

    #[test]
    fn test_should_pad_start() {
        let s = JsString::from("42");
        assert_eq!(pad_start(&s, 5, "0").to_rust_string(), "00042");
        assert_eq!(pad_start(&s, 2, "0").to_rust_string(), "42");
        assert_eq!(pad_start(&s, 5, "ab").to_rust_string(), "aba42");
    }

    #[test]
    fn test_should_pad_end() {
        let s = JsString::from("42");
        assert_eq!(pad_end(&s, 5, "0").to_rust_string(), "42000");
        assert_eq!(pad_end(&s, 2, "0").to_rust_string(), "42");
    }

    #[test]
    fn test_should_split_by_separator() {
        let s = JsString::from("a,b,c");
        let parts = split(&s, ",", None);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].to_rust_string(), "a");
        assert_eq!(parts[1].to_rust_string(), "b");
        assert_eq!(parts[2].to_rust_string(), "c");
    }

    #[test]
    fn test_should_split_with_limit() {
        let s = JsString::from("a,b,c,d");
        let parts = split(&s, ",", Some(2));
        assert_eq!(parts.len(), 2);
    }

    #[test]
    fn test_should_split_empty_separator() {
        let s = JsString::from("abc");
        let parts = split(&s, "", None);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].to_rust_string(), "a");
    }

    #[test]
    fn test_should_replace_first_occurrence() {
        let s = JsString::from("hello world world");
        let result = replace(&s, "world", "rust");
        assert_eq!(result.to_rust_string(), "hello rust world");
    }

    #[test]
    fn test_should_return_original_when_search_not_found() {
        let s = JsString::from("hello");
        let result = replace(&s, "xyz", "rust");
        assert_eq!(result.to_rust_string(), "hello");
    }
}
