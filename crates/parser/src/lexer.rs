//! JavaScript tokenizer (lexer).
//!
//! The [`Lexer`] scans UTF-8 source bytes and produces a stream of [`Token`]s.
//! It handles whitespace and comment skipping, number and string literal parsing,
//! template literals, identifier and keyword recognition, and all ES2024 operators
//! and punctuation. Line/column tracking is maintained for error reporting.

use crate::{
    error::LexError,
    token::{Token, is_reserved_word, is_strict_mode_reserved_word, lookup_keyword},
};

/// Saved lexer position for backtracking during speculative parsing.
///
/// Created by [`Lexer::save_pos`] and consumed by [`Lexer::restore_pos`].
#[derive(Debug, Clone)]
pub struct LexerPos {
    pos: usize,
    line: u32,
    col: u32,
    had_newline: bool,
    token_start: usize,
    token_end: usize,
}

/// A JavaScript lexer that produces tokens from UTF-8 source bytes.
///
/// # Examples
///
/// ```
/// use rjs_parser::Lexer;
/// use rjs_parser::token::Token;
///
/// let mut lexer = Lexer::new(b"let x = 42;");
/// let tok = lexer.next_token().unwrap();
/// assert_eq!(tok, Token::Let);
/// ```
#[derive(Debug)]
pub struct Lexer<'src> {
    source: &'src [u8],
    pos: usize,
    line: u32,
    col: u32,
    had_newline: bool,
    /// Byte offset where the most recently scanned token began (after any
    /// leading whitespace/comments). Used by the parser to capture source
    /// ranges for `Function.prototype.toString`.
    pub token_start: usize,
    /// Byte offset immediately after the most recently scanned token, prior
    /// to any trailing whitespace/comments consumed by the next scan. The
    /// parser uses this to compute function source ranges that stop at the
    /// closing brace without swallowing trailing comments/newlines.
    pub token_end: usize,
    /// Whether the lexer is operating in strict mode (affects octal escapes, etc.).
    pub strict_mode: bool,
    /// Whether the most recently scanned string literal contained a legacy
    /// octal escape (`\0` followed by digits, or `\1`–`\7`, `\8`, `\9`). The
    /// parser uses this to retroactively reject strings that are part of a
    /// directive prologue ending in `"use strict"`.
    pub last_string_had_legacy_escape: bool,
    /// Whether the most recently scanned identifier token
    /// (`Token::Ident` or `Token::EscapedReserved`) contained at least
    /// one `\uXXXX` / `\u{...}` escape. The parser consults this to
    /// reject escaped contextual keywords (`\u0061sync`, `o\u0066`,
    /// etc.) per §12.1.
    pub last_ident_had_escape: bool,
}

impl<'src> Lexer<'src> {
    /// Return the current byte offset in the source. Used by the parser to
    /// capture source ranges for `Function.prototype.toString`.
    #[inline]
    #[must_use]
    pub fn offset(&self) -> usize {
        self.pos
    }

