//! JSON parsing and serialization.
//!
//! Provides a recursive descent JSON parser that produces [`JsValue`] instances,
//! and a serializer that converts `JsValue` back to JSON strings. This
//! implements the core of `JSON.parse()` and `JSON.stringify()`.

use rjs_core::{JsError, JsString, JsTag, JsValue};

/// Parse a JSON string into a [`JsValue`].
///
/// Supports numbers, strings (as heap-allocated `JsString`), booleans, and null.
/// Arrays and objects are parsed for validation but represented as
/// `JsValue::UNDEFINED` stubs (full support requires runtime allocation).
///
/// # Errors
///
/// Returns [`JsError::Syntax`] if the input is not valid JSON.
///
/// # Examples
///
/// ```
/// use rjs_builtins::json::json_parse;
///
/// let val = json_parse("42").unwrap();
/// assert_eq!(val.as_int(), Some(42));
///
/// let val = json_parse("true").unwrap();
/// assert_eq!(val.as_bool(), Some(true));
///
/// let val = json_parse("null").unwrap();
/// assert!(val.is_null());
/// ```
pub fn json_parse(text: &str) -> Result<JsValue, JsError> {
    let mut parser = JsonParser::new(text);
    let value = parser.parse_value()?;
    parser.skip_whitespace();
    if parser.pos < parser.input.len() {
        return Err(JsError::Syntax(
            "unexpected characters after JSON value".into(),
        ));
    }
    Ok(value)
}

/// Serialize a [`JsValue`] to a JSON string.
///
/// Handles numbers, strings, booleans, null, and undefined.
/// Objects and arrays require runtime context for property enumeration.
///
/// # Errors
///
/// Returns [`JsError::Type`] if the value cannot be serialized (e.g., `undefined`
/// at the top level returns `undefined` per spec, but we return an error for clarity).
///
/// # Examples
///
/// ```
/// use rjs_core::JsValue;
/// use rjs_builtins::json::json_stringify;
///
/// assert_eq!(json_stringify(&JsValue::new_int(42)).unwrap(), "42");
/// assert_eq!(json_stringify(&JsValue::TRUE).unwrap(), "true");
/// assert_eq!(json_stringify(&JsValue::NULL).unwrap(), "null");
/// ```
pub fn json_stringify(value: &JsValue) -> Result<String, JsError> {
    stringify_value(value)
}

