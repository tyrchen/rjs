//! JavaScript runtime and execution context.
//!
//! The [`JsRuntime`] owns the global state shared across all execution contexts:
//! the atom table, GC state, and class definitions. Each [`JsContext`] represents
//! an independent execution realm with its own global object and exception state.
//!
//! ## Ownership Model
//!
//! A `JsRuntime` owns the atom table and GC. Multiple `JsContext` instances can
//! share a single runtime. Currently, contexts hold a raw pointer to their runtime;
//! future phases will refine this to a safer ownership model.

use std::{
    collections::{HashMap, VecDeque},
    fmt,
    ptr::NonNull,
};

use crate::{
    atom::{Atom, AtomTable},
    gc::{GcState, GcThing},
    module::ModuleDef,
    object::{JsObject, PromiseReaction},
    value::JsValue,
};

/// A microtask job scheduled on the runtime's job queue.
///
/// Jobs are drained by [`JsRuntime::take_pending_jobs`] (called by the
/// interpreter's microtask runner) after every top-level script execution and
/// after every callback invocation that can re-enter user code.
#[derive(Debug, Clone)]
pub enum Job {
    /// Run a single promise reaction. The `is_fulfill` flag selects whether
    /// the reaction's handler (if any) sees `value` as a fulfillment value or
    /// a rejection reason.
    PromiseReaction {
        /// The reaction (capability + handler) to invoke.
        reaction: PromiseReaction,
        /// The value passed to the handler.
        value: JsValue,
        /// Whether this reaction is being invoked on fulfillment.
        is_fulfill: bool,
    },
    /// Resolve a promise with a thenable object: calls `thenable.then(resolve,
    /// reject)` in a microtask, per spec.
    ResolveThenable {
        /// The promise whose resolve/reject functions are passed to `then`.
        promise: JsValue,
        /// The thenable object to unwrap.
        thenable: JsValue,
        /// The resolved `then` function (already fetched to preserve spec
        /// ordering of the property lookup).
        then_fn: JsValue,
    },
}

/// A class definition registered with the runtime.
///
/// Each built-in or user-defined object class has a [`ClassDef`] that holds
/// its name and (in future phases) finalizer, GC mark, and call hooks.
#[derive(Debug)]
pub struct ClassDef {
    /// The interned name of this class.
    pub name: Atom,
}

/// The JavaScript runtime: owns the atom table, GC, and class registry.
///
/// A single `JsRuntime` can host multiple [`JsContext`] instances that share
/// its atom table and garbage collector.
///
/// # Examples
///
/// ```
/// use rjs_core::JsRuntime;
///
/// let mut rt = JsRuntime::new();
/// let atom = rt.new_atom("hello");
/// assert_eq!(rt.get_atom_str(atom), Some("hello"));
/// ```
pub struct JsRuntime {
    /// The global string interning table.
    pub atom_table: AtomTable,
    /// The garbage collector state.
    pub gc_state: GcState,
    /// Registered class definitions, indexed by `ClassId`.
    pub classes: Vec<ClassDef>,
    /// Loaded ES modules, keyed by their resolved path.
    pub loaded_modules: HashMap<String, ModuleDef>,
    /// Pending microtask jobs (Promise reactions and resolve-thenable jobs).
    pub job_queue: VecDeque<Job>,
    /// Cache for tagged template string objects. Keyed by
    /// `(function_ptr_as_usize, template_index)` — per spec, the same call
    /// site must return the same frozen array object across invocations.
    pub template_object_cache: HashMap<(usize, u32), JsValue>,
}

impl JsRuntime {
    /// Create a new runtime with default settings.
    ///
    /// Initializes the atom table with predefined atoms, an empty GC state,
    /// and no registered classes.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsRuntime;
    ///
    /// let rt = JsRuntime::new();
    /// assert_eq!(rt.classes.len(), 0);
    /// ```
    pub fn new() -> Self {
        Self {
            atom_table: AtomTable::new(),
            gc_state: GcState::new(),
            classes: Vec::new(),
            loaded_modules: HashMap::new(),
            job_queue: VecDeque::new(),
            template_object_cache: HashMap::new(),
        }
    }

