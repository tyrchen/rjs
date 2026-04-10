//! Error types for the rjs engine.

/// Errors that can occur in the rjs engine.
#[derive(Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum JsError {
    /// Out of memory.
    #[error("out of memory")]
    OutOfMemory,

    /// Type error (e.g., calling a non-function).
    #[error("TypeError: {0}")]
    Type(String),

    /// Reference error (e.g., accessing undefined variable).
    #[error("ReferenceError: {0}")]
    Reference(String),

    /// Range error (e.g., invalid array length).
    #[error("RangeError: {0}")]
    Range(String),

    /// Syntax error from parser.
    #[error("SyntaxError: {0}")]
    Syntax(String),

    /// URI error (e.g., malformed URI in `decodeURIComponent`).
    #[error("URIError: {0}")]
    Uri(String),

    /// Internal error for unrecoverable engine bugs.
    #[error("InternalError: {0}")]
    Internal(String),

    /// A JavaScript exception was thrown (value stored on context).
    #[error("exception thrown")]
    Exception,
}

/// Result type alias for rjs operations.
pub type Result<T> = std::result::Result<T, JsError>;
