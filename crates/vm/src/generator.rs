//! Generator runtime support.
//!
//! A generator object wraps a suspended [`CallFrame`] together with raw
//! pointers to the enclosing [`ParsedFunction`]'s bytecode/constants/nested
//! functions arrays. These arrays are stable for the entire lifetime of
//! the top-level [`crate::Interpreter::execute`] call because the parser
//! returns a [`ParsedFunction`] tree that the caller owns; the VM only
//! borrows into it.
//!
//! On `Generator.prototype.next(value)`, the saved frame is swapped back
//! into a transient [`CallFrame`] borrowing those stable pointers, the
//! resumption value is pushed onto the frame's value stack, and
//! [`crate::interpreter::run_vm_loop`] is re-entered. If the body yields
//! again, the frame state is snapshotted back out. If the body returns
//! (or throws), the generator transitions to `Completed`.
//!
//! Raw pointers are used throughout because `rjs-core`'s `ObjectData::Generator`
//! variant carries an opaque `*mut u8` to avoid a dependency on `rjs-vm`.

use std::{collections::HashMap, ptr::NonNull};

use rjs_core::{GenStatus, GeneratorState, JsContext, JsError, JsRuntime, JsValue, ObjectData};
use rjs_parser::{ParsedFunction, TemplateEntry};

use crate::frame::{CallFrame, CatchHandler, FrameKind};

/// Owned snapshot of a suspended generator frame.
///
/// Holds everything needed to reconstitute a transient [`CallFrame`] that
/// borrows the stable bytecode/constants/nested-functions arrays of the
/// owning [`ParsedFunction`].
#[derive(Debug)]
pub struct SavedGeneratorFrame {
    /// Program counter inside `bytecode`.
    pub pc: usize,
    /// Saved value stack.
    pub stack: Vec<JsValue>,
    /// Saved locals.
    pub locals: Vec<JsValue>,
    /// Saved catch-handler stack.
    pub catch_stack: Vec<CatchHandler>,
    /// Saved `last_exception` cell.
    pub last_exception: JsValue,
    /// Saved `last_pop` cell.
    pub last_pop: JsValue,
    /// Saved `this` binding.
    pub this_val: JsValue,
    /// Saved `with`-scope chain.
    pub with_stack: Vec<JsValue>,
    /// Saved `last_prop_receiver`.
    pub last_prop_receiver: JsValue,
    /// Raw pointer to the bytecode slice (stable for the life of the
    /// owning `ParsedFunction`).
    pub bytecode: NonNull<[u8]>,
    /// Raw pointer to the constant pool slice.
    pub constants: NonNull<[JsValue]>,
    /// Raw pointer to the nested-functions slice.
    pub functions: NonNull<[ParsedFunction]>,
    /// Template entries for tagged template literal support.
    pub template_entries: &'static [TemplateEntry],
    /// Identity key for template object caching.
    pub func_identity: usize,
    /// Saved `arguments` object for this generator call. Set up at creation
    /// time and installed into globals on each resume.
    pub arguments_obj: JsValue,
    /// Whether this generator was defined in strict mode.
    pub is_strict: bool,
}

impl SavedGeneratorFrame {
    /// Build a fresh suspended frame for a generator call.
    ///
    /// The PC is positioned at 0 (before `InitialYield`). `locals` already
    /// contain the caller's parameters.
    pub fn new_initial(
        func: &ParsedFunction,
        locals: Vec<JsValue>,
        this_val: JsValue,
        arguments_obj: JsValue,
    ) -> Self {
        let bytecode: &[u8] = &func.bytecode;
        let constants: &[JsValue] = &func.constants;
        let functions: &[ParsedFunction] = &func.functions;
        Self {
            pc: 0,
            stack: Vec::new(),
            locals,
            catch_stack: Vec::new(),
            last_exception: JsValue::UNDEFINED,
            last_pop: JsValue::UNDEFINED,
            this_val,
            with_stack: Vec::new(),
            last_prop_receiver: JsValue::UNDEFINED,
            bytecode: NonNull::from(bytecode),
            constants: NonNull::from(constants),
            functions: NonNull::from(functions),
            // Safety: template_entries is borrowed from the ParsedFunction which
            // outlives the generator. We transmute the lifetime to 'static for
            // storage in the heap-allocated SavedGeneratorFrame.
            template_entries: unsafe {
                std::mem::transmute::<&[TemplateEntry], &'static [TemplateEntry]>(
                    &func.template_entries,
                )
            },
            func_identity: std::ptr::from_ref(func) as usize,
            arguments_obj,
            is_strict: func.is_strict,
        }
    }
}

