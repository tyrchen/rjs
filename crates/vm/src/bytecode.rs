//! Bytecode data structures for compiled JavaScript functions.
//!
//! This module defines the compiled function representation ([`FunctionBytecode`]),
//! variable descriptors, closure capture information, and source location mapping.
//! It also provides low-level helpers for reading typed values from a bytecode stream.

use std::fmt;

use rjs_core::{Atom, GcHeader, GcObjType, GcThing, JsValue};

/// The kind of function, determining calling convention and `this` binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FuncKind {
    /// A normal `function` declaration or expression.
    Normal,
    /// A generator function (`function*`).
    Generator,
    /// An async function (`async function`).
    Async,
    /// An async generator function (`async function*`).
    AsyncGenerator,
    /// An arrow function (`=>`).
    Arrow,
    /// A method definition in an object or class.
    Method,
    /// A class constructor (`constructor() {}`).
    ClassConstructor,
    /// A derived class constructor (`class Foo extends Bar { constructor() {} }`).
    DerivedClassConstructor,
}

/// A variable definition in a function scope.
#[derive(Debug, Clone)]
pub struct VarDef {
    /// The variable name atom.
    pub name: Atom,
    /// The scope level where this variable is defined.
    pub scope_level: u16,
    /// Whether this is a lexical binding (`let`/`const`/`class`).
    pub is_lexical: bool,
    /// Whether this is a `const` binding.
    pub is_const: bool,
    /// Whether this variable is captured by a closure.
    pub is_captured: bool,
}

/// Describes how a closure variable is captured from an enclosing scope.
#[derive(Debug, Clone)]
pub enum ClosureSource {
    /// Captured from a local variable at the given index.
    Local(u16),
    /// Captured from a function argument at the given index.
    Arg(u16),
    /// Captured from the parent function's closure var at the given index.
    ParentRef(u16),
    /// Captured from a global variable.
    Global,
    /// Captured from a module-level variable at the given index.
    Module(u16),
}

/// A captured variable descriptor for closures.
#[derive(Debug, Clone)]
pub struct ClosureVar {
    /// The variable name atom.
    pub name: Atom,
    /// How this variable is captured.
    pub source: ClosureSource,
    /// Whether this is a lexical binding.
    pub is_lexical: bool,
    /// Whether this is a `const` binding.
    pub is_const: bool,
}

/// Compiled function bytecode: the result of compiling a JavaScript function.
///
/// This is a GC-managed object containing the bytecode instruction stream,
/// constant pool, variable definitions, and metadata needed for execution.
#[non_exhaustive]
pub struct FunctionBytecode {
    /// GC header (must be first field for pointer casting).
    pub header: GcHeader,
    /// The function name (or `Atom::NONE` for anonymous functions).
    pub name: Atom,
    /// The bytecode instruction stream.
    pub bytecode: Vec<u8>,
    /// Constant pool: values referenced by `PushConst` and similar opcodes.
    pub constants: Vec<JsValue>,
    /// Local variable definitions.
    pub var_defs: Vec<VarDef>,
    /// Closure variable descriptors.
    pub closure_vars: Vec<ClosureVar>,
    /// Number of declared parameters.
    pub arg_count: u16,
    /// Number of local variables (including temporaries).
    pub var_count: u16,
    /// Maximum operand stack depth needed.
    pub stack_size: u16,
    /// Source location table mapping PC to line/column.
    pub source_loc: SourceLocTable,
    /// The kind of function.
    pub func_kind: FuncKind,
    /// Whether the function runs in strict mode.
    pub is_strict: bool,
    /// Whether the function has a `.prototype` property.
    pub has_prototype: bool,
    /// Whether this is a derived class constructor.
    pub is_derived_class_constructor: bool,
    /// Whether the function has a simple parameter list (no destructuring/defaults).
    pub has_simple_parameter_list: bool,
    /// Whether the function needs a home object (for `super`).
    pub needs_home_object: bool,
}

