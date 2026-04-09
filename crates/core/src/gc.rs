//! Garbage collector with mark-and-sweep collection.
//!
//! The GC maintains an intrusive linked list of all heap-allocated objects.
//! Collection uses a two-phase mark-and-sweep algorithm:
//!
//! 1. **Mark**: Starting from a set of root pointers, recursively mark all reachable objects as
//!    `Black` via the tracer callback.
//! 2. **Sweep**: Walk the full object list. Any object still `White` (unmarked) after marking is
//!    unreachable and is collected for deallocation.
//!
//! The previous cycle-collector infrastructure (3-color decrement/scan/sweep)
//! is retained for potential future ref-counting integration but the primary
//! collection entry point is [`GcState::mark_and_sweep`].

use std::{cell::Cell, fmt, ptr::NonNull};

/// Type alias for the GC tracer callback.
///
/// Given a GC object (via its header pointer), the tracer calls the visitor
/// closure for each of that object's GC-managed children.
pub type GcTracer = dyn Fn(NonNull<GcHeader>, &mut dyn FnMut(&GcHeader));

/// The type of a GC-managed object, used for dispatch during marking and finalization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GcObjType {
    /// A regular JavaScript object.
    JsObject = 0,
    /// Compiled function bytecode.
    FunctionBytecode = 1,
    /// An object shape (hidden class).
    Shape = 2,
    /// A closure variable reference.
    VarRef = 3,
    /// Async function state.
    AsyncFunction = 4,
    /// A JavaScript context (realm).
    JsContext = 5,
    /// A JavaScript string.
    JsString = 6,
    /// An ES module.
    Module = 7,
}

/// Mark state for the cycle collector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GcMark {
    /// Not yet visited in this GC cycle.
    White = 0,
    /// Visited during decrement phase.
    Gray = 1,
    /// Confirmed reachable during scan phase.
    Black = 2,
}

/// Header prepended to every GC-managed allocation.
///
/// Contains reference count, GC metadata, and intrusive linked list pointers
/// for the GC object registry.
pub struct GcHeader {
    ref_count: Cell<u32>,
    gc_mark: Cell<GcMark>,
    gc_obj_type: GcObjType,
    gc_prev: Cell<Option<NonNull<GcHeader>>>,
    gc_next: Cell<Option<NonNull<GcHeader>>>,
}

impl GcHeader {
    /// Create a new GC header with ref_count = 1.
    pub fn new(obj_type: GcObjType) -> Self {
        Self {
            ref_count: Cell::new(1),
            gc_mark: Cell::new(GcMark::White),
            gc_obj_type: obj_type,
            gc_prev: Cell::new(None),
            gc_next: Cell::new(None),
        }
    }

    /// Get the current reference count.
    #[inline]
    pub fn ref_count(&self) -> u32 {
        self.ref_count.get()
    }

    /// Increment the reference count.
    #[inline]
    pub fn inc_ref(&self) {
        self.ref_count.set(self.ref_count.get() + 1);
    }

    /// Decrement the reference count. Returns the new count.
    #[inline]
    pub fn dec_ref(&self) -> u32 {
        let new = self.ref_count.get() - 1;
        self.ref_count.set(new);
        new
    }

    /// Get the GC object type.
    #[inline]
    pub fn obj_type(&self) -> GcObjType {
        self.gc_obj_type
    }

    /// Get the current mark state.
    #[inline]
    pub fn mark(&self) -> GcMark {
        self.gc_mark.get()
    }

    /// Set the mark state.
    #[inline]
    pub fn set_mark(&self, mark: GcMark) {
        self.gc_mark.set(mark);
    }

    /// Get the next pointer in the GC object list.
    #[inline]
    pub fn next(&self) -> Option<NonNull<GcHeader>> {
        self.gc_next.get()
    }

    /// Set the next pointer in the GC object list.
    #[inline]
    pub fn set_next(&self, next: Option<NonNull<GcHeader>>) {
        self.gc_next.set(next);
    }