    /// Enqueue a microtask job.
    ///
    /// Jobs are drained by the interpreter after every top-level script
    /// execution (and must also be drained by embedders between scripts).
    #[inline]
    pub fn enqueue_job(&mut self, job: Job) {
        self.job_queue.push_back(job);
    }

    /// Pop the next pending job, returning `None` when the queue is empty.
    #[inline]
    pub fn dequeue_job(&mut self) -> Option<Job> {
        self.job_queue.pop_front()
    }

    /// Number of pending jobs.
    #[inline]
    pub fn pending_job_count(&self) -> usize {
        self.job_queue.len()
    }

    /// Intern a string and return its atom.
    ///
    /// If the string is already interned, returns the existing atom.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsRuntime;
    ///
    /// let mut rt = JsRuntime::new();
    /// let a1 = rt.new_atom("foo");
    /// let a2 = rt.new_atom("foo");
    /// assert_eq!(a1, a2);
    /// ```
    #[inline]
    pub fn new_atom(&mut self, s: &str) -> Atom {
        self.atom_table.intern(s)
    }

    /// Get the string value of an atom.
    ///
    /// Returns `None` if the atom has been freed or is invalid.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::JsRuntime;
    ///
    /// let mut rt = JsRuntime::new();
    /// let atom = rt.new_atom("test");
    /// assert_eq!(rt.get_atom_str(atom), Some("test"));
    /// ```
    #[inline]
    pub fn get_atom_str(&self, atom: Atom) -> Option<&str> {
        self.atom_table.get_str(atom)
    }

    /// Register a new class definition, returning its index.
    ///
    /// The index can be used as a [`ClassId`](crate::ClassId) value.
    pub fn register_class(&mut self, def: ClassDef) -> u16 {
        let id = self.classes.len() as u16;
        self.classes.push(def);
        id
    }

    /// Get a loaded module by its resolved path.
    ///
    /// Returns `None` if no module has been loaded at that path.
    pub fn get_module(&self, path: &str) -> Option<&ModuleDef> {
        self.loaded_modules.get(path)
    }

    /// Insert a loaded module into the registry.
    ///
    /// Overwrites any previously loaded module at the same path.
    pub fn insert_module(&mut self, path: String, module: ModuleDef) {
        self.loaded_modules.insert(path, module);
    }

    /// Allocate a new [`JsObject`] on the heap and link it into the cycle
    /// collector's object list.
    ///
    /// This is the sanctioned path for creating garbage-collected objects in
    /// the VM. Previously the interpreter used `Box::into_raw(Box::new(..))`
    /// directly, which leaked the object and bypassed the collector entirely.
    /// Phase P funnels allocations through here so that Phase G can later
    /// actually run the collector without having to audit every allocation
    /// site again.
    ///
    /// The returned pointer owns exactly one reference count. Callers are
    /// responsible for ensuring the object is eventually freed (Phase G will
    /// wire this up to the sweep phase).
    #[must_use]
    pub fn alloc_object(&mut self, obj: JsObject) -> *mut JsObject {
        let ptr = Box::into_raw(Box::new(obj));
        // SAFETY: `ptr` was just allocated from a Box and is non-null. We
        // link its GC header into the collector list; the pointer remains
        // valid until the object is explicitly freed.
        unsafe {
            let header_ptr = NonNull::new_unchecked(
                std::ptr::from_ref((*ptr).gc_header())
                    .cast::<crate::gc::GcHeader>()
                    .cast_mut(),
            );
            self.gc_state.register(header_ptr);
        }
        ptr
    }
}

impl Default for JsRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for JsRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JsRuntime")
            .field("atom_table", &self.atom_table)
            .field("gc_state", &self.gc_state)
            .field("classes", &self.classes.len())
            .field("loaded_modules", &self.loaded_modules.len())
            .finish()
    }
}