    /// Return the underlying source bytes.
    #[inline]
    #[must_use]
    pub fn source(&self) -> &'src [u8] {
        self.source
    }

    /// Create a new lexer for the given UTF-8 source bytes.
    pub fn new(source: &'src [u8]) -> Self {
        let mut lexer = Self {
            source,
            pos: 0,
            line: 1,
            col: 1,
            had_newline: false,
            token_start: 0,
            token_end: 0,
            strict_mode: false,
            last_string_had_legacy_escape: false,
            last_ident_had_escape: false,
        };
        // Skip hashbang comment (#!) at the start of the source.
        if source.len() >= 2 && source[0] == b'#' && source[1] == b'!' {
            lexer.pos = 2;
            lexer.col = 3;
            while lexer.pos < source.len() {
                let ch = source[lexer.pos];
                if ch == b'\n' || ch == b'\r' {
                    // Check for \r\n sequence
                    if ch == b'\r' && lexer.pos + 1 < source.len() && source[lexer.pos + 1] == b'\n'
                    {
                        lexer.pos += 1;
                    }
                    lexer.pos += 1;
                    lexer.line += 1;
                    lexer.col = 1;
                    lexer.had_newline = true;
                    break;
                }
                // Also check for LS (U+2028) and PS (U+2029) encoded as UTF-8
                if ch == 0xE2
                    && lexer.pos + 2 < source.len()
                    && source[lexer.pos + 1] == 0x80
                    && (source[lexer.pos + 2] == 0xA8 || source[lexer.pos + 2] == 0xA9)
                {
                    lexer.pos += 3;
                    lexer.line += 1;
                    lexer.col = 1;
                    lexer.had_newline = true;
                    break;
                }
                lexer.pos += 1;
                lexer.col += 1;
            }
        }
        lexer
    }

    /// Get the current 1-based line number.
    pub fn line(&self) -> u32 {
        self.line
    }

    /// Get the current 1-based column number.
    pub fn col(&self) -> u32 {
        self.col
    }

    /// Returns `true` if a newline was encountered before the last token.
    ///
    /// This is used by the parser for automatic semicolon insertion (ASI).
    pub fn had_newline(&self) -> bool {
        self.had_newline
    }

    /// Save the current lexer position for backtracking.
    ///
    /// Returns an opaque snapshot that can be passed to [`restore_pos`](Self::restore_pos).
    pub fn save_pos(&self) -> LexerPos {
        LexerPos {
            pos: self.pos,
            line: self.line,
            col: self.col,
            had_newline: self.had_newline,
            token_start: self.token_start,
            token_end: self.token_end,
        }
    }

    /// Restore the lexer to a previously saved position.
    ///
    /// Used by the parser for speculative parsing (e.g., detecting arrow
    /// functions vs. parenthesized expressions).
    pub fn restore_pos(&mut self, saved: LexerPos) {
        self.pos = saved.pos;
        self.line = saved.line;
        self.col = saved.col;
        self.had_newline = saved.had_newline;
        self.token_start = saved.token_start;
        self.token_end = saved.token_end;
    }

    /// Scan and return the next token.
    ///
    /// # Errors
    ///
    /// Returns `LexError` on invalid characters, unterminated strings/comments,
    /// or malformed numeric literals.
    pub fn next_token(&mut self) -> Result<Token, LexError> {
        self.had_newline = false;
        // Record the end of the previous token before consuming leading
        // whitespace/comments for the next one.
        self.token_end = self.pos;
        self.skip_whitespace_and_comments()?;

        if self.pos >= self.source.len() {
            self.token_start = self.pos;
            return Ok(Token::Eof);
        }

        self.token_start = self.pos;
        let ch = self.source[self.pos];
        match ch {
            b'0'..=b'9' => self.scan_number(),
            b'"' | b'\'' => self.scan_string(ch),
            b'`' => self.scan_template(),
            b'#' => self.scan_private_name(),
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => self.scan_identifier(),
            // Unicode escape \uHHHH at the start of an identifier
            b'\\' if self.pos + 1 < self.source.len() && self.source[self.pos + 1] == b'u' => {
                self.scan_identifier()
            }
            _ if ch >= 0x80 && is_utf8_id_start(self.source, self.pos) => self.scan_identifier(),
            _ => self.scan_punctuation(),
        }
    }

    // -- Whitespace and comment skipping --

    fn skip_whitespace_and_comments(&mut self) -> Result<(), LexError> {
        loop {
            self.skip_whitespace();
            if self.pos + 1 < self.source.len() && self.source[self.pos] == b'/' {
                match self.source[self.pos + 1] {
                    b'/' => {
                        self.skip_line_comment();
                        continue;
                    }
                    b'*' => {
                        self.skip_block_comment()?;
                        continue;
                    }
                    _ => {}
                }
            }
            break;
        }
        Ok(())
    }

    fn skip_whitespace(&mut self) {
        while self.pos < self.source.len() {
            match self.source[self.pos] {
                b' ' | b'\t' | b'\r' | 0x0B | 0x0C => {
                    self.pos += 1;
                    self.col += 1;
                }
                b'\n' => {
                    self.pos += 1;
                    self.line += 1;
                    self.col = 1;
                    self.had_newline = true;
                }
                b if b >= 0x80 => {
                    if let Some((ch, len)) = self.peek_unicode_whitespace() {
                        // U+2028 LINE SEPARATOR and U+2029 PARAGRAPH SEPARATOR
                        // are line terminators per the ECMAScript spec.
                        if ch == '\u{2028}' || ch == '\u{2029}' {
                            self.pos += len;
                            self.line += 1;
                            self.col = 1;
                            self.had_newline = true;
                        } else {
                            self.pos += len;
                            self.col += 1;
                        }
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
    }

    /// Check if the current position starts a multi-byte Unicode whitespace character.
    ///
    /// Returns `Some((char, byte_len))` if the character is a Unicode whitespace
    /// or BOM that should be skipped, or `None` if it is not whitespace.
    fn peek_unicode_whitespace(&self) -> Option<(char, usize)> {
        let (ch, len) = decode_utf8_char(self.source, self.pos);
        match ch {
            '\u{00A0}' // NO-BREAK SPACE
            | '\u{FEFF}' // BOM / ZERO WIDTH NO-BREAK SPACE
            | '\u{2028}' // LINE SEPARATOR
            | '\u{2029}' // PARAGRAPH SEPARATOR
            | '\u{2000}' // EN QUAD
            | '\u{2001}' // EM QUAD
            | '\u{2002}' // EN SPACE
            | '\u{2003}' // EM SPACE
            | '\u{2004}' // THREE-PER-EM SPACE
            | '\u{2005}' // FOUR-PER-EM SPACE
            | '\u{2006}' // SIX-PER-EM SPACE
            | '\u{2007}' // FIGURE SPACE
            | '\u{2008}' // PUNCTUATION SPACE
            | '\u{2009}' // THIN SPACE
            | '\u{200A}' // HAIR SPACE
            | '\u{202F}' // NARROW NO-BREAK SPACE
            | '\u{205F}' // MEDIUM MATHEMATICAL SPACE
            | '\u{3000}' // IDEOGRAPHIC SPACE
            | '\u{1680}' // OGHAM SPACE MARK
            => Some((ch, len)),
            _ => None,
        }
    }

    fn skip_line_comment(&mut self) {
        self.pos += 2; // skip //
        self.col += 2;
        while self.pos < self.source.len() {
            let b = self.source[self.pos];
            if b == b'\n' {
                break;
            }
            // U+2028 LINE SEPARATOR = E2 80 A8, U+2029 PARAGRAPH SEPARATOR = E2 80 A9
            if b == 0xE2
                && self.pos + 2 < self.source.len()
                && self.source[self.pos + 1] == 0x80
                && (self.source[self.pos + 2] == 0xA8 || self.source[self.pos + 2] == 0xA9)
            {
                break;
            }
            self.pos += 1;
            self.col += 1;
        }
    }

    fn skip_block_comment(&mut self) -> Result<(), LexError> {
        let start_line = self.line;
        let start_col = self.col;
        self.pos += 2; // skip /*
        self.col += 2;
        loop {
            if self.pos >= self.source.len() {
                return Err(LexError::Syntax {
                    line: start_line,
                    col: start_col,
                    message: "unterminated block comment".into(),
                });
            }
            if self.source[self.pos] == b'*'
                && self.pos + 1 < self.source.len()
                && self.source[self.pos + 1] == b'/'
            {
                self.pos += 2;
                self.col += 2;
                return Ok(());
            }
            if self.source[self.pos] == b'\n' {
                self.line += 1;
                self.col = 1;
                self.had_newline = true;
            } else if self.source[self.pos] == 0xE2
                && self.pos + 2 < self.source.len()
                && self.source[self.pos + 1] == 0x80
                && (self.source[self.pos + 2] == 0xA8 || self.source[self.pos + 2] == 0xA9)
            {
                // U+2028 LINE SEPARATOR or U+2029 PARAGRAPH SEPARATOR
                self.pos += 2; // skip extra bytes (third byte consumed by pos += 1 below)
                self.line += 1;
                self.col = 1;
                self.had_newline = true;
            } else {
                self.col += 1;
            }
            self.pos += 1;
        }
    }

    // -- Number scanning --

    fn scan_number(&mut self) -> Result<Token, LexError> {
        let start = self.pos;
        let start_col = self.col;

        if self.source[self.pos] == b'0' && self.pos + 1 < self.source.len() {
            match self.source[self.pos + 1] {
                b'x' | b'X' => return self.scan_radix_number(start, 16),
                b'o' | b'O' => return self.scan_radix_number(start, 8),
                b'b' | b'B' => return self.scan_radix_number(start, 2),
                // Legacy octal (0-7) or non-octal decimal (8-9): both are legacy
                // extensions forbidden in strict mode.
                b'0'..=b'9' => return self.scan_legacy_octal(start),
                // `0_` followed by a digit is a legacy-octal-like literal with
                // a numeric separator, which is forbidden.
                b'_' if self.pos + 2 < self.source.len()
                    && self.source[self.pos + 2].is_ascii_digit() =>
                {
                    return self.scan_legacy_octal(start);
                }
                _ => {}
            }
        }

        // Decimal integer part
        self.scan_decimal_digits();

        // Fractional part
        if self.pos < self.source.len() && self.source[self.pos] == b'.' {
            let next_after_dot = self.source.get(self.pos + 1).copied();
            if next_after_dot.is_some_and(|c| c.is_ascii_digit()) {
                // `1.5` - include dot and fractional digits
                self.pos += 1;
                self.col += 1;
                self.scan_decimal_digits();
            } else if next_after_dot.is_some_and(|c| c == b'e' || c == b'E') {
                // `1.e1` - include dot (no fractional digits), exponent follows
                self.pos += 1;
                self.col += 1;
            } else if next_after_dot.is_none()
                || !next_after_dot.unwrap_or(0).is_ascii_alphanumeric()
            {
                // `1.` at end or before non-alphanumeric (e.g., whitespace, operator)
                self.pos += 1;
                self.col += 1;
            }
        }

        // Exponent part
        if self.pos < self.source.len()
            && (self.source[self.pos] == b'e' || self.source[self.pos] == b'E')
        {
            // Numeric separator before exponent indicator is invalid.
            if self.pos > start && self.source[self.pos - 1] == b'_' {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: start_col,
                    message: "numeric separator cannot appear adjacent to exponent indicator"
                        .into(),
                });
            }
            self.pos += 1;
            self.col += 1;
            if self.pos < self.source.len()
                && (self.source[self.pos] == b'+' || self.source[self.pos] == b'-')
            {
                self.pos += 1;
                self.col += 1;
            }
            if self.pos >= self.source.len() || !self.source[self.pos].is_ascii_digit() {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: start_col,
                    message: "expected digit after exponent".into(),
                });
            }
            self.scan_decimal_digits();
        }

        // BigInt suffix
        if self.pos < self.source.len() && self.source[self.pos] == b'n' {
            self.pos += 1;
            self.col += 1;
            let text = build_number_string(&self.source[start..self.pos - 1]);
            return Ok(Token::BigInt(text));
        }

        // Check for trailing numeric separator
        if self.pos > start && self.source[self.pos - 1] == b'_' {
            return Err(LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "trailing numeric separator".into(),
            });
        }

        // Numeric literal must not be directly followed by IdentifierStart
        if self.pos < self.source.len() {
            let next = self.source[self.pos];
            if next.is_ascii_alphabetic() || next == b'_' || next == b'$' {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: start_col,
                    message: "identifier starts immediately after numeric literal".into(),
                });
            }
            // Check multi-byte Unicode identifier starts (but not whitespace)
            if next >= 0x80 && is_utf8_id_start(self.source, self.pos) {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: start_col,
                    message: "identifier starts immediately after numeric literal".into(),
                });
            }
        }

        let text = build_number_string(&self.source[start..self.pos]);
        let val: f64 = text.parse().map_err(|_| LexError::Syntax {
            line: self.line,
            col: start_col,
            message: format!("invalid number literal: {text}"),
        })?;
        Ok(Token::Number(val))
    }

    fn scan_radix_number(&mut self, start: usize, radix: u32) -> Result<Token, LexError> {
        let start_col = self.col;
        self.pos += 2; // skip 0x/0o/0b
        self.col += 2;

        let digits_start = self.pos;
        let mut last_was_underscore = false;
        while self.pos < self.source.len() {
            let ch = self.source[self.pos];
            if ch == b'_' {
                if last_was_underscore || self.pos == digits_start {
                    return Err(LexError::Syntax {
                        line: self.line,
                        col: self.col,
                        message: "invalid numeric separator".into(),
                    });
                }
                last_was_underscore = true;
                self.pos += 1;
                self.col += 1;
                continue;
            }
            let valid = match radix {
                16 => ch.is_ascii_hexdigit(),
                8 => (b'0'..=b'7').contains(&ch),
                2 => ch == b'0' || ch == b'1',
                _ => false,
            };
            if !valid {
                break;
            }
            last_was_underscore = false;
            self.pos += 1;
            self.col += 1;
        }

        if self.pos == digits_start {
            return Err(LexError::Syntax {
                line: self.line,
                col: start_col,
                message: "expected digits after numeric prefix".into(),
            });
        }

        // Check for trailing numeric separator
        if self.source[self.pos - 1] == b'_' {
            return Err(LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "trailing numeric separator".into(),
            });
        }

        // BigInt suffix
        if self.pos < self.source.len() && self.source[self.pos] == b'n' {
            self.pos += 1;
            self.col += 1;
            let text = build_number_string(&self.source[start..self.pos - 1]);
            return Ok(Token::BigInt(text));
        }

        let digits_str = build_number_string(&self.source[digits_start..self.pos]);
        let val = u64::from_str_radix(&digits_str, radix).map_err(|_| LexError::Syntax {
            line: self.line,
            col: start_col,
            message: "invalid numeric literal".into(),
        })?;
        Ok(Token::Number(val as f64))
    }

    /// Scan a legacy octal literal (e.g. `010` = 8 in octal).
    ///
    /// If any digit 8 or 9 appears, this is a "non-octal decimal integer" which
    /// is also a legacy extension forbidden in strict mode.
    fn scan_legacy_octal(&mut self, start: usize) -> Result<Token, LexError> {
        let start_col = self.col;
        // Consume all digits (0-9); numeric separators are NOT allowed in
        // legacy octal literals.
        self.pos += 1; // skip leading '0'
        self.col += 1;
        let mut has_non_octal = false;
        while self.pos < self.source.len() {
            let ch = self.source[self.pos];
            match ch {
                b'_' => {
                    // Numeric separators in legacy octal-like literals are a
                    // SyntaxError per spec.
                    return Err(LexError::Syntax {
                        line: self.line,
                        col: start_col,
                        message: "numeric separators are not allowed in legacy octal literals"
                            .into(),
                    });
                }
                b'0'..=b'7' => {
                    self.pos += 1;
                    self.col += 1;
                }
                b'8' | b'9' => {
                    has_non_octal = true;
                    self.pos += 1;
                    self.col += 1;
                }
                _ => break,
            }
        }

        // If followed by a dot or exponent, treat as a decimal number
        if self.pos < self.source.len()
            && (self.source[self.pos] == b'.'
                || self.source[self.pos] == b'e'
                || self.source[self.pos] == b'E')
        {
            let text = build_number_string(&self.source[start..self.pos]);
            // Re-enter decimal parsing for the fractional/exponent part.
            // For simplicity, parse the whole thing as decimal.
            if self.source[self.pos] == b'.' {
                self.pos += 1;
                self.col += 1;
                self.scan_decimal_digits();
            }
            if self.pos < self.source.len()
                && (self.source[self.pos] == b'e' || self.source[self.pos] == b'E')
            {
                self.pos += 1;
                self.col += 1;
                if self.pos < self.source.len()
                    && (self.source[self.pos] == b'+' || self.source[self.pos] == b'-')
                {
                    self.pos += 1;
                    self.col += 1;
                }
                self.scan_decimal_digits();
            }
            let full_text = build_number_string(&self.source[start..self.pos]);
            let val: f64 = full_text
                .parse()
                .unwrap_or_else(|_| text.parse().unwrap_or(0.0));
            return Ok(Token::LegacyOctal(val));
        }

        let digits = build_number_string(&self.source[start..self.pos]);
        let val = if has_non_octal {
            // Non-octal decimal: parse as decimal
            digits.parse::<f64>().unwrap_or(0.0)
        } else {
            // True legacy octal: parse as octal
            #[allow(clippy::cast_precision_loss)]
            {
                u64::from_str_radix(&digits[1..], 8).unwrap_or(0) as f64
            }
        };
        Ok(Token::LegacyOctal(val))
    }

    fn scan_decimal_digits(&mut self) {
        let mut last_was_underscore = false;
        while self.pos < self.source.len() {
            let ch = self.source[self.pos];
            if ch == b'_' {
                if last_was_underscore {
                    break; // Double underscore: will be caught by trailing separator check
                }
                last_was_underscore = true;
                self.pos += 1;
                self.col += 1;
            } else if ch.is_ascii_digit() {
                last_was_underscore = false;
                self.pos += 1;
                self.col += 1;
            } else {
                break;
            }
        }
    }

    /// Parse a leading-dot float literal such as `.5` or `.123e4`.
    ///
    /// Called from `scan_dot` after the dot has already been consumed and the
    /// next character is known to be a digit.
    fn scan_leading_dot_number(&mut self) -> Result<Token, LexError> {
        let start_col = self.col;
        // The dot was already consumed; collect fractional digits.
        let mut text = String::from("0.");
        while self.pos < self.source.len()
            && (self.source[self.pos].is_ascii_digit() || self.source[self.pos] == b'_')
        {
            if self.source[self.pos] != b'_' {
                text.push(self.source[self.pos] as char);
            }
            self.pos += 1;
            self.col += 1;
        }

        // Exponent part
        if self.pos < self.source.len()
            && (self.source[self.pos] == b'e' || self.source[self.pos] == b'E')
        {
            text.push('e');
            self.pos += 1;
            self.col += 1;
            if self.pos < self.source.len()
                && (self.source[self.pos] == b'+' || self.source[self.pos] == b'-')
            {
                text.push(self.source[self.pos] as char);
                self.pos += 1;
                self.col += 1;
            }
            if self.pos >= self.source.len() || !self.source[self.pos].is_ascii_digit() {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: start_col,
                    message: "expected digit after exponent".into(),
                });
            }
            while self.pos < self.source.len() && self.source[self.pos].is_ascii_digit() {
                text.push(self.source[self.pos] as char);
                self.pos += 1;
                self.col += 1;
            }
        }

        let val: f64 = text.parse().map_err(|_| LexError::Syntax {
            line: self.line,
            col: start_col,
            message: format!("invalid number literal: {text}"),
        })?;
        Ok(Token::Number(val))
    }

    // -- String scanning --

    fn scan_string(&mut self, quote: u8) -> Result<Token, LexError> {
        let start_line = self.line;
        let start_col = self.col;
        self.pos += 1; // skip opening quote
        self.col += 1;

        let mut value = String::new();
        self.last_string_had_legacy_escape = false;
        loop {
            if self.pos >= self.source.len() {
                return Err(LexError::Syntax {
                    line: start_line,
                    col: start_col,
                    message: "unterminated string literal".into(),
                });
            }
            let ch = self.source[self.pos];
            if ch == quote {
                self.pos += 1;
                self.col += 1;
                return Ok(Token::String(value));
            }
            if ch == b'\n' || ch == b'\r' {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: self.col,
                    message: "unterminated string literal".into(),
                });
            }
            if ch == b'\\' {
                // Peek for legacy-escape sequences before calling the scanner
                // (which may accept them in sloppy mode). Flag for retroactive
                // strict-mode checking.
                if self.pos + 1 < self.source.len() {
                    let next = self.source[self.pos + 1];
                    if next == b'8' || next == b'9' {
                        self.last_string_had_legacy_escape = true;
                    } else if next == b'0' {
                        // `\0` followed by a digit is a legacy octal escape.
                        if self.pos + 2 < self.source.len()
                            && self.source[self.pos + 2].is_ascii_digit()
                        {
                            self.last_string_had_legacy_escape = true;
                        }
                    } else if (b'1'..=b'7').contains(&next) {
                        self.last_string_had_legacy_escape = true;
                    }
                }
                let esc = self.scan_escape_sequence()?;
                value.push_str(&esc);
            } else if ch >= 0x80 {
                let (c, len) = decode_utf8_char(self.source, self.pos);
                value.push(c);
                self.pos += len;
                self.col += 1;
            } else {
                value.push(ch as char);
                self.pos += 1;
                self.col += 1;
            }
        }
    }

    fn scan_escape_sequence(&mut self) -> Result<String, LexError> {
        self.pos += 1; // skip backslash
        self.col += 1;
        if self.pos >= self.source.len() {
            return Err(LexError::UnexpectedEof);
        }
        let ch = self.source[self.pos];
        self.pos += 1;
        self.col += 1;
        match ch {
            b'n' => Ok("\n".into()),
            b't' => Ok("\t".into()),
            b'r' => Ok("\r".into()),
            b'\\' => Ok("\\".into()),
            b'\'' => Ok("'".into()),
            b'"' => Ok("\"".into()),
            b'0' => {
                // \0 is a null escape, but \0N where N is a digit is a legacy
                // octal escape.
                if self.pos < self.source.len() && self.source[self.pos].is_ascii_digit() {
                    if self.strict_mode {
                        return Err(LexError::Syntax {
                            line: self.line,
                            col: self.col,
                            message: "octal escape sequences are not allowed in strict mode".into(),
                        });
                    }
                    // Legacy octal: parse remaining digits
                    let mut val: u32 = 0;
                    while self.pos < self.source.len()
                        && self.source[self.pos] >= b'0'
                        && self.source[self.pos] <= b'7'
                    {
                        val = val * 8 + u32::from(self.source[self.pos] - b'0');
                        self.pos += 1;
                        self.col += 1;
                    }
                    let mut s = String::new();
                    s.push(char::from_u32(val).unwrap_or('\u{FFFD}'));
                    Ok(s)
                } else {
                    Ok("\0".into())
                }
            }
            b'1'..=b'7' => {
                // Legacy octal escape sequences
                if self.strict_mode {
                    return Err(LexError::Syntax {
                        line: self.line,
                        col: self.col,
                        message: "octal escape sequences are not allowed in strict mode".into(),
                    });
                }
                let mut val = u32::from(ch - b'0');
                // Consume up to 2 more octal digits
                for _ in 0..2 {
                    if self.pos < self.source.len()
                        && self.source[self.pos] >= b'0'
                        && self.source[self.pos] <= b'7'
                    {
                        val = val * 8 + u32::from(self.source[self.pos] - b'0');
                        self.pos += 1;
                        self.col += 1;
                    } else {
                        break;
                    }
                }
                let mut s = String::new();
                s.push(char::from_u32(val).unwrap_or('\u{FFFD}'));
                Ok(s)
            }
            b'8' | b'9' => {
                // Non-octal decimal escapes: forbidden in strict mode
                if self.strict_mode {
                    return Err(LexError::Syntax {
                        line: self.line,
                        col: self.col,
                        message: "\\8 and \\9 escape sequences are not allowed in strict mode"
                            .into(),
                    });
                }
                let mut s = String::new();
                s.push(ch as char);
                Ok(s)
            }
            b'b' => Ok("\u{0008}".into()),
            b'f' => Ok("\u{000C}".into()),
            b'v' => Ok("\u{000B}".into()),
            b'x' => {
                let hi = self.hex_digit()?;
                let lo = self.hex_digit()?;
                let code = (hi << 4) | lo;
                let mut buf = String::new();
                buf.push(code as u8 as char);
                Ok(buf)
            }
            b'u' => self.scan_unicode_escape(),
            b'\n' => {
                self.line += 1;
                self.col = 1;
                Ok(String::new())
            }
            b'\r' => {
                self.line += 1;
                self.col = 1;
                // \r\n counts as one line continuation
                if self.pos < self.source.len() && self.source[self.pos] == b'\n' {
                    self.pos += 1;
                }
                Ok(String::new())
            }
            // Line separator (U+2028) and paragraph separator (U+2029) line
            // continuations are encoded as 3-byte UTF-8 sequences.
            0xE2 if self.pos + 1 < self.source.len()
                && self.source[self.pos] == 0x80
                && (self.source[self.pos + 1] == 0xA8 || self.source[self.pos + 1] == 0xA9) =>
            {
                self.pos += 2;
                self.line += 1;
                self.col = 1;
                Ok(String::new())
            }
            other if other >= 0x80 => {
                // Multi-byte UTF-8 character after `\`: back up one byte and
                // decode the full character.
                self.pos -= 1;
                self.col -= 1;
                let (c, len) = decode_utf8_char(self.source, self.pos);
                self.pos += len;
                self.col += 1;
                let mut s = String::new();
                s.push(c);
                Ok(s)
            }
            other => {
                let mut s = String::new();
                s.push(other as char);
                Ok(s)
            }
        }
    }

    fn scan_unicode_escape(&mut self) -> Result<String, LexError> {
        if self.pos < self.source.len() && self.source[self.pos] == b'{' {
            // \u{HHHHH}
            self.pos += 1;
            self.col += 1;
            let mut code: u32 = 0;
            let mut count = 0;
            while self.pos < self.source.len() && self.source[self.pos] != b'}' {
                let d = self.hex_digit()?;
                code = code * 16 + d;
                count += 1;
                if count > 6 {
                    return Err(LexError::Syntax {
                        line: self.line,
                        col: self.col,
                        message: "unicode escape too long".into(),
                    });
                }
            }
            if self.pos >= self.source.len() {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: self.col,
                    message: "unterminated unicode escape".into(),
                });
            }
            self.pos += 1; // skip }
            self.col += 1;
            let c = char::from_u32(code).ok_or_else(|| LexError::Syntax {
                line: self.line,
                col: self.col,
                message: format!("invalid unicode code point: U+{code:04X}"),
            })?;
            let mut s = String::new();
            s.push(c);
            Ok(s)
        } else {
            // \uHHHH
            let mut code: u32 = 0;
            for _ in 0..4 {
                let d = self.hex_digit()?;
                code = code * 16 + d;
            }
            let c = char::from_u32(code).ok_or_else(|| LexError::Syntax {
                line: self.line,
                col: self.col,
                message: format!("invalid unicode code point: U+{code:04X}"),
            })?;
            let mut s = String::new();
            s.push(c);
            Ok(s)
        }
    }

    fn hex_digit(&mut self) -> Result<u32, LexError> {
        if self.pos >= self.source.len() {
            return Err(LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "expected hex digit".into(),
            });
        }
        let ch = self.source[self.pos];
        let val = match ch {
            b'0'..=b'9' => u32::from(ch - b'0'),
            b'a'..=b'f' => u32::from(ch - b'a') + 10,
            b'A'..=b'F' => u32::from(ch - b'A') + 10,
            _ => {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: self.col,
                    message: format!("expected hex digit, got '{}'", ch as char),
                });
            }
        };
        self.pos += 1;
        self.col += 1;
        Ok(val)
    }

    // -- Template literal scanning --

    /// Scan a template literal starting from the opening backtick.
    /// Produces `TemplateNoSub` or `TemplateHead` depending on whether
    /// `${` is encountered before the closing backtick.
    fn scan_template(&mut self) -> Result<Token, LexError> {
        self.pos += 1; // skip backtick
        self.col += 1;
        self.scan_template_body(true)
    }

    /// Resume scanning a template literal after a `}` that closes an
    /// expression. Produces `TemplateMiddle` or `TemplateTail`.
    ///
    /// The caller must ensure that `self.pos` is positioned right after the
    /// closing `}` of the template expression.
    pub fn scan_template_continuation(&mut self) -> Result<Token, LexError> {
        // pos should be right after the } already
        self.scan_template_body(false)
    }

    /// Core template scanning. `is_head` is true when we started from a
    /// backtick (head or no-sub), false when resuming after `}` (middle or
    /// tail).
    fn scan_template_body(&mut self, is_head: bool) -> Result<Token, LexError> {
        let start_line = self.line;
        let start_col = self.col;
        let mut cooked = String::new();
        let mut raw = String::new();
        let mut cooked_valid = true;

        loop {
            if self.pos >= self.source.len() {
                return Err(LexError::Syntax {
                    line: start_line,
                    col: start_col,
                    message: "unterminated template literal".into(),
                });
            }
            let ch = self.source[self.pos];
            match ch {
                b'`' => {
                    // End of template
                    self.pos += 1;
                    self.col += 1;
                    return Ok(if is_head {
                        Token::TemplateNoSub {
                            cooked: if cooked_valid { Some(cooked) } else { None },
                            raw,
                        }
                    } else {
                        Token::TemplateTail {
                            cooked: if cooked_valid { Some(cooked) } else { None },
                            raw,
                        }
                    });
                }
                b'$' if self.pos + 1 < self.source.len() && self.source[self.pos + 1] == b'{' => {
                    // Start of expression
                    self.pos += 2; // skip ${
                    self.col += 2;
                    return Ok(if is_head {
                        Token::TemplateHead {
                            cooked: if cooked_valid { Some(cooked) } else { None },
                            raw,
                        }
                    } else {
                        Token::TemplateMiddle {
                            cooked: if cooked_valid { Some(cooked) } else { None },
                            raw,
                        }
                    });
                }
                b'\\' => {
                    // Capture the raw escape text
                    let esc_start = self.pos;
                    match self.scan_escape_sequence_for_template() {
                        Ok(esc) => {
                            // Raw: the literal source bytes for the escape
                            let esc_end = self.pos;
                            let raw_slice = &self.source[esc_start..esc_end];
                            let raw_str = String::from_utf8_lossy(raw_slice);
                            raw.push_str(&raw_str);
                            cooked.push_str(&esc);
                        }
                        Err(_) => {
                            // Invalid escape in template: cooked becomes
                            // undefined (per tagged template literal revision,
                            // ES2018). We still consume the raw text.
                            cooked_valid = false;
                            // The escape scanner may have advanced pos partially;
                            // capture whatever was consumed as raw text.
                            let esc_end = self.pos;
                            let raw_slice = &self.source[esc_start..esc_end];
                            let raw_str = String::from_utf8_lossy(raw_slice);
                            raw.push_str(&raw_str);
                        }
                    }
                }
                b'\r' => {
                    // Normalize \r and \r\n to \n
                    self.pos += 1;
                    self.line += 1;
                    self.col = 1;
                    if self.pos < self.source.len() && self.source[self.pos] == b'\n' {
                        self.pos += 1;
                    }
                    raw.push('\n');
                    cooked.push('\n');
                }
                b'\n' => {
                    raw.push('\n');
                    cooked.push('\n');
                    self.pos += 1;
                    self.line += 1;
                    self.col = 1;
                }
                _ if ch >= 0x80 => {
                    let (c, len) = decode_utf8_char(self.source, self.pos);
                    raw.push(c);
                    cooked.push(c);
                    self.pos += len;
                    self.col += 1;
                }
                _ => {
                    raw.push(ch as char);
                    cooked.push(ch as char);
                    self.pos += 1;
                    self.col += 1;
                }
            }
        }
    }

    /// Scan an escape sequence inside a template literal.
    /// Unlike `scan_escape_sequence`, this returns an error on invalid
    /// escapes rather than failing the whole parse (for tagged template
    /// literal revision support).
    fn scan_escape_sequence_for_template(&mut self) -> Result<String, LexError> {
        let save_line = self.line;
        let save_col = self.col;

        self.pos += 1; // skip backslash
        self.col += 1;

        if self.pos >= self.source.len() {
            return Err(LexError::UnexpectedEof);
        }

        let ch = self.source[self.pos];
        self.pos += 1;
        self.col += 1;

        match ch {
            b'n' => Ok("\n".into()),
            b't' => Ok("\t".into()),
            b'r' => Ok("\r".into()),
            b'\\' => Ok("\\".into()),
            b'\'' => Ok("'".into()),
            b'"' => Ok("\"".into()),
            b'`' => Ok("`".into()),
            b'$' => Ok("$".into()),
            b'b' => Ok("\u{0008}".into()),
            b'f' => Ok("\u{000C}".into()),
            b'v' => Ok("\u{000B}".into()),
            b'0' => {
                // \0 is null, but \0N (digit) is legacy octal — illegal in templates
                if self.pos < self.source.len() && self.source[self.pos].is_ascii_digit() {
                    // Restore position to cover the whole raw escape
                    // but mark it as invalid
                    while self.pos < self.source.len()
                        && self.source[self.pos] >= b'0'
                        && self.source[self.pos] <= b'9'
                    {
                        self.pos += 1;
                        self.col += 1;
                    }
                    Err(LexError::Syntax {
                        line: save_line,
                        col: save_col,
                        message: "octal escape sequences are not allowed in template literals"
                            .into(),
                    })
                } else {
                    Ok("\0".into())
                }
            }
            b'1'..=b'9' => {
                // Legacy octal / \8 \9 — not allowed in templates
                // Consume remaining digits for raw capture
                while self.pos < self.source.len()
                    && self.source[self.pos] >= b'0'
                    && self.source[self.pos] <= b'9'
                {
                    self.pos += 1;
                    self.col += 1;
                }
                Err(LexError::Syntax {
                    line: save_line,
                    col: save_col,
                    message: "octal escape sequences are not allowed in template literals".into(),
                })
            }
            b'x' => {
                // Must have exactly 2 hex digits
                let hi = self.hex_digit_or_err()?;
                let lo = self.hex_digit_or_err()?;
                let code = (hi << 4) | lo;
                let mut buf = String::new();
                buf.push(code as u8 as char);
                Ok(buf)
            }
            b'u' => self.scan_unicode_escape(),
            b'\n' => {
                self.line += 1;
                self.col = 1;
                Ok(String::new())
            }
            b'\r' => {
                self.line += 1;
                self.col = 1;
                if self.pos < self.source.len() && self.source[self.pos] == b'\n' {
                    self.pos += 1;
                }
                Ok(String::new())
            }
            // Line separator / paragraph separator
            0xE2 if self.pos + 1 < self.source.len()
                && self.source[self.pos] == 0x80
                && (self.source[self.pos + 1] == 0xA8 || self.source[self.pos + 1] == 0xA9) =>
            {
                self.pos += 2;
                self.line += 1;
                self.col = 1;
                Ok(String::new())
            }
            _ if ch >= 0x80 => {
                // Non-ASCII character after backslash — the escape is the
                // character itself in a template context.
                // Back up one byte (we already consumed it) and decode the
                // full UTF-8 codepoint.
                self.pos -= 1;
                self.col -= 1;
                let (c, len) = decode_utf8_char(self.source, self.pos);
                self.pos += len;
                self.col += 1;
                let mut s = String::new();
                s.push(c);
                Ok(s)
            }
            _ => {
                // Identity escape (any other character)
                let mut s = String::new();
                s.push(ch as char);
                Ok(s)
            }
        }
    }

    /// Try to read a hex digit; return an error on failure (does not panic).
    fn hex_digit_or_err(&mut self) -> Result<u32, LexError> {
        if self.pos >= self.source.len() {
            return Err(LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "expected hex digit".into(),
            });
        }
        let ch = self.source[self.pos];
        let val = match ch {
            b'0'..=b'9' => u32::from(ch - b'0'),
            b'a'..=b'f' => u32::from(ch - b'a') + 10,
            b'A'..=b'F' => u32::from(ch - b'A') + 10,
            _ => {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: self.col,
                    message: "expected hex digit".into(),
                });
            }
        };
        self.pos += 1;
        self.col += 1;
        Ok(val)
    }

    // -- Identifier scanning --

    fn scan_identifier(&mut self) -> Result<Token, LexError> {
        let mut decoded = String::new();
        let mut has_escape = false;

        // Consume first character (may be a Unicode escape)
        if self.source[self.pos] == b'\\' {
            let ch = self.scan_unicode_escape_in_ident()?;
            // The decoded character must be a valid ID_Start character per spec.
            if !ch.is_ascii_alphanumeric()
                && ch != '_'
                && ch != '$'
                && !rjs_unicode::is_id_start(ch)
            {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: self.col,
                    message: format!(
                        "unicode escape \\u{:04X} is not a valid identifier start character",
                        ch as u32
                    ),
                });
            }
            decoded.push(ch);
            has_escape = true;
        } else if self.source[self.pos] >= 0x80 {
            let (c, len) = decode_utf8_char(self.source, self.pos);
            decoded.push(c);
            self.pos += len;
            self.col += 1;
        } else {
            decoded.push(self.source[self.pos] as char);
            self.pos += 1;
            self.col += 1;
        }

        // Consume continuation characters
        while self.pos < self.source.len() {
            let ch = self.source[self.pos];
            if ch == b'\\' && self.pos + 1 < self.source.len() && self.source[self.pos + 1] == b'u'
            {
                let c = self.scan_unicode_escape_in_ident()?;
                // The decoded character must be a valid ID_Continue character per spec.
                if !c.is_ascii_alphanumeric()
                    && c != '_'
                    && c != '$'
                    && !rjs_unicode::is_id_continue(c)
                {
                    return Err(LexError::Syntax {
                        line: self.line,
                        col: self.col,
                        message: format!(
                            "unicode escape \\u{:04X} is not a valid identifier character",
                            c as u32
                        ),
                    });
                }
                decoded.push(c);
                has_escape = true;
            } else if ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'$' {
                decoded.push(ch as char);
                self.pos += 1;
                self.col += 1;
            } else if ch >= 0x80 && is_utf8_id_continue(self.source, self.pos) {
                let (c, len) = decode_utf8_char(self.source, self.pos);
                decoded.push(c);
                self.pos += len;
                self.col += 1;
            } else {
                break;
            }
        }

        // When there are no escapes, check for keywords
        if !has_escape && let Some(kw) = lookup_keyword(&decoded) {
            self.last_ident_had_escape = false;
            return Ok(kw);
        }
        self.last_ident_had_escape = has_escape;
        // Literal keywords (`true`, `false`, `null`) spelled with unicode
        // escapes are SyntaxErrors per spec. Other reserved words with escapes
        // are valid as property names but not as binding identifiers or
        // identifier references — emit `EscapedReserved` so the parser can
        // distinguish them.
        if has_escape {
            match decoded.as_str() {
                "true" | "false" | "null" => {
                    return Err(LexError::Syntax {
                        line: self.line,
                        col: self.col,
                        message: format!(
                            "keyword '{decoded}' cannot contain unicode escape sequences"
                        ),
                    });
                }
                _ => {}
            }
            if is_reserved_word(&decoded) || is_strict_mode_reserved_word(&decoded) {
                return Ok(Token::EscapedReserved(decoded));
            }
        }
        Ok(Token::Ident(decoded))
    }

    /// Decode a `\uHHHH` or `\u{H...}` escape sequence within an identifier.
    /// The lexer position must be at the `\` character.
    fn scan_unicode_escape_in_ident(&mut self) -> Result<char, LexError> {
        // Skip '\'
        self.pos += 1;
        self.col += 1;
        // Skip 'u'
        if self.pos >= self.source.len() || self.source[self.pos] != b'u' {
            return Err(LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "expected 'u' after '\\' in identifier".into(),
            });
        }
        self.pos += 1;
        self.col += 1;

        if self.pos < self.source.len() && self.source[self.pos] == b'{' {
            // \u{H...} form
            self.pos += 1;
            self.col += 1;
            let start = self.pos;
            while self.pos < self.source.len() && self.source[self.pos] != b'}' {
                self.pos += 1;
                self.col += 1;
            }
            if self.pos >= self.source.len() {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: self.col,
                    message: "unterminated unicode escape".into(),
                });
            }
            let hex_str = std::str::from_utf8(&self.source[start..self.pos]).map_err(|_| {
                LexError::Syntax {
                    line: self.line,
                    col: self.col,
                    message: "invalid unicode escape".into(),
                }
            })?;
            self.pos += 1; // skip '}'
            self.col += 1;
            let code_point = u32::from_str_radix(hex_str, 16).map_err(|_| LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "invalid unicode escape".into(),
            })?;
            char::from_u32(code_point).ok_or_else(|| LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "invalid unicode code point".into(),
            })
        } else {
            // \uHHHH form: exactly 4 hex digits
            if self.pos + 4 > self.source.len() {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: self.col,
                    message: "expected 4 hex digits in unicode escape".into(),
                });
            }
            let hex_str =
                std::str::from_utf8(&self.source[self.pos..self.pos + 4]).map_err(|_| {
                    LexError::Syntax {
                        line: self.line,
                        col: self.col,
                        message: "invalid unicode escape".into(),
                    }
                })?;
            let code_point = u32::from_str_radix(hex_str, 16).map_err(|_| LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "invalid hex digits in unicode escape".into(),
            })?;
            self.pos += 4;
            self.col += 4;
            char::from_u32(code_point).ok_or_else(|| LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "invalid unicode code point".into(),
            })
        }
    }

    fn scan_private_name(&mut self) -> Result<Token, LexError> {
        self.pos += 1; // skip #
        self.col += 1;
        if self.pos >= self.source.len() {
            return Err(LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "expected identifier after #".into(),
            });
        }
        let ch = self.source[self.pos];

        // Handle Unicode escape sequences after #: #\u0078 or #\u{78}
        if ch == b'\\' && self.pos + 1 < self.source.len() && self.source[self.pos + 1] == b'u' {
            let mut decoded = String::new();
            let c = self.scan_unicode_escape_in_ident()?;
            decoded.push(c);
            // Continue scanning identifier characters
            while self.pos < self.source.len() {
                let b = self.source[self.pos];
                if b == b'\\'
                    && self.pos + 1 < self.source.len()
                    && self.source[self.pos + 1] == b'u'
                {
                    let c = self.scan_unicode_escape_in_ident()?;
                    decoded.push(c);
                } else if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' {
                    decoded.push(b as char);
                    self.pos += 1;
                    self.col += 1;
                } else if b >= 0x80 && is_utf8_id_continue(self.source, self.pos) {
                    let (c, len) = decode_utf8_char(self.source, self.pos);
                    decoded.push(c);
                    self.pos += len;
                    self.col += 1;
                } else {
                    break;
                }
            }
            return Ok(Token::PrivateName(decoded));
        }

        // Handle multi-byte Unicode identifier starts
        if ch >= 0x80 && is_utf8_id_start(self.source, self.pos) {
            let mut decoded = String::new();
            let (c, len) = decode_utf8_char(self.source, self.pos);
            decoded.push(c);
            self.pos += len;
            self.col += 1;
            while self.pos < self.source.len() {
                let b = self.source[self.pos];
                if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' {
                    decoded.push(b as char);
                    self.pos += 1;
                    self.col += 1;
                } else if b >= 0x80 && is_utf8_id_continue(self.source, self.pos) {
                    let (c, len) = decode_utf8_char(self.source, self.pos);
                    decoded.push(c);
                    self.pos += len;
                    self.col += 1;
                } else {
                    break;
                }
            }
            return Ok(Token::PrivateName(decoded));
        }

        if !ch.is_ascii_alphabetic() && ch != b'_' && ch != b'$' {
            return Err(LexError::Syntax {
                line: self.line,
                col: self.col,
                message: "expected identifier after #".into(),
            });
        }
        // Accumulate characters including `\u` escapes so names like
        // `#ZW_\u200C_NJ_` are decoded as a single private identifier.
        let mut decoded = String::new();
        while self.pos < self.source.len() {
            let c = self.source[self.pos];
            if c == b'\\' && self.pos + 1 < self.source.len() && self.source[self.pos + 1] == b'u' {
                let escaped = self.scan_unicode_escape_in_ident()?;
                decoded.push(escaped);
            } else if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' {
                decoded.push(c as char);
                self.pos += 1;
                self.col += 1;
            } else if c >= 0x80 && is_utf8_id_continue(self.source, self.pos) {
                let (ch, len) = decode_utf8_char(self.source, self.pos);
                decoded.push(ch);
                self.pos += len;
                self.col += 1;
            } else {
                break;
            }
        }
        Ok(Token::PrivateName(decoded))
    }

    // -- Punctuation and operator scanning --

    fn scan_punctuation(&mut self) -> Result<Token, LexError> {
        let ch = self.source[self.pos];
        self.pos += 1;
        self.col += 1;

        match ch {
            b'(' => Ok(Token::LParen),
            b')' => Ok(Token::RParen),
            b'[' => Ok(Token::LBracket),
            b']' => Ok(Token::RBracket),
            b'{' => Ok(Token::LBrace),
            b'}' => Ok(Token::RBrace),
            b',' => Ok(Token::Comma),
            b';' => Ok(Token::Semicolon),
            b':' => Ok(Token::Colon),
            b'~' => Ok(Token::Tilde),
            b'.' => self.scan_dot(),
            b'+' => self.scan_plus(),
            b'-' => self.scan_minus(),
            b'*' => self.scan_star(),
            b'/' => self.scan_slash(),
            b'%' => self.scan_percent(),
            b'=' => self.scan_equals(),
            b'!' => self.scan_bang(),
            b'<' => self.scan_lt(),
            b'>' => self.scan_gt(),
            b'&' => self.scan_amp(),
            b'|' => self.scan_pipe(),
            b'^' => self.scan_caret(),
            b'?' => self.scan_question(),
            _ if ch >= 0x80 => {
                // Multi-byte UTF-8: decode the full character for the error message.
                // Back up one byte since we already consumed one.
                self.pos -= 1;
                self.col -= 1;
                let (decoded, len) = decode_utf8_char(self.source, self.pos);
                self.pos += len;
                self.col += 1;
                Err(LexError::Syntax {
                    line: self.line,
                    col: self.col - 1,
                    message: format!("unexpected character: '{decoded}'"),
                })
            }
            _ => Err(LexError::Syntax {
                line: self.line,
                col: self.col - 1,
                message: format!("unexpected character: '{}'", ch as char),
            }),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.source.get(self.pos).copied()
    }

    fn eat_char(&mut self, expected: u8) -> bool {
        if self.peek() == Some(expected) {
            self.pos += 1;
            self.col += 1;
            true
        } else {
            false
        }
    }

    fn scan_dot(&mut self) -> Result<Token, LexError> {
        if self.peek() == Some(b'.') && self.source.get(self.pos + 1) == Some(&b'.') {
            self.pos += 2;
            self.col += 2;
            Ok(Token::DotDotDot)
        } else if self.peek().is_some_and(|c| c.is_ascii_digit()) {
            // Leading-dot float literal like `.5` or `.123e4`.
            // The dot has already been consumed by scan_punctuation, so we
            // back up and let scan_number_after_dot handle the fractional part.
            self.scan_leading_dot_number()
        } else {
            Ok(Token::Dot)
        }
    }

    fn scan_plus(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'+') {
            Ok(Token::PlusPlus)
        } else if self.eat_char(b'=') {
            Ok(Token::PlusEq)
        } else {
            Ok(Token::Plus)
        }
    }

    fn scan_minus(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'-') {
            Ok(Token::MinusMinus)
        } else if self.eat_char(b'=') {
            Ok(Token::MinusEq)
        } else if self.eat_char(b'>') {
            // HTML comment close --> (treated as line comment in non-module)
            Ok(Token::Arrow) // We treat => as Arrow; --> is rare
        } else {
            Ok(Token::Minus)
        }
    }

    fn scan_star(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'*') {
            if self.eat_char(b'=') {
                Ok(Token::StarStarEq)
            } else {
                Ok(Token::StarStar)
            }
        } else if self.eat_char(b'=') {
            Ok(Token::StarEq)
        } else {
            Ok(Token::Star)
        }
    }

    fn scan_slash(&mut self) -> Result<Token, LexError> {
        // Note: // and /* are handled in skip_whitespace_and_comments.
        // When we get here, it's a division operator or /=.
        if self.eat_char(b'=') {
            Ok(Token::SlashEq)
        } else {
            Ok(Token::Slash)
        }
    }

    /// Re-scan a regular expression literal after the opening `/` has been
    /// consumed (by `scan_punctuation`). Called by the parser when context
    /// indicates `/` starts a regex rather than division.
    ///
    /// For `Token::SlashEq` the `=` was also consumed, so it becomes the first
    /// character of the pattern. Pass `starts_with_eq = true` in that case.
    ///
    /// # Errors
    ///
    /// Returns `LexError` for unterminated regex literals or invalid flags.
    pub fn scan_regex_literal(&mut self, starts_with_eq: bool) -> Result<Token, LexError> {
        let mut pattern = String::new();
        if starts_with_eq {
            pattern.push('=');
        }

        let mut in_char_class = false;

        loop {
            if self.pos >= self.source.len() {
                return Err(LexError::Syntax {
                    line: self.line,
                    col: self.col,
                    message: "unterminated regular expression literal".into(),
                });
            }
            let ch = self.source[self.pos];
            match ch {
                b'/' if !in_char_class => {
                    // End of pattern.
                    self.pos += 1;
                    self.col += 1;
                    break;
                }
                b'[' => {
                    in_char_class = true;
                    pattern.push('[');
                    self.pos += 1;
                    self.col += 1;
                }
                b']' => {
                    in_char_class = false;
                    pattern.push(']');
                    self.pos += 1;
                    self.col += 1;
                }
                b'\\' => {
                    // Escape sequence: consume backslash and next char.
                    pattern.push('\\');
                    self.pos += 1;
                    self.col += 1;
                    if self.pos >= self.source.len() {
                        return Err(LexError::Syntax {
                            line: self.line,
                            col: self.col,
                            message: "unterminated regular expression literal".into(),
                        });
                    }
                    let next = self.source[self.pos];
                    if next == b'\n' || next == b'\r' {
                        return Err(LexError::Syntax {
                            line: self.line,
                            col: self.col,
                            message: "unterminated regular expression literal".into(),
                        });
                    }
                    // Handle multi-byte UTF-8 in the escaped char.
                    if next < 0x80 {
                        pattern.push(next as char);
                        self.pos += 1;
                        self.col += 1;
                    } else {
                        let rest = &self.source[self.pos..];
                        if let Ok(s) = std::str::from_utf8(rest)
                            && let Some(c) = s.chars().next()
                        {
                            let len = c.len_utf8();
                            pattern.push(c);
                            self.pos += len;
                            self.col += 1;
                        }
                    }
                }
                b'\n' | b'\r' => {
                    // Line terminators not allowed in regex literal.
                    return Err(LexError::Syntax {
                        line: self.line,
                        col: self.col,
                        message: "unterminated regular expression literal".into(),
                    });
                }
                _ if ch < 0x80 => {
                    pattern.push(ch as char);
                    self.pos += 1;
                    self.col += 1;
                }
                _ => {
                    // Multi-byte UTF-8 character.
                    let rest = &self.source[self.pos..];
                    if let Ok(s) = std::str::from_utf8(rest) {
                        if let Some(c) = s.chars().next() {
                            let len = c.len_utf8();
                            pattern.push(c);
                            self.pos += len;
                            self.col += 1;
                        }
                    } else {
                        self.pos += 1;
                        self.col += 1;
                    }
                }
            }
        }

        // Scan flags (identifier chars immediately after closing `/`).
        let mut flags = String::new();
        while self.pos < self.source.len() {
            let ch = self.source[self.pos];
            if ch.is_ascii_alphabetic() || ch == b'$' || ch == b'_' {
                flags.push(ch as char);
                self.pos += 1;
                self.col += 1;
            } else {
                break;
            }
        }

        Ok(Token::RegExp { pattern, flags })
    }

    fn scan_percent(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'=') {
            Ok(Token::PercentEq)
        } else {
            Ok(Token::Percent)
        }
    }

    fn scan_equals(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'=') {
            if self.eat_char(b'=') {
                Ok(Token::EqEqEq)
            } else {
                Ok(Token::EqEq)
            }
        } else if self.eat_char(b'>') {
            Ok(Token::Arrow)
        } else {
            Ok(Token::Eq)
        }
    }

    fn scan_bang(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'=') {
            if self.eat_char(b'=') {
                Ok(Token::BangEqEq)
            } else {
                Ok(Token::BangEq)
            }
        } else {
            Ok(Token::Bang)
        }
    }

    fn scan_lt(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'<') {
            if self.eat_char(b'=') {
                Ok(Token::LtLtEq)
            } else {
                Ok(Token::LtLt)
            }
        } else if self.eat_char(b'=') {
            Ok(Token::LtEq)
        } else {
            Ok(Token::Lt)
        }
    }

    fn scan_gt(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'>') {
            if self.eat_char(b'>') {
                if self.eat_char(b'=') {
                    Ok(Token::GtGtGtEq)
                } else {
                    Ok(Token::GtGtGt)
                }
            } else if self.eat_char(b'=') {
                Ok(Token::GtGtEq)
            } else {
                Ok(Token::GtGt)
            }
        } else if self.eat_char(b'=') {
            Ok(Token::GtEq)
        } else {
            Ok(Token::Gt)
        }
    }

    fn scan_amp(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'&') {
            if self.eat_char(b'=') {
                Ok(Token::AmpAmpEq)
            } else {
                Ok(Token::AmpAmp)
            }
        } else if self.eat_char(b'=') {
            Ok(Token::AmpEq)
        } else {
            Ok(Token::Amp)
        }
    }

    fn scan_pipe(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'|') {
            if self.eat_char(b'=') {
                Ok(Token::PipePipeEq)
            } else {
                Ok(Token::PipePipe)
            }
        } else if self.eat_char(b'=') {
            Ok(Token::PipeEq)
        } else {
            Ok(Token::Pipe)
        }
    }

    fn scan_caret(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'=') {
            Ok(Token::CaretEq)
        } else {
            Ok(Token::Caret)
        }
    }

    fn scan_question(&mut self) -> Result<Token, LexError> {
        if self.eat_char(b'?') {
            if self.eat_char(b'=') {
                Ok(Token::QuestionQuestionEq)
            } else {
                Ok(Token::QuestionQuestion)
            }
        } else if self.eat_char(b'.') {
            // ?. but not ?.digits (that would be ? followed by a number)
            if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                // Oops, put the dot back; this is ? then .N
                self.pos -= 1;
                self.col -= 1;
                Ok(Token::Question)
            } else {
                Ok(Token::QuestionDot)
            }
        } else {
            Ok(Token::Question)
        }
    }
}