/// Take ownership of the boxed frame stored inside a generator object's
/// [`GeneratorState::inner`] field. Returns `None` if the generator has no
/// pending frame (already completed).
fn take_saved_frame(state: &mut GeneratorState) -> Option<Box<SavedGeneratorFrame>> {
    if state.inner.is_null() {
        return None;
    }
    let ptr = state.inner.cast::<SavedGeneratorFrame>();
    state.inner = std::ptr::null_mut();
    // SAFETY: `inner` was populated by `install_saved_frame` below which
    // always uses `Box::into_raw(Box::<SavedGeneratorFrame>::new(..))`,
    // and is cleared exactly once per take.
    Some(unsafe { Box::from_raw(ptr) })
}

/// Install an owned saved frame into a generator's state slot.
pub fn install_saved_frame(state: &mut GeneratorState, frame: Box<SavedGeneratorFrame>) {
    debug_assert!(
        state.inner.is_null(),
        "generator inner slot already occupied"
    );
    state.inner = Box::into_raw(frame).cast();
}

/// Drop the saved frame (if any) held by a generator state. Intended for
/// the eventual `Drop`/GC hook; currently called from `resume_generator`
/// once the frame is consumed.
pub fn drop_saved_frame(state: &mut GeneratorState) {
    if let Some(frame) = take_saved_frame(state) {
        drop(frame);
    }
}

/// Resume a generator, pushing `sent` onto its value stack as the result
/// of the pending `Yield` expression (or discarded for the initial resume).
///
/// Returns the iterator result object `{ value, done }` on success.
///
/// # Errors
///
/// Propagates any [`JsError`] raised by the resumed body.
pub fn resume_generator(
    gen_obj_data: &mut GeneratorState,
    sent: JsValue,
    globals: *mut HashMap<String, JsValue>,
    ctx: &mut JsContext,
    runtime: &mut JsRuntime,
) -> Result<ResumeOutcome, JsError> {
    if matches!(gen_obj_data.status, GenStatus::Completed) {
        return Ok(ResumeOutcome::Done(JsValue::UNDEFINED));
    }
    if matches!(gen_obj_data.status, GenStatus::Executing) {
        return Err(JsError::Type("generator is already running".to_owned()));
    }
    let Some(mut saved) = take_saved_frame(gen_obj_data) else {
        gen_obj_data.status = GenStatus::Completed;
        return Ok(ResumeOutcome::Done(JsValue::UNDEFINED));
    };

    let was_start = matches!(gen_obj_data.status, GenStatus::SuspendedStart);
    gen_obj_data.status = GenStatus::Executing;

    // SAFETY: the bytecode/constants/functions pointers reference slices
    // stored inside the `ParsedFunction` tree owned by the top-level
    // `execute` caller. They remain valid for the entire generator
    // lifetime because generators cannot outlive the top-level script.
    let bytecode: &[u8] = unsafe { saved.bytecode.as_ref() };
    let constants: &[JsValue] = unsafe { saved.constants.as_ref() };
    let functions: &[ParsedFunction] = unsafe { saved.functions.as_ref() };

    // On a post-initial resume, the sent value replaces the yielded
    // expression's result. For the start resume, the value is ignored per
    // spec (the generator hasn't reached any yield yet).
    if !was_start {
        saved.stack.push(sent);
    }

    // Install the `arguments` object in globals for the generator body.
    let globals_map = unsafe { &mut *globals };
    let old_arguments = globals_map.insert("arguments".to_owned(), saved.arguments_obj);

    let mut frame = CallFrame {
        pc: saved.pc,
        stack: std::mem::take(&mut saved.stack),
        locals: std::mem::take(&mut saved.locals),
        bytecode,
        constants,
        catch_stack: std::mem::take(&mut saved.catch_stack),
        last_exception: saved.last_exception,
        last_pop: saved.last_pop,
        functions,
        globals,
        this_val: saved.this_val,
        with_stack: std::mem::take(&mut saved.with_stack),
        last_prop_receiver: saved.last_prop_receiver,
        kind: FrameKind::Generator,
        suspended: false,
        yielded: None,
        is_generator_frame: true,
        pending_throw: None,
        pending_abrupt_return: None,
        pending_abrupt_jump: None,
        template_entries: saved.template_entries,
        func_identity: saved.func_identity,
        var_refs: Vec::new(),
        local_var_refs: Vec::new(),
        is_strict: saved.is_strict,
        mapped_arguments_obj: JsValue::UNDEFINED,
        mapped_arg_count: 0,
        new_target: JsValue::UNDEFINED,
        active_class_ctor: JsValue::UNDEFINED,
        super_called: false,
    };

    let result = crate::interpreter::run_vm_loop(&mut frame, ctx, runtime);

    // Restore the previous `arguments` binding.
    let globals_map = unsafe { &mut *globals };
    if let Some(prev) = old_arguments {
        globals_map.insert("arguments".to_owned(), prev);
    } else {
        globals_map.remove("arguments");
    }

    match result {
        Ok(val) => {
            if let Some(yield_val) = frame.yielded.take() {
                // Snapshot back.
                saved.pc = frame.pc;
                saved.stack = std::mem::take(&mut frame.stack);
                saved.locals = std::mem::take(&mut frame.locals);
                saved.catch_stack = std::mem::take(&mut frame.catch_stack);
                saved.last_exception = frame.last_exception;
                saved.last_pop = frame.last_pop;
                saved.this_val = frame.this_val;
                saved.with_stack = std::mem::take(&mut frame.with_stack);
                saved.last_prop_receiver = frame.last_prop_receiver;
                install_saved_frame(gen_obj_data, saved);
                gen_obj_data.status = GenStatus::SuspendedYield;
                Ok(ResumeOutcome::Yielded(yield_val))
            } else {
                gen_obj_data.status = GenStatus::Completed;
                Ok(ResumeOutcome::Done(val))
            }
        }
        Err(err) => {
            gen_obj_data.status = GenStatus::Completed;
            Err(err)
        }
    }
}