    /// Get the previous pointer in the GC object list.
    #[inline]
    pub fn prev(&self) -> Option<NonNull<GcHeader>> {
        self.gc_prev.get()
    }

    /// Set the previous pointer in the GC object list.
    #[inline]
    pub fn set_prev(&self, prev: Option<NonNull<GcHeader>>) {
        self.gc_prev.set(prev);
    }
}

impl fmt::Debug for GcHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GcHeader")
            .field("ref_count", &self.ref_count.get())
            .field("mark", &self.gc_mark.get())
            .field("type", &self.gc_obj_type)
            .finish()
    }
}

/// Trait for types that can be managed by the GC.
///
/// Implementors must start with a [`GcHeader`] field and be able to
/// enumerate their GC-managed children for cycle detection.
pub trait GcThing {
    /// Get a reference to this object's GC header.
    fn gc_header(&self) -> &GcHeader;

    /// Visit all GC-managed children of this object.
    ///
    /// The visitor callback should be called for each child's `GcHeader`.
    /// This is used by the cycle collector to traverse the object graph.
    fn trace(&self, visitor: &mut dyn FnMut(&GcHeader));
}

/// A pointer to a GC-managed object.
///
/// This is a raw pointer wrapper that does NOT automatically manage reference
/// counts. Callers must manually call `dup()` and `free()` (or use higher-level
/// wrappers that do so).
pub struct GcPtr<T: GcThing> {
    ptr: NonNull<T>,
}

impl<T: GcThing> GcPtr<T> {
    /// Create a new GcPtr from a NonNull pointer.
    ///
    /// # Safety
    ///
    /// The pointer must be valid and point to a GC-managed allocation.
    pub fn new(ptr: NonNull<T>) -> Self {
        Self { ptr }
    }

    /// Get the underlying raw pointer.
    #[inline]
    pub fn as_ptr(&self) -> *mut T {
        self.ptr.as_ptr()
    }

    /// Get a reference to the pointed-to value.
    ///
    /// # Safety
    ///
    /// The pointer must still be valid (not freed).
    #[inline]
    pub unsafe fn as_ref(&self) -> &T {
        unsafe { self.ptr.as_ref() }
    }

    /// Get a mutable reference to the pointed-to value.
    ///
    /// # Safety
    ///
    /// The pointer must still be valid and there must be no other references.
    #[inline]
    pub unsafe fn as_mut(&mut self) -> &mut T {
        unsafe { self.ptr.as_mut() }
    }

    /// Increment the reference count.
    pub fn dup(&self) {
        unsafe { self.ptr.as_ref() }.gc_header().inc_ref();
    }

    /// Get a pointer to the GC header.
    pub fn header_ptr(&self) -> NonNull<GcHeader> {
        // GcHeader must be the first field of T
        self.ptr.cast()
    }
}

impl<T: GcThing> Clone for GcPtr<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: GcThing> Copy for GcPtr<T> {}

impl<T: GcThing> fmt::Debug for GcPtr<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GcPtr({:p})", self.ptr)
    }
}

impl<T: GcThing> PartialEq for GcPtr<T> {
    fn eq(&self, other: &Self) -> bool {
        self.ptr == other.ptr
    }
}

impl<T: GcThing> Eq for GcPtr<T> {}

/// State for the garbage collector's cycle detection.
///
/// Maintains the list of all GC-managed objects and runs the three-phase
/// cycle collection algorithm when triggered.
pub struct GcState {
    /// Head of the main GC object list.
    obj_list_head: Option<NonNull<GcHeader>>,
    /// Total number of GC objects.
    obj_count: usize,
    /// Number of objects allocated since last GC cycle.
    allocs_since_gc: usize,
    /// Allocation threshold before triggering a GC cycle.
    gc_threshold: usize,
}

impl GcState {
    /// Default number of allocations before triggering cycle collection.
    const DEFAULT_GC_THRESHOLD: usize = 256;

    /// Create a new GC state.
    pub fn new() -> Self {
        Self {
            obj_list_head: None,
            obj_count: 0,
            allocs_since_gc: 0,
            gc_threshold: Self::DEFAULT_GC_THRESHOLD,
        }
    }