// -- Utility functions --

/// Decode one UTF-8 character from the given byte slice at `pos`.
fn decode_utf8_char(bytes: &[u8], pos: usize) -> (char, usize) {
    let b0 = bytes[pos];
    if b0 < 0x80 {
        return (b0 as char, 1);
    }
    let (len, mask) = if b0 & 0xE0 == 0xC0 {
        (2, 0x1F)
    } else if b0 & 0xF0 == 0xE0 {
        (3, 0x0F)
    } else {
        (4, 0x07)
    };
    let mut code = u32::from(b0) & mask;
    for i in 1..len {
        if pos + i < bytes.len() {
            code = (code << 6) | (u32::from(bytes[pos + i]) & 0x3F);
        }
    }
    let c = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
    (c, len)
}

/// Build a number string from source bytes, stripping underscores.
fn build_number_string(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len());
    for &b in bytes {
        if b != b'_' {
            s.push(b as char);
        }
    }
    s
}

/// Check if the byte at `pos` is a Unicode `ID_Start` character.
///
/// Delegates to `rjs_unicode::is_id_start` which implements the full
/// Unicode `ID_Start` property (including `Other_ID_Start` grandfathered
/// symbols like `℘` and `℮`).
fn is_utf8_id_start(bytes: &[u8], pos: usize) -> bool {
    let (c, _) = decode_utf8_char(bytes, pos);
    rjs_unicode::is_id_start(c)
}

