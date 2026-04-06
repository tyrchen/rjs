//! Built-in JavaScript objects for rjs.
//!
//! This crate provides the built-in JavaScript operations including number
//! conversion, string manipulation, math functions, JSON parsing/serialization,
//! and type coercion per the ECMAScript specification.

#![warn(missing_docs, missing_debug_implementations)]

pub mod coerce;
pub mod json;
pub mod math;
pub mod number;
pub mod string_ops;
