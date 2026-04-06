# rjs - Architecture Design

## 1. Value Representation

### NaN Boxing (64-bit)

Like QuickJS, rjs uses NaN boxing to represent all JS values in a single `u64`. This is critical for performance -- avoiding heap allocation for primitives and keeping stack frames cache-friendly.

```rust
/// A JavaScript value. 64 bits, NaN-boxed.
///
/// Layout (64-bit):
///   - Float64: IEEE 754 double, stored with tag offset to avoid overlap
///   - Int32:   [TAG_INT (16 bits)] [0 (16 bits)] [i32 value (32 bits)]
///   - Bool:    [TAG_BOOL (16 bits)] [0 (16 bits)] [0 or 1 (32 bits)]
///   - Null:    [TAG_NULL (16 bits)] [0 (48 bits)]
///   - Undefined: [TAG_UNDEFINED (16 bits)] [0 (48 bits)]
///   - Pointer: [TAG_xxx (16 bits)] [pointer (48 bits)] (objects, strings, symbols, bigint)
///
/// Tags for pointer types are negative (high bit set) to distinguish from doubles.
/// Pointer tags: OBJECT=-1, STRING=-7, SYMBOL=-8, BIG_INT=-9
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct JsValue(u64);
```

**Tag Constants:**

```rust
const TAG_INT: i32 = 0;
const TAG_BOOL: i32 = 1;
const TAG_NULL: i32 = 2;
const TAG_UNDEFINED: i32 = 3;
const TAG_FLOAT64: i32 = 8;
const TAG_OBJECT: i32 = -1;
const TAG_STRING: i32 = -7;
const TAG_SYMBOL: i32 = -8;
const TAG_BIG_INT: i32 = -9;
```

**Design Decisions:**
- `JsValue` is `Copy` -- no implicit refcount changes on move
- Explicit `dup()` / `free()` or a `JsValueGuard` wrapper for refcounted values
- `JsValue::is_gc_type()` checks if tag is negative (pointer type requiring refcounting)

### Alternative Considered: Tagged Pointer

A tagged pointer scheme (3-bit tag, 61-bit payload) was considered but rejected because:
- NaN boxing stores f64 natively without conversion overhead
- QuickJS's NaN boxing is battle-tested and well-understood
- 48-bit pointer space is sufficient for all modern platforms

## 2. Object Model

### Shapes (Hidden Classes)

Objects use shapes for property metadata, matching QuickJS's design. Shapes are immutable and shared across objects with the same property layout.

```rust
/// Immutable property descriptor layout, shared across objects.
pub struct Shape {
    header: GcHeader,
    proto: Option<GcPtr<JsObject>>,
    properties: Box<[ShapeProperty]>,
    prop_hash: Box<[u32]>,           // Hash table for O(1) property lookup
    hash: u32,                        // Shape identity hash
    deleted_count: u32,
}

pub struct ShapeProperty {
    atom: Atom,
    flags: PropertyFlags,             // configurable, enumerable, writable, getter/setter
    hash_next: u32,                   // Chain in property hash table
}
```

### Object Structure

```rust
pub struct JsObject {
    header: GcHeader,
    shape: GcPtr<Shape>,
    properties: Vec<Property>,        // Values corresponding to shape slots
    class: ClassId,
    extensible: bool,
    data: ObjectData,                 // Union-like enum for class-specific data
}

pub enum ObjectData {
    None,
    Array(ArrayData),
    Function(FunctionData),
    BoundFunction(BoundFunctionData),
    ArrayBuffer(ArrayBufferData),
    Map(MapData),
    Set(SetData),
    Promise(PromiseData),
    Generator(GeneratorData),
    Proxy(ProxyData),
    RegExp(RegExpData),
    // ... other built-in types
}

pub enum Property {
    Value(JsValue),
    GetSet { getter: Option<GcPtr<JsObject>>, setter: Option<GcPtr<JsObject>> },
    VarRef(GcPtr<VarRef>),
    AutoInit { realm: GcPtr<JsContext>, id: u32, opaque: *mut () },
}
```

### Property Lookup

1. Hash the atom, index into `shape.prop_hash`
2. Walk `hash_next` chain in `shape.properties`
3. If found, index into `object.properties` at same slot
4. If not found, follow prototype chain via `shape.proto`

Shape transitions: when a property is added, a new shape is created (or found in a transition cache). Objects sharing the old shape are unaffected.

## 3. Memory Management

### Reference Counting + Cycle Collection

rjs uses reference counting for deterministic cleanup with a cycle-detecting GC for circular references, matching QuickJS's approach.

