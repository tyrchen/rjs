//! Parser and lexer error types.
//!
//! Provides structured error types for syntax errors, unexpected tokens,
//! and unexpected end-of-input conditions during lexing and parsing.

use std::fmt;

use crate::token::Token;

/// Errors produced by the lexer during tokenization.
#[derive(Debug, thiserror::Error)]
pub enum LexError {
    /// A syntax error at a specific source location.
    #[error("{line}:{col}: {message}")]
    Syntax {
        /// The 1-based line number.
        line: u32,
        /// The 1-based column number.
        col: u32,
        /// Description of the error.
        message: String,
    },

    /// Unexpected end of input while scanning a token.
    #[error("unexpected end of input")]
    UnexpectedEof,
}

/// Errors produced by the parser.
#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    /// A syntax error at a specific source location.
    #[error("{file}:{line}:{col}: {message}")]
    Syntax {
        /// Source file name (or `"<input>"`).
        file: String,
        /// The 1-based line number.
        line: u32,
        /// The 1-based column number.
        col: u32,
        /// Description of the error.
        message: String,
    },

    /// An unexpected token was encountered.
    #[error("unexpected token: {0}")]
    UnexpectedToken(TokenDisplay),

    /// Unexpected end of input.
    #[error("unexpected end of input")]
    UnexpectedEof,

    /// A lexer error propagated to the parser.
    #[error("lex error: {0}")]
    Lex(#[from] LexError),
}

/// Wrapper around `Token` for `Display` in error messages.
///
/// `thiserror` requires `Display` for fields in `#[error(...)]` format strings,
/// but `Token` only implements `Debug`. This wrapper delegates to `Debug`.
#[derive(Debug)]
pub struct TokenDisplay(Token);

impl TokenDisplay {
    /// Create a new `TokenDisplay` from a token.
    pub fn new(token: Token) -> Self {
        Self(token)
    }
}

impl fmt::Display for TokenDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_format_lex_error() {
        let err = LexError::Syntax {
            line: 1,
            col: 5,
            message: "invalid character".into(),
        };
        assert_eq!(err.to_string(), "1:5: invalid character");
    }

    #[test]
    fn test_should_format_parse_error_syntax() {
        let err = ParseError::Syntax {
            file: "<input>".into(),
            line: 3,
            col: 10,
            message: "expected semicolon".into(),
        };
        assert_eq!(err.to_string(), "<input>:3:10: expected semicolon");
    }

    #[test]
    fn test_should_format_unexpected_token() {
        let err = ParseError::UnexpectedToken(TokenDisplay::new(Token::Plus));
        assert_eq!(err.to_string(), "unexpected token: +");
    }

    #[test]
    fn test_should_format_unexpected_eof() {
        let err = ParseError::UnexpectedEof;
        assert_eq!(err.to_string(), "unexpected end of input");
    }

    #[test]
    fn test_should_convert_lex_error_to_parse_error() {
        let lex_err = LexError::UnexpectedEof;
        let parse_err: ParseError = lex_err.into();
        assert!(matches!(parse_err, ParseError::Lex(_)));
    }
}