/// A JavaScript execution context (realm).
///
/// Each context has its own global object and exception state but shares the
/// runtime's atom table and garbage collector.
///
/// # Examples
///
/// ```
/// use rjs_core::{JsRuntime, JsContext, JsValue};
///
/// let mut rt = JsRuntime::new();
/// let mut ctx = JsContext::new(&mut rt);
/// assert!(ctx.get_exception().is_none());
/// ```
pub struct JsContext {
    /// Raw pointer to the owning runtime.
    ///
    /// This is a raw pointer because multiple contexts may share a runtime,
    /// and the context needs mutable access to the runtime's atom table.
    /// Future phases will introduce a safer abstraction.
    runtime: *mut JsRuntime,
    /// The global object for this context.
    pub global_obj: JsValue,
    /// The currently pending exception, if any.
    current_exception: Option<JsValue>,
}

impl JsContext {
    /// Create a new context bound to the given runtime.
    ///
    /// The global object is initialized to `JsValue::UNDEFINED` and will be
    /// set up with built-in properties in later phases.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::{JsRuntime, JsContext};
    ///
    /// let mut rt = JsRuntime::new();
    /// let ctx = JsContext::new(&mut rt);
    /// assert!(ctx.global_obj.is_undefined());
    /// ```
    pub fn new(runtime: &mut JsRuntime) -> Self {
        Self {
            runtime: runtime as *mut JsRuntime,
            global_obj: JsValue::UNDEFINED,
            current_exception: None,
        }
    }

    /// Throw an exception, storing it on this context.
    ///
    /// Returns `JsValue::EXCEPTION` as a sentinel that callers can propagate.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::{JsRuntime, JsContext, JsValue};
    ///
    /// let mut rt = JsRuntime::new();
    /// let mut ctx = JsContext::new(&mut rt);
    /// let result = ctx.throw_exception(JsValue::new_int(42));
    /// assert!(result.is_exception());
    /// assert!(ctx.get_exception().is_some());
    /// ```
    pub fn throw_exception(&mut self, val: JsValue) -> JsValue {
        self.current_exception = Some(val);
        JsValue::EXCEPTION
    }

    /// Get the current pending exception, if any.
    ///
    /// This does not clear the exception; use [`clear_exception`](Self::clear_exception)
    /// for that.
    #[inline]
    pub fn get_exception(&self) -> Option<JsValue> {
        self.current_exception
    }

    /// Clear the current exception and return it.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::{JsRuntime, JsContext, JsValue};
    ///
    /// let mut rt = JsRuntime::new();
    /// let mut ctx = JsContext::new(&mut rt);
    /// ctx.throw_exception(JsValue::new_int(1));
    /// let exc = ctx.clear_exception();
    /// assert!(exc.is_some());
    /// assert!(ctx.get_exception().is_none());
    /// ```
    pub fn clear_exception(&mut self) -> Option<JsValue> {
        self.current_exception.take()
    }

    /// Get a reference to the owning runtime.
    ///
    /// # Safety
    ///
    /// The runtime pointer must still be valid. This is guaranteed as long as
    /// the context does not outlive the runtime.
    #[inline]
    pub fn runtime(&self) -> &JsRuntime {
        unsafe { &*self.runtime }
    }

    /// Get a mutable reference to the owning runtime.
    ///
    /// # Safety
    ///
    /// The runtime pointer must still be valid and there must be no other
    /// references to the runtime.
    #[inline]
    pub fn runtime_mut(&mut self) -> &mut JsRuntime {
        unsafe { &mut *self.runtime }
    }
}