/// Internal JSON parser state.
#[derive(Debug)]
struct JsonParser<'a> {
    input: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            input: text.as_bytes(),
            pos: 0,
        }
    }

    fn skip_whitespace(&mut self) {
        while self.pos < self.input.len() {
            match self.input[self.pos] {
                b' ' | b'\t' | b'\n' | b'\r' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    fn advance(&mut self) -> Option<u8> {
        if self.pos < self.input.len() {
            let b = self.input[self.pos];
            self.pos += 1;
            Some(b)
        } else {
            None
        }
    }

    fn expect(&mut self, expected: u8) -> Result<(), JsError> {
        match self.advance() {
            Some(b) if b == expected => Ok(()),
            Some(b) => Err(JsError::Syntax(format!(
                "expected '{}', found '{}'",
                expected as char, b as char
            ))),
            None => Err(JsError::Syntax(format!(
                "expected '{}', found end of input",
                expected as char
            ))),
        }
    }

    fn parse_value(&mut self) -> Result<JsValue, JsError> {
        self.skip_whitespace();
        match self.peek() {
            Some(b'"') => self.parse_string(),
            Some(b't') => self.parse_true(),
            Some(b'f') => self.parse_false(),
            Some(b'n') => self.parse_null(),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_object(),
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            Some(b) => Err(JsError::Syntax(format!(
                "unexpected character '{}'",
                b as char
            ))),
            None => Err(JsError::Syntax("unexpected end of input".into())),
        }
    }

    fn parse_true(&mut self) -> Result<JsValue, JsError> {
        self.expect_literal(b"true")?;
        Ok(JsValue::TRUE)
    }

    fn parse_false(&mut self) -> Result<JsValue, JsError> {
        self.expect_literal(b"false")?;
        Ok(JsValue::FALSE)
    }

    fn parse_null(&mut self) -> Result<JsValue, JsError> {
        self.expect_literal(b"null")?;
        Ok(JsValue::NULL)
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Result<(), JsError> {
        for &expected in literal {
            match self.advance() {
                Some(b) if b == expected => {}
                _ => {
                    return Err(JsError::Syntax(format!(
                        "expected '{}'",
                        std::str::from_utf8(literal).unwrap_or("?")
                    )));
                }
            }
        }
        Ok(())
    }

    fn parse_number(&mut self) -> Result<JsValue, JsError> {
        let start = self.pos;

        // Optional negative sign
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }

        // Integer part
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while self.pos < self.input.len() && self.input[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
            }
            _ => return Err(JsError::Syntax("invalid number".into())),
        }

        let mut is_float = false;

        // Fractional part
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if self.pos >= self.input.len() || !self.input[self.pos].is_ascii_digit() {
                return Err(JsError::Syntax(
                    "invalid number: expected digit after '.'".into(),
                ));
            }
            while self.pos < self.input.len() && self.input[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }

        // Exponent part
        if self.peek() == Some(b'e') || self.peek() == Some(b'E') {
            is_float = true;
            self.pos += 1;
            if self.peek() == Some(b'+') || self.peek() == Some(b'-') {
                self.pos += 1;
            }
            if self.pos >= self.input.len() || !self.input[self.pos].is_ascii_digit() {
                return Err(JsError::Syntax(
                    "invalid number: expected digit in exponent".into(),
                ));
            }
            while self.pos < self.input.len() && self.input[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }

        let num_str = std::str::from_utf8(&self.input[start..self.pos])
            .map_err(|_| JsError::Syntax("invalid UTF-8 in number".into()))?;

        if !is_float {
            // Try parsing as i32 first for efficiency
            if let Ok(i) = num_str.parse::<i32>() {
                return Ok(JsValue::new_int(i));
            }
        }

        let f: f64 = num_str
            .parse()
            .map_err(|_| JsError::Syntax(format!("invalid number: {num_str}")))?;
        Ok(JsValue::new_float64(f))
    }

    fn parse_string(&mut self) -> Result<JsValue, JsError> {
        self.expect(b'"')?;
        let mut buf = String::new();

        loop {
            match self.advance() {
                Some(b'"') => break,
                Some(b'\\') => {
                    let escaped = self.parse_escape()?;
                    buf.push(escaped);
                }
                Some(b) if b >= 0x20 => buf.push(b as char),
                Some(_) => return Err(JsError::Syntax("invalid character in string".into())),
                None => return Err(JsError::Syntax("unterminated string".into())),
            }
        }

        let js_str = Box::new(JsString::from(buf.as_str()));
        let ptr = Box::into_raw(js_str).cast::<u8>();
        Ok(JsValue::new_ptr(JsTag::String, ptr))
    }

    fn parse_escape(&mut self) -> Result<char, JsError> {
        match self.advance() {
            Some(b'"') => Ok('"'),
            Some(b'\\') => Ok('\\'),
            Some(b'/') => Ok('/'),
            Some(b'b') => Ok('\u{0008}'),
            Some(b'f') => Ok('\u{000C}'),
            Some(b'n') => Ok('\n'),
            Some(b'r') => Ok('\r'),
            Some(b't') => Ok('\t'),
            Some(b'u') => self.parse_unicode_escape(),
            _ => Err(JsError::Syntax("invalid escape sequence".into())),
        }
    }

    fn parse_unicode_escape(&mut self) -> Result<char, JsError> {
        let mut code: u32 = 0;
        for _ in 0..4 {
            let b = self
                .advance()
                .ok_or_else(|| JsError::Syntax("unterminated unicode escape".into()))?;
            let digit = match b {
                b'0'..=b'9' => u32::from(b - b'0'),
                b'a'..=b'f' => u32::from(b - b'a') + 10,
                b'A'..=b'F' => u32::from(b - b'A') + 10,
                _ => return Err(JsError::Syntax("invalid unicode escape digit".into())),
            };
            code = (code << 4) | digit;
        }
        char::from_u32(code).ok_or_else(|| JsError::Syntax("invalid unicode code point".into()))
    }

    fn parse_array(&mut self) -> Result<JsValue, JsError> {
        self.expect(b'[')?;
        self.skip_whitespace();

        // Parse elements to validate JSON, but return UNDEFINED as a stub
        // since creating array objects requires runtime allocation.
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsValue::UNDEFINED);
        }

        loop {
            self.parse_value()?;
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(JsError::Syntax("expected ',' or ']' in array".into())),
            }
        }

        Ok(JsValue::UNDEFINED)
    }

    fn parse_object(&mut self) -> Result<JsValue, JsError> {
        self.expect(b'{')?;
        self.skip_whitespace();

        // Parse entries to validate JSON, but return UNDEFINED as a stub
        // since creating objects requires runtime allocation.
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsValue::UNDEFINED);
        }

        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(JsError::Syntax("expected string key in object".into()));
            }
            self.parse_string()?;
            self.skip_whitespace();
            self.expect(b':')?;
            self.parse_value()?;
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(JsError::Syntax("expected ',' or '}' in object".into())),
            }
        }

        Ok(JsValue::UNDEFINED)
    }
}