    /// Set the allocation threshold for triggering GC.
    pub fn set_threshold(&mut self, threshold: usize) {
        self.gc_threshold = threshold;
    }

    /// Get the total number of managed objects.
    pub fn obj_count(&self) -> usize {
        self.obj_count
    }

    /// Get the head of the GC object list (for iteration during shutdown).
    pub fn obj_list_head(&self) -> Option<NonNull<GcHeader>> {
        self.obj_list_head
    }

    /// Register a new GC object. The object is prepended to the GC list.
    ///
    /// # Safety
    ///
    /// The header pointer must be valid and the object must remain allocated
    /// until it is unlinked from the GC list.
    pub unsafe fn register(&mut self, header: NonNull<GcHeader>) {
        let header_ref = unsafe { header.as_ref() };

        // Prepend to the list
        header_ref.set_next(self.obj_list_head);
        header_ref.set_prev(None);

        if let Some(old_head) = self.obj_list_head {
            unsafe { old_head.as_ref() }.set_prev(Some(header));
        }
        self.obj_list_head = Some(header);

        self.obj_count += 1;
        self.allocs_since_gc += 1;
    }

    /// Unlink a GC object from the list (called before freeing).
    ///
    /// # Safety
    ///
    /// The header pointer must be valid and currently linked in the GC list.
    pub unsafe fn unlink(&mut self, header: NonNull<GcHeader>) {
        let header_ref = unsafe { header.as_ref() };
        let prev = header_ref.prev();
        let next = header_ref.next();

        if let Some(prev_ptr) = prev {
            unsafe { prev_ptr.as_ref() }.set_next(next);
        } else {
            self.obj_list_head = next;
        }

        if let Some(next_ptr) = next {
            unsafe { next_ptr.as_ref() }.set_prev(prev);
        }

        self.obj_count -= 1;
    }

    /// Check if the GC threshold has been reached and a cycle collection
    /// should be run.
    pub fn should_collect(&self) -> bool {
        self.allocs_since_gc >= self.gc_threshold
    }

    /// Run a mark-and-sweep garbage collection pass.
    ///
    /// `roots` is a slice of header pointers that are known to be live
    /// (e.g. pointers reachable from the VM stack, locals, globals, and
    /// the context's global object / exception). The `tracer` callback
    /// enumerates children of a given object header so the mark phase can
    /// follow references transitively.
    ///
    /// Returns the list of now-unlinked header pointers whose backing
    /// allocations must be dropped by the caller (since `GcState` does not
    /// know the concrete type behind each header).
    pub fn mark_and_sweep(
        &mut self,
        roots: &[NonNull<GcHeader>],
        tracer: &GcTracer,
    ) -> Vec<NonNull<GcHeader>> {
        self.allocs_since_gc = 0;

        // Phase 1: Mark — paint all reachable objects Black.
        // Use an explicit worklist to avoid deep recursion.
        let mut worklist: Vec<NonNull<GcHeader>> = Vec::with_capacity(roots.len());
        for &root in roots {
            // SAFETY: root pointers are guaranteed valid by the caller.
            let hdr = unsafe { root.as_ref() };
            if hdr.mark() != GcMark::Black {
                hdr.set_mark(GcMark::Black);
                worklist.push(root);
            }
        }

        while let Some(ptr) = worklist.pop() {
            tracer(ptr, &mut |child_hdr| {
                if child_hdr.mark() != GcMark::Black {
                    child_hdr.set_mark(GcMark::Black);
                    worklist.push(NonNull::from(child_hdr));
                }
            });
        }

        // Phase 2: Sweep — collect all White (unmarked) objects.
        let mut to_free = Vec::new();
        let mut current = self.obj_list_head;

        while let Some(header_ptr) = current {
            // SAFETY: header_ptr is in the GC list and still allocated.
            let header = unsafe { header_ptr.as_ref() };
            current = header.next();

            if header.mark() == GcMark::Black {
                // Reachable — reset for next cycle.
                header.set_mark(GcMark::White);
            } else {
                // Unreachable — collect.
                to_free.push(header_ptr);
            }
        }

        // Unlink collected objects from the intrusive list.
        for &ptr in &to_free {
            // SAFETY: ptr is still linked (we haven't freed it yet).
            unsafe { self.unlink(ptr) };
        }

        to_free
    }

