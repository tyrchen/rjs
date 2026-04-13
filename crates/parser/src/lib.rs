//! JavaScript lexer, parser, and bytecode compiler for rjs.
//!
//! This crate provides the complete front-end pipeline: source text is tokenized
//! by the [`Lexer`], parsed by the [`Parser`], and directly compiled to bytecode
//! in [`ParsedFunction`].
//!
//! # Examples
//!
//! ```
//! use rjs_parser::Parser;
//!
//! let mut parser = Parser::new(b"var x = 1 + 2;").unwrap();
//! let result = parser.parse_script().unwrap();
//! assert!(!result.bytecode.is_empty());
//! ```

#![warn(missing_docs, missing_debug_implementations)]

pub mod error;
pub mod lexer;
pub mod parser;
pub mod token;

pub use error::{LexError, ParseError};
pub use lexer::{Lexer, LexerPos};
pub use parser::{ClosureVarDesc, Op, ParsedFunction, Parser, TemplateEntry};