/// Serialize a single `JsValue` to a JSON string fragment.
fn stringify_value(value: &JsValue) -> Result<String, JsError> {
    if let Some(i) = value.as_int() {
        return Ok(i.to_string());
    }
    if let Some(f) = value.as_float64() {
        if f.is_nan() || f.is_infinite() {
            return Ok("null".into());
        }
        return Ok(crate::number::number_to_string(f));
    }
    if let Some(b) = value.as_bool() {
        return Ok(if b { "true" } else { "false" }.into());
    }
    if value.is_null() {
        return Ok("null".into());
    }
    if value.is_undefined() {
        // JSON.stringify returns undefined for undefined values at top level,
        // but in arrays they become "null". We return an error here for clarity.
        return Err(JsError::Type("undefined is not valid JSON".into()));
    }
    if value.is_string()
        && let Some(ptr) = value.as_ptr()
    {
        let js_str: &JsString = unsafe { &*ptr.cast::<JsString>() };
        let s = js_str.to_rust_string();
        return Ok(format!("\"{}\"", escape_json_string(&s)));
    }
    // Objects and arrays would require runtime context to enumerate properties.
    Err(JsError::Type(
        "cannot serialize this value type to JSON without runtime context".into(),
    ))
}

/// Escape a string for JSON output, handling special characters.
fn escape_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            c if c < '\u{0020}' => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::approx_constant, clippy::bind_instead_of_map)]
mod tests {
    use super::*;

    #[test]
    fn test_should_parse_integer() {
        assert_eq!(json_parse("42").and_then(|v| Ok(v.as_int())), Ok(Some(42)));
        assert_eq!(
            json_parse("-42").and_then(|v| Ok(v.as_int())),
            Ok(Some(-42))
        );
        assert_eq!(json_parse("0").and_then(|v| Ok(v.as_int())), Ok(Some(0)));
    }

    #[test]
    fn test_should_parse_float() {
        let val = json_parse("3.14");
        assert!(val.is_ok());
        let val = val.ok().and_then(|v| v.as_float64());
        assert!(val.is_some_and(|f| (f - 3.14).abs() < 1e-10));
    }

    #[test]
    fn test_should_parse_float_with_exponent() {
        let val = json_parse("1e10");
        assert!(val.is_ok());
        let val = val.ok().and_then(|v| v.as_float64());
        assert!(val.is_some_and(|f| (f - 1e10).abs() < 1.0));
    }

    #[test]
    fn test_should_parse_boolean() {
        assert_eq!(json_parse("true").map(|v| v.as_bool()), Ok(Some(true)));
        assert_eq!(json_parse("false").map(|v| v.as_bool()), Ok(Some(false)));
    }

    #[test]
    fn test_should_parse_null() {
        let val = json_parse("null");
        assert!(val.is_ok());
        assert!(val.ok().is_some_and(|v| v.is_null()));
    }