impl FunctionBytecode {
    /// Create a new `FunctionBytecode` with the given name and function kind.
    ///
    /// All collections are initialized empty and numeric fields to zero/false.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::Atom;
    /// use rjs_vm::{FuncKind, FunctionBytecode};
    ///
    /// let bc = FunctionBytecode::new(Atom::NONE, FuncKind::Normal);
    /// assert_eq!(bc.func_kind, FuncKind::Normal);
    /// assert!(bc.bytecode.is_empty());
    /// ```
    pub fn new(name: Atom, func_kind: FuncKind) -> Self {
        Self {
            header: GcHeader::new(GcObjType::FunctionBytecode),
            name,
            bytecode: Vec::new(),
            constants: Vec::new(),
            var_defs: Vec::new(),
            closure_vars: Vec::new(),
            arg_count: 0,
            var_count: 0,
            stack_size: 0,
            source_loc: SourceLocTable::new(),
            func_kind,
            is_strict: false,
            has_prototype: false,
            is_derived_class_constructor: false,
            has_simple_parameter_list: true,
            needs_home_object: false,
        }
    }
}

impl GcThing for FunctionBytecode {
    fn gc_header(&self) -> &GcHeader {
        &self.header
    }

    fn trace(&self, visitor: &mut dyn FnMut(&GcHeader)) {
        // Trace constants that are GC-managed values
        for val in &self.constants {
            if val.has_ref_count()
                && let Some(ptr) = val.as_ptr()
                && !ptr.is_null()
            {
                // SAFETY: We checked has_ref_count and non-null; the pointer
                // points to a GC-managed allocation with a GcHeader prefix.
                let header = unsafe { &*(ptr.cast::<GcHeader>()) };
                visitor(header);
            }
        }
    }
}

impl fmt::Debug for FunctionBytecode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FunctionBytecode")
            .field("name", &self.name)
            .field("bytecode_len", &self.bytecode.len())
            .field("constants_len", &self.constants.len())
            .field("var_defs_len", &self.var_defs.len())
            .field("closure_vars_len", &self.closure_vars.len())
            .field("arg_count", &self.arg_count)
            .field("var_count", &self.var_count)
            .field("stack_size", &self.stack_size)
            .field("func_kind", &self.func_kind)
            .field("is_strict", &self.is_strict)
            .finish()
    }
}

/// Maps bytecode PC offsets to source line and column numbers.
///
/// Entries are stored sorted by PC offset for efficient binary search lookup.
#[derive(Debug, Clone, Default)]
pub struct SourceLocTable {
    entries: Vec<SourceLocEntry>,
}

/// A single entry mapping a bytecode PC to a source location.
#[derive(Debug, Clone)]
struct SourceLocEntry {
    /// Bytecode program counter offset.
    pc: u32,
    /// Source line number (1-based).
    line: u32,
    /// Source column number (0-based).
    col: u32,
}

impl SourceLocTable {
    /// Create a new empty source location table.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Add a mapping from a bytecode PC to a source location.
    ///
    /// Entries should be added in increasing PC order. If the new entry has
    /// the same line and column as the previous entry, it is deduplicated.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_vm::SourceLocTable;
    ///
    /// let mut table = SourceLocTable::new();
    /// table.add(0, 1, 0);
    /// table.add(5, 2, 4);
    /// assert_eq!(table.lookup(0), Some((1, 0)));
    /// assert_eq!(table.lookup(3), Some((1, 0)));
    /// assert_eq!(table.lookup(5), Some((2, 4)));
    /// ```
    pub fn add(&mut self, pc: u32, line: u32, col: u32) {
        // Deduplicate: skip if same line/col as previous entry
        if let Some(last) = self.entries.last()
            && last.line == line
            && last.col == col
        {
            return;
        }
        self.entries.push(SourceLocEntry { pc, line, col });
    }

    /// Look up the source location for a given bytecode PC.
    ///
    /// Returns the `(line, col)` of the last entry whose `pc` is `<= target_pc`,
    /// or `None` if no entry exists before this PC.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_vm::SourceLocTable;
    ///
    /// let mut table = SourceLocTable::new();
    /// table.add(0, 1, 0);
    /// table.add(10, 2, 5);
    ///
    /// assert_eq!(table.lookup(0), Some((1, 0)));
    /// assert_eq!(table.lookup(5), Some((1, 0)));
    /// assert_eq!(table.lookup(10), Some((2, 5)));
    /// assert_eq!(table.lookup(20), Some((2, 5)));
    /// ```
    pub fn lookup(&self, target_pc: u32) -> Option<(u32, u32)> {
        if self.entries.is_empty() {
            return None;
        }

        // Binary search for the last entry with pc <= target_pc
        let idx = match self.entries.binary_search_by_key(&target_pc, |e| e.pc) {
            Ok(i) => i,
            Err(0) => return None,
            Err(i) => i - 1,
        };

        let entry = &self.entries[idx];
        Some((entry.line, entry.col))
    }