/// Resume a generator with an abrupt completion (throw or return).
///
/// `throw(e)` resumes the frame with a pending thrown value at the yield
/// site so any surrounding try/catch unwinds normally. `return(v)` resumes
/// with a pending abrupt-return signal that unwinds through pending
/// finally handlers and completes the generator.
///
/// # Errors
///
/// Propagates uncaught exceptions raised by the resumed body.
pub fn resume_generator_abrupt(
    gen_obj_data: &mut GeneratorState,
    kind: crate::interpreter::AbruptKind,
    globals: *mut HashMap<String, JsValue>,
    ctx: &mut JsContext,
    runtime: &mut JsRuntime,
) -> Result<ResumeOutcome, JsError> {
    if matches!(gen_obj_data.status, GenStatus::Completed) {
        return Ok(ResumeOutcome::Done(JsValue::UNDEFINED));
    }
    if matches!(gen_obj_data.status, GenStatus::Executing) {
        return Err(JsError::Type("generator is already running".to_owned()));
    }
    let Some(mut saved) = take_saved_frame(gen_obj_data) else {
        gen_obj_data.status = GenStatus::Completed;
        return Ok(ResumeOutcome::Done(JsValue::UNDEFINED));
    };

    gen_obj_data.status = GenStatus::Executing;

    // SAFETY: see `resume_generator`.
    let bytecode: &[u8] = unsafe { saved.bytecode.as_ref() };
    let constants: &[JsValue] = unsafe { saved.constants.as_ref() };
    let functions: &[ParsedFunction] = unsafe { saved.functions.as_ref() };

    let (pending_throw, pending_abrupt_return) = match kind {
        crate::interpreter::AbruptKind::Throw(v) => (Some(v), None),
        crate::interpreter::AbruptKind::Return(v) => (None, Some(v)),
    };

    // Install the `arguments` object in globals for the generator body.
    let globals_map = unsafe { &mut *globals };
    let old_arguments = globals_map.insert("arguments".to_owned(), saved.arguments_obj);

    let mut frame = CallFrame {
        pc: saved.pc,
        stack: std::mem::take(&mut saved.stack),
        locals: std::mem::take(&mut saved.locals),
        bytecode,
        constants,
        catch_stack: std::mem::take(&mut saved.catch_stack),
        last_exception: saved.last_exception,
        last_pop: saved.last_pop,
        functions,
        globals,
        this_val: saved.this_val,
        with_stack: std::mem::take(&mut saved.with_stack),
        last_prop_receiver: saved.last_prop_receiver,
        kind: FrameKind::Generator,
        suspended: false,
        yielded: None,
        is_generator_frame: true,
        pending_throw,
        pending_abrupt_return,
        pending_abrupt_jump: None,
        template_entries: saved.template_entries,
        func_identity: saved.func_identity,
        var_refs: Vec::new(),
        local_var_refs: Vec::new(),
        is_strict: saved.is_strict,
        mapped_arguments_obj: JsValue::UNDEFINED,
        mapped_arg_count: 0,
        new_target: JsValue::UNDEFINED,
        active_class_ctor: JsValue::UNDEFINED,
        super_called: false,
    };

    let result = crate::interpreter::run_vm_loop(&mut frame, ctx, runtime);

    // Restore the previous `arguments` binding.
    let globals_map = unsafe { &mut *globals };
    if let Some(prev) = old_arguments {
        globals_map.insert("arguments".to_owned(), prev);
    } else {
        globals_map.remove("arguments");
    }

    match result {
        Ok(val) => {
            if let Some(yield_val) = frame.yielded.take() {
                saved.pc = frame.pc;
                saved.stack = std::mem::take(&mut frame.stack);
                saved.locals = std::mem::take(&mut frame.locals);
                saved.catch_stack = std::mem::take(&mut frame.catch_stack);
                saved.last_exception = frame.last_exception;
                saved.last_pop = frame.last_pop;
                saved.this_val = frame.this_val;
                saved.with_stack = std::mem::take(&mut frame.with_stack);
                saved.last_prop_receiver = frame.last_prop_receiver;
                install_saved_frame(gen_obj_data, saved);
                gen_obj_data.status = GenStatus::SuspendedYield;
                Ok(ResumeOutcome::Yielded(yield_val))
            } else {
                gen_obj_data.status = GenStatus::Completed;
                Ok(ResumeOutcome::Done(val))
            }
        }
        Err(err) => {
            gen_obj_data.status = GenStatus::Completed;
            Err(err)
        }
    }
}