    /// Run the three-phase cycle collection algorithm (legacy).
    ///
    /// Returns the list of header pointers to free.
    ///
    /// This method relies on accurate reference counts, which the current
    /// VM does not maintain at every value-copy site. Prefer
    /// [`mark_and_sweep`](Self::mark_and_sweep) for actual collection.
    pub fn collect_cycles(&mut self, tracer: &GcTracer) -> Vec<NonNull<GcHeader>> {
        self.allocs_since_gc = 0;

        // Phase 1: Decrement - mark all as gray, decrement children
        self.phase_decrement(tracer);

        // Phase 2: Scan - re-increment from rooted objects
        self.phase_scan(tracer);

        // Phase 3: Sweep - collect unreachable objects
        self.phase_sweep()
    }

    fn phase_decrement(&self, tracer: &GcTracer) {
        let mut current = self.obj_list_head;
        while let Some(header_ptr) = current {
            let header = unsafe { header_ptr.as_ref() };
            header.set_mark(GcMark::Gray);

            // Decrement ref counts of all children
            tracer(header_ptr, &mut |child_header| {
                child_header.dec_ref();
            });

            current = header.next();
        }
    }

    fn phase_scan(&self, tracer: &GcTracer) {
        let mut current = self.obj_list_head;
        while let Some(header_ptr) = current {
            let header = unsafe { header_ptr.as_ref() };
            current = header.next();

            if header.mark() == GcMark::Gray && header.ref_count() > 0 {
                // This object is rooted externally - scan it
                self.scan_from(header_ptr, tracer);
            }
        }
    }

    fn scan_from(&self, root: NonNull<GcHeader>, tracer: &GcTracer) {
        let header = unsafe { root.as_ref() };
        header.set_mark(GcMark::Black);

        tracer(root, &mut |child_header| {
            child_header.inc_ref();
            if child_header.mark() != GcMark::Black {
                // Need to scan this child too - use the header's pointer
                let child_ptr = NonNull::from(child_header);
                // Recursively scan (in practice, QuickJS uses a worklist)
                unsafe { child_ptr.as_ref() }.set_mark(GcMark::Black);
            }
        });
    }

    fn phase_sweep(&mut self) -> Vec<NonNull<GcHeader>> {
        let mut to_free = Vec::new();
        let mut current = self.obj_list_head;

        while let Some(header_ptr) = current {
            let header = unsafe { header_ptr.as_ref() };
            current = header.next();

            if header.mark() == GcMark::Gray && header.ref_count() == 0 {
                // Unreachable cycle member - collect it
                to_free.push(header_ptr);
            }

            // Reset mark for next cycle
            header.set_mark(GcMark::White);
        }

        // Unlink collected objects
        for &ptr in &to_free {
            unsafe { self.unlink(ptr) };
        }

        to_free
    }
}

impl Default for GcState {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for GcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GcState")
            .field("obj_count", &self.obj_count)
            .field("allocs_since_gc", &self.allocs_since_gc)
            .field("gc_threshold", &self.gc_threshold)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::alloc::{Layout, alloc, dealloc};

    use super::*;

    /// A minimal GC-managed test object.
    #[repr(C)]
    struct TestObj {
        header: GcHeader,
        value: i32,
        child: Option<NonNull<TestObj>>,
    }

    impl GcThing for TestObj {
        fn gc_header(&self) -> &GcHeader {
            &self.header
        }

        fn trace(&self, visitor: &mut dyn FnMut(&GcHeader)) {
            if let Some(child) = self.child {
                visitor(unsafe { &child.as_ref().header });
            }
        }
    }