```rust
pub struct GcHeader {
    ref_count: Cell<u32>,
    gc_mark: Cell<GcMark>,
    gc_obj_type: GcObjType,
    // Intrusive linked list for GC traversal
    gc_prev: Cell<Option<NonNull<GcHeader>>>,
    gc_next: Cell<Option<NonNull<GcHeader>>>,
}

pub struct GcPtr<T> {
    ptr: NonNull<T>,  // T must start with GcHeader
}
```

**Cycle Collection Algorithm (3-phase):**

1. **Decrement Phase**: For every GC object, decrement ref counts of all children. Objects reaching zero are suspected cycles.
2. **Scan Phase**: Starting from objects still referenced externally (ref_count > 0 after decrement), re-increment children. These are reachable.
3. **Sweep Phase**: Any object still at ref_count == 0 is in an unreachable cycle. Free them.

**GC Trigger**: Run cycle collection when total allocations since last GC exceed a configurable threshold (default: 256 objects).

**Weak References**: `WeakRef<T>` stores a raw pointer + generation counter. Cleared during sweep phase.

### Why Not Tracing GC?

- Reference counting gives deterministic finalization (important for embedding)
- QuickJS proves this approach works well for JS engines
- Cycle collection handles the one weakness of refcounting
- Simpler implementation than a full tracing GC
- No stop-the-world pauses for non-cyclic workloads

## 4. Atom System (String Interning)

```rust
/// Interned string identifier. 32-bit index into the atom table.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Atom(u32);

pub struct AtomTable {
    entries: Vec<Option<AtomEntry>>,
    hash_table: Vec<u32>,             // hash -> atom index
    free_list: Vec<u32>,              // Recycled atom slots
}

struct AtomEntry {
    string: JsString,
    hash: u32,
    hash_next: u32,
    ref_count: u32,
    atom_type: AtomType,              // Regular, Symbol, PrivateName
}
```

Pre-defined atoms for keywords and well-known strings (0..~150) are allocated at startup and never freed.

## 5. String Representation

```rust
pub enum JsString {
    /// Latin-1 encoded (1 byte per char), for ASCII-only strings
    Latin1(JsStringInner<u8>),
    /// UTF-16 encoded (2 bytes per char), for strings with non-Latin1 chars
    Utf16(JsStringInner<u16>),
}

pub struct JsStringInner<T> {
    header: GcHeader,
    hash: u32,
    data: Box<[T]>,
}
```

**Rope optimization**: For string concatenation hot paths, use a rope structure that lazily flattens:

```rust
pub enum JsStringRepr {
    Flat(JsString),
    Rope { left: GcPtr<JsStringRepr>, right: GcPtr<JsStringRepr>, len: u32, depth: u8 },
}
```

Flatten when: depth exceeds threshold (16), or when character-level access is needed.

## 6. Bytecode Design

### Instruction Format

Variable-length instructions (1-9 bytes), stack-based VM. Matches QuickJS's opcode set for proven semantics.

```rust
#[repr(u8)]
pub enum OpCode {
    // Stack manipulation
    Push0 = 0, Push1, PushI8, PushI16, PushI32,
    PushConst, PushAtom, PushUndefined, PushNull, PushTrue, PushFalse,
    Dup, Drop, Nip, Swap, Rot3L, Rot3R, Insert3,

    // Variable access (short forms for slots 0-3)
    GetLoc0, GetLoc1, GetLoc2, GetLoc3, GetLoc,
    PutLoc0, PutLoc1, PutLoc2, PutLoc3, PutLoc,
    GetArg0, GetArg1, GetArg2, GetArg3, GetArg,
    PutArg0, PutArg1, PutArg2, PutArg3, PutArg,
    GetVarRef, PutVarRef,

    // Property access
    GetField, PutField, DefineField,
    GetArrayEl, PutArrayEl,
    GetSuperValue, PutSuperValue,
    GetPrivateField, PutPrivateField,

    // Arithmetic
    Add, Sub, Mul, Div, Mod, Pow, Neg, Inc, Dec, PostInc, PostDec,

    // Bitwise
    BitAnd, BitOr, BitXor, BitNot, Shl, Sar, Shr,

    // Comparison
    Lt, Lte, Gt, Gte, Eq, Neq, StrictEq, StrictNeq,
    IsUndefined, IsNull, IsObject, IsFunction, TypeOf, InstanceOf, In,

    // Control flow
    IfTrue, IfFalse, Goto, Return, Throw, ThrowError,
    Call0, Call1, Call2, Call3, Call,
    TailCall, CallMethod, CallConstructor,

    // Object/class
    Object, Array, ArrayFrom, Regexp,
    DefineClass, DefineMethod,
    GetSuper, CheckBrand,

    // Iterator/async
    ForOfStart, ForOfNext, ForAwaitOfStart,
    Yield, YieldStar, Await,

    // Exception handling
    Catch, Finally, Gosub, Ret,

    // Module
    Import, ImportMeta,

    // Scope (intermediate, resolved before execution)
    ScopeGetVar, ScopePutVar, ScopeDefineVar,
    EnterScope, LeaveScope,
}
```