impl fmt::Debug for JsContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JsContext")
            .field("global_obj", &self.global_obj)
            .field("has_exception", &self.current_exception.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_create_runtime() {
        let rt = JsRuntime::new();
        assert_eq!(rt.classes.len(), 0);
    }

    #[test]
    fn test_should_intern_and_retrieve_atoms() {
        let mut rt = JsRuntime::new();
        let atom = rt.new_atom("hello");
        assert_eq!(rt.get_atom_str(atom), Some("hello"));

        let atom2 = rt.new_atom("hello");
        assert_eq!(atom, atom2);
    }

    #[test]
    fn test_should_register_class() {
        let mut rt = JsRuntime::new();
        let name_atom = rt.new_atom("Object");
        let id = rt.register_class(ClassDef { name: name_atom });
        assert_eq!(id, 0);
        assert_eq!(rt.classes.len(), 1);

        let name_atom2 = rt.new_atom("Array");
        let id2 = rt.register_class(ClassDef { name: name_atom2 });
        assert_eq!(id2, 1);
    }

    #[test]
    fn test_should_create_context() {
        let mut rt = JsRuntime::new();
        let ctx = JsContext::new(&mut rt);
        assert!(ctx.global_obj.is_undefined());
        assert!(ctx.get_exception().is_none());
    }

    #[test]
    fn test_should_throw_and_get_exception() {
        let mut rt = JsRuntime::new();
        let mut ctx = JsContext::new(&mut rt);

        let result = ctx.throw_exception(JsValue::new_int(42));
        assert!(result.is_exception());

        let exc = ctx.get_exception();
        assert!(exc.is_some());
        assert_eq!(exc.and_then(|v| v.as_int()), Some(42));
    }

    #[test]
    fn test_should_clear_exception() {
        let mut rt = JsRuntime::new();
        let mut ctx = JsContext::new(&mut rt);

        ctx.throw_exception(JsValue::new_int(1));
        let exc = ctx.clear_exception();
        assert!(exc.is_some());
        assert!(ctx.get_exception().is_none());
    }

    #[test]
    fn test_should_clear_returns_none_when_no_exception() {
        let mut rt = JsRuntime::new();
        let mut ctx = JsContext::new(&mut rt);
        assert!(ctx.clear_exception().is_none());
    }

    #[test]
    fn test_should_access_runtime_from_context() {
        let mut rt = JsRuntime::new();
        let atom = rt.new_atom("test");

        let ctx = JsContext::new(&mut rt);
        assert_eq!(ctx.runtime().get_atom_str(atom), Some("test"));
    }

    #[test]
    fn test_should_mutate_runtime_from_context() {
        let mut rt = JsRuntime::new();
        let mut ctx = JsContext::new(&mut rt);

        let atom = ctx.runtime_mut().new_atom("dynamic");
        assert_eq!(ctx.runtime().get_atom_str(atom), Some("dynamic"));
    }

    #[test]
    fn test_should_debug_format_runtime() {
        let rt = JsRuntime::new();
        let dbg = format!("{rt:?}");
        assert!(dbg.contains("JsRuntime"));
    }

    #[test]
    fn test_should_debug_format_context() {
        let mut rt = JsRuntime::new();
        let ctx = JsContext::new(&mut rt);
        let dbg = format!("{ctx:?}");
        assert!(dbg.contains("JsContext"));
    }

    #[test]
    fn test_should_default_runtime() {
        let rt = JsRuntime::default();
        assert_eq!(rt.classes.len(), 0);
    }

    #[test]
    fn test_should_insert_and_get_module() {
        use crate::module::ModuleDef;

        let mut rt = JsRuntime::new();
        assert!(rt.get_module("test.js").is_none());

        let m = ModuleDef::new("test.js".into());
        rt.insert_module("test.js".into(), m);
        assert!(rt.get_module("test.js").is_some());
        assert_eq!(
            rt.get_module("test.js").map(|m| &m.name),
            Some(&"test.js".to_owned())
        );
    }

    #[test]
    fn test_should_have_empty_modules_on_new_runtime() {
        let rt = JsRuntime::new();
        assert!(rt.loaded_modules.is_empty());
    }
}