    /// Get the number of entries in the table.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Check if the table is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

// --- Bytecode reader helpers ---

/// Read a `u8` from the bytecode stream at `*pc` and advance `*pc` by 1.
///
/// # Panics
///
/// Panics if `*pc >= bc.len()`.
#[inline]
pub fn read_u8(bc: &[u8], pc: &mut usize) -> u8 {
    let val = bc[*pc];
    *pc += 1;
    val
}

/// Read an `i8` from the bytecode stream at `*pc` and advance `*pc` by 1.
///
/// # Panics
///
/// Panics if `*pc >= bc.len()`.
#[inline]
pub fn read_i8(bc: &[u8], pc: &mut usize) -> i8 {
    let val = bc[*pc] as i8;
    *pc += 1;
    val
}

/// Read a big-endian `u16` from the bytecode stream at `*pc` and advance `*pc` by 2.
///
/// # Panics
///
/// Panics if `*pc + 1 >= bc.len()`.
#[inline]
pub fn read_u16(bc: &[u8], pc: &mut usize) -> u16 {
    let val = u16::from_be_bytes([bc[*pc], bc[*pc + 1]]);
    *pc += 2;
    val
}

/// Read a big-endian `i16` from the bytecode stream at `*pc` and advance `*pc` by 2.
///
/// # Panics
///
/// Panics if `*pc + 1 >= bc.len()`.
#[inline]
pub fn read_i16(bc: &[u8], pc: &mut usize) -> i16 {
    let val = i16::from_be_bytes([bc[*pc], bc[*pc + 1]]);
    *pc += 2;
    val
}

/// Read a big-endian `u32` from the bytecode stream at `*pc` and advance `*pc` by 4.
///
/// # Panics
///
/// Panics if `*pc + 3 >= bc.len()`.
#[inline]
pub fn read_u32(bc: &[u8], pc: &mut usize) -> u32 {
    let val = u32::from_be_bytes([bc[*pc], bc[*pc + 1], bc[*pc + 2], bc[*pc + 3]]);
    *pc += 4;
    val
}

/// Read a big-endian `i32` from the bytecode stream at `*pc` and advance `*pc` by 4.
///
/// # Panics
///
/// Panics if `*pc + 3 >= bc.len()`.
#[inline]
pub fn read_i32(bc: &[u8], pc: &mut usize) -> i32 {
    let val = i32::from_be_bytes([bc[*pc], bc[*pc + 1], bc[*pc + 2], bc[*pc + 3]]);
    *pc += 4;
    val
}

// --- Bytecode writer helpers ---

/// Write a `u8` to the bytecode stream.
#[inline]
pub fn write_u8(bc: &mut Vec<u8>, val: u8) {
    bc.push(val);
}

/// Write an `i8` to the bytecode stream.
#[inline]
pub fn write_i8(bc: &mut Vec<u8>, val: i8) {
    bc.push(val as u8);
}

/// Write a big-endian `u16` to the bytecode stream.
#[inline]
pub fn write_u16(bc: &mut Vec<u8>, val: u16) {
    bc.extend_from_slice(&val.to_be_bytes());
}

/// Write a big-endian `i16` to the bytecode stream.
#[inline]
pub fn write_i16(bc: &mut Vec<u8>, val: i16) {
    bc.extend_from_slice(&val.to_be_bytes());
}

/// Write a big-endian `u32` to the bytecode stream.
#[inline]
pub fn write_u32(bc: &mut Vec<u8>, val: u32) {
    bc.extend_from_slice(&val.to_be_bytes());
}

/// Write a big-endian `i32` to the bytecode stream.
#[inline]
pub fn write_i32(bc: &mut Vec<u8>, val: i32) {
    bc.extend_from_slice(&val.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_create_function_bytecode() {
        let bc = FunctionBytecode::new(Atom::NONE, FuncKind::Normal);
        assert_eq!(bc.func_kind, FuncKind::Normal);
        assert!(bc.bytecode.is_empty());
        assert!(bc.constants.is_empty());
        assert!(bc.var_defs.is_empty());
        assert!(bc.closure_vars.is_empty());
        assert_eq!(bc.arg_count, 0);
        assert_eq!(bc.var_count, 0);
        assert_eq!(bc.stack_size, 0);
        assert!(!bc.is_strict);
        assert!(bc.has_simple_parameter_list);
    }

    #[test]
    fn test_should_implement_gc_thing() {
        let bc = FunctionBytecode::new(Atom::NONE, FuncKind::Arrow);
        assert_eq!(bc.gc_header().obj_type(), GcObjType::FunctionBytecode);
        assert_eq!(bc.gc_header().ref_count(), 1);
    }

    #[test]
    fn test_should_trace_constant_pool() {
        let mut bc = FunctionBytecode::new(Atom::NONE, FuncKind::Normal);
        // Add non-refcounted values (should not be traced)
        bc.constants.push(JsValue::new_int(42));
        bc.constants.push(JsValue::UNDEFINED);

        let mut traced = 0u32;
        bc.trace(&mut |_header| {
            traced += 1;
        });
        assert_eq!(traced, 0, "Non-refcounted values should not be traced");
    }

    #[test]
    fn test_should_debug_format_function_bytecode() {
        let bc = FunctionBytecode::new(Atom::NONE, FuncKind::Async);
        let debug_str = format!("{bc:?}");
        assert!(debug_str.contains("FunctionBytecode"));
        assert!(debug_str.contains("Async"));
    }

    #[test]
    fn test_should_add_and_lookup_source_locations() {
        let mut table = SourceLocTable::new();
        table.add(0, 1, 0);
        table.add(5, 2, 4);
        table.add(10, 3, 8);

        assert_eq!(table.lookup(0), Some((1, 0)));
        assert_eq!(table.lookup(3), Some((1, 0)));
        assert_eq!(table.lookup(5), Some((2, 4)));
        assert_eq!(table.lookup(7), Some((2, 4)));
        assert_eq!(table.lookup(10), Some((3, 8)));
        assert_eq!(table.lookup(100), Some((3, 8)));
    }

    #[test]
    fn test_should_return_none_for_empty_source_loc() {
        let table = SourceLocTable::new();
        assert_eq!(table.lookup(0), None);
        assert!(table.is_empty());
    }

    #[test]
    fn test_should_return_none_for_pc_before_first_entry() {
        let mut table = SourceLocTable::new();
        table.add(5, 1, 0);
        assert_eq!(table.lookup(3), None);
    }

    #[test]
    fn test_should_deduplicate_source_locations() {
        let mut table = SourceLocTable::new();
        table.add(0, 1, 0);
        table.add(5, 1, 0); // same line/col, should be deduplicated
        table.add(10, 2, 0);
        assert_eq!(table.len(), 2);
    }

    #[test]
    fn test_should_read_u8() {
        let bc = vec![0x42];
        let mut pc = 0;
        assert_eq!(read_u8(&bc, &mut pc), 0x42);
        assert_eq!(pc, 1);
    }

    #[test]
    fn test_should_read_i8() {
        let bc = vec![0xFF]; // -1 as i8
        let mut pc = 0;
        assert_eq!(read_i8(&bc, &mut pc), -1);
        assert_eq!(pc, 1);
    }

    #[test]
    fn test_should_read_u16() {
        let bc = vec![0x01, 0x02];
        let mut pc = 0;
        assert_eq!(read_u16(&bc, &mut pc), 0x0102);
        assert_eq!(pc, 2);
    }

    #[test]
    fn test_should_read_i16() {
        let bc = vec![0xFF, 0xFE]; // -2 as i16 (big-endian)
        let mut pc = 0;
        assert_eq!(read_i16(&bc, &mut pc), -2);
        assert_eq!(pc, 2);
    }

    #[test]
    fn test_should_read_u32() {
        let bc = vec![0x00, 0x01, 0x02, 0x03];
        let mut pc = 0;
        assert_eq!(read_u32(&bc, &mut pc), 0x0001_0203);
        assert_eq!(pc, 4);
    }

    #[test]
    fn test_should_read_i32() {
        let bc = vec![0xFF, 0xFF, 0xFF, 0xFE]; // -2 as i32 (big-endian)
        let mut pc = 0;
        assert_eq!(read_i32(&bc, &mut pc), -2);
        assert_eq!(pc, 4);
    }

    #[test]
    fn test_should_read_sequential_values() {
        let bc = vec![0x0A, 0x00, 0x14, 0x00, 0x00, 0x00, 0x2A];
        let mut pc = 0;
        assert_eq!(read_u8(&bc, &mut pc), 0x0A);
        assert_eq!(read_u16(&bc, &mut pc), 0x0014);
        assert_eq!(read_i32(&bc, &mut pc), 0x0000_002A);
        assert_eq!(pc, 7);
    }

    #[test]
    fn test_should_write_u8() {
        let mut bc = Vec::new();
        write_u8(&mut bc, 0x42);
        assert_eq!(bc, vec![0x42]);
    }

    #[test]
    fn test_should_write_i8() {
        let mut bc = Vec::new();
        write_i8(&mut bc, -1);
        assert_eq!(bc, vec![0xFF]);
    }

    #[test]
    fn test_should_write_u16() {
        let mut bc = Vec::new();
        write_u16(&mut bc, 0x0102);
        assert_eq!(bc, vec![0x01, 0x02]);
    }

    #[test]
    fn test_should_write_i16() {
        let mut bc = Vec::new();
        write_i16(&mut bc, -2);
        assert_eq!(bc, vec![0xFF, 0xFE]);
    }

    #[test]
    fn test_should_write_u32() {
        let mut bc = Vec::new();
        write_u32(&mut bc, 0x0001_0203);
        assert_eq!(bc, vec![0x00, 0x01, 0x02, 0x03]);
    }

    #[test]
    fn test_should_write_i32() {
        let mut bc = Vec::new();
        write_i32(&mut bc, -2);
        assert_eq!(bc, vec![0xFF, 0xFF, 0xFF, 0xFE]);
    }

    #[test]
    fn test_should_round_trip_write_read() {
        let mut bc = Vec::new();
        write_u8(&mut bc, 42);
        write_i8(&mut bc, -10);
        write_u16(&mut bc, 1000);
        write_i16(&mut bc, -500);
        write_u32(&mut bc, 100_000);
        write_i32(&mut bc, -100_000);

        let mut pc = 0;
        assert_eq!(read_u8(&bc, &mut pc), 42);
        assert_eq!(read_i8(&bc, &mut pc), -10);
        assert_eq!(read_u16(&bc, &mut pc), 1000);
        assert_eq!(read_i16(&bc, &mut pc), -500);
        assert_eq!(read_u32(&bc, &mut pc), 100_000);
        assert_eq!(read_i32(&bc, &mut pc), -100_000);
        assert_eq!(pc, bc.len());
    }

    #[test]
    fn test_should_compare_func_kinds() {
        assert_ne!(FuncKind::Normal, FuncKind::Arrow);
        assert_eq!(FuncKind::Async, FuncKind::Async);
    }

    #[test]
    fn test_should_clone_var_def() {
        let vd = VarDef {
            name: Atom::NONE,
            scope_level: 0,
            is_lexical: true,
            is_const: true,
            is_captured: false,
        };
        let vd2 = vd.clone();
        assert_eq!(vd.name, vd2.name);
        assert_eq!(vd.is_lexical, vd2.is_lexical);
    }

    #[test]
    fn test_should_clone_closure_var() {
        let cv = ClosureVar {
            name: Atom::NONE,
            source: ClosureSource::Local(3),
            is_lexical: false,
            is_const: false,
        };
        let cv2 = cv.clone();
        assert_eq!(cv.name, cv2.name);
        assert!(!cv2.is_const);
    }

    #[test]
    fn test_should_debug_closure_source_variants() {
        let variants = [
            ClosureSource::Local(0),
            ClosureSource::Arg(1),
            ClosureSource::ParentRef(2),
            ClosureSource::Global,
            ClosureSource::Module(3),
        ];
        for v in &variants {
            let s = format!("{v:?}");
            assert!(!s.is_empty());
        }
    }
}
