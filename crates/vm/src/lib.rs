//! Bytecode interpreter for rjs.
//!
//! This crate provides the bytecode VM infrastructure for the rjs JavaScript engine,
//! including opcode definitions, compiled function bytecode representation, and
//! bytecode stream reader/writer utilities.

#![warn(missing_docs, missing_debug_implementations)]

mod bytecode;
pub mod date;
mod frame;
mod generator;
mod interpreter;
mod methods;
mod opcode;

pub use bytecode::{
    ClosureSource, ClosureVar, FuncKind, FunctionBytecode, SourceLocTable, VarDef, read_i8,
    read_i16, read_i32, read_u8, read_u16, read_u32, write_i8, write_i16, write_i32, write_u8,
    write_u16, write_u32,
};
pub use frame::{CallFrame, FrameKind, VarRef};
pub use interpreter::Interpreter;
pub use opcode::{OPCODE_COUNT, OpCode, OpcodeInfo};
