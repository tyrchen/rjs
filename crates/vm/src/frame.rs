//! Reified per-call execution frame.
//!
//! A [`CallFrame`] captures everything that used to live in the interpreter's
//! anonymous `VmState` struct: program counter, value stack, locals, borrowed
//! bytecode/constants/nested-function tables, the catch-handler stack, and the
//! transient "last receiver"/"last popped"/"last exception" slots.
//!
//! Reifying the frame is the enabler for Phase A (real Promise microtask
//! queue) and Phase B (generators / async), both of which require the ability
//! to suspend a call, store its state on the heap, and later resume it. This
//! phase only introduces the struct and the `kind`/`suspended` tracking; the
//! dispatch loop is still driven recursively through the host stack, and
//! generators/async remain unimplemented — hence the corresponding
//! [`FrameKind`] variants are defined but never constructed yet.
//!
//! QuickJS reference: `JS_CallInternal` in `vendors/quickjs/quickjs.c`
//! (~line 17800) — a single giant function whose locals are conceptually
//! this struct.

use std::collections::HashMap;

use rjs_core::JsValue;
use rjs_parser::ParsedFunction;

/// What kind of call a frame represents.
///
/// Currently only `Script` and `Function` are ever constructed; the
/// `Generator` and `Async` variants are reserved for later phases so that
/// downstream code can already pattern-match exhaustively on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// The top-level script frame created by [`crate::Interpreter::execute`].
    Script,
    /// An ordinary JS function invocation.
    Function,
    /// A generator function frame (reserved for Phase B).
    Generator,
    /// An async function frame (reserved for Phase B).
    Async,
}

/// A catch handler entry saved on the catch stack.
#[derive(Debug, Clone)]
pub struct CatchHandler {
    /// PC to jump to when an exception is caught.
    pub catch_pc: usize,
    /// Stack depth to restore when catching.
    pub stack_depth: usize,
}

/// Reified per-call VM state.
///
/// Borrows the currently-executing function's bytecode, constants, and
/// nested-function table; owns the value stack, locals, and per-frame
/// bookkeeping fields.
#[derive(Debug)]
pub struct CallFrame<'a> {
    /// Program counter into `bytecode`.
    pub pc: usize,
    /// JS value stack for this frame.
    pub stack: Vec<JsValue>,
    /// Local variable slots.
    pub locals: Vec<JsValue>,
    /// Borrowed bytecode for the function running in this frame.
    pub bytecode: &'a [u8],
    /// Borrowed constant pool.
    pub constants: &'a [JsValue],
    /// Active catch handlers in LIFO order.
    pub catch_stack: Vec<CatchHandler>,
    /// The last caught exception value (for `GetException`).
    pub last_exception: JsValue,
    /// The last value that was popped (for script completion value).
    pub last_pop: JsValue,
    /// Nested function definitions for closure creation and calls.
    pub functions: &'a [ParsedFunction],
    /// Global variable storage (shared across frames via raw pointer).
    pub globals: *mut HashMap<String, JsValue>,
    /// The `this` value for the current execution context.
    pub this_val: JsValue,
    /// Stack of objects for `with` statement scope resolution.
    pub with_stack: Vec<JsValue>,
    /// The receiver from the last `GetProp` operation, used by `Call` to
    /// dispatch bound method calls with the correct `this` value.
    pub last_prop_receiver: JsValue,
    /// Whether this frame represents a script, function, generator, or async
    /// call. Used by later phases to special-case return/yield semantics.
    pub kind: FrameKind,
    /// Whether this frame has been suspended (reserved for generators/async).
    /// Always `false` in Phase P.
    pub suspended: bool,
    /// If set, indicates the frame executed an `InitialYield` or `Yield`
    /// opcode: the contained value is the yielded value and the dispatch
    /// loop exits preserving `pc`, `stack`, and `locals` so a generator
    /// helper can snapshot the frame.
    pub yielded: Option<JsValue>,
    /// Whether this frame is the body of a generator function. Used by
    /// the `Return` opcode to convert ordinary returns into a generator
    /// completion result.
    pub is_generator_frame: bool,
}