/// Outcome of a single resume of a generator.
#[derive(Debug)]
pub enum ResumeOutcome {
    /// The body executed a `Yield` opcode and suspended with this value.
    Yielded(JsValue),
    /// The body reached a `Return` opcode or ran off the end.
    Done(JsValue),
}

/// Construct a fresh generator object for a call to a `function*`.
///
/// Installs a suspended saved frame pointing at PC 0 (so the first `next`
/// call will execute the `InitialYield` opcode and return
/// `{ value: undefined, done: false }` — matching QuickJS's behaviour).
pub fn make_generator_object(
    runtime: &mut JsRuntime,
    func: &ParsedFunction,
    locals: Vec<JsValue>,
    this_val: JsValue,
    actual_args: &[JsValue],
) -> JsValue {
    // Create an arguments object from the actual call arguments (not just
    // declared parameters). Previously we used `locals.iter().take(arg_count)`
    // which lost any extra arguments beyond the declared parameter count.
    let args: Vec<JsValue> = actual_args.to_vec();
    let gen_func_ptr = std::ptr::from_ref(func) as usize;
    #[allow(clippy::cast_possible_truncation)]
    let gen_callee = JsValue::new_ptr(rjs_core::JsTag::FunctionBytecode, gen_func_ptr as *mut u8);
    let arguments_obj =
        crate::interpreter::create_arguments_object(runtime, &args, gen_callee, func.is_strict);
    let saved = Box::new(SavedGeneratorFrame::new_initial(
        func,
        locals,
        this_val,
        arguments_obj,
    ));
    let mut gen_state = GeneratorState {
        status: GenStatus::SuspendedStart,
        inner: std::ptr::null_mut(),
    };
    install_saved_frame(&mut gen_state, saved);

    let shape = rjs_core::Shape::new(None);
    let mut obj = rjs_core::JsObject::with_data(
        shape,
        rjs_core::CLASS_OBJECT,
        ObjectData::Generator(Box::new(gen_state)),
    );
    // Tag the object so `methods.rs` can dispatch `next`/`return`/`throw`
    // and `Symbol.iterator`.
    obj.set_property_by_name("__is_generator__".to_owned(), JsValue::TRUE);
    crate::interpreter::leak_object(runtime, obj)
}

/// Construct an async generator object for a call to `async function*`.
///
/// The returned object is tagged with `__is_async_generator__` so that the
/// method dispatch can wrap results in Promises.
pub fn make_async_generator_object(
    runtime: &mut JsRuntime,
    func: &ParsedFunction,
    locals: Vec<JsValue>,
    this_val: JsValue,
    actual_args: &[JsValue],
) -> JsValue {
    let args: Vec<JsValue> = actual_args.to_vec();
    let async_gen_func_ptr = std::ptr::from_ref(func) as usize;
    #[allow(clippy::cast_possible_truncation)]
    let async_gen_callee = JsValue::new_ptr(
        rjs_core::JsTag::FunctionBytecode,
        async_gen_func_ptr as *mut u8,
    );
    let arguments_obj = crate::interpreter::create_arguments_object(
        runtime,
        &args,
        async_gen_callee,
        func.is_strict,
    );
    let saved = Box::new(SavedGeneratorFrame::new_initial(
        func,
        locals,
        this_val,
        arguments_obj,
    ));
    let mut gen_state = GeneratorState {
        status: GenStatus::SuspendedStart,
        inner: std::ptr::null_mut(),
    };
    install_saved_frame(&mut gen_state, saved);

    let shape = rjs_core::Shape::new(None);
    let mut obj = rjs_core::JsObject::with_data(
        shape,
        rjs_core::CLASS_OBJECT,
        ObjectData::Generator(Box::new(gen_state)),
    );
    // Tag as async generator (distinct from sync generator).
    obj.set_property_by_name("__is_async_generator__".to_owned(), JsValue::TRUE);
    // Also tag as generator for get_generator_state to work.
    obj.set_property_by_name("__is_generator__".to_owned(), JsValue::TRUE);
    crate::interpreter::leak_object(runtime, obj)
}