/// Check if the byte at `pos` is a Unicode `ID_Continue` character.
///
/// Delegates to `rjs_unicode::is_id_continue` which implements the full
/// `ID_Continue` property plus ZWNJ/ZWJ as required by ES2024.
fn is_utf8_id_continue(bytes: &[u8], pos: usize) -> bool {
    let (c, _) = decode_utf8_char(bytes, pos);
    rjs_unicode::is_id_continue(c)
}

#[cfg(test)]
#[allow(clippy::approx_constant)]
mod tests {
    use super::*;

    /// Helper: collect all tokens from source into a vec.
    fn tokenize(src: &str) -> Result<Vec<Token>, LexError> {
        let mut lexer = Lexer::new(src.as_bytes());
        let mut tokens = Vec::new();
        loop {
            let tok = lexer.next_token()?;
            if tok == Token::Eof {
                break;
            }
            tokens.push(tok);
        }
        Ok(tokens)
    }

    #[test]
    fn test_should_tokenize_empty_input() {
        let tokens = tokenize("").unwrap();
        assert!(tokens.is_empty());
    }

    #[test]
    fn test_should_tokenize_keywords() {
        let tokens = tokenize("let const var if else while for").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Let,
                Token::Const,
                Token::Var,
                Token::If,
                Token::Else,
                Token::While,
                Token::For
            ]
        );
    }

    #[test]
    fn test_should_tokenize_identifiers() {
        let tokens = tokenize("foo _bar $baz a123").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Ident("foo".into()),
                Token::Ident("_bar".into()),
                Token::Ident("$baz".into()),
                Token::Ident("a123".into()),
            ]
        );
    }

    #[test]
    fn test_should_tokenize_integer_literals() {
        let tokens = tokenize("0 42 1_000").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Number(0.0),
                Token::Number(42.0),
                Token::Number(1000.0)
            ]
        );
    }

    #[test]
    fn test_should_tokenize_float_literals() {
        let tokens = tokenize("3.14 1e10 2.5e-3").unwrap();
        assert_eq!(tokens.len(), 3);
        match &tokens[0] {
            Token::Number(n) => assert!((*n - 3.14_f64).abs() < f64::EPSILON),
            other => panic!("expected Number, got {other:?}"),
        }
        assert_eq!(tokens[1], Token::Number(1e10));
        assert_eq!(tokens[2], Token::Number(2.5e-3));
    }

    #[test]
    fn test_should_tokenize_hex_octal_binary() {
        let tokens = tokenize("0xFF 0o77 0b1010").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Number(255.0),
                Token::Number(63.0),
                Token::Number(10.0)
            ]
        );
    }

    #[test]
    fn test_should_tokenize_bigint() {
        let tokens = tokenize("42n 0xFFn").unwrap();
        assert_eq!(
            tokens,
            vec![Token::BigInt("42".into()), Token::BigInt("0xFF".into())]
        );
    }

    #[test]
    fn test_should_tokenize_string_literals() {
        let tokens = tokenize(r#""hello" 'world'"#).unwrap();
        assert_eq!(
            tokens,
            vec![Token::String("hello".into()), Token::String("world".into())]
        );
    }

    #[test]
    fn test_should_tokenize_string_escape_sequences() {
        let tokens = tokenize(r#""\n\t\r\\\"" '\x41' '\u0042' '\u{1F600}'"#).unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::String("\n\t\r\\\"".into()),
                Token::String("A".into()),
                Token::String("B".into()),
                Token::String("\u{1F600}".into()),
            ]
        );
    }

    #[test]
    fn test_should_tokenize_template_literal_simple() {
        let tokens = tokenize("`hello world`").unwrap();
        assert_eq!(
            tokens,
            vec![Token::TemplateNoSub {
                cooked: Some("hello world".into()),
                raw: "hello world".into(),
            }]
        );
    }

    #[test]
    fn test_should_tokenize_template_head() {
        // When the lexer encounters `a${, it produces TemplateHead and stops
        // before the expression. The expression tokens and continuation are
        // handled by the parser calling scan_template_continuation.
        let mut lexer = Lexer::new(b"`a${x}b`");
        let head = lexer.next_token().unwrap();
        assert_eq!(
            head,
            Token::TemplateHead {
                cooked: Some("a".into()),
                raw: "a".into(),
            }
        );
        // Next token should be the identifier inside the expression
        let ident = lexer.next_token().unwrap();
        assert_eq!(ident, Token::Ident("x".into()));
        // After parsing the expression, the parser would call
        // scan_template_continuation after consuming the `}`
        // For now just verify the head works.
    }

    #[test]
    fn test_should_tokenize_operators() {
        let tokens = tokenize("+ - * / % ** ++ --").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Plus,
                Token::Minus,
                Token::Star,
                Token::Slash,
                Token::Percent,
                Token::StarStar,
                Token::PlusPlus,
                Token::MinusMinus,
            ]
        );
    }

    #[test]
    fn test_should_tokenize_comparison_operators() {
        let tokens = tokenize("== != === !== < > <= >=").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::EqEq,
                Token::BangEq,
                Token::EqEqEq,
                Token::BangEqEq,
                Token::Lt,
                Token::Gt,
                Token::LtEq,
                Token::GtEq,
            ]
        );
    }

    #[test]
    fn test_should_tokenize_logical_operators() {
        let tokens = tokenize("&& || ?? ! ?. ??=").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::AmpAmp,
                Token::PipePipe,
                Token::QuestionQuestion,
                Token::Bang,
                Token::QuestionDot,
                Token::QuestionQuestionEq,
            ]
        );
    }

    #[test]
    fn test_should_tokenize_assignment_operators() {
        let tokens = tokenize("= += -= *= /= %= **= &&= ||=").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Eq,
                Token::PlusEq,
                Token::MinusEq,
                Token::StarEq,
                Token::SlashEq,
                Token::PercentEq,
                Token::StarStarEq,
                Token::AmpAmpEq,
                Token::PipePipeEq,
            ]
        );
    }

    #[test]
    fn test_should_tokenize_bitwise_operators() {
        let tokens = tokenize("& | ^ ~ << >> >>> <<= >>= >>>=").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Amp,
                Token::Pipe,
                Token::Caret,
                Token::Tilde,
                Token::LtLt,
                Token::GtGt,
                Token::GtGtGt,
                Token::LtLtEq,
                Token::GtGtEq,
                Token::GtGtGtEq,
            ]
        );
    }

    #[test]
    fn test_should_tokenize_punctuation() {
        let tokens = tokenize("( ) [ ] { } . ... , ; : =>").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::LParen,
                Token::RParen,
                Token::LBracket,
                Token::RBracket,
                Token::LBrace,
                Token::RBrace,
                Token::Dot,
                Token::DotDotDot,
                Token::Comma,
                Token::Semicolon,
                Token::Colon,
                Token::Arrow,
            ]
        );
    }

    #[test]
    fn test_should_skip_line_comments() {
        let tokens = tokenize("a // comment\nb").unwrap();
        assert_eq!(
            tokens,
            vec![Token::Ident("a".into()), Token::Ident("b".into())]
        );
    }

    #[test]
    fn test_should_skip_block_comments() {
        let tokens = tokenize("a /* block */ b").unwrap();
        assert_eq!(
            tokens,
            vec![Token::Ident("a".into()), Token::Ident("b".into())]
        );
    }

    #[test]
    fn test_should_error_on_unterminated_block_comment() {
        let result = tokenize("/* unterminated");
        assert!(result.is_err());
    }

    #[test]
    fn test_should_error_on_unterminated_string() {
        let result = tokenize("\"unterminated");
        assert!(result.is_err());
    }

    #[test]
    fn test_should_track_line_and_column() {
        let mut lexer = Lexer::new(b"a\nb\nc");
        assert_eq!(lexer.line(), 1);

        lexer.next_token().unwrap(); // a
        assert_eq!(lexer.line(), 1);

        lexer.next_token().unwrap(); // b
        assert_eq!(lexer.line(), 2);

        lexer.next_token().unwrap(); // c
        assert_eq!(lexer.line(), 3);
    }

    #[test]
    fn test_should_detect_newline_for_asi() {
        let mut lexer = Lexer::new(b"a\nb");
        lexer.next_token().unwrap(); // a
        assert!(!lexer.had_newline());

        lexer.next_token().unwrap(); // b
        assert!(lexer.had_newline());
    }

    #[test]
    fn test_should_tokenize_private_name() {
        let tokens = tokenize("#field").unwrap();
        assert_eq!(tokens, vec![Token::PrivateName("field".into())]);
    }

    #[test]
    fn test_should_tokenize_var_declaration() {
        let tokens = tokenize("let x = 42;").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Let,
                Token::Ident("x".into()),
                Token::Eq,
                Token::Number(42.0),
                Token::Semicolon,
            ]
        );
    }

    #[test]
    fn test_should_tokenize_function_call() {
        let tokens = tokenize("foo(1, 2)").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Ident("foo".into()),
                Token::LParen,
                Token::Number(1.0),
                Token::Comma,
                Token::Number(2.0),
                Token::RParen,
            ]
        );
    }

    #[test]
    fn test_should_tokenize_arrow_function() {
        let tokens = tokenize("(x) => x + 1").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::LParen,
                Token::Ident("x".into()),
                Token::RParen,
                Token::Arrow,
                Token::Ident("x".into()),
                Token::Plus,
                Token::Number(1.0),
            ]
        );
    }

    #[test]
    fn test_should_tokenize_ternary() {
        let tokens = tokenize("a ? b : c").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Ident("a".into()),
                Token::Question,
                Token::Ident("b".into()),
                Token::Colon,
                Token::Ident("c".into()),
            ]
        );
    }

    #[test]
    fn test_should_tokenize_null_true_false() {
        let tokens = tokenize("null true false").unwrap();
        assert_eq!(tokens, vec![Token::Null, Token::True, Token::False]);
    }

    #[test]
    fn test_should_error_on_unexpected_character() {
        let result = tokenize("@");
        assert!(result.is_err());
    }
}