    fn alloc_test_obj(value: i32) -> NonNull<TestObj> {
        let layout = Layout::new::<TestObj>();
        let ptr = unsafe { alloc(layout) }.cast::<TestObj>();
        assert!(!ptr.is_null());
        unsafe {
            ptr.write(TestObj {
                header: GcHeader::new(GcObjType::JsObject),
                value,
                child: None,
            });
        }
        NonNull::new(ptr).expect("allocation failed")
    }

    fn free_test_obj(ptr: NonNull<TestObj>) {
        let layout = Layout::new::<TestObj>();
        unsafe { dealloc(ptr.as_ptr().cast(), layout) };
    }

    #[test]
    fn test_should_track_ref_count() {
        let header = GcHeader::new(GcObjType::JsObject);
        assert_eq!(header.ref_count(), 1);

        header.inc_ref();
        assert_eq!(header.ref_count(), 2);

        let new_count = header.dec_ref();
        assert_eq!(new_count, 1);
        assert_eq!(header.ref_count(), 1);
    }

    #[test]
    fn test_should_register_and_unlink_objects() {
        let mut gc = GcState::new();
        let obj1 = alloc_test_obj(1);
        let obj2 = alloc_test_obj(2);

        unsafe {
            gc.register(obj1.cast());
            gc.register(obj2.cast());
        }
        assert_eq!(gc.obj_count(), 2);

        unsafe { gc.unlink(obj1.cast()) };
        assert_eq!(gc.obj_count(), 1);

        unsafe { gc.unlink(obj2.cast()) };
        assert_eq!(gc.obj_count(), 0);

        free_test_obj(obj1);
        free_test_obj(obj2);
    }

    #[test]
    fn test_should_detect_gc_threshold() {
        let mut gc = GcState::new();
        gc.set_threshold(2);

        let obj1 = alloc_test_obj(1);
        unsafe { gc.register(obj1.cast()) };
        assert!(!gc.should_collect());

        let obj2 = alloc_test_obj(2);
        unsafe { gc.register(obj2.cast()) };
        assert!(gc.should_collect());

        unsafe {
            gc.unlink(obj1.cast());
            gc.unlink(obj2.cast());
        }
        free_test_obj(obj1);
        free_test_obj(obj2);
    }

    #[test]
    fn test_should_collect_simple_cycle() {
        let mut gc = GcState::new();

        // Create two objects pointing at each other
        let obj_a = alloc_test_obj(1);
        let obj_b = alloc_test_obj(2);

        // Make them point to each other
        unsafe {
            (*obj_a.as_ptr()).child = Some(obj_b);
            (*obj_b.as_ptr()).child = Some(obj_a);
        }

        // Both have ref_count = 1 from creation
        // Simulate: external code increments ref for the circular ref
        unsafe {
            obj_a.as_ref().header.inc_ref(); // ref_count = 2 (one external, one from obj_b)
            obj_b.as_ref().header.inc_ref(); // ref_count = 2 (one external, one from obj_a)
        }

        unsafe {
            gc.register(obj_a.cast());
            gc.register(obj_b.cast());
        }

        // Drop external references (decrement)
        unsafe {
            obj_a.as_ref().header.dec_ref(); // ref_count = 1 (only from obj_b)
            obj_b.as_ref().header.dec_ref(); // ref_count = 1 (only from obj_a)
        }

        // Now only the cycle keeps them alive
        let tracer = |header_ptr: NonNull<GcHeader>, visitor: &mut dyn FnMut(&GcHeader)| {
            // Find the TestObj from the header
            let obj_ptr: NonNull<TestObj> = header_ptr.cast();
            let obj = unsafe { obj_ptr.as_ref() };
            obj.trace(visitor);
        };

        let freed = gc.collect_cycles(&tracer);
        assert_eq!(freed.len(), 2, "Should collect both objects in the cycle");

        // Clean up the allocated memory
        free_test_obj(obj_a);
        free_test_obj(obj_b);
    }