    #[test]
    fn test_should_parse_with_whitespace() {
        assert_eq!(
            json_parse("  42  ").and_then(|v| Ok(v.as_int())),
            Ok(Some(42))
        );
    }

    #[test]
    fn test_should_reject_trailing_characters() {
        assert!(json_parse("42 abc").is_err());
    }

    #[test]
    fn test_should_reject_empty_input() {
        assert!(json_parse("").is_err());
    }

    #[test]
    fn test_should_reject_invalid_json() {
        assert!(json_parse("undefined").is_err());
        assert!(json_parse("{missing_quotes: 1}").is_err());
    }

    /// Helper to extract the Rust string from a parsed JSON string value.
    fn extract_string(val: &JsValue) -> String {
        assert!(val.is_string(), "expected string value, got {val:?}");
        let ptr = val.as_ptr().expect("string should have pointer");
        let js_str: &JsString = unsafe { &*ptr.cast::<JsString>() };
        js_str.to_rust_string()
    }

    #[test]
    fn test_should_parse_string() {
        let val = json_parse("\"hello\"").expect("parse failed");
        assert_eq!(extract_string(&val), "hello");
    }

    #[test]
    fn test_should_parse_string_with_escapes() {
        let val = json_parse("\"hello\\nworld\"").expect("parse failed");
        assert_eq!(extract_string(&val), "hello\nworld");

        let val = json_parse("\"\\u0041\"").expect("parse failed");
        assert_eq!(extract_string(&val), "A");
    }

    #[test]
    fn test_should_parse_empty_array() {
        assert!(json_parse("[]").is_ok());
    }

    #[test]
    fn test_should_parse_array_with_values() {
        assert!(json_parse("[1, 2, 3]").is_ok());
        assert!(json_parse("[1, \"hello\", true, null]").is_ok());
    }

    #[test]
    fn test_should_parse_empty_object() {
        assert!(json_parse("{}").is_ok());
    }

    #[test]
    fn test_should_parse_object_with_entries() {
        assert!(json_parse("{\"a\": 1, \"b\": 2}").is_ok());
    }

    #[test]
    fn test_should_parse_nested_structures() {
        assert!(json_parse("{\"a\": [1, {\"b\": true}]}").is_ok());
    }

    #[test]
    fn test_should_stringify_integer() {
        assert_eq!(json_stringify(&JsValue::new_int(42)), Ok("42".into()));
        assert_eq!(json_stringify(&JsValue::new_int(-1)), Ok("-1".into()));
    }

    #[test]
    fn test_should_stringify_float() {
        assert_eq!(
            json_stringify(&JsValue::new_float64(3.14)),
            Ok("3.14".into())
        );
    }

    #[test]
    fn test_should_stringify_nan_as_null() {
        assert_eq!(
            json_stringify(&JsValue::new_float64(f64::NAN)),
            Ok("null".into())
        );
    }

    #[test]
    fn test_should_stringify_infinity_as_null() {
        assert_eq!(
            json_stringify(&JsValue::new_float64(f64::INFINITY)),
            Ok("null".into())
        );
    }

    #[test]
    fn test_should_stringify_boolean() {
        assert_eq!(json_stringify(&JsValue::TRUE), Ok("true".into()));
        assert_eq!(json_stringify(&JsValue::FALSE), Ok("false".into()));
    }

    #[test]
    fn test_should_stringify_null() {
        assert_eq!(json_stringify(&JsValue::NULL), Ok("null".into()));
    }

    #[test]
    fn test_should_reject_stringify_undefined() {
        assert!(json_stringify(&JsValue::UNDEFINED).is_err());
    }

    #[test]
    fn test_should_stringify_string() {
        let val = json_parse("\"hello\"").expect("parse failed");
        assert_eq!(json_stringify(&val).expect("stringify failed"), "\"hello\"");
    }

    #[test]
    fn test_should_stringify_string_with_escapes() {
        let val = json_parse("\"hello\\nworld\"").expect("parse failed");
        assert_eq!(
            json_stringify(&val).expect("stringify failed"),
            "\"hello\\nworld\""
        );
    }
}
