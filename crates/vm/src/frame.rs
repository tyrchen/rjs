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

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use rjs_core::JsValue;
use rjs_parser::{ParsedFunction, TemplateEntry};

/// Indirection cell for a captured variable.
///
/// While the declaring scope is live, the VarRef holds the value directly.
/// Multiple closures can share the same `VarRef` via `Rc<RefCell<VarRef>>`,
/// ensuring mutations are visible across all closures that captured the
/// same binding.
///
/// QuickJS reference: `JSVarRef` in `quickjs.h`.
#[derive(Debug, Clone)]
pub struct VarRef {
    /// The current value of the captured variable.
    pub value: JsValue,
}

impl VarRef {
    /// Create a new VarRef with the given initial value.
    pub fn new(value: JsValue) -> Self {
        Self { value }
    }

    /// Read the current value.
    pub fn get(&self) -> JsValue {
        self.value
    }

    /// Write a new value.
    pub fn set(&mut self, val: JsValue) {
        self.value = val;
    }
}

/// Magic number stored at the start of `ClosureState` to distinguish it
/// from a raw `ParsedFunction` pointer at runtime.
pub const CLOSURE_STATE_MAGIC: u64 = 0xC105_0BE5_CAFE_F00D;

/// Runtime state for a closure instance. Pairs a `ParsedFunction` pointer
/// with the VarRef array captured at closure-creation time. Each invocation
/// of the enclosing function produces a fresh `ClosureState` with its own
/// VarRef set, ensuring independent closure instances do not share bindings.
///
/// Heap-allocated and leaked so that the raw pointer stored in a `JsValue`
/// remains valid for the lifetime of the runtime.
#[derive(Debug)]
#[repr(C)]
pub struct ClosureState {
    /// Magic number to identify this as a ClosureState (not a ParsedFunction).
    /// Read via raw pointer cast in `resolve_closure_func`, not through field access.
    #[allow(dead_code)]
    pub magic: u64,
    /// Pointer to the function definition (immutable, shared across instances).
    pub func_ptr: usize,
    /// VarRef cells captured by this closure instance.
    pub var_refs: Vec<Rc<RefCell<VarRef>>>,
}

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

/// Whether a catch handler entry leads to a `catch` block or to a pure
/// `finally` block. Pure-finally handlers are transparent to
/// `Generator.prototype.return`: an abrupt-return signal passes through
/// them (running their finalizer) but is not caught by them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandlerKind {
    /// `try { } catch (e) { }` — catches thrown values and abrupt returns
    /// behave like uncaught.
    Catch,
    /// `try { } finally { }` with no `catch` clause — runs the finally
    /// block during unwinding for both thrown values and abrupt returns.
    Finally,
}

/// A catch handler entry saved on the catch stack.
#[derive(Debug, Clone)]
pub struct CatchHandler {
    /// PC to jump to when an exception is caught.
    pub catch_pc: usize,
    /// Stack depth to restore when catching.
    pub stack_depth: usize,
    /// What kind of handler this is (catch vs pure finally).
    pub kind: HandlerKind,
    /// `with_stack` depth to restore when catching. If an exception is thrown
    /// inside a `with` block, entries pushed after the handler was installed
    /// must be popped so that the scope chain is consistent.
    pub with_depth: usize,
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
    /// Pending thrown value to raise at the start of the next dispatch step.
    /// Set by `Generator.prototype.throw` to simulate an exception arising
    /// at the yield site so that the frame's existing `catch_stack` handles
    /// it normally.
    pub pending_throw: Option<JsValue>,
    /// Pending abrupt return value. Set by `Generator.prototype.return` to
    /// run any in-flight `finally` blocks before completing the generator.
    /// When set and the frame has no catch handler, the frame returns this
    /// value immediately; otherwise it unwinds through finally handlers and
    /// the final `LeaveFinally` returns this value.
    pub pending_abrupt_return: Option<JsValue>,
    /// Pending abrupt jump target. Set when `break`/`continue` must first
    /// execute a `finally` block before completing the jump. After
    /// `LeaveFinally`, the VM resumes by jumping to this PC.
    pub pending_abrupt_jump: Option<usize>,
    /// Template entries for tagged template literal support.
    pub template_entries: &'a [TemplateEntry],
    /// Identity key for the current function definition, used as part of
    /// the template object cache key. Set to the pointer address of the
    /// `ParsedFunction` that owns this frame's bytecode.
    pub func_identity: usize,
    /// VarRef cells for this closure. Populated by `MakeClosure` from the
    /// parent frame's locals or the parent closure's own `var_refs`. Each
    /// entry corresponds to a `ClosureVarDesc` in the `ParsedFunction`.
    pub var_refs: Vec<Rc<RefCell<VarRef>>>,
    /// VarRef cells created for captured locals in this frame. Indexed by
    /// local slot index. `None` if that local is not (yet) captured.
    /// Lazily populated when `MakeClosure` creates a VarRef for a local.
    pub local_var_refs: Vec<Option<Rc<RefCell<VarRef>>>>,
    /// Whether this frame is executing in strict mode.
    pub is_strict: bool,
    /// The arguments object for mapped arguments (sloppy mode with simple
    /// params). `UNDEFINED` when not applicable. When set, writes to
    /// `locals[i]` for `i < mapped_arg_count` are mirrored to the arguments
    /// object, and vice versa.
    pub mapped_arguments_obj: JsValue,
    /// Number of formal parameters that are mapped between the arguments
    /// object and local variable slots.
    pub mapped_arg_count: u16,
    /// The `new.target` value for this call frame. Set to the constructor
    /// function when invoked via `new`; `undefined` for regular calls.
    pub new_target: JsValue,
    /// The active class constructor for this frame. When a class
    /// constructor body is currently executing, this is the class
    /// object itself (carrying `$$parent_ctor`). Used by `super()` so
    /// the parent lookup tracks the active frame's class — not the
    /// instance's constructor — which lets multi-level extends chains
    /// (`class C extends B extends A`) walk up one step per `super()`
    /// call instead of recursing forever.
    pub active_class_ctor: JsValue,
    /// Whether `super()` has been invoked in this frame (only meaningful
    /// for derived class constructors). Used to throw `ReferenceError`
    /// when the body completes without calling `super()`, per spec
    /// §10.2.2 step 14 (`GetThisBinding` on an uninitialized `[[ThisValue]]`).
    pub super_called: bool,
}