    #[test]
    fn test_should_not_collect_rooted_objects() {
        let mut gc = GcState::new();

        let obj = alloc_test_obj(1);
        unsafe { gc.register(obj.cast()) };

        // Object has ref_count = 1 (externally rooted)
        let tracer = |_header_ptr: NonNull<GcHeader>, _visitor: &mut dyn FnMut(&GcHeader)| {
            // No children
        };

        let freed = gc.collect_cycles(&tracer);
        assert!(freed.is_empty(), "Should not collect rooted objects");

        unsafe { gc.unlink(obj.cast()) };
        free_test_obj(obj);
    }

    #[test]
    fn test_should_mark_and_sweep_unreachable() {
        let mut gc = GcState::new();

        let obj1 = alloc_test_obj(1);
        let obj2 = alloc_test_obj(2);
        let obj3 = alloc_test_obj(3);

        unsafe {
            gc.register(obj1.cast());
            gc.register(obj2.cast());
            gc.register(obj3.cast());
        }
        assert_eq!(gc.obj_count(), 3);

        // obj1 is a root, obj2 is reachable from obj1, obj3 is unreachable
        unsafe { (*obj1.as_ptr()).child = Some(obj2) };

        let tracer = |header_ptr: NonNull<GcHeader>, visitor: &mut dyn FnMut(&GcHeader)| {
            let obj_ptr: NonNull<TestObj> = header_ptr.cast();
            let obj = unsafe { obj_ptr.as_ref() };
            obj.trace(visitor);
        };

        let roots = vec![obj1.cast()];
        let freed = gc.mark_and_sweep(&roots, &tracer);

        assert_eq!(freed.len(), 1, "Should collect exactly obj3");
        assert_eq!(gc.obj_count(), 2, "Two objects should remain");

        // The freed pointer should be obj3's header
        assert_eq!(freed[0], obj3.cast());

        // Clean up
        unsafe {
            gc.unlink(obj1.cast());
            gc.unlink(obj2.cast());
        }
        free_test_obj(obj1);
        free_test_obj(obj2);
        free_test_obj(obj3);
    }

    #[test]
    fn test_should_mark_and_sweep_keep_all_rooted() {
        let mut gc = GcState::new();

        let obj1 = alloc_test_obj(1);
        let obj2 = alloc_test_obj(2);

        unsafe {
            gc.register(obj1.cast());
            gc.register(obj2.cast());
        }

        let tracer = |_header_ptr: NonNull<GcHeader>, _visitor: &mut dyn FnMut(&GcHeader)| {};

        // Both objects are roots — none should be freed
        let roots = vec![obj1.cast(), obj2.cast()];
        let freed = gc.mark_and_sweep(&roots, &tracer);
        assert!(freed.is_empty(), "All rooted objects should survive");
        assert_eq!(gc.obj_count(), 2);

        unsafe {
            gc.unlink(obj1.cast());
            gc.unlink(obj2.cast());
        }
        free_test_obj(obj1);
        free_test_obj(obj2);
    }

    #[test]
    fn test_should_mark_and_sweep_cycle_without_roots() {
        let mut gc = GcState::new();

        let obj_a = alloc_test_obj(1);
        let obj_b = alloc_test_obj(2);

        // Create a cycle: a -> b -> a
        unsafe {
            (*obj_a.as_ptr()).child = Some(obj_b);
            (*obj_b.as_ptr()).child = Some(obj_a);
        }

        unsafe {
            gc.register(obj_a.cast());
            gc.register(obj_b.cast());
        }

        let tracer = |header_ptr: NonNull<GcHeader>, visitor: &mut dyn FnMut(&GcHeader)| {
            let obj_ptr: NonNull<TestObj> = header_ptr.cast();
            let obj = unsafe { obj_ptr.as_ref() };
            obj.trace(visitor);
        };

        // No roots — the cycle should be collected
        let freed = gc.mark_and_sweep(&[], &tracer);
        assert_eq!(freed.len(), 2, "Both cycle members should be collected");
        assert_eq!(gc.obj_count(), 0);

        free_test_obj(obj_a);
        free_test_obj(obj_b);
    }
}