### Function Bytecode

```rust
pub struct FunctionBytecode {
    header: GcHeader,
    name: Atom,
    bytecode: Box<[u8]>,
    constants: Box<[JsValue]>,        // Constant pool
    var_defs: Box<[VarDef]>,          // Local variable descriptors
    closure_vars: Box<[ClosureVar]>,  // Captured variable descriptors
    arg_count: u16,
    var_count: u16,
    stack_size: u16,
    source_loc: SourceLocTable,       // PC -> line/column mapping
    func_kind: FuncKind,              // Normal, Generator, Async, AsyncGenerator
    is_strict: bool,
    has_prototype: bool,
    realm: GcPtr<JsContext>,
}

pub enum FuncKind {
    Normal,
    Generator,
    Async,
    AsyncGenerator,
    Arrow,
    Method,
    ClassConstructor,
    DerivedClassConstructor,
}
```

## 7. Interpreter Loop

### Dispatch Strategy

Use a `match`-based dispatch as the baseline, with a computed-goto equivalent via function pointer table behind a feature flag.

```rust
pub fn execute(ctx: &mut JsContext, func: &FunctionBytecode) -> Result<JsValue> {
    let mut pc: usize = 0;
    let mut stack = StackFrame::new(func.stack_size);

    loop {
        let op = OpCode::from_u8(func.bytecode[pc]);
        pc += 1;

        match op {
            OpCode::Push0 => stack.push(JsValue::int(0)),
            OpCode::PushI32 => {
                let val = read_i32(&func.bytecode, &mut pc);
                stack.push(JsValue::int(val));
            }
            OpCode::Add => {
                let rhs = stack.pop();
                let lhs = stack.pop();
                stack.push(js_add(ctx, lhs, rhs)?);
            }
            OpCode::GetField => {
                let atom = read_atom(&func.bytecode, &mut pc);
                let obj = stack.pop();
                stack.push(js_get_property(ctx, obj, atom)?);
            }
            OpCode::Call => {
                let argc = read_u16(&func.bytecode, &mut pc);
                // ... call handling
            }
            OpCode::Return => {
                return Ok(stack.pop());
            }
            // ... ~200+ opcodes
        }
    }
}
```

### Performance Considerations

- **Inline fast paths**: Arithmetic on two i32 values should avoid function calls
- **Type specialization**: Common patterns like `i32 + i32`, `string + string` get dedicated fast paths
- **Stack frame reuse**: Tail calls reuse the current frame
- **Constant folding in bytecode**: Compiler emits optimized sequences

## 8. Parser & Compiler

### Direct Compilation (No AST)

Like QuickJS, rjs compiles directly from source to bytecode in a single pass. No AST intermediate representation.

**Rationale:**
- Lower memory usage (no AST allocation)
- Faster compilation (single pass)
- QuickJS proves this approach handles full ES2024+
- Trade-off: harder to implement cross-function optimizations (acceptable for interpreter-only)

### Parser Architecture

```rust
pub struct Parser<'src> {
    source: &'src [u8],
    pos: usize,
    line: u32,
    col: u32,
    token: Token,
    prev_token_end: usize,
    func_stack: Vec<FunctionDef>,     // Nested function compilation
    is_module: bool,
    strict_mode: bool,
}

pub struct FunctionDef {
    bytecode: DynBuf,
    constants: Vec<JsValue>,
    vars: Vec<VarDef>,
    closure_vars: Vec<ClosureVar>,
    scopes: Vec<Scope>,
    labels: Vec<Label>,
    arg_count: u16,
    func_kind: FuncKind,
}
```

### Compilation Phases

1. **Tokenization + Parsing + Bytecode Emission** (single pass)
   - Recursive descent parser with Pratt parsing for expressions
   - Emits preliminary bytecode with scope-relative variable references
   - Uses intermediate opcodes (`ScopeGetVar`, `ScopePutVar`)

2. **Variable Resolution** (post-parse)
   - Resolves scope opcodes to specific `GetLoc`/`PutLoc`/`GetVarRef`/etc.
   - Determines which variables are captured by closures
   - Dead code elimination for unreachable finalizers
   - Peephole optimizations

3. **Label Resolution**
   - Resolves jump labels to absolute bytecode offsets
   - Selects optimal jump width (8-bit, 16-bit, 32-bit)

4. **Stack Size Computation**
   - BFS over control flow graph
   - Computes maximum stack depth
   - Validates no underflow/overflow

5. **Short Opcode Optimization**
   - Replace `GetLoc(0)` with `GetLoc0`, `Call(2)` with `Call2`, etc.
   - Reduces bytecode size ~30-50%

## 9. Closures

```rust
pub struct VarRef {
    header: GcHeader,
    value: JsValue,                   // The actual value (when detached)
    is_detached: bool,                // true = value is on heap; false = points to stack
}

pub struct ClosureVar {
    name: Atom,
    source: ClosureSource,
    is_lexical: bool,
    is_const: bool,
}

pub enum ClosureSource {
    Local(u16),          // Local var in parent
    Arg(u16),            // Argument in parent
    ParentRef(u16),      // Already a closure var in parent
    Global,              // Global variable
    Module(u16),         // Module-level variable
}
```

When a function exits, any `VarRef` that was captured by a child closure is "detached" -- its value is copied from the stack to the heap-allocated `VarRef.value` field.

## 10. Module System

```rust
pub struct ModuleDef {
    header: GcHeader,
    name: Atom,
    status: ModuleStatus,
    imports: Vec<ImportEntry>,
    exports: Vec<ExportEntry>,
    star_exports: Vec<StarExportEntry>,
    required_modules: Vec<GcPtr<ModuleDef>>,
    func_obj: JsValue,               // Module function (JS) or init_func (native)
    namespace: JsValue,              // Module namespace object (lazy)
    has_tla: bool,                   // Top-level await
    eval_promise: JsValue,           // For async evaluation
}

pub enum ModuleStatus {
    Unlinked,
    Linking,
    Linked,
    Evaluating,
    EvaluatingAsync,
    Evaluated,
    Error(JsValue),
}
```

Module loading pipeline:
1. `load_module(specifier)` -> normalize path -> load source
2. Parse source -> create `FunctionBytecode` for module body
3. `link_module()` -> resolve dependencies (DFS with cycle detection via Tarjan's)
4. `evaluate_module()` -> execute module function, populate exports

## 11. RegExp Engine

Separate `rjs-regexp` crate with its own bytecode format:

```rust
pub struct CompiledRegExp {
    bytecode: Box<[u8]>,
    flags: RegExpFlags,
    capture_count: u16,
    stack_size: u16,
    named_groups: Option<Vec<(String, u16)>>,
}
```

**Engine type**: Backtracking NFA (matching QuickJS's approach).

Opcodes: char matching, assertions, splits (for alternation), quantifier loops, capture save/restore, lookahead/lookbehind.

**Safety**: Interrupt counter to prevent ReDoS. Configurable step limit.

## 12. Unicode Support

Separate `rjs-unicode` crate with:
- Compressed Unicode property tables (binary search on packed u32 entries)
- Case conversion (upper, lower, title) with multi-character expansion
- Normalization (NFC, NFD, NFKC, NFKD)
- Character classification (ID_Start, ID_Continue, etc.)
- Unicode-aware regex character classes

## 13. Runtime & Context

```rust
pub struct JsRuntime {
    atom_table: AtomTable,
    classes: Vec<ClassDef>,
    gc_state: GcState,
    job_queue: VecDeque<Job>,         // Microtask queue (Promise jobs)
    module_loader: Box<dyn ModuleLoader>,
    module_resolver: Box<dyn ModuleResolver>,
    malloc_state: MallocState,        // Memory tracking/limits
    interrupt_handler: Option<Box<dyn Fn() -> bool>>,
}

pub struct JsContext {
    runtime: Rc<RefCell<JsRuntime>>,  // Shared runtime
    global_obj: GcPtr<JsObject>,
    builtins: Builtins,               // Cached constructors/prototypes
    loaded_modules: HashMap<Atom, GcPtr<ModuleDef>>,
    current_exception: Option<JsValue>,
}

pub struct StackFrame {
    prev: Option<Box<StackFrame>>,
    func: JsValue,
    arg_buf: Vec<JsValue>,
    var_buf: Vec<JsValue>,
    var_refs: Vec<Option<GcPtr<VarRef>>>,
    pc: usize,
    stack: Vec<JsValue>,
    is_strict: bool,
}
```

## 14. Error Handling Strategy

- Parser errors: `ParseError` with source location, recovered into `JsValue` exceptions
- Runtime errors: `Result<JsValue, JsError>` throughout the interpreter
- GC errors: OOM triggers `JsError::OutOfMemory`
- All errors carry stack traces when debug info is available

## 15. Performance-Critical Design Decisions

| Decision | Rationale |
|----------|-----------|
| NaN boxing | Same as QuickJS; avoids heap allocation for primitives |
| Shape-based objects | Proven fast property access with shape sharing |
| Ref counting + cycle GC | Deterministic finalization, low pause times |
| Direct compilation (no AST) | Fast compile, low memory |
| Stack-based VM | Simpler than register-based, compact bytecode |
| Latin1/UTF16 dual strings | Memory efficient for ASCII-heavy workloads |
| Rope concatenation | O(1) string concat for hot paths |
| Inline caches (future) | Shape-based IC slots for hot property accesses |
