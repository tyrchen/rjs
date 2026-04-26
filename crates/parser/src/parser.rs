//! Recursive-descent JavaScript parser with direct bytecode emission.
//!
//! The parser reads tokens from the [`Lexer`] and emits bytecode into a
//! [`ParsedFunction`]. It uses Pratt parsing for expressions with correct
//! operator precedence. Statement parsing covers `var`/`let`/`const`,
//! `if`/`else`, `while`, `do-while`, `for`, `return`, `throw`,
//! `try`/`catch`/`finally`, `switch`, and block statements.

use rjs_core::{JsBigInt, JsString, JsTag, JsValue};

use crate::{
    error::{ParseError, TokenDisplay},
    lexer::Lexer,
    token::{Token, is_reserved_word, is_strict_mode_reserved_word},
};

/// Format an f64 as a JavaScript Number.toString(10) result.
///
/// Uses `ryu_js` for spec-compliant formatting (e.g. `0.0000001` -> `"1e-7"`).
fn js_format_number(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_owned();
    }
    if n.is_infinite() {
        return if n > 0.0 {
            "Infinity".to_owned()
        } else {
            "-Infinity".to_owned()
        };
    }
    if n == 0.0 {
        return "0".to_owned();
    }
    // Integer-valued floats: no decimal
    if n.fract() == 0.0 && n.abs() < 1e20 && n.abs() < (1_u64 << 53) as f64 {
        #[allow(clippy::cast_possible_truncation)]
        let i = n as i64;
        return i.to_string();
    }
    let mut buf = ryu_js::Buffer::new();
    buf.format(n).to_owned()
}

/// Describes the target of a left-hand-side expression for assignment.
#[derive(Debug)]
enum LhsTarget {
    /// A local variable at the given slot index.
    Local(u16),
    /// A global variable with the given constant-pool index.
    Global(u32),
    /// A closure variable (VarRef) at the given closure_vars index.
    VarRef(u16),
    /// A property access: the bytecode before the trailing GetProp pushes the
    /// object, and `atom_idx` is the constant-pool index of the property name.
    /// `obj_end` is the byte offset where the GetProp opcode begins (so we can
    /// truncate and re-emit SetProp).
    Property { obj_end: usize, atom_idx: u32 },
    /// A computed element access: the bytecode before the trailing GetElem pushes
    /// the object and key. `elem_start` is the byte offset where the GetElem
    /// opcode begins.
    Element { elem_start: usize },
    /// A private field access: `obj.#field`. `obj_end` is the byte offset where
    /// the `PrivateGet` opcode begins; `atom_idx` is the private name atom.
    PrivateProperty { obj_end: usize, atom_idx: u32 },
    /// A variable accessed through a `with` scope chain.
    WithVar(u32),
    /// A local variable read via the with-scope chain (compile-time resolved
    /// to a local, but a `with(...)` in scope may shadow it at runtime).
    LocalInWith { atom_idx: u32, local_idx: u16 },
    /// Unknown or unsupported LHS.
    Unknown,
}

/// A saved snapshot for re-parsing a default expression inside the function
/// body scope. We need both the lexer position (just past the first token of
/// the default) AND that first token itself, since `Lexer::save_pos` only
/// captures the byte offset, not the already-tokenised lookahead.
#[derive(Debug, Clone)]
struct DefaultExprRange {
    /// Lexer position just past the first token of the default expression.
    lex_after_first: crate::lexer::LexerPos,
    /// The first token of the default expression.
    first_token: Token,
    /// Whether a newline preceded the first token.
    had_newline: bool,
}

/// A function parameter specification.
#[derive(Debug, Clone)]
enum ParamSpec {
    Ident(String),
    /// An identifier parameter with a default expression. The default is
    /// captured as a lexer-position range so it can be re-parsed inside the
    /// function-body scope (where it must reference the inner constant pool).
    IdentDefault(String, DefaultExprRange),
    Pattern(BindingPattern),
    /// A destructuring parameter with a default expression (e.g. `([x] = [])`).
    PatternDefault(BindingPattern, DefaultExprRange),
    /// A rest parameter (`...name`). Treated as a non-simple parameter.
    Rest(String),
}

/// Compute ES spec `[[FunctionLength]]`: count of parameters before the first
/// one with a default value. Rest parameters don't count.
fn compute_fn_length(params: &[ParamSpec]) -> u16 {
    let mut count: u16 = 0;
    for p in params {
        match p {
            ParamSpec::Ident(_) | ParamSpec::Pattern(_) => count += 1,
            ParamSpec::IdentDefault(_, _)
            | ParamSpec::PatternDefault(_, _)
            | ParamSpec::Rest(_) => break,
        }
    }
    count
}

/// A binding pattern for destructuring (array or object).
#[derive(Debug, Clone)]
enum BindingPattern {
    Array {
        elements: Vec<ArrayPatternElement>,
        rest: Option<Box<BindingTarget>>,
    },
    Object {
        properties: Vec<ObjectPatternProperty>,
        rest: Option<String>,
    },
}

/// Pre-compiled default expression for a destructuring binding. Carries the
/// bytecode together with any nested functions it references. Constants are
/// kept in the enclosing function's constant pool so bytecode indices are
/// already absolute and need no relocation.
#[derive(Debug, Clone)]
struct DefaultBytecode {
    code: Vec<u8>,
    functions: Vec<ParsedFunction>,
    /// Original starting index of the captured functions in the enclosing
    /// function table, used to compute a relocation delta on re-emission.
    func_start: usize,
}

/// Collect all bound names from a parameter list (including names inside
/// destructuring patterns) for duplicate detection.
fn collect_param_bound_names(params: &[ParamSpec]) -> Vec<String> {
    let mut names = Vec::new();
    for p in params {
        match p {
            ParamSpec::Ident(n) | ParamSpec::IdentDefault(n, _) | ParamSpec::Rest(n) => {
                names.push(n.clone());
            }
            ParamSpec::Pattern(pat) | ParamSpec::PatternDefault(pat, _) => {
                collect_pattern_bound_names(pat, &mut names);
            }
        }
    }
    names
}

/// Collect all bound names from a binding pattern.
fn collect_pattern_bound_names(pattern: &BindingPattern, names: &mut Vec<String>) {
    match pattern {
        BindingPattern::Array { elements, rest } => {
            for elem in elements {
                if let ArrayPatternElement::Element { target, .. } = elem {
                    collect_target_bound_names(target, names);
                }
            }
            if let Some(rest_target) = rest {
                collect_target_bound_names(rest_target, names);
            }
        }
        BindingPattern::Object { properties, rest } => {
            for prop in properties {
                collect_target_bound_names(&prop.target, names);
            }
            if let Some(rest_name) = rest {
                names.push(rest_name.clone());
            }
        }
    }
}

/// Collect bound names from a binding target.
fn collect_target_bound_names(target: &BindingTarget, names: &mut Vec<String>) {
    match target {
        BindingTarget::Ident(n) => names.push(n.clone()),
        BindingTarget::Pattern(pat) => collect_pattern_bound_names(pat, names),
        BindingTarget::MemberExpr { .. } => {}
    }
}

/// Check if a binding pattern contains any default-value expressions.
fn pattern_has_default(pattern: &BindingPattern) -> bool {
    match pattern {
        BindingPattern::Array { elements, .. } => elements.iter().any(|e| {
            matches!(
                e,
                ArrayPatternElement::Element {
                    default: Some(_),
                    ..
                }
            )
        }),
        BindingPattern::Object { properties, .. } => properties.iter().any(|p| p.default.is_some()),
    }
}

/// A single element of an array destructuring pattern.
#[derive(Debug, Clone)]
enum ArrayPatternElement {
    /// An elision/hole, e.g. the middle of `[a, , c]`.
    Hole,
    /// A binding with an optional default value. The default is pre-compiled
    /// bytecode that evaluates to the default value.
    Element {
        target: BindingTarget,
        default: Option<DefaultBytecode>,
    },
}

/// A property of an object destructuring pattern.
#[derive(Debug, Clone)]
struct ObjectPatternProperty {
    key: String,
    target: BindingTarget,
    default: Option<DefaultBytecode>,
    /// Pre-compiled bytecode for a computed property key (`[expr]`). When
    /// present, the `key` field is a placeholder and should be ignored; the
    /// bytecode leaves the computed key value on the stack.
    computed_key_bytecode: Option<Vec<u8>>,
}

/// The target of a destructuring binding: an identifier, nested pattern, or
/// member expression (only valid in assignment destructuring, not declarations).
#[derive(Debug, Clone)]
enum BindingTarget {
    Ident(String),
    Pattern(Box<BindingPattern>),
    /// A pre-compiled member expression target (e.g. `x.y` or `x[0]`).
    /// The bytecode pushes `... obj` (for property access) or
    /// `... obj key` (for element access) onto the stack. Constants
    /// referenced by the bytecode remain in the enclosing function's
    /// constant pool, so indices are valid without adjustment.
    MemberExpr {
        /// Bytecode to evaluate everything except the final get.
        object_bytecode: Vec<u8>,
        /// `true` when the target ends with `GetElem` (computed), `false`
        /// for `GetProp` (named).
        is_elem: bool,
        /// For named access (`GetProp`), the constant pool atom index of
        /// the property name.
        prop_atom: u32,
    },
}

/// Bytecode opcodes emitted by the parser.
///
/// These are preliminary opcodes that will be consumed by the VM interpreter.
/// Each opcode is a single byte, optionally followed by operand bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    /// No operation.
    Nop = 0,
    /// Push a constant from the constant pool: `LoadConst <u32 index>`.
    LoadConst = 1,
    /// Push `undefined` onto the stack.
    LoadUndefined = 2,
    /// Push `null` onto the stack.
    LoadNull = 3,
    /// Push `true` onto the stack.
    LoadTrue = 4,
    /// Push `false` onto the stack.
    LoadFalse = 5,
    /// Push `this` onto the stack.
    LoadThis = 6,
    /// Load a local variable: `GetLocal <u16 index>`.
    GetLocal = 7,
    /// Store into a local variable: `SetLocal <u16 index>`.
    SetLocal = 8,
    /// Load a global variable by name: `GetGlobal <u32 atom>`.
    GetGlobal = 9,
    /// Store into a global variable: `SetGlobal <u32 atom>`.
    SetGlobal = 10,
    /// Get a property: `GetProp <u32 atom>`.
    GetProp = 11,
    /// Set a property: `SetProp <u32 atom>`.
    SetProp = 12,
    /// Get a computed property (key on stack).
    GetElem = 13,
    /// Set a computed property (key and value on stack).
    SetElem = 14,
    /// Binary add.
    Add = 20,
    /// Binary subtract.
    Sub = 21,
    /// Binary multiply.
    Mul = 22,
    /// Binary divide.
    Div = 23,
    /// Binary modulo.
    Mod = 24,
    /// Binary exponentiation.
    Pow = 25,
    /// Bitwise AND.
    BitAnd = 26,
    /// Bitwise OR.
    BitOr = 27,
    /// Bitwise XOR.
    BitXor = 28,
    /// Left shift.
    Shl = 29,
    /// Signed right shift.
    Shr = 30,
    /// Unsigned right shift.
    UShr = 31,
    /// Strict equality `===`.
    StrictEq = 32,
    /// Strict inequality `!==`.
    StrictNe = 33,
    /// Abstract equality `==`.
    Eq = 34,
    /// Abstract inequality `!=`.
    Ne = 35,
    /// Less than.
    Lt = 36,
    /// Less than or equal.
    Le = 37,
    /// Greater than.
    Gt = 38,
    /// Greater than or equal.
    Ge = 39,
    /// `instanceof` operator.
    InstanceOf = 40,
    /// `in` operator.
    In = 41,
    /// Unary negate.
    Neg = 50,
    /// Unary plus (to-number).
    Pos = 51,
    /// Logical NOT.
    Not = 52,
    /// Bitwise NOT.
    BitNot = 53,
    /// `typeof` operator.
    TypeOf = 54,
    /// `void` operator.
    Void = 55,
    /// `delete` operator on property.
    Delete = 56,
    /// Pre/post increment: `Inc`.
    Inc = 57,
    /// Pre/post decrement: `Dec`.
    Dec = 58,
    /// Unconditional jump: `Jump <i32 offset>`.
    Jump = 60,
    /// Jump if top of stack is falsy: `JumpIfFalse <i32 offset>`.
    JumpIfFalse = 61,
    /// Jump if top of stack is truthy: `JumpIfTrue <i32 offset>`.
    JumpIfTrue = 62,
    /// Call a function: `Call <u16 argc>`.
    Call = 70,
    /// Call a method after a `GetProp`: pops `argc` args, then the method
    /// value, then the receiver (the value the method was fetched from).
    /// Emitted for the `obj.method(args)` pattern so argument evaluation
    /// that clobbers `last_prop_receiver` cannot corrupt the `this` binding.
    CallMethod = 142,
    /// `CallMethod` variant for spread-argument calls. The stack layout is
    /// `... receiver method argsArr`; pops argsArr, method, and receiver.
    CallMethodSpread = 143,
    /// Call super constructor with spread arguments.
    /// Stack: ... argsArr -> ... this
    /// No additional operands.
    SuperCallSpread = 144,
    /// Call with `new`: `New <u16 argc>`.
    CallNew = 71,
    /// Return from function.
    Return = 72,
    /// Throw an exception.
    Throw = 73,
    /// Call a function whose argument list is supplied as a single array on
    /// the stack (used by spread calls): `CallSpread`. Stack: ... fn argsArr.
    CallSpread = 74,
    /// Pop the top of the stack.
    Pop = 80,
    /// Duplicate the top of the stack.
    Dup = 81,
    /// Duplicate the top two stack elements.
    Dup2 = 83,
    /// Swap the top two stack values.
    Swap = 82,
    /// Create an empty object.
    NewObject = 90,
    /// Create an array with N elements: `NewArray <u16 count>`.
    NewArray = 91,
    /// Append a single element to an array on the stack. Stack: ... arr val -> ... arr.
    ArrayAppend = 94,
    /// Spread an iterable (array) onto an array on the stack. Stack: ... arr iter -> ... arr.
    ArrayAppendSpread = 99,
    /// Define a property on an object (key, value on stack).
    DefineProperty = 92,
    /// Create a closure from a nested function: `MakeClosure <u32 index>`.
    MakeClosure = 93,
    /// Access `import.meta` object.
    ImportMeta = 95,
    /// Dynamic `import()` expression: `DynamicImport`.
    DynamicImport = 96,
    /// Enter a `with` scope: pops object from stack, pushes onto with-scope chain.
    EnterWith = 97,
    /// Leave a `with` scope: pops from the with-scope chain.
    LeaveWith = 98,
    /// Push exception handler: `PushCatch <i32 catch_offset>`.
    PushCatch = 100,
    /// Push a pure-finally handler: `PushFinally <i32 finally_offset>`.
    /// Identical encoding to [`Op::PushCatch`] but the runtime records the
    /// handler as a finally (so abrupt-return signals unwind through it).
    PushFinally = 110,
    /// Pop exception handler.
    PopCatch = 101,
    /// Push the caught exception value.
    GetException = 102,
    /// Enter a `finally` block.
    EnterFinally = 103,
    /// Leave a `finally` block.
    LeaveFinally = 104,
    /// Get an iterator from the value on top of the stack.
    /// Pops the iterable, pushes a built-in iterator object.
    GetIterator = 105,
    /// Pop an iterator and push a result object `{value, done}` from `next()`.
    IteratorNext = 106,
    /// Initial suspend at the start of a generator function body. Causes
    /// the current frame to yield back `undefined` to the caller of the
    /// generator function so that invoking a generator returns a suspended
    /// generator object without running the body. 1 byte.
    InitialYield = 107,
    /// Suspend the current generator frame, yielding the top-of-stack value
    /// as `{ value, done: false }`. On resume, the value passed to `next(v)`
    /// is pushed onto the stack. 1 byte.
    Yield = 108,
    /// Return from a generator frame with the top-of-stack value, producing
    /// `{ value, done: true }`. 1 byte.
    GeneratorReturn = 109,
    // --- Class opcodes (Phase C) ---
    /// Create a class constructor+prototype pair.
    /// Stack: ... -> ... constructor prototype
    /// Operand: `[u32 ctor_func_idx]` — the index into the nested functions
    /// table for the constructor body.  If no explicit constructor was
    /// provided the parser synthesises a default one.
    ClassCreate = 120,
    /// Set up inheritance for a derived class.
    /// Stack: ... constructor prototype parent -> ... constructor prototype
    /// Sets `prototype.__proto__ = parent.prototype` and
    /// `constructor.__proto__ = parent`.
    ClassSetup = 121,
    /// Define a non-enumerable method on the top-of-stack object.
    /// Stack: ... obj key closure -> ... obj
    /// Operand: `[u8 kind]`  0 = method, 1 = getter, 2 = setter, 3 = static method,
    ///                        4 = static getter, 5 = static setter
    DefineClassMethod = 122,
    /// Call super constructor.
    /// Stack: ... constructor arg0 .. argN -> ... this
    /// Operand: `[u16 argc]`
    SuperCall = 123,
    /// Load super property.  Stack: ... -> ... value
    /// Operand: `[u32 atom]`
    SuperGet = 124,
    /// Store super property.  Stack: ... value -> ... value
    /// Operand: `[u32 atom]`
    SuperSet = 125,
    /// Load a private field. Stack: ... obj -> ... value
    /// Operand: `[u32 private_atom]`
    PrivateGet = 126,
    /// Store a private field. Stack: ... obj value -> ... value
    /// Operand: `[u32 private_atom]`
    PrivateSet = 127,
    /// `#field in obj` brand check. Stack: ... obj -> ... bool
    /// Operand: `[u32 private_atom]`
    PrivateIn = 128,
    /// Define a private field on an object (initializer).
    /// Stack: ... obj value -> ... obj
    /// Operand: `[u32 private_atom]`
    DefinePrivateField = 129,
    /// Add brand to the object on top of stack. Stack: ... obj -> ... obj
    /// Operand: `[u32 brand_atom]`
    AddBrand = 130,
    /// Initialize class instance fields. The operand is the func index of
    /// the synthetic field-initializer function. The `this` on TOS is used.
    /// Stack: ... this -> ... this
    /// Operand: `[u32 init_func_idx]`
    ClassFieldInit = 131,

    /// Push a template strings object for tagged templates.
    /// The operand is an index into the function's `template_entries` table.
    /// On first execution at a given call site the VM creates a frozen array
    /// of cooked strings with a frozen `raw` property and caches it; on
    /// subsequent executions the cached object is returned.
    /// Stack: ... -> ... template_object
    /// Operand: `[u32 template_idx]`
    TemplateObject = 132,

    /// Copy all own enumerable properties from the top-of-stack value into
    /// the object below it (object spread in literals: `{...src}`).
    /// Stack: ... obj src -> ... obj
    ObjectSpread = 133,

    /// Define a getter on an object. Stack: ... obj key closure -> ... obj
    DefineGetter = 134,
    /// Define a setter on an object. Stack: ... obj key closure -> ... obj
    DefineSetter = 135,
    /// Delete a property from an object. Stack: ... obj key -> ... bool
    DeleteProp = 136,
    /// Computed super property read: `super[expr]`.
    /// Stack: ... key -> ... value
    /// No operands. The key is popped from the stack.
    SuperGetComputed = 137,
    /// Computed super property write: `super[expr] = val`.
    /// Stack: ... key value -> ... value
    /// No operands.
    SuperSetComputed = 138,
    /// Construct with spread arguments: `new F(...args)`.
    /// Stack: ... constructor argsArr -> ... result
    /// No operands.
    CallNewSpread = 139,

    /// Return from an async function. Resolves the async function's promise
    /// with the return value. Stack: ... value -> (returns).
    ReturnAsync = 140,
    /// Await a promise value. If the value is a thenable, suspends execution
    /// and resumes when the thenable settles. For non-thenable values, acts as
    /// a pass-through. Stack: ... value -> ... resolved_value.
    Await = 141,

    /// Jump if top of stack is null or undefined (pops). `JumpIfNullish <i32 offset>`.
    /// Used by optional chaining `?.` to short-circuit to `undefined`.
    JumpIfNullish = 63,
    /// Jump if top of stack is NOT null/undefined (pops). `JumpIfNotNullish <i32 offset>`.
    /// Used by nullish coalescing `??` to skip the right operand.
    JumpIfNotNullish = 64,

    /// Create a RegExp object from pattern and flags strings on the stack.
    /// Stack: ... pattern flags -> ... regexp_object
    /// No operands. Pops two strings, pushes a RegExp object.
    Regexp = 150,

    /// Set a pending abrupt-jump target. When `break`/`continue` must first
    /// pass through a `finally` block, this opcode stores the absolute target
    /// PC so `LeaveFinally` can jump there after the finally body runs.
    /// Operand: `[u32 absolute_pc]`.
    SetAbruptJump = 151,

    /// Collect all enumerable string keys from the prototype chain for
    /// `for-in` enumeration. Stack: ... obj -> ... keysArray
    /// No operands. Walks `[[Prototype]]` chain, collecting enumerable
    /// string-keyed properties, deduplicating by name.
    ForInKeys = 152,

    /// Throw TypeError if top-of-stack is `null` or `undefined`.
    CheckObjectCoercible = 111,

    /// Get a variable through the with-scope chain (falls through to
    /// globals). 5 bytes: `[op] [u32 atom]`.
    WithGetVar = 160,
    /// Put a variable through the with-scope chain (falls through to
    /// globals). 5 bytes: `[op] [u32 atom]`.
    WithPutVar = 161,
    /// Delete a variable from the with-scope chain or global scope.
    /// Stack: ... -> ... bool
    /// Operand: `[u32 atom]`
    WithDeleteVar = 162,

    /// Load a closure variable (VarRef): `GetVarRef <u16 index>`.
    /// The index refers to the closure's `closure_vars` array. At runtime
    /// this reads through the VarRef indirection cell.
    GetVarRef = 170,
    /// Store into a closure variable (VarRef): `SetVarRef <u16 index>`.
    /// Pops value from the stack, writes through the VarRef cell, and
    /// pushes the value back (like `SetLocal`).
    SetVarRef = 171,
    /// Store into a closure variable without keeping on stack: `PutVarRef <u16 index>`.
    PutVarRef = 172,

    /// Declare a global variable binding without overwriting existing values.
    /// Used for `var` hoisting inside `with` blocks at script level.
    /// If the global does not exist yet, creates it with value `undefined`.
    /// Operand: `[u32 atom]`. Stack: unchanged.
    DeclareGlobalVar = 173,

    /// Pop the top of the stack without updating the completion value
    /// (`last_pop`). Used by `var`/`let`/`const` declarations whose
    /// completion value is `empty` per spec.
    SilentPop = 174,

    /// Like `SetGlobal` but throws `ReferenceError` if the variable is
    /// not already declared. Used for assignments (not declarations)
    /// inside strict-mode functions.
    SetGlobalStrict = 175,
    /// Convert TOS to a numeric value (Number or BigInt), preserving BigInt.
    /// Unlike `Pos` (unary `+`), this does not throw for BigInt.
    ToNumeric = 176,

    /// Set a variable through the with-scope chain, falling back to a local
    /// slot if not found. Operand: `[u32 atom] [u16 local_idx]`.
    /// Stack: ..., value → ..., value (keeps value on stack, like SetLocal).
    WithPutLocal = 177,

    /// Push the `new.target` meta-property value onto the stack.
    /// Inside a constructor call, this is the constructor function;
    /// in a regular call, it is `undefined`.
    LoadNewTarget = 178,

    /// Coerce the value on top of the stack to a property key (via
    /// `ToPropertyKey`, which invokes `ToPrimitive` on objects). Used by
    /// computed property names in object literals to preserve the spec
    /// evaluation order: the key is coerced before the value expression is
    /// evaluated.
    ToPropertyKey = 179,

    /// Resolve a `with`-scope reference by name and push the base that
    /// currently owns it (or `undefined` as a sentinel meaning "fell
    /// through to the global environment"). Does NOT invoke any getter.
    /// Used by compound assignment inside `with` so read and write share
    /// the same base, per §13.5.4 (PutValue uses the original reference).
    /// Operand: atom-pool index of the name.
    ResolveWithBase = 180,
    /// Pop a base produced by [`Op::ResolveWithBase`] and read the named
    /// property. If the base is `undefined`, falls through to the global
    /// read. Accessor getters on the base are invoked.
    /// Operand: atom-pool index of the name.
    GetFromWithBase = 181,
    /// Pop `(base, value)` off the stack and store `value` using the
    /// base produced by [`Op::ResolveWithBase`]. If the base is
    /// `undefined`, falls through to the global write. Accessor setters
    /// on the base are invoked. Pushes `value` back so the compound
    /// assignment expression yields the new value.
    /// Operand: atom-pool index of the name.
    SetToWithBase = 182,

    /// Pop a base produced by [`Op::ResolveWithBase`] and read the name
    /// from it, falling back to a function-local slot when the base is
    /// `undefined` (spec PutValue/GetValue land in the outer environment
    /// record, which for our purposes is the surrounding function's
    /// locals). Accessor getters on the base are invoked.
    /// Operand: `[u32 atom] [u16 local_idx]`.
    GetFromBaseOrLocal = 183,
    /// Pop `(base, value)` off the stack and store `value` using the
    /// base from [`Op::ResolveWithBase`], falling back to the given
    /// function-local slot when the base is `undefined`. Accessor
    /// setters on the base are invoked. Pushes `value` back.
    /// Operand: `[u32 atom] [u16 local_idx]`.
    SetToBaseOrLocal = 184,

    /// Read a name through the with-scope chain, falling back to the
    /// given function-local slot if the chain does not claim the name.
    /// Used inside a `with` block for identifier reads whose compile-
    /// time resolution points at a local in the enclosing function —
    /// the with-object may shadow the local at runtime per §13.5.
    /// Operand: `[u32 atom] [u16 local_idx]`.
    WithGetLocal = 185,

    /// Like [`Op::DefineProperty`] but with no `__proto__` special case.
    /// Used by shorthand (`{__proto__}`) and computed (`{["__proto__"]:
    /// v}`) object-literal forms, where §B.3.1 creates an own data
    /// property named `"__proto__"` instead of setting [[Prototype]].
    /// Stack: ..., obj, key, value -> ..., obj.
    DefineOwnProperty = 186,

    /// Spec `IteratorClose` step 9: pop the value returned by
    /// `iter.return()` and throw `TypeError` if it is not an Object.
    /// Otherwise the value is silently discarded. Used by the array
    /// destructuring close (`[a] = iter`) and the for-of break path.
    /// Stack: ..., result -> ...
    IteratorCloseValidate = 187,

    /// Push the `Uninitialized` sentinel onto the stack. Used by array
    /// literal codegen for elision holes (`[, 1]`): `NewArray` recognises
    /// the sentinel and skips storing those slots, so `0 in [, 1]` is
    /// `false` and inherited indexed accessors fire.
    LoadUninitialized = 188,

    /// Halt execution (end of script).
    Halt = 255,
}

/// A single entry in the template-strings table, representing the cooked and
/// raw strings for one tagged-template call site.
#[derive(Debug, Clone)]
pub struct TemplateEntry {
    /// The cooked strings (escape-processed). `None` entries mean the cooked
    /// value is `undefined` (invalid escape in tagged template).
    pub cooked: Vec<Option<String>>,
    /// The raw strings (escape text preserved literally).
    pub raw: Vec<String>,
}

/// Describes how a closure variable is captured from an enclosing scope.
///
/// Each entry in a function's `closure_vars` array represents one variable
/// that the function accesses from an outer scope. At runtime, these are
/// resolved into `VarRef` indirection cells.
#[derive(Debug, Clone)]
pub struct ClosureVarDesc {
    /// The variable name (for debugging/error messages).
    pub name: String,
    /// Whether this variable comes from the immediate parent's locals
    /// (`true`) or from the parent's own closure vars (`false`, transitive).
    pub is_local: bool,
    /// For `is_local=true`: the local slot index in the parent function.
    /// For `is_local=false`: the `closure_vars` index in the parent function.
    pub parent_idx: u16,
}

/// Output of parsing a function or script.
///
/// Contains the emitted bytecode, constant pool, and metadata needed
/// by the VM to execute the function.
#[derive(Debug, Clone)]
pub struct ParsedFunction {
    /// The emitted bytecode.
    pub bytecode: Vec<u8>,
    /// The constant pool (literals referenced by `LoadConst`).
    pub constants: Vec<JsValue>,
    /// Number of declared parameters.
    pub arg_count: u16,
    /// ES spec `[[FunctionLength]]`: number of parameters before the first
    /// default value or rest parameter.
    pub fn_length: u16,
    /// Number of local variable slots needed.
    pub var_count: u16,
    /// Whether the function is in strict mode.
    pub is_strict: bool,
    /// The function name (empty for anonymous/script).
    pub name: String,
    /// Module import entries: (local_name, module_specifier).
    pub imports: Vec<(String, String)>,
    /// Module export entries: (export_name, local_name).
    pub exports: Vec<(String, String)>,
    /// Whether this was parsed as a module (contains import/export).
    pub is_module: bool,
    /// Nested function definitions.
    pub functions: Vec<ParsedFunction>,
    /// Whether this function was declared as a generator (`function*`).
    pub is_generator: bool,
    /// Whether this function was declared as async (`async function`).
    pub is_async: bool,
    /// Whether this is a class constructor (affects `new` semantics).
    pub is_class_ctor: bool,
    /// Whether this is a derived class constructor (must call `super()` before `this`).
    pub is_derived_ctor: bool,
    /// Whether this function uses `super` property access (needs home object).
    pub has_super_access: bool,
    /// Whether this function was defined inside a `with` block and needs
    /// to inherit the caller's with-scope chain at call time.
    pub needs_with_scope: bool,
    /// Template-strings table for tagged template literals. Each entry holds
    /// the cooked and raw strings for one call site, indexed by
    /// `Op::TemplateObject` operands.
    pub template_entries: Vec<TemplateEntry>,
    /// Closure variable descriptors for variables captured from enclosing scopes.
    /// Each entry describes one captured variable and how to resolve it at runtime.
    pub closure_vars: Vec<ClosureVarDesc>,
    /// Bitmap indicating which local slots are captured by at least one inner
    /// function. Indexed by local slot index; `true` means the local needs a
    /// VarRef indirection cell at runtime.
    pub captured_locals: Vec<bool>,
    /// Whether the function has only simple parameters (no rest, no defaults,
    /// no destructuring). Sloppy-mode functions with simple parameters use a
    /// mapped arguments object; all others use an unmapped one.
    pub has_simple_params: bool,
    /// Whether this is an arrow function (not constructable with `new`).
    pub is_arrow: bool,
    /// Original source text for `Function.prototype.toString`. Empty for
    /// functions synthesized without a source (e.g., built-in trampolines).
    pub source_text: String,
}

/// Information about a declared local variable.
#[derive(Debug, Clone)]
struct LocalVar {
    name: String,
    index: u16,
}

/// Snapshot of an enclosing function's scope, used for closure capture analysis.
/// When an inner function references a variable that is not local to it, the
/// parser walks this stack to find which enclosing scope owns the variable.
#[derive(Debug, Clone)]
struct ParentScope {
    /// The locals of the enclosing function.
    locals: Vec<LocalVar>,
    /// The closure_vars of the enclosing function (for transitive captures).
    closure_vars: Vec<ClosureVarDesc>,
    /// Bitmap of which locals in this scope are already marked as captured.
    captured_locals: Vec<bool>,
}

/// A loop/switch context for break/continue label resolution.
#[derive(Debug, Clone)]
struct LoopContext {
    /// Label for break: jumps past the loop/switch (forward jump, patched later).
    break_label: u32,
    /// Bytecode offset to jump to for continue (backward jump).
    /// `None` for switch statements (no continue).
    continue_target: Option<usize>,
    /// Forward-jump label for continue (used by `for` loops where the update
    /// section is emitted after the body). When set, `parse_continue_statement`
    /// emits a forward jump to this label instead of a backward jump.
    continue_label: Option<u32>,
    /// Optional user-provided label name (for labeled statements).
    name: Option<String>,
    /// For for-of loops: the local slot holding the iterator object.
    /// When set, `break` emits `IteratorClose` before jumping.
    for_of_iter_slot: Option<u16>,
    /// True for switch statements: the discriminant is on the stack and must
    /// be silently popped when `break`/`continue` crosses this boundary to
    /// reach an enclosing loop.
    is_switch: bool,
}

/// Kind of a class element (method, field, accessor, etc.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
enum ClassElementKind {
    Constructor,
    Method,
    Getter,
    Setter,
    StaticMethod,
    StaticGetter,
    StaticSetter,
    Field,
    StaticField,
    StaticBlock,
    PrivateMethod,
    PrivateGetter,
    PrivateSetter,
    PrivateField,
    StaticPrivateMethod,
    StaticPrivateGetter,
    StaticPrivateSetter,
    StaticPrivateField,
}

/// A parsed class element before bytecode emission.
#[derive(Debug, Clone)]
struct ClassElement {
    kind: ClassElementKind,
    /// Property name (or private name without `#` prefix).
    name: String,
    /// Constant pool index for the name atom (0 for computed).
    name_atom: u32,
    /// Index into the functions table for methods/constructors.
    func_idx: usize,
    /// Whether this uses a computed property name.
    is_computed: bool,
    /// Bytecode for the computed key expression (empty when not computed).
    /// Captured at parse time against an isolated constant/function pool so
    /// it can be re-emitted inside the field initializer function body.
    computed_key_bytecode: Vec<u8>,
    /// Constants referenced by the computed key bytecode.
    computed_key_constants: Vec<JsValue>,
    /// Nested functions referenced by the computed key bytecode.
    computed_key_functions: Vec<ParsedFunction>,
    /// Bytecode for the field initializer expression.
    field_init_bytecode: Vec<u8>,
    /// Constants for the field initializer expression.
    field_init_constants: Vec<JsValue>,
    /// Nested functions in the field initializer expression.
    field_init_functions: Vec<ParsedFunction>,
}

/// Adjust bytecode constant and function indices by the given offsets.
///
/// Scans through bytecode, recognizing opcodes that reference the constant
/// pool (`LoadConst`, `GetGlobal`, `SetGlobal`, `GetProp`, `SetProp`) and
/// function table (`MakeClosure`), and adds the appropriate offset to their
/// operands.
#[allow(clippy::collapsible_match, clippy::collapsible_if)]
fn adjust_bytecode(bc: &[u8], const_offset: usize, func_offset: usize) -> Vec<u8> {
    let mut out = bc.to_vec();
    let mut pc = 0;
    while pc < out.len() {
        let op = out[pc];
        pc += 1;
        match op {
            // Opcodes with u32 constant pool index: LoadConst, GetGlobal, SetGlobal,
            // GetProp, SetProp, SuperGet (124), SuperSet (125),
            // PrivateGet (126), PrivateSet (127), PrivateIn (128),
            // DefinePrivateField (129), WithGetVar (160), WithPutVar (161),
            // SetGlobalStrict (175), ResolveWithBase (180),
            // GetFromWithBase (181), SetToWithBase (182)
            1 | 9 | 10 | 11 | 12 | 124 | 125 | 126 | 127 | 128 | 129 | 160 | 161 | 175 | 180
            | 181 | 182 => {
                if pc + 4 <= out.len() {
                    let idx = u32::from_le_bytes([out[pc], out[pc + 1], out[pc + 2], out[pc + 3]]);
                    #[allow(clippy::cast_possible_truncation)]
                    let new_idx = idx.wrapping_add(const_offset as u32);
                    let bytes = new_idx.to_le_bytes();
                    out[pc..pc + 4].copy_from_slice(&bytes);
                    pc += 4;
                }
            }
            // Opcodes with [u32 atom] [u16 local_idx] operand:
            // WithPutLocal (177), GetFromBaseOrLocal (183),
            // SetToBaseOrLocal (184), WithGetLocal (185). The u32 is a
            // constant-pool index that must shift alongside the other
            // u32-constant entries.
            177 | 183 | 184 | 185 => {
                if pc + 6 <= out.len() {
                    let idx = u32::from_le_bytes([out[pc], out[pc + 1], out[pc + 2], out[pc + 3]]);
                    #[allow(clippy::cast_possible_truncation)]
                    let new_idx = idx.wrapping_add(const_offset as u32);
                    let bytes = new_idx.to_le_bytes();
                    out[pc..pc + 4].copy_from_slice(&bytes);
                    pc += 6;
                }
            }
            // MakeClosure (93) and ClassCreate (120) with u32 func index
            93 | 120 => {
                if pc + 4 <= out.len() {
                    let idx = u32::from_le_bytes([out[pc], out[pc + 1], out[pc + 2], out[pc + 3]]);
                    #[allow(clippy::cast_possible_truncation)]
                    let new_idx = idx.wrapping_add(func_offset as u32);
                    let bytes = new_idx.to_le_bytes();
                    out[pc..pc + 4].copy_from_slice(&bytes);
                    pc += 4;
                }
            }
            // Opcodes with u16 operand
            7 | 8 | 70 | 71 | 91 => {
                pc += 2;
            }
            // Opcodes with i32 operand (jumps)
            60 | 61 | 62 | 100 | 110 => {
                pc += 4;
            }
            // All other opcodes: 1 byte (no operand)
            _ => {}
        }
    }
    out
}

/// A JavaScript parser that reads tokens and emits bytecode.
///
/// # Examples
///
/// ```
/// use rjs_parser::Parser;
///
/// let mut parser = Parser::new(b"var x = 1 + 2;").unwrap();
/// let result = parser.parse_script().unwrap();
/// assert!(!result.bytecode.is_empty());
/// ```
#[derive(Debug)]
pub struct Parser<'src> {
    lexer: Lexer<'src>,
    current: Token,
    previous: Token,
    /// Byte offset where the *previous* token (the one in `self.previous`)
    /// began in the source buffer. Used by arrow-function callers to
    /// recover the start of a shorthand like `name => expr` after the
    /// identifier has already been consumed.
    prev_token_start: usize,
    had_newline: bool,
    is_module: bool,
    strict_mode: bool,
    file: String,
    // Bytecode emission state
    bytecode: Vec<u8>,
    constants: Vec<JsValue>,
    label_count: u32,
    /// Maps label id -> bytecode offset of the i32 operand to patch.
    label_offsets: Vec<(u32, usize)>,
    // Variable tracking
    locals: Vec<LocalVar>,
    next_local: u16,
    // Module metadata
    imports: Vec<(String, String)>,
    exports: Vec<(String, String)>,
    // Nested functions
    functions: Vec<ParsedFunction>,
    /// Stack of loop/switch contexts for break/continue resolution.
    loop_stack: Vec<LoopContext>,
    /// Pending label name for the next loop/switch statement.
    pending_label: Option<String>,
    /// Nesting depth of function bodies. 0 = top-level script.
    function_depth: u32,
    /// Nesting depth of *non-arrow* function bodies. Used to validate
    /// `new.target` per §15.1.1/§15.2.1: inside script or module code,
    /// `new.target` is a SyntaxError unless the enclosing function chain
    /// contains at least one non-arrow function (arrow functions inherit
    /// `[[NewTarget]]` from their caller, so an arrow at the top level has
    /// no caller to inherit from).
    non_arrow_function_depth: u32,
    /// Whether the innermost parsed body is the body of a class
    /// `static { ... }` initialization block. Enforces the §15.7.1 early
    /// errors: no `return`, no `yield` (regardless of outer generator
    /// context), `await` is always treated as the await operator
    /// (regardless of outer async context), and no `arguments` reference.
    in_static_init: bool,
    /// Nesting depth of parameter-default expressions. Per §15.5 and
    /// §27.3: FormalParameters of a generator or async generator must not
    /// contain `YieldExpression` / `AwaitExpression` (early error). A
    /// non-zero value means we are currently inside a default expression
    /// and must reject yield/await even though the enclosing function is
    /// a generator/async context.
    param_default_depth: u32,
    /// BoundNames of the current function's FormalParameters, tracked
    /// separately from `block_lexical_scopes` so §10.2.1 "parameter name
    /// also in LexicallyDeclaredNames of body" is enforced for top-level
    /// body `let`/`const`/function declarations without blocking body
    /// `var` redeclarations (which ARE allowed). Saved/restored at
    /// function entry/exit.
    current_function_params: Vec<String>,
    /// Whether the current function body being compiled is a generator.
    /// Set by `parse_function_body` when called with `is_generator = true`
    /// and propagated into [`ParsedFunction::is_generator`]. Read by
    /// `parse_yield_expression` to validate that `yield` appears only inside
    /// a generator body.
    in_generator: bool,
    /// Whether the current function body being compiled is an async function.
    /// When `true`, `await` is treated as the await operator.
    /// When `false`, `await` is treated as an identifier (in sloppy mode).
    in_async: bool,
    /// Whether the current function is a class constructor.
    in_class_ctor: bool,
    /// Whether the current class is a derived class (has `extends`).
    in_derived_ctor: bool,
    /// Whether we are inside a class method body (enables `super.prop` access).
    in_class_method: bool,
    /// Whether we are inside a class field initializer (forbids `arguments`).
    in_class_field_init: bool,
    /// Whether the enclosing class (at parse time) has a heritage clause.
    /// Used to know whether a constructor method body should be compiled
    /// with `in_derived_ctor = true`.
    current_class_is_derived: bool,
    /// Stack of private name scopes for class bodies. Each entry maps a
    /// `#name` to a unique constant-pool atom used as the internal property
    /// key for that private field/method.
    private_name_scopes: Vec<Vec<(String, u32)>>,
    /// Stack of referenced-but-not-yet-validated private names per class scope.
    /// Populated during parsing; validated after the full class body is parsed.
    private_name_refs: Vec<Vec<(String, u32, u32)>>,
    /// Template-strings table populated during parsing, transferred to
    /// `ParsedFunction::template_entries`.
    template_entries: Vec<TemplateEntry>,
    /// Tracks lexically-declared names inside a switch block to detect
    /// duplicate declarations (ES2024 §14.12.1 Early Errors).
    /// `Some((lexical, var))` while parsing inside a switch body, `None` otherwise.
    switch_lexical_names: Option<(Vec<String>, Vec<String>)>,
    /// Stack of lexically-declared and var-declared names for block statements.
    /// Each entry corresponds to a `{ ... }` block scope and tracks
    /// `(lexical_names, var_names)` to detect duplicate lexical declarations
    /// and var-vs-lexical conflicts per ES2024 §14.2.1 Early Errors.
    block_lexical_scopes: Vec<(Vec<String>, Vec<String>)>,
    /// Stack of try/finally scopes. When `break`/`continue` crosses a
    /// try/finally boundary, the emitter must jump through the finally block
    /// instead of directly to the target. Each entry is `(finally_label,
    /// needs_pop_catch)`: the label points to the `EnterFinally` instruction,
    /// and the flag indicates whether the catch handler is still active (true
    /// in the try body, false in the catch body).
    finally_scope_stack: Vec<(u32, bool)>,
    /// Nesting depth of `with` statements. When > 0, non-local variable
    /// accesses must use `WithGetVar`/`WithPutVar` opcodes that consult the
    /// runtime with-scope chain before falling through to globals.
    with_depth: u32,
    /// Nesting depth of `with` statements that are directly in the current
    /// function scope (NOT inherited from parent). Used to determine whether
    /// `var` assignments should go through the with-scope chain.
    direct_with_depth: u32,
    /// Stack of enclosing function scopes for closure capture analysis.
    /// When parsing an inner function, the parent's scope is pushed here
    /// so variable resolution can detect cross-scope references.
    parent_scopes: Vec<ParentScope>,
    /// Closure variable descriptors being collected for the function currently
    /// being compiled. Moved into `ParsedFunction::closure_vars` when the
    /// function body finishes.
    current_closure_vars: Vec<ClosureVarDesc>,
    /// Bitmap of captured locals for the function currently being compiled.
    /// Moved into `ParsedFunction::captured_locals` when done.
    current_captured_locals: Vec<bool>,
}

impl<'src> Parser<'src> {
    /// Create a new parser for the given source bytes.
    ///
    /// # Errors
    ///
    /// Returns `ParseError` if the first token cannot be read.
    pub fn new(source: &'src [u8]) -> Result<Self, ParseError> {
        let mut lexer = Lexer::new(source);
        let first = lexer.next_token()?;
        let had_newline = lexer.had_newline();
        Ok(Self {
            lexer,
            current: first,
            previous: Token::Eof,
            prev_token_start: 0,
            had_newline,
            is_module: false,
            strict_mode: false,
            file: "<input>".into(),
            bytecode: Vec::with_capacity(256),
            constants: Vec::new(),
            label_count: 0,
            label_offsets: Vec::new(),
            locals: Vec::new(),
            next_local: 0,
            imports: Vec::new(),
            exports: Vec::new(),
            functions: Vec::new(),
            loop_stack: Vec::new(),
            pending_label: None,
            function_depth: 0,
            non_arrow_function_depth: 0,
            in_static_init: false,
            param_default_depth: 0,
            current_function_params: Vec::new(),
            in_generator: false,
            in_async: false,
            in_class_ctor: false,
            in_derived_ctor: false,
            in_class_method: false,
            in_class_field_init: false,
            current_class_is_derived: false,
            private_name_scopes: Vec::new(),
            private_name_refs: Vec::new(),
            template_entries: Vec::new(),
            switch_lexical_names: None,
            block_lexical_scopes: Vec::new(),
            finally_scope_stack: Vec::new(),
            with_depth: 0,
            direct_with_depth: 0,
            parent_scopes: Vec::new(),
            current_closure_vars: Vec::new(),
            current_captured_locals: Vec::new(),
        })
    }

    /// Set the filename for error messages.
    pub fn set_file(&mut self, file: &str) {
        self.file = file.to_owned();
    }

    /// Slice the source bytes between the given byte offsets as a UTF-8
    /// `String`. Invalid UTF-8 is replaced using the standard lossy
    /// conversion.
    fn slice_source(&self, start: usize, end: usize) -> String {
        let src = self.lexer.source();
        let s = start.min(src.len());
        let e = end.min(src.len()).max(s);
        String::from_utf8_lossy(&src[s..e]).into_owned()
    }

    /// Parse a complete script or module.
    ///
    /// If the source contains `import` or `export` declarations at the top
    /// level, the result will have `is_module` set to `true` and modules
    /// are implicitly strict.
    ///
    /// # Errors
    ///
    /// Returns `ParseError` on any syntax error.
    pub fn parse_script(&mut self) -> Result<ParsedFunction, ParseError> {
        // Directive prologue: consume string literals at the start of the
        // script. Track whether any contained a legacy octal/\8\9 escape;
        // if `"use strict"` is among them, retroactively reject them.
        self.parse_directive_prologue()?;

        // Pre-scan for `var` declarations at script level and hoist them
        // as locals so they can be referenced before their declaration.
        self.hoist_var_declarations();

        while self.current != Token::Eof {
            match &self.current {
                Token::Import => self.parse_import_declaration()?,
                Token::Export => self.parse_export_declaration()?,
                _ => self.parse_statement()?,
            }
        }

        // Modules are implicitly strict
        if self.is_module {
            self.strict_mode = true;
        }

        self.emit_op(Op::Halt);

        Ok(ParsedFunction {
            bytecode: std::mem::take(&mut self.bytecode),
            constants: std::mem::take(&mut self.constants),
            arg_count: 0,
            fn_length: 0,
            var_count: self.next_local,
            is_strict: self.strict_mode,
            name: String::new(),
            imports: std::mem::take(&mut self.imports),
            exports: std::mem::take(&mut self.exports),
            is_module: self.is_module,
            functions: std::mem::take(&mut self.functions),
            is_generator: false,
            is_async: false,
            is_class_ctor: false,
            is_derived_ctor: false,
            has_super_access: false,
            needs_with_scope: false,
            template_entries: std::mem::take(&mut self.template_entries),
            closure_vars: Vec::new(),
            captured_locals: Vec::new(),
            has_simple_params: true,
            is_arrow: false,
            source_text: String::new(),
        })
    }

    // -- Token helpers --

    fn advance(&mut self) -> Result<(), ParseError> {
        self.previous = std::mem::replace(&mut self.current, Token::Eof);
        // The current token's start becomes the new previous token's start.
        self.prev_token_start = self.lexer.token_start;
        self.current = self.lexer.next_token()?;
        self.had_newline = self.lexer.had_newline();
        Ok(())
    }

    /// Consume the directive prologue at the start of a script, function
    /// body, or arrow body. A directive is an ExpressionStatement whose
    /// expression is exactly a single string literal.
    ///
    /// Returns `true` if `"use strict"` was encountered. Retroactively
    /// rejects directive strings containing legacy octal / `\8` / `\9`
    /// escapes when strict mode is engaged by this prologue (spec
    /// "HasDirectSuper" / "UseStrictDirective" early errors).
    fn parse_directive_prologue(&mut self) -> Result<bool, ParseError> {
        let mut saw_use_strict = false;
        let mut prologue_had_legacy = false;
        #[allow(clippy::while_let_loop)]
        loop {
            let (value, had_legacy) = match &self.current {
                Token::String(s) => (s.clone(), self.lexer.last_string_had_legacy_escape),
                _ => break,
            };
            // Save state so we can roll back if the string is not a directive
            // (e.g. `"foo".bar`).
            let saved_pos = self.lexer.save_pos();
            let saved_legacy = self.lexer.last_string_had_legacy_escape;
            let saved_lexer_strict = self.lexer.strict_mode;
            let saved_current = self.current.clone();
            let saved_previous = self.previous.clone();
            let saved_had_newline = self.had_newline;

            self.advance()?;
            let is_directive_terminator = self.current == Token::Semicolon
                || self.current == Token::RBrace
                || self.current == Token::Eof
                || self.had_newline;
            if !is_directive_terminator {
                // Not a directive; roll back and let the caller parse the
                // expression statement normally.
                self.lexer.restore_pos(saved_pos);
                self.lexer.last_string_had_legacy_escape = saved_legacy;
                self.lexer.strict_mode = saved_lexer_strict;
                self.current = saved_current;
                self.previous = saved_previous;
                self.had_newline = saved_had_newline;
                break;
            }
            // Consume optional `;`.
            self.eat(&Token::Semicolon)?;
            // Emit a no-op expression statement: Push + Pop, matching the
            // standard ExpressionStatement semantics.
            let idx = self.add_string_constant(&value);
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
            self.emit_op(Op::Pop);
            if value == "use strict" {
                self.strict_mode = true;
                self.lexer.strict_mode = true;
                saw_use_strict = true;
            }
            if had_legacy {
                prologue_had_legacy = true;
            }
        }
        if saw_use_strict && prologue_had_legacy {
            return Err(self.error(
                "octal escape sequences are not allowed in strict mode (directive prologue)",
            ));
        }
        Ok(saw_use_strict)
    }

    fn expect(&mut self, token: &Token) -> Result<(), ParseError> {
        if self.check(token) {
            self.advance()?;
            Ok(())
        } else {
            Err(self.error_expected(&format!("{token:?}")))
        }
    }

    fn eat(&mut self, token: &Token) -> Result<bool, ParseError> {
        if self.check(token) {
            self.advance()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn check(&self, token: &Token) -> bool {
        std::mem::discriminant(&self.current) == std::mem::discriminant(token)
    }

    /// Returns `true` if the current token is a contextual keyword that can be
    /// used as an identifier (e.g. `async`, `yield` outside generators, `await`
    /// outside async functions, `let` in sloppy mode).
    fn is_contextual_keyword_as_identifier(&self) -> bool {
        match &self.current {
            Token::Async => true,
            Token::Yield if !self.in_generator && !self.strict_mode => true,
            Token::Await if !self.in_async && !self.strict_mode => true,
            Token::Let if !self.strict_mode => true,
            _ => false,
        }
    }

    fn error(&self, message: &str) -> ParseError {
        ParseError::Syntax {
            file: self.file.clone(),
            line: self.lexer.line(),
            col: self.lexer.col(),
            message: message.into(),
        }
    }

    /// Compile the pattern at parse time so that malformed regex literals
    /// raise a `SyntaxError` during the parse phase rather than at first
    /// runtime evaluation. Per spec §22.2.7.5 PatternEarlyErrors, any
    /// regex literal that cannot be parsed produces a SyntaxError early
    /// error; test262 reflects this with `negative.phase: parse`.
    fn validate_regex_literal(&self, pattern: &str, flags: &str) -> Result<(), ParseError> {
        let mut rflags = rjs_regexp::RegExpFlags::default();
        let mut seen = [false; 128];
        for ch in flags.chars() {
            let idx = ch as usize;
            if idx < 128 {
                if seen[idx] {
                    return Err(self.error(&format!("duplicate regular expression flag '{ch}'")));
                }
                seen[idx] = true;
            }
            match ch {
                'g' => rflags.global = true,
                'i' => rflags.ignore_case = true,
                'm' => rflags.multiline = true,
                's' => rflags.dot_all = true,
                'u' => rflags.unicode = true,
                'y' => rflags.sticky = true,
                'd' => rflags.has_indices = true,
                _ => return Err(self.error(&format!("invalid regular expression flag '{ch}'"))),
            }
        }
        rjs_regexp::compile(pattern, &rflags)
            .map(drop)
            .map_err(|e| self.error(&format!("invalid regular expression: {e}")))
    }

    fn error_expected(&self, what: &str) -> ParseError {
        self.error(&format!("expected {what}, got {:?}", self.current))
    }

    /// Check for automatic semicolon insertion (ASI).
    fn expect_semicolon(&mut self) -> Result<(), ParseError> {
        if self.eat(&Token::Semicolon)? {
            return Ok(());
        }
        // ASI: newline before current token, or current token is } or EOF
        if self.had_newline || self.current == Token::RBrace || self.current == Token::Eof {
            return Ok(());
        }
        Err(self.error_expected("';'"))
    }

    // -- Statement parsing --

    fn parse_statement(&mut self) -> Result<(), ParseError> {
        self.parse_statement_impl(true, false)
    }

    /// Parse a statement that does not allow lexical declarations
    /// (e.g., the body of `if`, `with`).
    fn parse_non_lexical_statement(&mut self) -> Result<(), ParseError> {
        self.parse_statement_impl(false, false)
    }

    /// Parse a statement body for an iteration statement (`while`, `for`,
    /// `do-while`, `for-in`, `for-of`). Function declarations are
    /// forbidden per ES2024 §14.7.1 (even in sloppy mode).
    fn parse_iteration_body(&mut self) -> Result<(), ParseError> {
        self.parse_statement_impl(false, true)
    }

    fn parse_statement_impl(
        &mut self,
        allow_lexical: bool,
        forbid_func_decl: bool,
    ) -> Result<(), ParseError> {
        match &self.current {
            Token::LBrace => self.parse_block(),
            Token::Var => self.parse_var_statement(),
            Token::Let | Token::Const => {
                if !allow_lexical {
                    return Err(self.error(
                        "lexical declarations are not allowed in single-statement context",
                    ));
                }
                self.parse_let_const_statement()
            }
            Token::If => self.parse_if_statement(),
            Token::While => self.parse_while_statement(),
            Token::Do => self.parse_do_while_statement(),
            Token::For => self.parse_for_statement(),
            Token::Return => self.parse_return_statement(),
            Token::Throw => self.parse_throw_statement(),
            Token::Try => self.parse_try_statement(),
            Token::Switch => self.parse_switch_statement(),
            Token::Function => {
                // Generator declarations (function*) are never allowed in
                // single-statement context. Plain function declarations are
                // only forbidden in strict mode or in iteration statement bodies.
                if !allow_lexical {
                    // Iteration statement bodies forbid ALL function declarations.
                    if forbid_func_decl {
                        return Err(self.error(
                            "function declarations are not allowed as the body of an iteration \
                             statement",
                        ));
                    }
                    // Peek ahead: if the token after `function` is `*`, this is
                    // a generator — always forbidden in non-block statement position.
                    let saved = self.lexer.save_pos();
                    let saved_current = self.current.clone();
                    let saved_prev = self.previous.clone();
                    let saved_nl = self.had_newline;
                    self.advance()?; // skip 'function'
                    let is_gen = self.check(&Token::Star);
                    self.lexer.restore_pos(saved);
                    self.current = saved_current;
                    self.previous = saved_prev;
                    self.had_newline = saved_nl;
                    if is_gen {
                        return Err(self.error(
                            "generator declarations are not allowed in single-statement context",
                        ));
                    }
                    if self.strict_mode {
                        return Err(self.error(
                            "in strict mode, function declarations are not allowed in \
                             single-statement context",
                        ));
                    }
                }
                self.parse_function_declaration()
            }
            Token::Async => {
                // `async function` / `async function*` in single-statement context
                // (e.g. if body, while body) is always a SyntaxError.
                if !allow_lexical {
                    return Err(self.error(
                        "async function declarations are not allowed in single-statement context",
                    ));
                }
                self.parse_function_declaration()
            }
            Token::Class => {
                if !allow_lexical {
                    return Err(self
                        .error("class declarations are not allowed in single-statement context"));
                }
                self.parse_class_declaration()
            }
            Token::With => self.parse_with_statement(),
            Token::Break => self.parse_break_statement(),
            Token::Continue => self.parse_continue_statement(),
            Token::Semicolon => {
                self.advance()?;
                Ok(())
            }
            Token::Debugger => {
                self.advance()?;
                self.expect_semicolon()?;
                Ok(())
            }
            Token::Ident(_) => {
                // Check for labeled statement: `ident : statement`
                if self.peek_is_colon() {
                    // Per ECMA-262, IsLabelledFunction(Statement) must be false
                    // for if/with/iteration statement bodies. When allow_lexical
                    // is false, we're in a single-statement context where
                    // labelled function declarations are forbidden.
                    if !allow_lexical && self.is_labelled_function() {
                        return Err(self.error(
                            "labelled function declarations are not allowed in this context",
                        ));
                    }
                    return self.parse_labeled_statement();
                }
                self.parse_expression_statement()
            }
            _ => self.parse_expression_statement(),
        }
    }

    fn parse_block(&mut self) -> Result<(), ParseError> {
        self.expect(&Token::LBrace)?;
        self.block_lexical_scopes.push((Vec::new(), Vec::new()));
        while self.current != Token::RBrace && self.current != Token::Eof {
            self.parse_statement()?;
        }
        // Propagate var-declared names to the parent scope so that lexical
        // declarations in enclosing blocks can still detect conflicts with
        // hoisted var names from inner blocks.
        if let Some((_lexical, var_names)) = self.block_lexical_scopes.pop()
            && let Some(parent) = self.block_lexical_scopes.last_mut()
        {
            parent.1.extend(var_names);
        }
        self.expect(&Token::RBrace)?;
        Ok(())
    }

    fn parse_var_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'var'
        self.parse_var_declarations()?;
        self.expect_semicolon()?;
        Ok(())
    }

    fn parse_let_const_statement(&mut self) -> Result<(), ParseError> {
        let is_const = self.current == Token::Const;
        self.advance()?; // skip 'let' or 'const'
        self.parse_var_declarations_inner_kind(is_const, false)?;
        self.expect_semicolon()?;
        Ok(())
    }

    /// Register a lexically-declared name in the innermost block scope.
    /// Returns an error if the name duplicates a lexical or var name, or
    /// (when we're at the function body's top-level) clashes with a
    /// FormalParameter name per §10.2.1 early error.
    fn check_block_lexical_name(&mut self, name: &str) -> Result<(), ParseError> {
        // Only enforce the parameter-clash rule at the function body's
        // top-level (no inner block has been entered yet). Inner blocks
        // may shadow params per spec, so we skip the check once block
        // scopes are nested below the body.
        if self.block_lexical_scopes.is_empty()
            && self.current_function_params.iter().any(|n| n == name)
        {
            return Err(self.error(&format!(
                "identifier '{name}' has already been declared as a parameter"
            )));
        }
        if let Some(scope) = self.block_lexical_scopes.last_mut() {
            if scope.0.iter().any(|n| n == name) || scope.1.iter().any(|n| n == name) {
                return Err(self.error(&format!("identifier '{name}' has already been declared")));
            }
            scope.0.push(name.to_owned());
        }
        Ok(())
    }

    /// Register a var-declared name and check against lexical names in ALL
    /// enclosing block scopes (not just the innermost), because `var` hoists
    /// to the function/script level and must not conflict with any lexical
    /// binding in any enclosing block within the same function scope.
    fn check_block_var_name(&mut self, name: &str) -> Result<(), ParseError> {
        for scope in &self.block_lexical_scopes {
            if scope.0.iter().any(|n| n == name) {
                return Err(self.error(&format!("identifier '{name}' has already been declared")));
            }
        }
        if let Some(scope) = self.block_lexical_scopes.last_mut() {
            scope.1.push(name.to_owned());
        }
        Ok(())
    }

    /// Register a lexical name in the current switch block scope.
    /// Returns an error if the name duplicates a lexical or var name.
    fn check_switch_lexical_name(&mut self, name: &str) -> Result<(), ParseError> {
        if let Some((ref mut lexical, ref var_names)) = self.switch_lexical_names {
            if lexical.iter().any(|n| n == name) || var_names.iter().any(|n| n == name) {
                return Err(self.error(&format!(
                    "identifier '{name}' has already been declared in this switch block"
                )));
            }
            lexical.push(name.to_owned());
        }
        Ok(())
    }

    /// Register a var-declared name in the current switch block scope.
    /// Returns an error if the name conflicts with a lexical name.
    fn check_switch_var_name(&mut self, name: &str) -> Result<(), ParseError> {
        if let Some((ref lexical, ref mut var_names)) = self.switch_lexical_names {
            if lexical.iter().any(|n| n == name) {
                return Err(self.error(&format!(
                    "identifier '{name}' has already been declared in this switch block"
                )));
            }
            var_names.push(name.to_owned());
        }
        Ok(())
    }

    /// Check if a binding name is forbidden in strict mode.
    fn check_strict_binding_name(&self, name: &str) -> Result<(), ParseError> {
        if self.strict_mode && (name == "eval" || name == "arguments") {
            return Err(self.error(&format!(
                "'{name}' cannot be used as a variable name in strict mode"
            )));
        }
        Ok(())
    }

    /// Reject `yield` as a BindingIdentifier inside a generator (`[+Yield]`
    /// context) and `await` inside an async function / module
    /// (`[+Await]`). Applied at destructuring-target and shorthand-property
    /// sites where an IdentifierReference is expected.
    fn check_contextual_binding_name(&self, name: &str) -> Result<(), ParseError> {
        if self.in_generator && name == "yield" {
            return Err(
                self.error("'yield' is not a valid binding identifier inside generator functions")
            );
        }
        if self.in_async && name == "await" {
            return Err(
                self.error("'await' is not a valid binding identifier inside async functions")
            );
        }
        Ok(())
    }

    fn parse_var_declarations(&mut self) -> Result<(), ParseError> {
        self.parse_var_declarations_inner_kind(false, true)
    }

    fn parse_var_declarations_inner(&mut self, require_init: bool) -> Result<(), ParseError> {
        self.parse_var_declarations_inner_kind(require_init, false)
    }

    fn parse_var_declarations_inner_kind(
        &mut self,
        require_init: bool,
        is_var: bool,
    ) -> Result<(), ParseError> {
        loop {
            // Destructuring binding: var [a, b] = rhs or var {x, y} = rhs
            if self.check(&Token::LBracket) || self.check(&Token::LBrace) {
                let is_array = self.check(&Token::LBracket);
                // Pre-scan pattern to pre-declare names (so `var` hoisting
                // doesn't leave them undeclared in nested contexts).
                // We parse the pattern immediately, emitting code after RHS.
                // Strategy: parse pattern into an in-memory structure, then
                // compile destructuring after evaluating RHS.
                let pattern = if is_array {
                    self.parse_array_pattern()?
                } else {
                    self.parse_object_pattern()?
                };
                self.expect(&Token::Eq)?;
                // Evaluate RHS, store in a temp slot, compile destructuring,
                // then drop the temp.
                self.parse_assignment_expr()?;
                let rhs_slot = self.declare_anonymous_local();
                self.emit_op(Op::SetLocal);
                self.emit_u16(rhs_slot);
                self.emit_op(Op::Pop);
                self.compile_destructuring(&pattern, rhs_slot)?;

                if !self.eat(&Token::Comma)? {
                    break;
                }
                continue;
            }

            let name = self.expect_identifier()?;
            self.check_strict_binding_name(&name)?;
            // Reject duplicate lexical names in block and switch scopes.
            if is_var {
                self.check_block_var_name(&name)?;
                self.check_switch_var_name(&name)?;
            } else {
                self.check_block_lexical_name(&name)?;
                self.check_switch_lexical_name(&name)?;
            }
            // At script level (function_depth == 0), all declarations
            // (var, let, const) bind globally so that nested functions can
            // read them via global lookups. Technically top-level let/const
            // live in the script's lexical environment — distinct from the
            // global object — but we approximate by using global bindings.
            let use_global = self.function_depth == 0;
            let local_idx = if use_global {
                0
            } else {
                self.declare_local(&name)
            };

            if self.eat(&Token::Eq)? {
                // When a `var` with an initializer is inside a `with` block at
                // script level, we must pre-declare the global binding (hoisting)
                // before evaluating the initializer through the with-scope chain.
                // Otherwise the global may never be created if the `with` object
                // shadows the name.
                if use_global && is_var && self.with_depth > 0 {
                    let atom = self.add_string_constant(&name);
                    self.emit_op(Op::DeclareGlobalVar);
                    self.emit_u32(atom);
                }
                let func_count_before = self.functions.len();
                let bc_pos_before = self.bytecode.len();
                self.parse_assignment_expr()?;
                self.try_set_function_name(&name, func_count_before, bc_pos_before);
                if use_global {
                    self.emit_set_global(&name);
                } else if is_var && self.direct_with_depth > 0 {
                    // Inside a direct with block (same function scope):
                    // check with-scope first, fall back to local slot.
                    let atom = self.add_string_constant(&name);
                    self.emit_op(Op::WithPutLocal);
                    self.emit_u32(atom);
                    self.emit_u16(local_idx);
                } else {
                    self.emit_op(Op::SetLocal);
                    self.emit_u16(local_idx);
                }
                // Use SilentPop: var/let/const completion value is `empty`.
                self.emit_op(Op::SilentPop);
            } else if require_init {
                return Err(self.error("missing initializer in const declaration"));
            } else {
                self.emit_op(Op::LoadUndefined);
                if use_global {
                    // No initializer: just declare the binding in the function
                    // scope. Do NOT use WithPutVar — the `var` hoisting itself
                    // should not set the with object.
                    let atom = self.add_string_constant(&name);
                    self.emit_op(Op::SetGlobal);
                    self.emit_u32(atom);
                } else {
                    self.emit_op(Op::SetLocal);
                    self.emit_u16(local_idx);
                }
                // Use SilentPop: var/let/const completion value is `empty`.
                self.emit_op(Op::SilentPop);
            }

            if !self.eat(&Token::Comma)? {
                break;
            }
        }
        Ok(())
    }

    fn expect_identifier(&mut self) -> Result<String, ParseError> {
        // Escaped reserved words (e.g. `bre\u0061k`) are never valid as
        // BindingIdentifier or IdentifierReference. Strict-mode reserved
        // words (e.g. `\u0069mplements`) are only invalid in strict mode.
        if let Token::EscapedReserved(ref name) = self.current {
            if is_reserved_word(name) {
                return Err(self.error(&format!(
                    "'{name}' is a reserved word and cannot be used as an identifier"
                )));
            }
            // Strict-mode reserved words with escapes: reject only in strict mode.
            if self.strict_mode && is_strict_mode_reserved_word(name) {
                return Err(self.error(&format!(
                    "'{name}' is not allowed as an identifier in strict mode"
                )));
            }
            // Escaped `yield` with escapes is restricted in generator contexts.
            if self.in_generator && name == "yield" {
                return Err(self
                    .error("'yield' is not allowed as an identifier inside generator functions"));
            }
            // Escaped `await` with escapes is restricted in async contexts.
            if self.in_async && name == "await" {
                return Err(
                    self.error("'await' is not allowed as an identifier inside async functions")
                );
            }
            // In non-strict mode, strict-mode reserved words are valid identifiers.
            let name = name.clone();
            self.advance()?;
            return Ok(name);
        }
        if let Token::Ident(ref name) = self.current {
            let name = name.clone();
            // Escaped reserved words like bre\u0061k ("break") cannot be used
            // as identifiers per ES2024 §12.6.2.
            if is_reserved_word(&name) {
                return Err(self.error(&format!(
                    "'{name}' is a reserved word and cannot be used as an identifier"
                )));
            }
            // Escaped keywords like \u0061wait ("await") and \u0079ield ("yield")
            // are still restricted in async/generator contexts.
            if self.in_async && name == "await" {
                return Err(
                    self.error("'await' is not allowed as an identifier inside async functions")
                );
            }
            if self.in_generator && name == "yield" {
                return Err(self
                    .error("'yield' is not allowed as an identifier inside generator functions"));
            }
            self.check_strict_reserved_word(&name)?;
            self.advance()?;
            return Ok(name);
        }
        // Contextual keywords that are always valid as identifiers
        // (they are not reserved words in any mode).
        match &self.current {
            Token::Get => {
                self.advance()?;
                return Ok("get".to_owned());
            }
            Token::Set => {
                self.advance()?;
                return Ok("set".to_owned());
            }
            Token::Of => {
                self.advance()?;
                return Ok("of".to_owned());
            }
            Token::From => {
                self.advance()?;
                return Ok("from".to_owned());
            }
            Token::As => {
                self.advance()?;
                return Ok("as".to_owned());
            }
            _ => {}
        }
        if self.strict_mode {
            match &self.current {
                Token::Let => {
                    self.advance()?;
                    Err(self.error("'let' is not allowed as an identifier in strict mode"))
                }
                Token::Yield => {
                    self.advance()?;
                    Err(self.error("'yield' is not allowed as an identifier in strict mode"))
                }
                Token::Await => {
                    self.advance()?;
                    Err(self.error("'await' is not allowed as an identifier in strict mode"))
                }
                _ => Err(self.error_expected("identifier")),
            }
        } else {
            match &self.current {
                Token::Yield if !self.in_generator => {
                    self.advance()?;
                    Ok("yield".to_owned())
                }
                Token::Yield => Err(self
                    .error("'yield' is not allowed as an identifier inside generator functions")),
                Token::Await if !self.in_async => {
                    self.advance()?;
                    Ok("await".to_owned())
                }
                Token::Await => {
                    Err(self
                        .error("'await' is not allowed as an identifier inside async functions"))
                }
                Token::Let => {
                    self.advance()?;
                    Ok("let".to_owned())
                }
                Token::Async => {
                    self.advance()?;
                    Ok("async".to_owned())
                }
                _ => Err(self.error_expected("identifier")),
            }
        }
    }

    /// In strict mode, future reserved words cannot be used as identifiers.
    fn check_strict_reserved_word(&self, name: &str) -> Result<(), ParseError> {
        if self.strict_mode {
            match name {
                "implements" | "interface" | "package" | "private" | "protected" | "public"
                | "static" | "let" | "yield" | "await" => {
                    return Err(self.error(&format!(
                        "'{name}' is not allowed as an identifier in strict mode"
                    )));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn parse_if_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'if'
        self.expect(&Token::LParen)?;
        self.parse_expression()?;
        self.expect(&Token::RParen)?;

        let else_label = self.emit_label();
        self.emit_op(Op::JumpIfFalse);
        self.emit_jump_placeholder(else_label);

        // Reset completion value to undefined so that empty bodies produce
        // `undefined` rather than leaking the previous statement's value.
        self.emit_completion_reset();
        self.parse_non_lexical_statement()?;

        if self.eat(&Token::Else)? {
            let end_label = self.emit_label();
            self.emit_op(Op::Jump);
            self.emit_jump_placeholder(end_label);
            self.patch_label(else_label);
            self.emit_completion_reset();
            self.parse_non_lexical_statement()?;
            self.patch_label(end_label);
        } else {
            // No else: when condition is false, spec says return
            // NormalCompletion(undefined). Emit a completion reset on the
            // false path (skip it when condition is true via a jump).
            let end_label = self.emit_label();
            self.emit_op(Op::Jump);
            self.emit_jump_placeholder(end_label);
            self.patch_label(else_label);
            self.emit_completion_reset();
            self.patch_label(end_label);
        }
        Ok(())
    }

    fn parse_break_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'break'
        // Optional label
        let label_name = if !self.had_newline
            && self.current != Token::Semicolon
            && self.current != Token::RBrace
            && self.current != Token::Eof
        {
            if let Token::Ident(_) = &self.current {
                Some(self.expect_identifier()?)
            } else {
                None
            }
        } else {
            None
        };
        self.expect_semicolon()?;

        // Find the matching loop context
        let ctx = if let Some(ref name) = label_name {
            self.loop_stack
                .iter()
                .rev()
                .find(|c| c.name.as_deref() == Some(name))
                .cloned()
        } else {
            self.loop_stack.last().cloned()
        };

        if let Some(ctx) = ctx {
            // Pop switch discriminants for any switch contexts we cross.
            let switch_pops = self
                .loop_stack
                .iter()
                .rev()
                .take_while(|c| c.break_label != ctx.break_label)
                .filter(|c| c.is_switch)
                .count();
            for _ in 0..switch_pops {
                self.emit_op(Op::SilentPop);
            }
            // If breaking out of a for-of loop, close the iterator.
            if let Some(iter_slot) = ctx.for_of_iter_slot {
                self.emit_iterator_close_for_break(iter_slot);
            }
            if let Some(&(finally_label, needs_pop_catch)) = self.finally_scope_stack.last() {
                // Break crosses a try/finally boundary: store the actual
                // target in pending_abrupt_jump, optionally pop the catch
                // handler, then jump to the finally block entry.
                self.emit_op(Op::SetAbruptJump);
                self.emit_jump_placeholder(ctx.break_label);
                if needs_pop_catch {
                    self.emit_op(Op::PopCatch);
                }
                self.emit_op(Op::Jump);
                self.emit_jump_placeholder(finally_label);
            } else {
                self.emit_op(Op::Jump);
                self.emit_jump_placeholder(ctx.break_label);
            }
        } else if label_name.is_some() {
            return Err(self.error("undefined break target"));
        } else if self.loop_stack.is_empty() {
            return Err(self.error("break must be inside a loop or switch"));
        }
        Ok(())
    }

    fn parse_continue_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'continue'
        // Optional label
        let label_name = if !self.had_newline
            && self.current != Token::Semicolon
            && self.current != Token::RBrace
            && self.current != Token::Eof
        {
            if let Token::Ident(_) = &self.current {
                Some(self.expect_identifier()?)
            } else {
                None
            }
        } else {
            None
        };
        self.expect_semicolon()?;

        // Find the matching loop context that supports continue
        let ctx = if let Some(ref name) = label_name {
            self.loop_stack
                .iter()
                .rev()
                .find(|c| {
                    (c.continue_target.is_some() || c.continue_label.is_some())
                        && c.name.as_deref() == Some(name)
                })
                .cloned()
        } else {
            self.loop_stack
                .iter()
                .rev()
                .find(|c| c.continue_target.is_some() || c.continue_label.is_some())
                .cloned()
        };

        if let Some(ctx) = ctx {
            // Pop switch discriminants for any switch contexts we cross.
            let switch_pops = self
                .loop_stack
                .iter()
                .rev()
                .take_while(|c| c.break_label != ctx.break_label)
                .filter(|c| c.is_switch)
                .count();
            for _ in 0..switch_pops {
                self.emit_op(Op::SilentPop);
            }
            if let Some(&(finally_label, needs_pop_catch)) = self.finally_scope_stack.last() {
                // Continue crosses a try/finally boundary: store the actual
                // target in pending_abrupt_jump, optionally pop the catch
                // handler, then jump to the finally block entry.
                self.emit_op(Op::SetAbruptJump);
                if let Some(label) = ctx.continue_label {
                    self.emit_jump_placeholder(label);
                } else if let Some(target) = ctx.continue_target {
                    let offset = target as i32 - self.bytecode.len() as i32 - 4;
                    self.emit_i32(offset);
                }
                if needs_pop_catch {
                    self.emit_op(Op::PopCatch);
                }
                self.emit_op(Op::Jump);
                self.emit_jump_placeholder(finally_label);
            } else if let Some(label) = ctx.continue_label {
                // Forward jump (for `for` loops where update is after body)
                self.emit_op(Op::Jump);
                self.emit_jump_placeholder(label);
            } else if let Some(target) = ctx.continue_target {
                // Backward jump (for `while`/`do-while` loops)
                self.emit_op(Op::Jump);
                let offset = target as i32 - self.bytecode.len() as i32 - 4;
                self.emit_i32(offset);
            }
        } else if label_name.is_some() {
            return Err(self.error("undefined continue target"));
        } else {
            return Err(self.error("continue must be inside a loop"));
        }
        Ok(())
    }

    fn parse_while_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'while'
        // Reset completion value to undefined before loop (spec: V = undefined).
        self.emit_completion_reset();
        let loop_start = self.bytecode.len();
        self.expect(&Token::LParen)?;
        self.parse_expression()?;
        self.expect(&Token::RParen)?;

        let exit_label = self.emit_label();
        self.emit_op(Op::JumpIfFalse);
        self.emit_jump_placeholder(exit_label);

        // Push loop context for break/continue
        self.loop_stack.push(LoopContext {
            break_label: exit_label,
            continue_target: Some(loop_start),
            continue_label: None,
            name: self.pending_label.take(),
            for_of_iter_slot: None,
            is_switch: false,
        });

        self.parse_iteration_body()?;

        self.loop_stack.pop();

        // Patch any continue jumps to point here (just before the backward jump)
        // Continue in while goes back to the condition check

        // Jump back to loop start
        self.emit_op(Op::Jump);
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.patch_label(exit_label);
        Ok(())
    }

    fn parse_do_while_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'do'
        // Reset completion value to undefined before loop (spec: V = undefined).
        self.emit_completion_reset();
        let loop_start = self.bytecode.len();
        let break_label = self.emit_label();
        let continue_label = self.emit_label();

        // For do-while, continue goes to the condition check (after the body).
        // Use a forward-jump label since the condition hasn't been emitted yet.
        self.loop_stack.push(LoopContext {
            break_label,
            continue_target: None,
            continue_label: Some(continue_label),
            name: self.pending_label.take(),
            for_of_iter_slot: None,
            is_switch: false,
        });

        self.parse_iteration_body()?;

        self.loop_stack.pop();
        self.patch_label(continue_label);

        self.expect(&Token::While)?;
        self.expect(&Token::LParen)?;
        self.parse_expression()?;
        self.expect(&Token::RParen)?;

        // Jump back if condition is true
        self.emit_op(Op::JumpIfTrue);
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.patch_label(break_label);
        self.expect_semicolon()?;
        Ok(())
    }

    fn parse_for_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'for'
        // Reset completion value to undefined before loop (spec: V = undefined).
        self.emit_completion_reset();
        // Optional `await` keyword for `for await ... of`. Only allowed
        // inside async functions. We accept and then treat the rest as a
        // normal `for-of` since the runtime already awaits in the body;
        // full async-iterator semantics would require iterator-result
        // unwrapping via Promise.resolve at each step.
        let mut is_for_await = false;
        if self.current == Token::Await {
            if !self.in_async {
                return Err(self.error("'for await' is only valid inside async functions"));
            }
            is_for_await = true;
            self.advance()?;
        }
        self.expect(&Token::LParen)?;

        // Detect for-in / for-of with a declaration.
        // Per spec §13.7 (for statements), when the head declares lexical
        // bindings via `let`/`const`, those names enter a scope that is
        // the parent of the body's scope. A `var x` in the body (which
        // hoists out of any block scope) then clashes with the let/const
        // binding and is an early SyntaxError.
        let head_is_lexical = self.check(&Token::Let) || self.check(&Token::Const);
        let for_head_scope_pushed = if head_is_lexical {
            self.block_lexical_scopes.push((Vec::new(), Vec::new()));
            true
        } else {
            false
        };
        if self.check(&Token::Var) || self.check(&Token::Let) || self.check(&Token::Const) {
            if let Some(()) = self.try_parse_for_in_of_decl()? {
                if for_head_scope_pushed
                    && let Some((_lex, vars)) = self.block_lexical_scopes.pop()
                    && let Some(parent) = self.block_lexical_scopes.last_mut()
                {
                    parent.1.extend(vars);
                }
                return Ok(());
            }
            if self.check(&Token::Var) {
                self.parse_var_statement_no_semi()?;
            } else {
                self.parse_let_const_statement_no_semi()?;
            }
        } else if self.check(&Token::LBracket) || self.check(&Token::LBrace) {
            // Bare destructuring for-of: for ([a, b] of arr) or for ({x} of objs)
            if let Some(()) = self.try_parse_for_in_of_bare_pattern()? {
                return Ok(());
            }
            self.parse_expression()?;
            // For-init expressions should not affect completion value.
            self.emit_op(Op::SilentPop);
        } else if self.check(&Token::Ident(String::new()))
            || self.is_contextual_keyword_as_identifier()
        {
            // for (x in obj) or for (x of arr) — bare identifier LHS.
            if let Some(()) = self.try_parse_for_in_of_bare(is_for_await)? {
                return Ok(());
            }
            self.parse_expression()?;
            // For-init expressions should not affect completion value.
            self.emit_op(Op::SilentPop);
        } else if !self.check(&Token::Semicolon) {
            self.parse_expression()?;
            // For-init expressions should not affect completion value.
            self.emit_op(Op::SilentPop);
        }
        self.expect(&Token::Semicolon)?;

        // Condition
        let condition_start = self.bytecode.len();
        let break_label = self.emit_label();
        let exit_label = if !self.check(&Token::Semicolon) {
            self.parse_expression()?;
            self.emit_op(Op::JumpIfFalse);
            self.emit_jump_placeholder(break_label);
            Some(break_label)
        } else {
            None
        };
        self.expect(&Token::Semicolon)?;

        // Update - we need to emit it after the body, so save position
        let update_start = self.bytecode.len();
        let has_update = !self.check(&Token::RParen);
        let mut update_bytes = Vec::new();
        if has_update {
            self.parse_expression()?;
            // Use SilentPop: for-loop update expressions should not
            // alter the statement completion value.
            self.emit_op(Op::SilentPop);
            // Extract the update bytecode to move after body
            update_bytes = self.bytecode[update_start..].to_vec();
            self.bytecode.truncate(update_start);
        }
        self.expect(&Token::RParen)?;

        // For continue, we use a forward-jump label that gets patched to
        // the update section position (right after the body).
        let continue_label = self.emit_label();

        self.loop_stack.push(LoopContext {
            break_label,
            continue_target: None,
            continue_label: Some(continue_label),
            name: self.pending_label.take(),
            for_of_iter_slot: None,
            is_switch: false,
        });

        // Body
        self.parse_iteration_body()?;

        self.loop_stack.pop();

        // Patch continue label (currently unused as we use backward jumps)
        self.patch_label(continue_label);

        // Update (appended after body)
        self.bytecode.extend_from_slice(&update_bytes);

        // Jump back to condition
        self.emit_op(Op::Jump);
        let offset = condition_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        if exit_label.is_some() {
            self.patch_label(break_label);
        } else {
            // No condition: infinite loop. Still need break label.
            self.patch_label(break_label);
        }
        if for_head_scope_pushed
            && let Some((_lex, vars)) = self.block_lexical_scopes.pop()
            && let Some(parent) = self.block_lexical_scopes.last_mut()
        {
            parent.1.extend(vars);
        }
        Ok(())
    }

    /// Try to parse a for-in / for-of with `var`/`let`/`const` declaration.
    /// Returns `Some(())` if a for-in/of was parsed; `None` if it's a regular
    /// `for` loop (caller should continue normal parsing).
    fn try_parse_for_in_of_decl(&mut self) -> Result<Option<()>, ParseError> {
        // Save state for backtracking
        let saved_pos = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;
        let saved_bc_len = self.bytecode.len();
        let saved_locals_len = self.locals.len();
        let saved_next_local = self.next_local;

        let decl_is_lexical = self.check(&Token::Let) || self.check(&Token::Const);
        self.advance()?; // skip var/let/const

        // Check for destructuring pattern: for (let [a,b] of ...) or for (let {x,y} of ...)
        if self.check(&Token::LBracket) || self.check(&Token::LBrace) {
            let pattern = if self.check(&Token::LBracket) {
                self.parse_array_pattern()?
            } else {
                self.parse_object_pattern()?
            };
            let is_in = self.check(&Token::In);
            let of_ident = matches!(&self.current, Token::Ident(s) if s == "of");
            if of_ident && self.lexer.last_ident_had_escape {
                return Err(self.error(
                    "the 'of' contextual keyword must not contain unicode escape sequences",
                ));
            }
            let is_of = matches!(&self.current, Token::Of) || of_ident;
            if !is_in && !is_of {
                // Not a for-in/of: backtrack
                self.lexer.restore_pos(saved_pos);
                self.current = saved_current;
                self.previous = saved_previous;
                self.had_newline = saved_had_newline;
                self.bytecode.truncate(saved_bc_len);
                self.locals.truncate(saved_locals_len);
                self.next_local = saved_next_local;
                return Ok(None);
            }
            self.advance()?; // skip in/of

            // Check for duplicate bound names in destructuring (const/let declarations).
            let mut bound_names = Vec::new();
            collect_pattern_bound_names(&pattern, &mut bound_names);
            for (i, n) in bound_names.iter().enumerate() {
                if bound_names[..i].iter().any(|prev| prev == n) {
                    return Err(self.error(&format!(
                        "duplicate variable name '{n}' in for-in/for-of declaration"
                    )));
                }
            }
            // Register let/const destructuring names as lexical in the
            // head's block scope so body `var x` triggers the §13.7 early
            // error. Var-declared destructuring names are registered as
            // vars instead.
            for n in &bound_names {
                if decl_is_lexical {
                    self.check_block_lexical_name(n)?;
                } else {
                    self.check_block_var_name(n)?;
                }
            }

            // Allocate a temp slot for the loop variable, destructure inside body.
            let loop_idx = self.declare_anonymous_local();
            // for-of: only AssignmentExpression (no comma); for-in: full Expression
            if is_of {
                self.parse_assignment_expr()?;
            } else {
                self.parse_expression()?;
            }
            self.expect(&Token::RParen)?;
            if is_in {
                self.emit_for_in_body_destructured(loop_idx, &pattern, false)?;
            } else {
                self.emit_for_of_body_destructured(loop_idx, &pattern, false)?;
            }
            return Ok(Some(()));
        }

        let name = match &self.current {
            Token::Ident(s) => {
                let s = s.clone();
                self.advance()?;
                s
            }
            _ => {
                // Restore
                self.lexer.restore_pos(saved_pos);
                self.current = saved_current;
                self.previous = saved_previous;
                self.had_newline = saved_had_newline;
                self.bytecode.truncate(saved_bc_len);
                self.locals.truncate(saved_locals_len);
                self.next_local = saved_next_local;
                return Ok(None);
            }
        };

        let is_in = self.check(&Token::In);
        let of_ident = matches!(&self.current, Token::Ident(s) if s == "of");
        let of_had_escape = of_ident && self.lexer.last_ident_had_escape;
        let is_of = matches!(&self.current, Token::Of) || of_ident;
        if !is_in && !is_of {
            self.lexer.restore_pos(saved_pos);
            self.current = saved_current;
            self.previous = saved_previous;
            self.had_newline = saved_had_newline;
            self.bytecode.truncate(saved_bc_len);
            self.locals.truncate(saved_locals_len);
            self.next_local = saved_next_local;
            return Ok(None);
        }
        if of_had_escape {
            return Err(
                self.error("the 'of' contextual keyword must not contain unicode escape sequences")
            );
        }
        self.advance()?; // skip in/of

        // Strict-mode: `for (var eval in ...)` / `for (var arguments of ...)` /
        // `for (let eval of ...)` etc. are early errors per spec §13.7 /
        // §14.5 (VariableDeclaration early errors cascade here).
        self.check_strict_binding_name(&name)?;
        // Register the loop binding in the head's block scope so a body
        // `var <name>` (hoisting past the iteration-body block) collides
        // per §13.7 early errors.
        if decl_is_lexical {
            self.check_block_lexical_name(&name)?;
        } else {
            self.check_block_var_name(&name)?;
        }

        let loop_idx = self.declare_local(&name);
        if is_of {
            self.parse_assignment_expr()?;
        } else {
            self.parse_expression()?;
        }
        self.expect(&Token::RParen)?;
        if is_in {
            self.emit_for_in_body(loop_idx)?;
        } else {
            self.emit_for_of_body(loop_idx)?;
        }
        Ok(Some(()))
    }

    /// Try to parse a for-in / for-of with a bare destructuring pattern LHS.
    /// e.g., `for ([a, b] of arr)` or `for ({x} of objs)`.
    fn try_parse_for_in_of_bare_pattern(&mut self) -> Result<Option<()>, ParseError> {
        let saved_pos = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;
        let saved_bc_len = self.bytecode.len();
        let saved_locals_len = self.locals.len();
        let saved_next_local = self.next_local;

        // Use assignment-pattern parsing which accepts member expression
        // targets (e.g. `for ([x.y] of ...)`) since these are bare patterns
        // not variable declarations.
        let saved_const_len = self.constants.len();
        let pattern = if self.check(&Token::LBracket) {
            self.parse_array_assign_pattern()?
        } else {
            self.parse_object_assign_pattern()?
        };

        let is_in = self.check(&Token::In);
        let of_ident = matches!(&self.current, Token::Ident(s) if s == "of");
        let of_had_escape = of_ident && self.lexer.last_ident_had_escape;
        let is_of = matches!(&self.current, Token::Of) || of_ident;
        if !is_in && !is_of {
            self.lexer.restore_pos(saved_pos);
            self.current = saved_current;
            self.previous = saved_previous;
            self.had_newline = saved_had_newline;
            self.bytecode.truncate(saved_bc_len);
            self.constants.truncate(saved_const_len);
            self.locals.truncate(saved_locals_len);
            self.next_local = saved_next_local;
            return Ok(None);
        }
        if of_had_escape {
            return Err(
                self.error("the 'of' contextual keyword must not contain unicode escape sequences")
            );
        }
        self.advance()?; // skip in/of

        let loop_idx = self.declare_anonymous_local();
        if is_of {
            self.parse_assignment_expr()?;
        } else {
            self.parse_expression()?;
        }
        self.expect(&Token::RParen)?;
        if is_in {
            self.emit_for_in_body_destructured(loop_idx, &pattern, true)?;
        } else {
            self.emit_for_of_body_destructured(loop_idx, &pattern, true)?;
        }
        Ok(Some(()))
    }

    /// Try to parse a for-in / for-of with a bare identifier LHS.
    /// `is_for_await` is true when the enclosing statement is
    /// `for await (...)`, which allows `async` as the LHS — bare
    /// `for (async of ...)` is otherwise a SyntaxError per §13.7.
    fn try_parse_for_in_of_bare(&mut self, is_for_await: bool) -> Result<Option<()>, ParseError> {
        let saved_pos = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;

        let was_async_kw = matches!(self.current, Token::Async);
        let name = match &self.current {
            Token::Ident(s) => s.clone(),
            Token::Async => "async".to_owned(),
            Token::Yield if !self.in_generator && !self.strict_mode => "yield".to_owned(),
            Token::Await if !self.in_async && !self.strict_mode => "await".to_owned(),
            Token::Let if !self.strict_mode => "let".to_owned(),
            _ => return Ok(None),
        };
        self.advance()?;
        let is_in = self.check(&Token::In);
        let of_ident = matches!(&self.current, Token::Ident(s) if s == "of");
        let of_had_escape = of_ident && self.lexer.last_ident_had_escape;
        let is_of = matches!(&self.current, Token::Of) || of_ident;
        if !is_in && !is_of {
            self.lexer.restore_pos(saved_pos);
            self.current = saved_current;
            self.previous = saved_previous;
            self.had_newline = saved_had_newline;
            return Ok(None);
        }
        if of_had_escape {
            return Err(
                self.error("the 'of' contextual keyword must not contain unicode escape sequences")
            );
        }
        // Per §13.7 / §14.7 (for-in/of head LHS), a bare `async` identifier
        // followed by `of` is a SyntaxError in a plain `for-of` to avoid
        // the `async arrow` ambiguity. `for await (async of ...)` is
        // still allowed because the `await` keyword disambiguates.
        if was_async_kw && is_of && !is_for_await {
            return Err(self.error("'async' is not a valid LHS in 'for-of' statement"));
        }
        self.advance()?; // skip in/of

        // Resolve the local slot (or declare one if it doesn't exist yet —
        // matches sloppy-mode behavior of creating a global).
        let loop_idx = self.declare_local(&name);
        if is_of {
            self.parse_assignment_expr()?;
        } else {
            self.parse_expression()?;
        }
        self.expect(&Token::RParen)?;
        if is_in {
            self.emit_for_in_body(loop_idx)?;
        } else {
            self.emit_for_of_body(loop_idx)?;
        }
        Ok(Some(()))
    }

    /// Emit for-in body. On entry, the iterated object is on the stack.
    /// `loop_idx` is the local slot that holds the current key.
    fn emit_for_in_body(&mut self, loop_idx: u16) -> Result<(), ParseError> {
        // Stack: obj
        // Use SilentPop: for-in internals should not affect completion value.
        let obj_slot = self.declare_anonymous_local();
        self.emit_op(Op::SetLocal);
        self.emit_u16(obj_slot);
        self.emit_op(Op::SilentPop);

        // Check for null/undefined — skip if so.
        let skip_label = self.emit_label();
        self.emit_op(Op::GetLocal);
        self.emit_u16(obj_slot);
        self.emit_op(Op::JumpIfNullish);
        self.emit_jump_placeholder(skip_label);

        // Collect all enumerable keys from the prototype chain (for-in spec).
        self.emit_op(Op::GetLocal);
        self.emit_u16(obj_slot);
        self.emit_op(Op::ForInKeys);
        let keys_slot = self.declare_anonymous_local();
        self.emit_op(Op::SetLocal);
        self.emit_u16(keys_slot);
        self.emit_op(Op::SilentPop);

        self.emit_index_loop(keys_slot, loop_idx, true)?;

        self.patch_label(skip_label);
        Ok(())
    }

    /// Lower `yield* <expr>` (with `<expr>` already pushed onto the stack)
    /// into a next-loop using the iterator protocol. The final value of
    /// the expression (the inner iterator's terminal `value`) is left on
    /// the stack.
    ///
    /// Pseudo-code:
    /// ```text
    /// iter = GetIterator(<expr>)
    /// received = undefined
    /// loop {
    ///   next_fn = iter.next
    ///   result = next_fn.call(iter, received)
    ///   if result.done { break result.value }
    ///   received = yield result.value
    /// }
    /// ```
    fn emit_yield_star(&mut self) -> Result<(), ParseError> {
        // Convert iterable to iterator.
        self.emit_op(Op::GetIterator);
        let iter_slot = self.declare_anonymous_local();
        self.emit_op(Op::SetLocal);
        self.emit_u16(iter_slot);
        self.emit_op(Op::Pop);

        // received = undefined
        let recv_slot = self.declare_anonymous_local();
        self.emit_op(Op::LoadUndefined);
        self.emit_op(Op::SetLocal);
        self.emit_u16(recv_slot);
        self.emit_op(Op::Pop);

        let loop_start = self.bytecode.len();
        // iter.next(received)
        self.emit_op(Op::GetLocal);
        self.emit_u16(iter_slot);
        let next_const = self.add_string_constant("next");
        self.emit_op(Op::GetProp);
        self.emit_u32(next_const);
        self.emit_op(Op::GetLocal);
        self.emit_u16(recv_slot);
        self.emit_op(Op::Call);
        self.emit_u16(1);
        // Stack: [result]
        // Dup to read .done without losing result.
        self.emit_op(Op::Dup);
        let done_const = self.add_string_constant("done");
        self.emit_op(Op::GetProp);
        self.emit_u32(done_const);
        // Stack: [result, done_bool]
        let break_label = self.emit_label();
        self.emit_op(Op::JumpIfTrue);
        self.emit_jump_placeholder(break_label);
        // Stack: [result]
        // yield result.value
        let value_const = self.add_string_constant("value");
        self.emit_op(Op::GetProp);
        self.emit_u32(value_const);
        // Stack: [result.value]
        self.emit_op(Op::Yield);
        // After resume, the sent value is on the stack → received = it.
        self.emit_op(Op::SetLocal);
        self.emit_u16(recv_slot);
        self.emit_op(Op::Pop);
        // Jump back to loop_start.
        self.emit_op(Op::Jump);
        #[allow(clippy::cast_possible_truncation)]
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.patch_label(break_label);
        // Stack: [result] (done == true). Replace with result.value.
        self.emit_op(Op::GetProp);
        self.emit_u32(value_const);
        Ok(())
    }

    /// Emit for-of body using the iterator protocol. Iterated value is on the
    /// stack on entry. Generates: `iter = GetIterator(value); loop { res =
    /// iter.next(); if res.done break; loop_var = res.value; body; }`.
    fn emit_for_of_body(&mut self, loop_idx: u16) -> Result<(), ParseError> {
        // Convert iterable to iterator and store in temp slot.
        // Use SilentPop: loop internals should not affect completion value.
        self.emit_op(Op::GetIterator);
        let iter_slot = self.declare_anonymous_local();
        self.emit_op(Op::SetLocal);
        self.emit_u16(iter_slot);
        self.emit_op(Op::SilentPop);

        // Store iterator results in a temp slot so nothing is left on the
        // stack during the loop body. This ensures break/continue can jump
        // to the break label without stack depth mismatch.
        let result_slot = self.declare_anonymous_local();

        let loop_start = self.bytecode.len();
        // result = iter.next()
        self.emit_op(Op::GetLocal);
        self.emit_u16(iter_slot);
        self.emit_op(Op::IteratorNext);
        self.emit_op(Op::SetLocal);
        self.emit_u16(result_slot);
        self.emit_op(Op::SilentPop);

        // Check result.done
        self.emit_op(Op::GetLocal);
        self.emit_u16(result_slot);
        let done_const = self.add_string_constant("done");
        self.emit_op(Op::GetProp);
        self.emit_u32(done_const);
        let break_label = self.emit_label();
        self.emit_op(Op::JumpIfTrue);
        self.emit_jump_placeholder(break_label);

        // Read result.value into loop variable
        self.emit_op(Op::GetLocal);
        self.emit_u16(result_slot);
        let value_const = self.add_string_constant("value");
        self.emit_op(Op::GetProp);
        self.emit_u32(value_const);
        self.emit_op(Op::SetLocal);
        self.emit_u16(loop_idx);
        self.emit_op(Op::SilentPop);

        let continue_label = self.emit_label();
        self.loop_stack.push(LoopContext {
            break_label,
            continue_target: None,
            continue_label: Some(continue_label),
            name: self.pending_label.take(),
            for_of_iter_slot: Some(iter_slot),
            is_switch: false,
        });

        self.parse_iteration_body()?;

        self.loop_stack.pop();
        self.patch_label(continue_label);

        // Jump back to loop_start
        self.emit_op(Op::Jump);
        #[allow(clippy::cast_possible_truncation)]
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.patch_label(break_label);
        Ok(())
    }

    /// Emit for-of body with destructuring. On entry, the iterated value is on
    /// the stack. Each iteration destructures the value into the pattern bindings.
    /// When `is_assignment` is true, targets are existing variables/member exprs
    /// (using `compile_assign_destructuring`); otherwise they are new declarations.
    fn emit_for_of_body_destructured(
        &mut self,
        loop_idx: u16,
        pattern: &BindingPattern,
        is_assignment: bool,
    ) -> Result<(), ParseError> {
        // Use SilentPop for all loop internals to avoid affecting completion value.
        self.emit_op(Op::GetIterator);
        let iter_slot = self.declare_anonymous_local();
        self.emit_op(Op::SetLocal);
        self.emit_u16(iter_slot);
        self.emit_op(Op::SilentPop);

        // Store iterator results in a temp slot so nothing is left on the
        // stack during the loop body. This ensures break/continue can jump
        // to the break label without stack depth mismatch.
        let result_slot = self.declare_anonymous_local();

        let loop_start = self.bytecode.len();
        self.emit_op(Op::GetLocal);
        self.emit_u16(iter_slot);
        self.emit_op(Op::IteratorNext);
        self.emit_op(Op::SetLocal);
        self.emit_u16(result_slot);
        self.emit_op(Op::SilentPop);

        // Check result.done
        self.emit_op(Op::GetLocal);
        self.emit_u16(result_slot);
        let done_const = self.add_string_constant("done");
        self.emit_op(Op::GetProp);
        self.emit_u32(done_const);
        let break_label = self.emit_label();
        self.emit_op(Op::JumpIfTrue);
        self.emit_jump_placeholder(break_label);

        // Read result.value into loop variable
        self.emit_op(Op::GetLocal);
        self.emit_u16(result_slot);
        let value_const = self.add_string_constant("value");
        self.emit_op(Op::GetProp);
        self.emit_u32(value_const);
        self.emit_op(Op::SetLocal);
        self.emit_u16(loop_idx);
        self.emit_op(Op::SilentPop);

        // Destructure the value stored in loop_idx.
        if is_assignment {
            self.compile_assign_destructuring(pattern, loop_idx)?;
        } else {
            self.compile_destructuring(pattern, loop_idx)?;
        }

        let continue_label = self.emit_label();
        self.loop_stack.push(LoopContext {
            break_label,
            continue_target: None,
            continue_label: Some(continue_label),
            name: self.pending_label.take(),
            for_of_iter_slot: Some(iter_slot),
            is_switch: false,
        });

        self.parse_iteration_body()?;

        self.loop_stack.pop();
        self.patch_label(continue_label);

        self.emit_op(Op::Jump);
        #[allow(clippy::cast_possible_truncation)]
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.patch_label(break_label);
        Ok(())
    }

    /// Emit for-in body with destructuring. On entry, the object is on the stack.
    fn emit_for_in_body_destructured(
        &mut self,
        loop_idx: u16,
        pattern: &BindingPattern,
        is_assignment: bool,
    ) -> Result<(), ParseError> {
        // Use SilentPop: for-in internals should not affect completion value.
        let obj_slot = self.declare_anonymous_local();
        self.emit_op(Op::SetLocal);
        self.emit_u16(obj_slot);
        self.emit_op(Op::SilentPop);

        // Skip if null/undefined
        let skip_label = self.emit_label();
        self.emit_op(Op::GetLocal);
        self.emit_u16(obj_slot);
        self.emit_op(Op::JumpIfNullish);
        self.emit_jump_placeholder(skip_label);

        let object_const = self.add_string_constant("Object");
        self.emit_op(Op::GetGlobal);
        self.emit_u32(object_const);
        let keys_const = self.add_string_constant("keys");
        self.emit_op(Op::GetProp);
        self.emit_u32(keys_const);
        self.emit_op(Op::GetLocal);
        self.emit_u16(obj_slot);
        self.emit_op(Op::Call);
        self.emit_u16(1);
        let keys_slot = self.declare_anonymous_local();
        self.emit_op(Op::SetLocal);
        self.emit_u16(keys_slot);
        self.emit_op(Op::SilentPop);

        // Standard index loop over keys array
        let i_slot = self.declare_anonymous_local();
        self.emit_number(0.0);
        self.emit_op(Op::SetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::SilentPop);

        let loop_start = self.bytecode.len();
        self.emit_op(Op::GetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(keys_slot);
        let len_idx = self.add_string_constant("length");
        self.emit_op(Op::GetProp);
        self.emit_u32(len_idx);
        self.emit_op(Op::Lt);
        let break_label = self.emit_label();
        self.emit_op(Op::JumpIfFalse);
        self.emit_jump_placeholder(break_label);

        // loop_var = keys[i]
        self.emit_op(Op::GetLocal);
        self.emit_u16(keys_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::GetElem);
        self.emit_op(Op::SetLocal);
        self.emit_u16(loop_idx);
        self.emit_op(Op::SilentPop);

        // Destructure the value stored in loop_idx.
        if is_assignment {
            self.compile_assign_destructuring(pattern, loop_idx)?;
        } else {
            self.compile_destructuring(pattern, loop_idx)?;
        }

        let continue_label = self.emit_label();
        self.loop_stack.push(LoopContext {
            break_label,
            continue_target: None,
            continue_label: Some(continue_label),
            name: self.pending_label.take(),
            for_of_iter_slot: None,
            is_switch: false,
        });

        self.parse_iteration_body()?;

        self.loop_stack.pop();
        self.patch_label(continue_label);

        // i++ (SilentPop: loop counter increment is internal)
        self.emit_op(Op::GetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::Inc);
        self.emit_op(Op::SetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::SilentPop);

        self.emit_op(Op::Jump);
        #[allow(clippy::cast_possible_truncation)]
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.patch_label(break_label);
        self.patch_label(skip_label);
        Ok(())
    }

    /// Emit a `for (i = 0; i < source.length; i++) { loop_var = source[i]; body }`.
    /// `is_for_in` is purely informational.
    fn emit_index_loop(
        &mut self,
        source_slot: u16,
        loop_idx: u16,
        _is_for_in: bool,
    ) -> Result<(), ParseError> {
        let i_slot = self.declare_anonymous_local();
        // i = 0 (SilentPop: loop internals don't affect completion value)
        self.emit_number(0.0);
        self.emit_op(Op::SetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::SilentPop);

        let loop_start = self.bytecode.len();
        // cond: i < source.length
        self.emit_op(Op::GetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(source_slot);
        let len_idx = self.add_string_constant("length");
        self.emit_op(Op::GetProp);
        self.emit_u32(len_idx);
        self.emit_op(Op::Lt);
        let break_label = self.emit_label();
        self.emit_op(Op::JumpIfFalse);
        self.emit_jump_placeholder(break_label);

        // loop_var = source[i] (SilentPop: assignment to loop var is internal)
        self.emit_op(Op::GetLocal);
        self.emit_u16(source_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::GetElem);
        self.emit_op(Op::SetLocal);
        self.emit_u16(loop_idx);
        self.emit_op(Op::SilentPop);

        let continue_label = self.emit_label();
        self.loop_stack.push(LoopContext {
            break_label,
            continue_target: None,
            continue_label: Some(continue_label),
            name: self.pending_label.take(),
            for_of_iter_slot: None,
            is_switch: false,
        });

        // Parse body.
        self.parse_iteration_body()?;

        self.loop_stack.pop();
        self.patch_label(continue_label);

        // i++ (SilentPop: loop counter increment is internal)
        self.emit_op(Op::GetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::Inc);
        self.emit_op(Op::SetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::SilentPop);

        // jump back to loop_start
        self.emit_op(Op::Jump);
        #[allow(clippy::cast_possible_truncation)]
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.patch_label(break_label);
        Ok(())
    }

    fn parse_var_statement_no_semi(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'var'
        self.parse_var_declarations()?;
        Ok(())
    }

    fn parse_let_const_statement_no_semi(&mut self) -> Result<(), ParseError> {
        let is_const = self.current == Token::Const;
        self.advance()?; // skip 'let'/'const'
        self.parse_var_declarations_inner(is_const)?;
        Ok(())
    }

    fn parse_return_statement(&mut self) -> Result<(), ParseError> {
        if self.function_depth == 0 {
            return Err(self.error("'return' statement is not allowed outside a function"));
        }
        if self.in_static_init {
            return Err(
                self.error("'return' is not allowed inside a class static initialization block")
            );
        }
        self.advance()?; // skip 'return'

        if self.current == Token::Semicolon
            || self.current == Token::RBrace
            || self.current == Token::Eof
            || self.had_newline
        {
            self.emit_op(Op::LoadUndefined);
        } else {
            self.parse_expression()?;
        }
        if self.in_async {
            self.emit_op(Op::ReturnAsync);
        } else {
            self.emit_op(Op::Return);
        }
        self.expect_semicolon()?;
        Ok(())
    }

    fn parse_throw_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'throw'

        if self.had_newline {
            return Err(self.error("no line terminator allowed after 'throw'"));
        }

        self.parse_expression()?;
        self.emit_op(Op::Throw);
        self.expect_semicolon()?;
        Ok(())
    }

    fn parse_try_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'try'
        // Reset completion value to undefined (spec: B = V).
        self.emit_completion_reset();

        // Peek ahead to determine whether this is a pure try/finally (no
        // catch clause). In that case we emit `PushFinally` so the runtime
        // knows the handler is transparent to abrupt-return signals; this
        // matches the spec requirement that `Generator.prototype.return`
        // runs pending finalizers.
        let catch_label = self.emit_label();
        // We need to decide the opcode before parsing the body; do a
        // lookahead over the body to see if a `catch` follows. Since the
        // body is balanced braces we cannot trivially peek, so we always
        // emit `PushCatch` and later patch to `PushFinally` when we
        // discover the absence of a `catch` clause. The opcode byte lives
        // at `push_catch_op_pos`.
        let push_catch_op_pos = self.bytecode.len();
        self.emit_op(Op::PushCatch);
        self.emit_jump_placeholder(catch_label);

        // Pre-create the finally label so break/continue inside the try
        // body can reference it (they need to jump through the finally
        // block before completing the abrupt transfer).
        let finally_label = self.emit_label();
        self.finally_scope_stack.push((finally_label, true));

        // Try block
        self.parse_block()?;
        self.emit_op(Op::PopCatch);

        self.finally_scope_stack.pop();

        self.emit_op(Op::Jump);
        self.emit_jump_placeholder(finally_label);

        // Catch block
        let has_catch = self.eat(&Token::Catch)?;
        if !has_catch {
            // Retroactively mark the handler as a pure-finally handler so
            // that `LeaveFinally` properly rethrows exceptions that were
            // pending when the finally block entered.
            self.bytecode[push_catch_op_pos] = Op::PushFinally as u8;
        }
        if has_catch {
            self.patch_label(catch_label);

            // Wrap the catch body in a fresh `PushFinally` so that an
            // exception (or `return`/`break`) inside the catch body still
            // triggers the finally block before the signal propagates
            // outward. The original `PushCatch` handler was popped when the
            // catch handler activated, so without this PushFinally there
            // is no in-frame handler covering the catch body. When no
            // finally clause follows, `finally_label` is patched directly
            // to the trailing `LeaveFinally` we emit unconditionally, so
            // a throw routes through it and gets rethrown.
            self.emit_op(Op::PushFinally);
            self.emit_jump_placeholder(finally_label);

            // Re-push the finally scope for the catch block so that
            // break/continue inside the catch body also jump through
            // the finally block. The wrapping PushFinally we just emitted
            // means PopCatch is needed before the abrupt jump.
            self.finally_scope_stack.push((finally_label, true));

            // Save locals state so the catch binding is block-scoped.
            let saved_locals_len = self.locals.len();

            // Optional catch binding: catch(e), catch({message}), catch([a, b])
            if self.eat(&Token::LParen)? {
                if self.check(&Token::LBracket) || self.check(&Token::LBrace) {
                    let pattern = if self.check(&Token::LBracket) {
                        self.parse_array_pattern()?
                    } else {
                        self.parse_object_pattern()?
                    };
                    // Check for duplicate bound names in catch parameter.
                    let mut bound = Vec::new();
                    collect_pattern_bound_names(&pattern, &mut bound);
                    for (i, n) in bound.iter().enumerate() {
                        if bound[..i].iter().any(|prev| prev == n) {
                            return Err(self.error(&format!(
                                "duplicate parameter name '{n}' in catch clause"
                            )));
                        }
                    }
                    self.expect(&Token::RParen)?;
                    self.emit_op(Op::GetException);
                    let temp_slot = self.declare_anonymous_local();
                    self.emit_op(Op::SetLocal);
                    self.emit_u16(temp_slot);
                    self.emit_op(Op::Pop);
                    self.compile_destructuring(&pattern, temp_slot)?;
                } else {
                    let name = self.expect_identifier()?;
                    // In strict mode, catch parameter cannot be 'eval' or 'arguments'.
                    if self.strict_mode && (name == "eval" || name == "arguments") {
                        return Err(self.error(&format!(
                            "'{name}' is not a valid catch parameter in strict mode"
                        )));
                    }
                    // Always allocate a fresh local for the catch binding so
                    // it does not shadow an identically-named outer catch
                    // variable in the same slot.
                    let local_idx = self.next_local;
                    self.locals.push(LocalVar {
                        name: name.clone(),
                        index: local_idx,
                    });
                    self.next_local += 1;
                    self.expect(&Token::RParen)?;
                    self.emit_op(Op::GetException);
                    self.emit_op(Op::SetLocal);
                    self.emit_u16(local_idx);
                    self.emit_op(Op::Pop);
                }
            }

            self.parse_block()?;

            // Restore locals to remove the catch binding from scope. The
            // allocated slots remain valid (the VM locals array keeps its
            // size) but the name will no longer resolve to them.
            self.locals.truncate(saved_locals_len);

            // Pop the finally scope we pushed for the catch block.
            self.finally_scope_stack.pop();

            // Match the wrapping `PushFinally` so the catch body's normal
            // completion falls into the finally block too.
            self.emit_op(Op::PopCatch);
        } else {
            self.patch_label(catch_label);
        }

        // Finally block
        let has_finally = self.eat(&Token::Finally)?;
        self.patch_label(finally_label);

        if has_finally {
            self.emit_op(Op::EnterFinally);
            self.parse_block()?;
            self.emit_op(Op::LeaveFinally);
        } else {
            // Even without an explicit finally block, emit LeaveFinally so
            // that pending abrupt jumps (break/continue inside the try body
            // that used SetAbruptJump) are properly consumed.
            self.emit_op(Op::LeaveFinally);
        }

        if !has_catch && !has_finally {
            return Err(self.error("expected 'catch' or 'finally' after 'try'"));
        }

        Ok(())
    }

    fn parse_switch_statement(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'switch'
        // Reset completion value to undefined (spec: V = undefined for switch).
        self.emit_completion_reset();
        self.expect(&Token::LParen)?;
        self.parse_expression()?;
        self.expect(&Token::RParen)?;
        self.expect(&Token::LBrace)?;

        // Track lexical names across the entire switch block for duplicate detection.
        let outer_switch_names = self.switch_lexical_names.take();
        self.switch_lexical_names = Some((Vec::new(), Vec::new()));

        let break_label = self.emit_label();
        self.loop_stack.push(LoopContext {
            break_label,
            continue_target: None, // switch does not support continue
            continue_label: None,
            name: self.pending_label.take(),
            for_of_iter_slot: None,
            is_switch: true,
        });

        // The compilation strategy follows QuickJS: case comparisons and
        // bodies are interleaved.  For each `case`, if there is a pending
        // fall-through from the previous clause's body we emit a Jump that
        // skips over the comparison code, so the fall-through lands directly
        // in the body.  For `default`, we record the body position and skip
        // it during the comparison phase; at the end, the "no match" target
        // is patched to jump to the default body.

        // `no_match_label`: if the previous case comparison failed, jump to
        // this label (the next comparison or default/end).
        let mut no_match_label: Option<u32> = None;
        // `fall_through_label`: if the previous case body falls through,
        // jump to this label (skip the next comparison, land in the next body).
        let mut fall_through_label: Option<u32> = None;
        // Absolute bytecode position of the default clause body start.
        let mut default_body_pos: Option<usize> = None;

        while self.current != Token::RBrace && self.current != Token::Eof {
            match &self.current {
                Token::Case => {
                    self.advance()?;

                    // If there is a fall-through from a previous body, skip
                    // the comparison code and jump directly to the body.
                    let skip_comparison = if fall_through_label.is_some() {
                        let lbl = self.emit_label();
                        self.emit_op(Op::Jump);
                        self.emit_jump_placeholder(lbl);
                        Some(lbl)
                    } else {
                        None
                    };

                    // Patch the previous case's "no match" label here so it
                    // tries this comparison next.
                    if let Some(nm) = no_match_label.take() {
                        self.patch_label(nm);
                    }

                    // Duplicate the discriminant for comparison
                    self.emit_op(Op::Dup);
                    self.parse_expression()?;
                    self.emit_op(Op::StrictEq);
                    self.expect(&Token::Colon)?;

                    let nm_label = self.emit_label();
                    self.emit_op(Op::JumpIfFalse);
                    self.emit_jump_placeholder(nm_label);
                    no_match_label = Some(nm_label);

                    // Patch fall-through and skip-comparison to here (body start).
                    if let Some(ft) = fall_through_label.take() {
                        self.patch_label(ft);
                    }
                    if let Some(sc) = skip_comparison {
                        self.patch_label(sc);
                    }

                    // Parse case body
                    while self.current != Token::Case
                        && self.current != Token::Default
                        && self.current != Token::RBrace
                        && self.current != Token::Eof
                    {
                        self.parse_statement()?;
                    }

                    // Set up fall-through for the next clause.
                    let ft_label = self.emit_label();
                    fall_through_label = Some(ft_label);
                }
                Token::Default => {
                    self.advance()?;
                    self.expect(&Token::Colon)?;

                    // If there is a fall-through from a previous body, skip
                    // the comparison check area and jump to the body.
                    let skip_comparison = if fall_through_label.is_some() {
                        let lbl = self.emit_label();
                        self.emit_op(Op::Jump);
                        self.emit_jump_placeholder(lbl);
                        Some(lbl)
                    } else {
                        None
                    };

                    // Patch the previous "no match" label: the comparison
                    // failed, so skip over the default body and try later cases.
                    // We need a jump that goes to the next case comparison (or end).
                    if let Some(nm) = no_match_label.take() {
                        // If there are cases after default, we need to skip
                        // the default body and try those cases first.
                        // Emit a jump-over-default and patch no_match to here.
                        self.patch_label(nm);
                    }

                    // Jump over the default body during the comparison phase;
                    // we will come back to it if no case matches.
                    let skip_default = self.emit_label();
                    self.emit_op(Op::Jump);
                    self.emit_jump_placeholder(skip_default);
                    no_match_label = Some(skip_default);

                    // Record the default body start position (absolute).
                    default_body_pos = Some(self.bytecode.len());

                    // Patch fall-through and skip-comparison to the body.
                    if let Some(ft) = fall_through_label.take() {
                        self.patch_label(ft);
                    }
                    if let Some(sc) = skip_comparison {
                        self.patch_label(sc);
                    }

                    while self.current != Token::Case
                        && self.current != Token::Default
                        && self.current != Token::RBrace
                        && self.current != Token::Eof
                    {
                        self.parse_statement()?;
                    }

                    let ft_label = self.emit_label();
                    fall_through_label = Some(ft_label);
                }
                _ => return Err(self.error_expected("'case' or 'default'")),
            }
        }

        // Patch the fall-through label first — code falling through from
        // the last clause body must skip over the "no match -> default" jump.
        if let Some(ft) = fall_through_label {
            // Emit a jump to skip over the "no match -> default" trampoline
            // that follows.  This ensures that code falling through from the
            // last case body does not accidentally enter the default body.
            let skip_trampoline = self.emit_label();
            self.emit_op(Op::Jump);
            self.emit_jump_placeholder(skip_trampoline);
            self.patch_label(ft);

            // Patch the final "no match" label.
            if let Some(nm) = no_match_label {
                if let Some(def_pos) = default_body_pos {
                    self.patch_label(nm);
                    self.emit_op(Op::Jump);
                    let operand_pos = self.bytecode.len();
                    #[allow(clippy::cast_possible_wrap)]
                    let offset = def_pos as i32 - (operand_pos as i32 + 4);
                    self.emit_i32(offset);
                } else {
                    self.patch_label(nm);
                }
            }

            self.patch_label(skip_trampoline);
        } else if let Some(nm) = no_match_label {
            if let Some(def_pos) = default_body_pos {
                self.patch_label(nm);
                self.emit_op(Op::Jump);
                let operand_pos = self.bytecode.len();
                #[allow(clippy::cast_possible_wrap)]
                let offset = def_pos as i32 - (operand_pos as i32 + 4);
                self.emit_i32(offset);
            } else {
                self.patch_label(nm);
            }
        }

        self.loop_stack.pop();

        // Restore outer switch lexical names tracking.
        self.switch_lexical_names = outer_switch_names;

        // Patch break_label BEFORE the Pop so that `break` statements jump
        // here and still execute the Pop (removing the discriminant from the
        // stack).  Previously the Pop was emitted before the label patch,
        // meaning `break` would skip it and leave the discriminant on the
        // stack as a stale value.
        self.patch_label(break_label);

        // Pop the discriminant (SilentPop to not affect completion value)
        self.emit_op(Op::SilentPop);

        self.expect(&Token::RBrace)?;
        Ok(())
    }

    fn parse_with_statement(&mut self) -> Result<(), ParseError> {
        if self.strict_mode {
            return Err(self.error("'with' statements are not allowed in strict mode"));
        }
        self.advance()?; // skip 'with'
        self.expect(&Token::LParen)?;
        self.parse_expression()?;
        self.expect(&Token::RParen)?;
        self.emit_op(Op::EnterWith);
        self.with_depth += 1;
        self.direct_with_depth += 1;
        // §14.11 — the body of a `with` statement is a Statement, not a
        // Declaration. FunctionDeclaration at that position is always a
        // SyntaxError. Reuse the iteration-body path which already
        // enforces the same restriction.
        self.parse_iteration_body()?;
        self.with_depth -= 1;
        self.direct_with_depth -= 1;
        self.emit_op(Op::LeaveWith);
        Ok(())
    }

    // -- Import/export parsing --

    fn parse_import_declaration(&mut self) -> Result<(), ParseError> {
        self.is_module = true;
        self.advance()?; // skip 'import'

        // Dynamic import as expression statement: import(...)
        if self.check(&Token::LParen) {
            self.emit_op(Op::DynamicImport);
            self.advance()?;
            self.parse_assignment_expr()?;
            self.expect(&Token::RParen)?;
            self.emit_op(Op::Pop);
            self.expect_semicolon()?;
            return Ok(());
        }

        // import.meta
        if self.check(&Token::Dot) {
            self.advance()?;
            if let Token::Ident(ref s) = self.current
                && s == "meta"
            {
                self.advance()?;
                self.emit_op(Op::ImportMeta);
                self.emit_op(Op::Pop);
                self.expect_semicolon()?;
                return Ok(());
            }
            return Err(self.error("expected 'meta' after 'import.'"));
        }

        // import 'module'; (side-effect import)
        if let Token::String(ref specifier) = self.current {
            let specifier = specifier.clone();
            self.advance()?;
            self.imports.push(("*side-effect*".into(), specifier));
            self.expect_semicolon()?;
            return Ok(());
        }

        // import * as ns from 'module';
        if self.check(&Token::Star) {
            self.advance()?;
            self.expect_as()?;
            let local = self.expect_identifier()?;
            self.expect_from()?;
            let specifier = self.expect_string_literal()?;
            self.imports.push((local.clone(), specifier));
            let local_idx = self.declare_local(&local);
            self.emit_op(Op::LoadUndefined);
            self.emit_op(Op::SetLocal);
            self.emit_u16(local_idx);
            self.emit_op(Op::Pop);
            self.expect_semicolon()?;
            return Ok(());
        }

        // import default, or import { named } from 'module'
        // import default from 'module';
        if let Token::Ident(_) = &self.current {
            let default_local = self.expect_identifier()?;

            if self.check(&Token::Comma) {
                // import default, { ... } from 'module'
                self.advance()?;
                let named = self.parse_import_named_bindings()?;
                self.expect_from()?;
                let specifier = self.expect_string_literal()?;
                self.imports
                    .push((default_local.clone(), specifier.clone()));
                for (imported, local) in &named {
                    self.imports.push((local.clone(), specifier.clone()));
                    let _ = imported; // used for linking, not bytecode
                }
                let local_idx = self.declare_local(&default_local);
                self.emit_op(Op::LoadUndefined);
                self.emit_op(Op::SetLocal);
                self.emit_u16(local_idx);
                self.emit_op(Op::Pop);
                for (_, local) in &named {
                    let idx = self.declare_local(local);
                    self.emit_op(Op::LoadUndefined);
                    self.emit_op(Op::SetLocal);
                    self.emit_u16(idx);
                    self.emit_op(Op::Pop);
                }
                self.expect_semicolon()?;
                return Ok(());
            }

            // import default from 'module';
            self.expect_from()?;
            let specifier = self.expect_string_literal()?;
            self.imports.push((default_local.clone(), specifier));
            let local_idx = self.declare_local(&default_local);
            self.emit_op(Op::LoadUndefined);
            self.emit_op(Op::SetLocal);
            self.emit_u16(local_idx);
            self.emit_op(Op::Pop);
            self.expect_semicolon()?;
            return Ok(());
        }

        // import { x, y as z } from 'module';
        if self.check(&Token::LBrace) {
            let named = self.parse_import_named_bindings()?;
            self.expect_from()?;
            let specifier = self.expect_string_literal()?;
            for (_, local) in &named {
                self.imports.push((local.clone(), specifier.clone()));
                let idx = self.declare_local(local);
                self.emit_op(Op::LoadUndefined);
                self.emit_op(Op::SetLocal);
                self.emit_u16(idx);
                self.emit_op(Op::Pop);
            }
            self.expect_semicolon()?;
            return Ok(());
        }

        Err(self.error("invalid import declaration"))
    }

    fn parse_import_named_bindings(&mut self) -> Result<Vec<(String, String)>, ParseError> {
        self.expect(&Token::LBrace)?;
        let mut bindings = Vec::new();
        if !self.check(&Token::RBrace) {
            loop {
                let imported = self.expect_identifier_or_keyword()?;
                let local = if self.eat_contextual("as")? {
                    self.expect_identifier()?
                } else {
                    imported.clone()
                };
                bindings.push((imported, local));
                if !self.eat(&Token::Comma)? {
                    break;
                }
                if self.check(&Token::RBrace) {
                    break;
                }
            }
        }
        self.expect(&Token::RBrace)?;
        Ok(bindings)
    }

    fn parse_export_declaration(&mut self) -> Result<(), ParseError> {
        self.is_module = true;
        self.advance()?; // skip 'export'

        // export default expr;
        if self.check(&Token::Default) {
            self.advance()?;
            self.exports.push(("default".into(), "default".into()));

            // export default function ...
            if self.check(&Token::Function) {
                self.parse_function_declaration()?;
                self.expect_semicolon()?;
                return Ok(());
            }

            // export default class ... (minimal: skip as expression)
            // export default <expression>;
            self.parse_assignment_expr()?;
            self.emit_op(Op::Pop);
            self.expect_semicolon()?;
            return Ok(());
        }

        // export { x, y as z };
        if self.check(&Token::LBrace) {
            self.advance()?;
            if !self.check(&Token::RBrace) {
                loop {
                    let local = self.expect_identifier_or_keyword()?;
                    let export_name = if self.eat_contextual("as")? {
                        self.expect_identifier_or_keyword()?
                    } else {
                        local.clone()
                    };
                    self.exports.push((export_name, local));
                    if !self.eat(&Token::Comma)? {
                        break;
                    }
                    if self.check(&Token::RBrace) {
                        break;
                    }
                }
            }
            self.expect(&Token::RBrace)?;

            // Optional: export { x } from 'module'; (re-export)
            if self.check(&Token::From) || self.check_contextual("from") {
                self.advance()?;
                let _specifier = self.expect_string_literal()?;
            }

            self.expect_semicolon()?;
            return Ok(());
        }

        // export * from 'module';
        if self.check(&Token::Star) {
            self.advance()?;
            // export * as ns from 'module';
            if self.eat_contextual("as")? {
                let _ns = self.expect_identifier()?;
            }
            self.expect_from()?;
            let _specifier = self.expect_string_literal()?;
            self.expect_semicolon()?;
            return Ok(());
        }

        // export var/let/const ...
        if self.check(&Token::Var) || self.check(&Token::Let) || self.check(&Token::Const) {
            // Collect the names by re-scanning after parsing.
            let saved_lex = self.lexer.save_pos();
            let saved_current = self.current.clone();
            let saved_previous = self.previous.clone();
            let saved_had_newline = self.had_newline;
            // `self.current` is Var/Let/Const; `self.lexer` is already past it.
            // First token to read is the first binding name.
            let mut export_names: Vec<String> = Vec::new();
            let mut paren_depth = 0i32;
            let mut bracket_depth = 0i32;
            let mut brace_depth = 0i32;
            let mut expect_name = true;
            #[allow(clippy::while_let_loop)]
            loop {
                let tok = match self.lexer.next_token() {
                    Ok(t) => t,
                    Err(_) => break,
                };
                match &tok {
                    Token::LParen => paren_depth += 1,
                    Token::RParen => paren_depth -= 1,
                    Token::LBracket => bracket_depth += 1,
                    Token::RBracket => bracket_depth -= 1,
                    Token::LBrace => brace_depth += 1,
                    Token::RBrace => {
                        if brace_depth == 0 {
                            break;
                        }
                        brace_depth -= 1;
                    }
                    Token::Semicolon | Token::Eof
                        if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 =>
                    {
                        break;
                    }
                    Token::Comma if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => {
                        expect_name = true;
                    }
                    Token::Ident(n)
                        if expect_name
                            && paren_depth == 0
                            && bracket_depth == 0
                            && brace_depth == 0 =>
                    {
                        export_names.push(n.clone());
                        expect_name = false;
                    }
                    _ => {}
                }
            }
            // Restore lexer state
            self.lexer.restore_pos(saved_lex);
            self.current = saved_current;
            self.previous = saved_previous;
            self.had_newline = saved_had_newline;

            if self.check(&Token::Var) {
                self.parse_var_statement()?;
            } else {
                self.parse_let_const_statement()?;
            }
            for name in export_names {
                self.exports.push((name.clone(), name));
            }
            return Ok(());
        }

        // export function f() { ... }
        if self.check(&Token::Function) {
            let saved_count = self.locals.len();
            let saved_funcs = self.functions.len();
            self.parse_function_declaration()?;
            if let Some(local) = self.locals.get(saved_count) {
                self.exports.push((local.name.clone(), local.name.clone()));
            } else if let Some(func) = self.functions.get(saved_funcs)
                && !func.name.is_empty()
            {
                self.exports.push((func.name.clone(), func.name.clone()));
            }
            return Ok(());
        }

        // export async function f() { ... }
        if self.check(&Token::Async) {
            let saved_count = self.locals.len();
            let saved_funcs = self.functions.len();
            self.parse_function_declaration()?;
            if let Some(local) = self.locals.get(saved_count) {
                self.exports.push((local.name.clone(), local.name.clone()));
            } else if let Some(func) = self.functions.get(saved_funcs)
                && !func.name.is_empty()
            {
                self.exports.push((func.name.clone(), func.name.clone()));
            }
            return Ok(());
        }

        Err(self.error("invalid export declaration"))
    }

    // -- Module parsing helpers --

    fn expect_from(&mut self) -> Result<(), ParseError> {
        if self.check(&Token::From) || self.check_contextual("from") {
            self.advance()?;
            Ok(())
        } else {
            Err(self.error_expected("'from'"))
        }
    }

    fn expect_as(&mut self) -> Result<(), ParseError> {
        if self.check(&Token::As) || self.check_contextual("as") {
            self.advance()?;
            Ok(())
        } else {
            Err(self.error_expected("'as'"))
        }
    }

    fn expect_string_literal(&mut self) -> Result<String, ParseError> {
        if let Token::String(ref s) = self.current {
            let s = s.clone();
            self.advance()?;
            Ok(s)
        } else {
            Err(self.error_expected("string literal"))
        }
    }

    fn check_contextual(&self, keyword: &str) -> bool {
        matches!(&self.current, Token::Ident(s) if s == keyword)
    }

    fn eat_contextual(&mut self, keyword: &str) -> Result<bool, ParseError> {
        if self.check_contextual(keyword)
            || matches!(
                (&self.current, keyword),
                (Token::As, "as") | (Token::From, "from")
            )
        {
            self.advance()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    // -- Function parsing --

    fn parse_function_declaration(&mut self) -> Result<(), ParseError> {
        // Capture start offset of "function" (or "async" prefix) for
        // `Function.prototype.toString` source preservation.
        let start_offset = self.lexer.token_start;
        // Optional 'async' prefix
        let is_async = self.eat(&Token::Async)?;
        self.advance()?; // skip 'function'

        // Optional generator '*'
        let is_generator = self.eat(&Token::Star)?;

        // Function name (required for declarations)
        let name = if matches!(&self.current, Token::Ident(_))
            || self.is_contextual_keyword_as_identifier()
        {
            self.expect_identifier()?
        } else {
            String::new()
        };

        let mut func = self.parse_function_body(&name, is_generator, is_async)?;
        // `token_end` points to the byte immediately after the closing `}` was
        // consumed, excluding any trailing whitespace/comments.
        let end_offset = self.lexer.token_end;
        func.source_text = self.slice_source(start_offset, end_offset);

        // Reject duplicate lexical names in block and switch scopes for
        // function declarations (they are lexically scoped in blocks).
        if !name.is_empty() {
            self.check_block_lexical_name(&name)?;
            self.check_switch_lexical_name(&name)?;
        }

        // Store nested function and emit closure creation
        let func_idx = self.functions.len();
        self.functions.push(func);

        if !name.is_empty() {
            if self.function_depth == 0 {
                // Top-level function declaration: install on the globals
                // so that nested functions and methods can find it.
                self.emit_op(Op::MakeClosure);
                #[allow(clippy::cast_possible_truncation)]
                self.emit_u32(func_idx as u32);
                self.emit_set_global(&name);
                self.emit_op(Op::Pop);
            } else {
                let local_idx = self.declare_local(&name);
                self.emit_op(Op::MakeClosure);
                #[allow(clippy::cast_possible_truncation)]
                self.emit_u32(func_idx as u32);
                self.emit_op(Op::SetLocal);
                self.emit_u16(local_idx);
                self.emit_op(Op::Pop);
            }
        } else {
            self.emit_op(Op::MakeClosure);
            #[allow(clippy::cast_possible_truncation)]
            self.emit_u32(func_idx as u32);
        }

        Ok(())
    }

    fn parse_function_expression(&mut self) -> Result<(), ParseError> {
        self.parse_function_expression_with_async(false)
    }

    #[allow(dead_code)]
    fn parse_async_function_expression(&mut self) -> Result<(), ParseError> {
        self.parse_function_expression_with_async(true)
    }

    fn parse_async_function_expression_from(
        &mut self,
        start_offset: usize,
    ) -> Result<(), ParseError> {
        self.parse_function_expression_with_async_from(true, start_offset)
    }

    fn parse_function_expression_with_async(&mut self, is_async: bool) -> Result<(), ParseError> {
        let start_offset = self.lexer.token_start;
        self.parse_function_expression_with_async_from(is_async, start_offset)
    }

    fn parse_function_expression_with_async_from(
        &mut self,
        is_async: bool,
        start_offset: usize,
    ) -> Result<(), ParseError> {
        self.advance()?; // skip 'function'

        // Optional generator '*'
        let is_generator = self.eat(&Token::Star)?;

        // Optional name for named function expressions
        let name = if matches!(&self.current, Token::Ident(_))
            || self.is_contextual_keyword_as_identifier()
        {
            self.expect_identifier()?
        } else {
            String::new()
        };
        // §15.5 / §15.6: a {Async,}GeneratorExpression's BindingIdentifier
        // is parsed with [+Yield]; an AsyncFunctionExpression / AsyncGenerator
        // with [+Await]. Reject `yield` / `await` at this position.
        if is_generator && name == "yield" {
            return Err(
                self.error("'yield' is not a valid binding identifier for a generator expression")
            );
        }
        if is_async && name == "await" {
            return Err(self.error(
                "'await' is not a valid binding identifier for an async function expression",
            ));
        }

        let mut func = self.parse_function_body(&name, is_generator, is_async)?;
        // `token_end` points to the byte immediately after the closing `}` was
        // consumed, excluding any trailing whitespace/comments.
        let end_offset = self.lexer.token_end;
        func.source_text = self.slice_source(start_offset, end_offset);

        let func_idx = self.functions.len();
        self.functions.push(func);

        self.emit_op(Op::MakeClosure);
        #[allow(clippy::cast_possible_truncation)]
        self.emit_u32(func_idx as u32);
        Ok(())
    }

    fn parse_arrow_function(&mut self, params: Vec<String>) -> Result<(), ParseError> {
        self.parse_arrow_function_with_source(params, None)
    }

    /// Parse an arrow function, optionally capturing `source_text` starting at
    /// `start_offset`. When `start_offset` is `None`, `prev_token_start` is
    /// used so shorthand arrows like `name => 1` keep the source starting at
    /// `name`.
    fn parse_arrow_function_with_source(
        &mut self,
        params: Vec<String>,
        start_offset: Option<usize>,
    ) -> Result<(), ParseError> {
        let start_offset = start_offset.unwrap_or(self.prev_token_start);
        self.parse_arrow_function_impl(params, start_offset)
    }

    fn parse_arrow_function_impl(
        &mut self,
        params: Vec<String>,
        start_offset: usize,
    ) -> Result<(), ParseError> {
        // Arrow functions always have strict parameter semantics: no duplicates.
        for i in 0..params.len() {
            for j in (i + 1)..params.len() {
                if params[i] == params[j] {
                    return Err(self.error("duplicate parameter name in arrow function"));
                }
            }
        }
        // In strict mode, `arguments` and `eval` are not valid parameter names.
        if self.strict_mode {
            for p in &params {
                if p == "arguments" || p == "eval" {
                    return Err(self.error(&format!(
                        "'{p}' is not a valid parameter name in strict mode"
                    )));
                }
            }
        }
        self.advance()?; // skip '=>'

        // Save outer parser state
        let outer_bytecode = std::mem::take(&mut self.bytecode);
        let outer_constants = std::mem::take(&mut self.constants);
        let outer_template_entries = std::mem::take(&mut self.template_entries);
        let outer_locals = std::mem::take(&mut self.locals);
        let outer_next_local = self.next_local;
        let outer_label_count = self.label_count;
        let outer_label_offsets = std::mem::take(&mut self.label_offsets);
        let outer_functions = std::mem::take(&mut self.functions);
        let outer_loop_stack = std::mem::take(&mut self.loop_stack);
        let outer_function_depth = self.function_depth;
        let outer_with_depth = self.with_depth;
        let outer_direct_with_depth = self.direct_with_depth;
        let mut outer_closure_vars = std::mem::take(&mut self.current_closure_vars);
        let mut outer_captured_locals = std::mem::take(&mut self.current_captured_locals);
        let outer_block_lexical_scopes = std::mem::take(&mut self.block_lexical_scopes);

        if self.function_depth > 0 {
            self.parent_scopes.push(ParentScope {
                locals: outer_locals.clone(),
                closure_vars: outer_closure_vars.clone(),
                captured_locals: outer_captured_locals.clone(),
            });
        }

        self.bytecode = Vec::with_capacity(64);
        self.constants = Vec::new();
        self.locals = Vec::new();
        self.next_local = 0;
        self.label_count = 0;
        self.label_offsets = Vec::new();
        self.functions = Vec::new();
        self.loop_stack = Vec::new();
        self.function_depth += 1;
        self.current_closure_vars = Vec::new();
        self.current_captured_locals = Vec::new();
        // If the parent had a `with` scope, keep with_depth at 1 so that
        // non-local variable accesses inside the inner function use
        // `WithGetVar`/`WithPutVar`. The function will inherit the
        // caller's with-scope chain at call time.
        let parent_had_with = outer_with_depth > 0;
        self.with_depth = if parent_had_with { 1 } else { 0 };
        self.direct_with_depth = 0; // Reset: new function scope has no direct with

        let is_async = self.in_async;

        // Declare parameters as locals
        for param in &params {
            self.declare_local(param);
        }

        let ret_op = if is_async {
            Op::ReturnAsync
        } else {
            Op::Return
        };

        if self.check(&Token::LBrace) {
            // Block body
            self.parse_block()?;
            // Implicit undefined return if no explicit return
            self.emit_op(Op::LoadUndefined);
            self.emit_op(ret_op);
        } else {
            // Expression body - implicit return
            self.parse_assignment_expr()?;
            self.emit_op(ret_op);
        }

        let end_offset = self.lexer.token_end;
        let source_text = self.slice_source(start_offset, end_offset);

        // Simple arrow: params is Vec<String>, no defaults possible
        #[allow(clippy::cast_possible_truncation)]
        let func = ParsedFunction {
            bytecode: std::mem::take(&mut self.bytecode),
            constants: std::mem::take(&mut self.constants),
            arg_count: params.len() as u16,
            fn_length: params.len() as u16,
            var_count: self.next_local,
            is_strict: self.strict_mode,
            name: String::new(),
            imports: Vec::new(),
            exports: Vec::new(),
            is_module: false,
            functions: std::mem::take(&mut self.functions),
            is_generator: false,
            is_async,
            is_class_ctor: false,
            is_derived_ctor: false,
            has_super_access: false,
            needs_with_scope: parent_had_with,
            template_entries: std::mem::take(&mut self.template_entries),
            closure_vars: std::mem::take(&mut self.current_closure_vars),
            captured_locals: std::mem::take(&mut self.current_captured_locals),
            has_simple_params: true, // updated below if non-simple
            is_arrow: true,
            source_text,
        };

        self.pop_parent_scope(
            outer_function_depth,
            &mut outer_captured_locals,
            &mut outer_closure_vars,
        );

        // Restore outer state
        self.bytecode = outer_bytecode;
        self.constants = outer_constants;
        self.template_entries = outer_template_entries;
        self.locals = outer_locals;
        self.next_local = outer_next_local;
        self.label_count = outer_label_count;
        self.label_offsets = outer_label_offsets;
        self.loop_stack = outer_loop_stack;
        self.function_depth = outer_function_depth;
        self.with_depth = outer_with_depth;
        self.direct_with_depth = outer_direct_with_depth;
        self.current_closure_vars = outer_closure_vars;
        self.current_captured_locals = outer_captured_locals;
        self.block_lexical_scopes = outer_block_lexical_scopes;

        let func_idx = outer_functions.len();
        self.functions = outer_functions;
        self.functions.push(func);

        self.emit_op(Op::MakeClosure);
        #[allow(clippy::cast_possible_truncation)]
        self.emit_u32(func_idx as u32);
        Ok(())
    }

    fn parse_function_body(
        &mut self,
        name: &str,
        is_generator: bool,
        is_async: bool,
    ) -> Result<ParsedFunction, ParseError> {
        self.parse_function_body_inner(name, is_generator, is_async, false)
    }

    /// Parse a method body, capturing source text starting at `start_offset`.
    /// Callers pass the byte offset where the method's source begins so the
    /// preserved text round-trips correctly through
    /// `Function.prototype.toString` (including leading `async`, `*`, `get`,
    /// `set`, and the method name).
    fn parse_method_body_from(
        &mut self,
        name: &str,
        is_generator: bool,
        is_async: bool,
        start_offset: usize,
    ) -> Result<ParsedFunction, ParseError> {
        let mut func = self.parse_function_body_inner(name, is_generator, is_async, true)?;
        let end_offset = self.lexer.token_end;
        func.source_text = self.slice_source(start_offset, end_offset);
        Ok(func)
    }

    fn parse_function_body_inner(
        &mut self,
        name: &str,
        is_generator: bool,
        is_async: bool,
        is_method: bool,
    ) -> Result<ParsedFunction, ParseError> {
        self.expect(&Token::LParen)?;

        // Save outer parser state BEFORE parsing parameters so that
        // destructuring default expressions are compiled with the inner
        // function's constant pool (avoiding cross-scope index mismatches).
        let outer_bytecode = std::mem::take(&mut self.bytecode);
        let outer_constants = std::mem::take(&mut self.constants);
        let outer_template_entries = std::mem::take(&mut self.template_entries);
        let outer_locals = std::mem::take(&mut self.locals);
        let outer_next_local = self.next_local;
        let outer_label_count = self.label_count;
        let outer_label_offsets = std::mem::take(&mut self.label_offsets);
        let outer_functions = std::mem::take(&mut self.functions);
        let outer_loop_stack = std::mem::take(&mut self.loop_stack);
        let outer_function_depth = self.function_depth;
        let outer_non_arrow_function_depth = self.non_arrow_function_depth;
        let outer_in_generator = self.in_generator;
        let outer_in_async = self.in_async;
        let outer_with_depth = self.with_depth;
        let outer_direct_with_depth = self.direct_with_depth;
        let mut outer_closure_vars = std::mem::take(&mut self.current_closure_vars);
        let mut outer_captured_locals = std::mem::take(&mut self.current_captured_locals);
        // A function body introduces a fresh lexical environment. Reset
        // `block_lexical_scopes` so outer block-scope entries do not
        // leak into body-level `let`/`const`/`var` duplicate checks.
        let outer_block_lexical_scopes = std::mem::take(&mut self.block_lexical_scopes);
        self.in_generator = is_generator;
        self.in_async = is_async;

        // Push parent scope for closure capture analysis. Only push if we
        // are inside a function (function_depth > 0), because top-level
        // script variables are accessed via globals, not VarRefs.
        if self.function_depth > 0 {
            self.parent_scopes.push(ParentScope {
                locals: outer_locals.clone(),
                closure_vars: outer_closure_vars.clone(),
                captured_locals: outer_captured_locals.clone(),
            });
        }

        self.bytecode = Vec::with_capacity(64);
        self.constants = Vec::new();
        self.locals = Vec::new();
        self.next_local = 0;
        self.label_count = 0;
        self.label_offsets = Vec::new();
        self.functions = Vec::new();
        self.loop_stack = Vec::new();
        self.function_depth += 1;
        self.non_arrow_function_depth += 1;
        self.current_closure_vars = Vec::new();
        self.current_captured_locals = Vec::new();
        let parent_had_with_fn = outer_with_depth > 0;
        self.with_depth = if parent_had_with_fn { 1 } else { 0 };
        self.direct_with_depth = 0;

        let params = self.parse_parameter_list()?;
        self.expect(&Token::RParen)?;

        // Compute fn_length: count params before first default/rest
        let fn_length = compute_fn_length(&params);

        // Declare parameters as locals in the new scope. For destructuring
        // patterns, allocate an anonymous slot for the argument.
        let mut destructure_ops: Vec<(u16, BindingPattern)> = Vec::new();
        // (param_local_idx, default_range) for parameters with defaults.
        let mut default_ops: Vec<(u16, DefaultExprRange)> = Vec::new();
        for param in &params {
            match param {
                ParamSpec::Ident(name) | ParamSpec::Rest(name) => {
                    self.declare_local(name);
                }
                ParamSpec::IdentDefault(name, range) => {
                    let slot = self.declare_local(name);
                    default_ops.push((slot, range.clone()));
                }
                ParamSpec::Pattern(pat) => {
                    let slot = self.declare_anonymous_local();
                    destructure_ops.push((slot, pat.clone()));
                }
                ParamSpec::PatternDefault(pat, range) => {
                    let slot = self.declare_anonymous_local();
                    default_ops.push((slot, range.clone()));
                    destructure_ops.push((slot, pat.clone()));
                }
            }
        }

        let outer_strict = self.strict_mode;

        // Parse block, checking for "use strict" directive at the start
        self.expect(&Token::LBrace)?;
        // Scan directive prologue; enters strict mode if "use strict" appears.
        let entered_strict = self.parse_directive_prologue()?;
        if entered_strict {
            // "use strict" in a function body with non-simple parameters is
            // a SyntaxError per ES2024 sec-function-definitions-static-semantics-early-errors.
            let is_simple = params.iter().all(|p| matches!(p, ParamSpec::Ident(_)));
            if !is_simple {
                return Err(self.error(
                    "illegal 'use strict' directive in function with non-simple parameter list",
                ));
            }
        }

        // Pre-scan function body for `var` declarations and hoist them.
        self.hoist_var_declarations();

        // Duplicate parameter names are forbidden in:
        // - strict mode (always)
        // - generators, async functions, arrow functions (UniqueFormalParameters)
        // - functions with default or destructuring parameters
        let has_defaults = params.iter().any(|p| {
            matches!(
                p,
                ParamSpec::IdentDefault(..) | ParamSpec::PatternDefault(..)
            )
        });
        let has_destructuring = params
            .iter()
            .any(|p| matches!(p, ParamSpec::Pattern(_) | ParamSpec::PatternDefault(..)));
        let require_unique = self.strict_mode
            || is_generator
            || is_async
            || is_method
            || has_defaults
            || has_destructuring;

        if require_unique {
            let bound_names = collect_param_bound_names(&params);
            for (i, n) in bound_names.iter().enumerate() {
                if self.strict_mode && (n == "eval" || n == "arguments") {
                    return Err(self.error(&format!(
                        "parameter name '{n}' is not allowed in strict mode"
                    )));
                }
                if bound_names[..i].iter().any(|prev| prev == n) {
                    return Err(
                        self.error(&format!("duplicate parameter name '{n}' is not allowed"))
                    );
                }
            }
            // Also reject function expressions/declarations named
            // `eval`/`arguments` in strict mode.
            if self.strict_mode && (name == "eval" || name == "arguments") {
                return Err(self.error(&format!(
                    "function name '{name}' is not allowed in strict mode"
                )));
            }
        }

        // Emit default-value initializers. For each parameter `p` with
        // default expression `d`, emit:  if (p === undefined) p = d;
        // The default expression is re-parsed inside the inner scope so it
        // emits into the inner constant pool and may reference parameters.
        if !default_ops.is_empty() {
            // Save current parser state (positioned at start of body).
            let saved_lex = self.lexer.save_pos();
            let saved_current = self.current.clone();
            let saved_previous = self.previous.clone();
            let saved_had_newline = self.had_newline;

            for (slot, range) in &default_ops {
                // GetLocal slot ; LoadUndefined ; StrictEq ; JumpIfFalse skip
                self.emit_op(Op::GetLocal);
                self.emit_u16(*slot);
                self.emit_op(Op::LoadUndefined);
                self.emit_op(Op::StrictEq);
                let skip = self.emit_label();
                self.emit_op(Op::JumpIfFalse);
                self.emit_jump_placeholder(skip);

                // Re-parse the default expression inside the inner scope.
                // Restore the lexer to just past the first token, prime
                // `self.current` with the saved first token, then parse.
                self.lexer.restore_pos(range.lex_after_first.clone());
                self.current = range.first_token.clone();
                self.had_newline = range.had_newline;
                self.parse_assignment_expr()?;

                // SetLocal slot ; Pop
                self.emit_op(Op::SetLocal);
                self.emit_u16(*slot);
                self.emit_op(Op::Pop);
                self.patch_label(skip);
            }

            // Restore parser state to where the body begins.
            self.lexer.restore_pos(saved_lex);
            self.current = saved_current;
            self.previous = saved_previous;
            self.had_newline = saved_had_newline;
        }

        // Emit destructuring code for pattern parameters.
        for (slot, pat) in &destructure_ops {
            self.compile_destructuring(pat, *slot)?;
        }

        // Generators suspend immediately after parameter initialization.
        // The caller of the generator function receives a generator object;
        // the body does not run until the first `next()` resumes this frame.
        if is_generator {
            self.emit_op(Op::InitialYield);
        }

        // Track parameter names for the §10.2.1 early error: BoundNames of
        // FormalParameters must not also occur in the top-level
        // LexicallyDeclaredNames of FunctionBody. Stored separately from
        // `block_lexical_scopes` so a body `var x` (same name as param)
        // stays valid — it's only `let`/`const`/function that conflict.
        // Swap in for the function body and restore on exit.
        let outer_fn_params = std::mem::replace(
            &mut self.current_function_params,
            collect_param_bound_names(&params),
        );

        while self.current != Token::RBrace && self.current != Token::Eof {
            self.parse_statement()?;
        }
        self.current_function_params = outer_fn_params;
        self.expect(&Token::RBrace)?;

        // Implicit undefined return
        self.emit_op(Op::LoadUndefined);
        if is_async {
            self.emit_op(Op::ReturnAsync);
        } else {
            self.emit_op(Op::Return);
        }

        let simple_params = params.iter().all(|p| matches!(p, ParamSpec::Ident(_)));
        #[allow(clippy::cast_possible_truncation)]
        let func = ParsedFunction {
            bytecode: std::mem::take(&mut self.bytecode),
            constants: std::mem::take(&mut self.constants),
            arg_count: params.len() as u16,
            fn_length,
            var_count: self.next_local,
            is_strict: self.strict_mode,
            name: name.to_owned(),
            imports: Vec::new(),
            exports: Vec::new(),
            is_module: false,
            functions: std::mem::take(&mut self.functions),
            is_generator: self.in_generator,
            is_async: self.in_async,
            is_class_ctor: false,
            is_derived_ctor: false,
            has_super_access: false,
            needs_with_scope: parent_had_with_fn,
            template_entries: std::mem::take(&mut self.template_entries),
            closure_vars: std::mem::take(&mut self.current_closure_vars),
            captured_locals: std::mem::take(&mut self.current_captured_locals),
            has_simple_params: simple_params,
            is_arrow: false,
            source_text: String::new(),
        };

        // Pop the parent scope we pushed when entering this function and
        // propagate captured_locals back to the outer scope.
        self.pop_parent_scope(
            outer_function_depth,
            &mut outer_captured_locals,
            &mut outer_closure_vars,
        );

        // Restore outer state
        self.bytecode = outer_bytecode;
        self.constants = outer_constants;
        self.template_entries = outer_template_entries;
        self.locals = outer_locals;
        self.next_local = outer_next_local;
        self.label_count = outer_label_count;
        self.label_offsets = outer_label_offsets;
        self.functions = outer_functions;
        self.loop_stack = outer_loop_stack;
        self.function_depth = outer_function_depth;
        self.non_arrow_function_depth = outer_non_arrow_function_depth;
        self.with_depth = outer_with_depth;
        self.direct_with_depth = outer_direct_with_depth;
        self.in_generator = outer_in_generator;
        self.in_async = outer_in_async;
        self.strict_mode = outer_strict;
        self.lexer.strict_mode = outer_strict;
        self.current_closure_vars = outer_closure_vars;
        self.current_captured_locals = outer_captured_locals;
        self.block_lexical_scopes = outer_block_lexical_scopes;

        Ok(func)
    }

    // -- Class parsing (Phase C) --

    /// Parse a class declaration: `class Name { ... }` or `class Name extends Expr { ... }`.
    /// Emits bytecode to create the class constructor and prototype, define
    /// methods, and store the class binding.
    fn parse_class_declaration(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'class'

        // Class name (required for declarations) — `await` is valid outside
        // async contexts, but `let`/`yield` are NOT since class bodies are
        // implicitly strict.
        let has_name = matches!(&self.current, Token::Ident(_))
            || (matches!(&self.current, Token::Await) && !self.in_async)
            || matches!(&self.current, Token::Async);
        let name = if has_name {
            self.expect_identifier()?
        } else {
            return Err(self.error("class declaration requires a name"));
        };

        self.parse_class_body_and_emit(&name)?;

        // Reject duplicate lexical names in block and switch scopes (class declarations are
        // lexical).
        self.check_block_lexical_name(&name)?;
        self.check_switch_lexical_name(&name)?;

        // Bind the class name (block-scoped like `let`)
        if self.function_depth == 0 {
            let atom = self.add_string_constant(&name);
            self.emit_op(Op::SetGlobal);
            self.emit_u32(atom);
            self.emit_op(Op::Pop);
        } else {
            let local_idx = self.declare_local(&name);
            self.emit_op(Op::SetLocal);
            self.emit_u16(local_idx);
            self.emit_op(Op::Pop);
        }

        Ok(())
    }

    /// Parse a class expression: `class { ... }` or `class Name { ... }`.
    /// Leaves the class constructor on the stack.
    fn parse_class_expression(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'class'

        // Optional name — `await` is valid as a class name outside async
        // contexts, but `let` and `yield` are NOT valid because class
        // definitions are implicitly strict (ES spec §10.2.1).
        let has_name = matches!(&self.current, Token::Ident(_))
            || (matches!(&self.current, Token::Await) && !self.in_async)
            || matches!(&self.current, Token::Async);
        let name = if has_name && !self.check(&Token::Extends) && !self.check(&Token::LBrace) {
            self.expect_identifier()?
        } else {
            String::new()
        };

        self.parse_class_body_and_emit(&name)?;
        // Constructor is left on the stack for the expression
        Ok(())
    }

    /// Core class body parsing: handles `extends`, `{` body `}`, and emits all
    /// class setup bytecode. Leaves the constructor on top of the stack.
    fn parse_class_body_and_emit(&mut self, name: &str) -> Result<(), ParseError> {
        // Per §15.7.1, *all parts* of a ClassDeclaration / ClassExpression
        // — including the ClassHeritage expression — are strict mode code.
        // Activate strict mode before parsing `extends <expr>` so that
        // constructs like `with` are rejected inside the heritage.
        let outer_strict = self.strict_mode;
        self.strict_mode = true;
        self.lexer.strict_mode = true;

        // Optional heritage: `extends expr`
        let has_extends = self.eat(&Token::Extends)?;
        if has_extends {
            // Parse the parent expression and leave it on the stack
            self.parse_assignment_expr()?;
        }

        self.expect(&Token::LBrace)?;

        // Push a new private name scope and reference list for this class body
        self.private_name_scopes.push(Vec::new());
        self.private_name_refs.push(Vec::new());

        // Track whether the enclosing class has a heritage clause so the
        // constructor body can be compiled with `in_derived_ctor = true`.
        let outer_current_class_is_derived = self.current_class_is_derived;
        self.current_class_is_derived = has_extends;
        let elements_result = self.parse_class_elements();
        self.current_class_is_derived = outer_current_class_is_derived;
        let elements = elements_result?;

        self.expect(&Token::RBrace)?;

        // Validate deferred private name references against declared names.
        let refs = self.private_name_refs.pop().unwrap_or_default();
        if let Some(scope) = self.private_name_scopes.last() {
            for (ref_name, line, col) in &refs {
                if !scope.iter().any(|(n, _)| n == ref_name) {
                    return Err(ParseError::Syntax {
                        file: self.file.clone(),
                        line: *line,
                        col: *col,
                        message: format!("private name #{ref_name} is not defined"),
                    });
                }
            }
        }

        // Restore outer strict mode after parsing class body.
        self.strict_mode = outer_strict;
        self.lexer.strict_mode = outer_strict;

        // Pop the private name scope
        let private_names = self.private_name_scopes.pop().unwrap_or_default();

        // Find or synthesize the constructor
        let ctor_func_idx = if let Some(idx) = elements
            .iter()
            .find(|e| e.kind == ClassElementKind::Constructor)
            .map(|e| e.func_idx)
        {
            idx
        } else {
            // Synthesize default constructor
            self.synthesize_default_ctor(name, has_extends, &elements)?
        };

        // Mark the constructor function appropriately and set its name to
        // the class name so that `ClassName.name` returns the correct value.
        if let Some(f) = self.functions.get_mut(ctor_func_idx) {
            f.is_class_ctor = true;
            f.is_derived_ctor = has_extends;
            f.name = name.to_owned();
        }

        // Emit: ClassCreate <ctor_func_idx>
        // Stack: ... (parent if extends) -> ... constructor prototype
        self.emit_op(Op::ClassCreate);
        #[allow(clippy::cast_possible_truncation)]
        self.emit_u32(ctor_func_idx as u32);

        if has_extends {
            // Stack: ... parent constructor prototype -> ... constructor prototype
            // We need parent below constructor/prototype, so it was already pushed
            // before ClassCreate. The ClassSetup opcode uses the parent from stack.
            self.emit_op(Op::ClassSetup);
        }

        // Emit brand additions for private names (for brand checking)
        for (_, atom) in &private_names {
            // Dup the prototype, add brand, pop
            // Actually we need to add the brand to the constructor, not prototype
            // Brand will be added to instances in ClassFieldInit/constructor
            // For now, just record the brand atom for runtime use
            let _ = atom;
        }

        // Define methods on prototype (non-static) and constructor (static)
        for elem in &elements {
            match elem.kind {
                ClassElementKind::Constructor => {} // already handled
                ClassElementKind::Method | ClassElementKind::Getter | ClassElementKind::Setter => {
                    // Stack: ... constructor prototype
                    // Dup prototype, push key, push closure, DefineClassMethod, Pop dup
                    self.emit_op(Op::Dup); // dup prototype
                    self.emit_class_element_key(elem)?;
                    self.emit_op(Op::MakeClosure);
                    #[allow(clippy::cast_possible_truncation)]
                    self.emit_u32(elem.func_idx as u32);
                    let kind_byte = match elem.kind {
                        ClassElementKind::Method => 0,
                        ClassElementKind::Getter => 1,
                        ClassElementKind::Setter => 2,
                        _ => 0,
                    };
                    self.emit_op(Op::DefineClassMethod);
                    self.bytecode.push(kind_byte);
                    self.emit_op(Op::Pop); // pop the dup'd prototype
                }
                ClassElementKind::StaticMethod
                | ClassElementKind::StaticGetter
                | ClassElementKind::StaticSetter => {
                    // Stack: ... constructor prototype
                    // We need the constructor. It's under prototype.
                    // Swap to get constructor on top, dup it, swap back
                    self.emit_op(Op::Swap); // ... prototype constructor
                    self.emit_op(Op::Dup); // ... prototype constructor constructor
                    self.emit_op(Op::Swap); // ... prototype constructor constructor -> rearrange
                    // Actually let me think about this differently.
                    // Stack is: constructor prototype
                    // I need: constructor prototype constructor (to define static on ctor)
                    // Then after DefineClassMethod: constructor prototype
                    // So: emit Swap, Dup, Swap to get ctor on top
                    // ... constructor prototype -> Swap -> prototype constructor
                    // -> Dup -> prototype constructor constructor
                    // -> push key, push closure, DefineClassMethod
                    // stack: prototype constructor
                    // -> Swap -> constructor prototype (restored)

                    // Undo the swaps above and redo correctly:
                    // Scratch the previous emitted ops and redo
                    // Remove last 3 ops (Swap, Dup, Swap)
                    self.bytecode.truncate(self.bytecode.len() - 3);

                    // Stack: constructor prototype
                    self.emit_op(Op::Swap); // prototype constructor
                    self.emit_op(Op::Dup); // prototype constructor constructor
                    self.emit_class_element_key(elem)?;
                    self.emit_op(Op::MakeClosure);
                    #[allow(clippy::cast_possible_truncation)]
                    self.emit_u32(elem.func_idx as u32);
                    let kind_byte = match elem.kind {
                        ClassElementKind::StaticMethod => 3,
                        ClassElementKind::StaticGetter => 4,
                        ClassElementKind::StaticSetter => 5,
                        _ => 3,
                    };
                    self.emit_op(Op::DefineClassMethod);
                    self.bytecode.push(kind_byte);
                    self.emit_op(Op::Pop); // pop the dup'd constructor
                    // Stack: prototype constructor
                    self.emit_op(Op::Swap); // constructor prototype
                }
                ClassElementKind::Field | ClassElementKind::StaticField => {
                    // Handled via ClassFieldInit
                }
                ClassElementKind::StaticBlock => {
                    // Handled separately
                }
                ClassElementKind::PrivateMethod => {
                    // Define private methods on the prototype
                    self.emit_op(Op::Dup); // dup prototype
                    self.emit_op(Op::MakeClosure);
                    #[allow(clippy::cast_possible_truncation)]
                    self.emit_u32(elem.func_idx as u32);
                    // Store as private property
                    self.emit_op(Op::DefinePrivateField);
                    self.emit_u32(elem.name_atom);
                    self.emit_op(Op::Pop); // pop the dup'd prototype
                }
                ClassElementKind::PrivateGetter => {
                    // Private getter: define as an accessor on the prototype.
                    // DefineGetter expects: ... obj key closure -> ... obj
                    self.emit_op(Op::Dup); // dup prototype
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(elem.name_atom);
                    self.emit_op(Op::MakeClosure);
                    #[allow(clippy::cast_possible_truncation)]
                    self.emit_u32(elem.func_idx as u32);
                    self.emit_op(Op::DefineGetter);
                    self.emit_op(Op::Pop); // pop the dup'd prototype
                }
                ClassElementKind::PrivateSetter => {
                    // Private setter: define as an accessor on the prototype.
                    self.emit_op(Op::Dup); // dup prototype
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(elem.name_atom);
                    self.emit_op(Op::MakeClosure);
                    #[allow(clippy::cast_possible_truncation)]
                    self.emit_u32(elem.func_idx as u32);
                    self.emit_op(Op::DefineSetter);
                    self.emit_op(Op::Pop); // pop the dup'd prototype
                }
                ClassElementKind::PrivateField => {
                    // Handled via ClassFieldInit
                }
                ClassElementKind::StaticPrivateMethod => {
                    // Define static private methods on the constructor
                    // Stack: constructor prototype
                    self.emit_op(Op::Swap); // prototype constructor
                    self.emit_op(Op::Dup); // prototype constructor constructor
                    self.emit_op(Op::MakeClosure);
                    #[allow(clippy::cast_possible_truncation)]
                    self.emit_u32(elem.func_idx as u32);
                    self.emit_op(Op::DefinePrivateField);
                    self.emit_u32(elem.name_atom);
                    self.emit_op(Op::Pop); // pop the dup'd constructor
                    self.emit_op(Op::Swap); // constructor prototype
                }
                ClassElementKind::StaticPrivateGetter => {
                    // Stack: constructor prototype
                    self.emit_op(Op::Swap); // prototype constructor
                    self.emit_op(Op::Dup); // prototype constructor constructor
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(elem.name_atom);
                    self.emit_op(Op::MakeClosure);
                    #[allow(clippy::cast_possible_truncation)]
                    self.emit_u32(elem.func_idx as u32);
                    self.emit_op(Op::DefineGetter);
                    self.emit_op(Op::Pop); // pop the dup'd constructor
                    self.emit_op(Op::Swap); // constructor prototype
                }
                ClassElementKind::StaticPrivateSetter => {
                    // Stack: constructor prototype
                    self.emit_op(Op::Swap); // prototype constructor
                    self.emit_op(Op::Dup); // prototype constructor constructor
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(elem.name_atom);
                    self.emit_op(Op::MakeClosure);
                    #[allow(clippy::cast_possible_truncation)]
                    self.emit_u32(elem.func_idx as u32);
                    self.emit_op(Op::DefineSetter);
                    self.emit_op(Op::Pop); // pop the dup'd constructor
                    self.emit_op(Op::Swap); // constructor prototype
                }
                ClassElementKind::StaticPrivateField => {
                    // Handled via static field initializer
                }
            }
        }

        // Collect instance fields (including private fields) for field initializer
        let instance_fields: Vec<&ClassElement> = elements
            .iter()
            .filter(|e| {
                matches!(
                    e.kind,
                    ClassElementKind::Field | ClassElementKind::PrivateField
                )
            })
            .collect();

        // Collect static elements first so we know whether to always emit
        // the instance-init slot even when it is empty. The runtime
        // `ClassFieldInit` handler distinguishes the two calls by whether
        // a `$$field_init_ptr` has already been stored on the constructor.
        let static_elements: Vec<&ClassElement> = elements
            .iter()
            .filter(|e| {
                matches!(
                    e.kind,
                    ClassElementKind::StaticField
                        | ClassElementKind::StaticPrivateField
                        | ClassElementKind::StaticBlock
                )
            })
            .collect();
        let need_instance_slot = !instance_fields.is_empty() || !static_elements.is_empty();

        if need_instance_slot {
            // Synthesize a field initializer function (empty body is fine if
            // there are no instance fields — it just needs to occupy the
            // "instance init" slot so the subsequent emit for static init is
            // treated as the static pass by the runtime).
            let init_idx = self.synthesize_field_init(&instance_fields, has_extends)?;
            // Emit ClassFieldInit on the constructor
            // Stack: constructor prototype -> constructor prototype
            self.emit_op(Op::Swap); // prototype constructor
            self.emit_op(Op::Dup); // prototype constructor constructor
            self.emit_op(Op::ClassFieldInit);
            #[allow(clippy::cast_possible_truncation)]
            self.emit_u32(init_idx as u32);
            self.emit_op(Op::Pop); // prototype constructor
            self.emit_op(Op::Swap); // constructor prototype
        }

        if !static_elements.is_empty() {
            let static_init_idx = self.synthesize_static_init(&static_elements)?;
            // Run the static initializer with the constructor as `this`
            self.emit_op(Op::Swap); // prototype constructor
            self.emit_op(Op::Dup); // prototype constructor constructor
            self.emit_op(Op::ClassFieldInit);
            #[allow(clippy::cast_possible_truncation)]
            self.emit_u32(static_init_idx as u32);
            self.emit_op(Op::Pop); // prototype constructor
            self.emit_op(Op::Swap); // constructor prototype
        }

        // Set constructor.prototype = prototype
        // Stack: constructor prototype
        // We need: constructor.prototype = prototype AND keep constructor on stack
        self.emit_op(Op::Pop); // drop prototype (it was already linked in ClassCreate)

        // Constructor is now on top of stack
        Ok(())
    }

    /// Emit the key for a class element (either a string constant or computed expression).
    fn emit_class_element_key(&mut self, elem: &ClassElement) -> Result<(), ParseError> {
        if elem.is_computed {
            // Re-emit the captured computed key bytecode, adjusting its
            // constant/function indices to the current enclosing function.
            let const_offset = self.constants.len();
            self.constants
                .extend(elem.computed_key_constants.iter().copied());
            let func_offset = self.functions.len();
            self.functions
                .extend(elem.computed_key_functions.iter().cloned());
            let adjusted = adjust_bytecode(&elem.computed_key_bytecode, const_offset, func_offset);
            self.bytecode.extend_from_slice(&adjusted);
        } else {
            let idx = self.add_string_constant(&elem.name);
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
        }
        Ok(())
    }

    /// Parse all class elements inside `{ ... }`.
    fn parse_class_elements(&mut self) -> Result<Vec<ClassElement>, ParseError> {
        let mut elements = Vec::new();
        let mut has_constructor = false;
        // Track private names for duplicate detection.
        // Each entry: (name, has_getter, has_setter, has_other).
        // (name, is_static, has_getter, has_setter, has_other)
        let mut private_names: Vec<(String, bool, bool, bool, bool)> = Vec::new();

        while !self.check(&Token::RBrace) && !self.check(&Token::Eof) {
            // Skip semicolons between class elements
            if self.eat(&Token::Semicolon)? {
                continue;
            }

            let elem = self.parse_one_class_element()?;

            // Reject duplicate constructors.
            if elem.kind == ClassElementKind::Constructor {
                if has_constructor {
                    return Err(self.error("a class may only have one constructor"));
                }
                has_constructor = true;
            }

            // Check for duplicate private names.
            let is_priv = matches!(
                elem.kind,
                ClassElementKind::PrivateMethod
                    | ClassElementKind::PrivateGetter
                    | ClassElementKind::PrivateSetter
                    | ClassElementKind::PrivateField
                    | ClassElementKind::StaticPrivateMethod
                    | ClassElementKind::StaticPrivateGetter
                    | ClassElementKind::StaticPrivateSetter
                    | ClassElementKind::StaticPrivateField
            );
            if is_priv {
                let is_getter = matches!(
                    elem.kind,
                    ClassElementKind::PrivateGetter | ClassElementKind::StaticPrivateGetter
                );
                let is_setter = matches!(
                    elem.kind,
                    ClassElementKind::PrivateSetter | ClassElementKind::StaticPrivateSetter
                );
                let is_other = !is_getter && !is_setter;
                let elem_is_static = matches!(
                    elem.kind,
                    ClassElementKind::StaticPrivateMethod
                        | ClassElementKind::StaticPrivateGetter
                        | ClassElementKind::StaticPrivateSetter
                        | ClassElementKind::StaticPrivateField
                );

                if let Some(entry) = private_names
                    .iter_mut()
                    .find(|(n, is_static, _, _, _)| *n == elem.name && *is_static == elem_is_static)
                {
                    // Duplicate is allowed only for a getter+setter pair
                    // with the same static-ness.
                    let conflict = if is_getter {
                        entry.2 || entry.4 // already has getter or other
                    } else if is_setter {
                        entry.3 || entry.4 // already has setter or other
                    } else {
                        true // method/field always conflicts
                    };
                    if conflict {
                        return Err(self.error(&format!(
                            "duplicate private name '#{}' in class body",
                            elem.name
                        )));
                    }
                    entry.2 |= is_getter;
                    entry.3 |= is_setter;
                    entry.4 |= is_other;
                } else if private_names.iter().any(|(n, _, _, _, _)| *n == elem.name) {
                    // Same name but different static-ness — always a conflict.
                    return Err(self.error(&format!(
                        "duplicate private name '#{}' in class body",
                        elem.name
                    )));
                } else {
                    private_names.push((
                        elem.name.clone(),
                        elem_is_static,
                        is_getter,
                        is_setter,
                        is_other,
                    ));
                }
            }

            elements.push(elem);
        }

        Ok(elements)
    }

    /// Parse a single class element (method, field, static, accessor, private, etc.)
    fn parse_one_class_element(&mut self) -> Result<ClassElement, ParseError> {
        let mut is_static = false;
        let mut is_getter = false;
        let mut is_setter = false;
        let mut is_private = false;
        let mut is_computed = false;

        // Check for 'static' prefix
        if self.check(&Token::Static) {
            // Lookahead: if followed by `{`, it's a static block
            let saved_pos = self.lexer.save_pos();
            let saved_current = self.current.clone();
            let saved_previous = self.previous.clone();
            let saved_had_newline = self.had_newline;

            self.advance()?;

            if self.check(&Token::LBrace) {
                // Static block: `static { ... }`
                let func = self.parse_function_body_block()?;
                let func_idx = self.functions.len();
                self.functions.push(func);
                return Ok(ClassElement {
                    kind: ClassElementKind::StaticBlock,
                    name: String::new(),
                    name_atom: 0,
                    func_idx,
                    is_computed: false,
                    computed_key_bytecode: Vec::new(),
                    computed_key_constants: Vec::new(),
                    computed_key_functions: Vec::new(),
                    field_init_bytecode: Vec::new(),
                    field_init_constants: Vec::new(),
                    field_init_functions: Vec::new(),
                });
            }

            // It's `static method/field`
            is_static = true;

            // Check if `static` is the property name itself (e.g., `static;` or `static = ...`)
            if self.check(&Token::Semicolon) || self.check(&Token::Eq) || self.check(&Token::RBrace)
            {
                // `static` is a field named "static"
                self.lexer.restore_pos(saved_pos);
                self.current = saved_current;
                self.previous = saved_previous;
                self.had_newline = saved_had_newline;
                is_static = false;
            }

            if !is_static {
                // Fall through to parse "static" as a property name
            }
        }

        // Check for get/set accessor prefix
        if !is_static && self.check(&Token::Static) {
            is_static = true;
            self.advance()?;
        }

        // Capture the start offset of the MethodDefinition's source text —
        // per spec §20.2.3.5 `Function.prototype.toString`, the source
        // preserved for a class method starts at its MethodDefinition (i.e.
        // after any leading `static` modifier) and runs through the closing
        // brace. This matches every assertion in the test262
        // `built-ins/Function/prototype/toString/*-static.js` fixtures.
        let element_start = self.lexer.token_start;

        // Check for `async` prefix (async methods / async generator methods).
        // In class bodies, `async` as a method prefix is always recognized
        // regardless of preceding newlines (unlike statement-level where
        // newlines separate statements).
        let mut _is_async = false;
        if self.current == Token::Async {
            // Peek ahead: if followed by a property name, `*`, or `#name`, it's
            // an async method prefix; otherwise `async` is the property name.
            let saved_pos = self.lexer.save_pos();
            let saved_current = self.current.clone();
            let saved_previous = self.previous.clone();
            let saved_had_newline = self.had_newline;
            self.advance()?;
            let next_is_method = matches!(
                &self.current,
                Token::Ident(_)
                    | Token::EscapedReserved(_)
                    | Token::String(_)
                    | Token::Number(_)
                    | Token::LegacyOctal(_)
                    | Token::LBracket
                    | Token::PrivateName(_)
                    | Token::Star
            ) || self.current.is_keyword();

            if next_is_method {
                // Consume `async`; leave current at the next token
                _is_async = true;
            } else {
                // Restore — `async` is the property name itself
                self.lexer.restore_pos(saved_pos);
                self.current = saved_current;
                self.previous = saved_previous;
                self.had_newline = saved_had_newline;
            }
        }

        // Check for accessor keywords
        if (self.current == Token::Get || self.current == Token::Set)
            && self.peek_is_property_name()
        {
            if self.current == Token::Get {
                is_getter = true;
            } else {
                is_setter = true;
            }
            self.advance()?;
        }

        // Check for generator method `*` prefix
        let _is_generator = self.eat(&Token::Star)?;

        // Parse the property name
        let mut computed_key_bytecode: Vec<u8> = Vec::new();
        let mut computed_key_constants: Vec<JsValue> = Vec::new();
        let mut computed_key_functions: Vec<ParsedFunction> = Vec::new();
        let (name, name_atom) = if let Token::PrivateName(ref pn) = self.current {
            is_private = true;
            let pn = pn.clone();
            self.declare_private_name(&pn);
            let atom = self.intern_private_name(&pn);
            self.advance()?;
            (pn, atom)
        } else if self.eat(&Token::LBracket)? {
            // Computed property name. Compile the key expression into an
            // isolated constant/function pool so it can be re-emitted later
            // (when the class field initializer function is synthesized).
            is_computed = true;
            let before_len = self.bytecode.len();
            let outer_constants = std::mem::take(&mut self.constants);
            let outer_functions = std::mem::take(&mut self.functions);
            self.parse_assignment_expr()?;
            self.expect(&Token::RBracket)?;
            let after_len = self.bytecode.len();
            computed_key_bytecode = self.bytecode[before_len..after_len].to_vec();
            self.bytecode.truncate(before_len);
            computed_key_constants = std::mem::replace(&mut self.constants, outer_constants);
            computed_key_functions = std::mem::replace(&mut self.functions, outer_functions);
            // Placeholder name only used for debugging / uniqueness.
            let placeholder = format!("__computed_{before_len}__");
            (placeholder, 0)
        } else {
            let n = self.parse_class_property_name()?;
            let a = self.add_string_constant(&n);
            (n, a)
        };

        // Class body early errors per ES2024 §15.7.
        // `#constructor` private name is forbidden.
        if is_private && name == "constructor" {
            return Err(self.error("classes may not have a private element named '#constructor'"));
        }
        // Non-computed field named "constructor" is forbidden.
        if !is_computed && !is_static && name == "constructor" && !self.check(&Token::LParen) {
            return Err(self.error("classes may not have a field named 'constructor'"));
        }
        // Static non-computed PUBLIC method/field named "prototype" is forbidden.
        // Private methods named "#prototype" are allowed (ES2024 §15.7).
        if is_static && !is_computed && !is_private && name == "prototype" {
            return Err(self.error("classes may not have a static element named 'prototype'"));
        }
        // Static non-computed field named "constructor" is forbidden.
        if is_static && !is_computed && name == "constructor" && !self.check(&Token::LParen) {
            return Err(self.error("classes may not have a static field named 'constructor'"));
        }

        // Determine if this is a method or a field
        if self.check(&Token::LParen) {
            // It's a method
            // Methods named "constructor" have special restrictions.
            let is_named_constructor =
                !is_static && !is_private && !is_computed && name == "constructor";

            // "constructor" cannot be a getter, setter, generator, or async method.
            if is_named_constructor && (is_getter || is_setter || _is_generator || _is_async) {
                return Err(self
                    .error("class constructor may not be a generator, async, getter, or setter"));
            }

            let is_ctor = is_named_constructor && !is_getter && !is_setter;

            // Save outer class state
            let outer_in_class_method = self.in_class_method;
            let outer_in_class_ctor = self.in_class_ctor;
            let outer_in_derived_ctor = self.in_derived_ctor;
            self.in_class_method = true;
            self.in_class_ctor = is_ctor;
            self.in_derived_ctor = is_ctor && self.current_class_is_derived;

            // Validate getter has zero params, setter has exactly one.
            if is_getter || is_setter {
                let saved_pos = self.lexer.save_pos();
                let saved_current = self.current.clone();
                let saved_prev = self.previous.clone();
                let saved_nl = self.had_newline;
                self.advance()?; // skip (
                if is_getter && !self.check(&Token::RParen) {
                    return Err(self.error("getter must have zero parameters"));
                }
                if is_setter {
                    if self.check(&Token::RParen) {
                        return Err(self.error("setter must have exactly one parameter"));
                    }
                    // Skip the single parameter
                    self.advance()?;
                    if self.eat(&Token::Eq)? {
                        // Skip default value
                        self.parse_assignment_expr()?;
                    }
                    if !self.check(&Token::RParen) {
                        return Err(self.error("setter must have exactly one parameter"));
                    }
                }
                self.lexer.restore_pos(saved_pos);
                self.current = saved_current;
                self.previous = saved_prev;
                self.had_newline = saved_nl;
            }

            // Per spec §8.5 SetFunctionName: the displayed name of a private
            // method/getter/setter includes the `#` prefix, since the lexed
            // identifier strips it. Public method names use as-is.
            let displayed = if is_private {
                format!("#{name}")
            } else {
                name.clone()
            };
            let func_name = if is_ctor {
                name.clone()
            } else if is_getter {
                format!("get {displayed}")
            } else if is_setter {
                format!("set {displayed}")
            } else {
                displayed
            };

            let func =
                self.parse_method_body_from(&func_name, _is_generator, _is_async, element_start)?;
            let func_idx = self.functions.len();
            self.functions.push(func);

            // Restore class state
            self.in_class_method = outer_in_class_method;
            self.in_class_ctor = outer_in_class_ctor;
            self.in_derived_ctor = outer_in_derived_ctor;

            let kind = if is_ctor {
                ClassElementKind::Constructor
            } else if is_private {
                if is_getter && is_static {
                    ClassElementKind::StaticPrivateGetter
                } else if is_getter {
                    ClassElementKind::PrivateGetter
                } else if is_setter && is_static {
                    ClassElementKind::StaticPrivateSetter
                } else if is_setter {
                    ClassElementKind::PrivateSetter
                } else if is_static {
                    ClassElementKind::StaticPrivateMethod
                } else {
                    ClassElementKind::PrivateMethod
                }
            } else if is_static {
                if is_getter {
                    ClassElementKind::StaticGetter
                } else if is_setter {
                    ClassElementKind::StaticSetter
                } else {
                    ClassElementKind::StaticMethod
                }
            } else if is_getter {
                ClassElementKind::Getter
            } else if is_setter {
                ClassElementKind::Setter
            } else {
                ClassElementKind::Method
            };

            Ok(ClassElement {
                kind,
                name,
                name_atom,
                func_idx,
                is_computed,
                computed_key_bytecode,
                computed_key_constants,
                computed_key_functions,
                field_init_bytecode: Vec::new(),
                field_init_constants: Vec::new(),
                field_init_functions: Vec::new(),
            })
        } else {
            // It's a field
            // Parse optional initializer
            let (init_bytecode, init_constants, init_functions) = if self.eat(&Token::Eq)? {
                // Capture the initializer expression bytecode
                let outer_bytecode = std::mem::take(&mut self.bytecode);
                let outer_constants = std::mem::take(&mut self.constants);
                let outer_functions = std::mem::take(&mut self.functions);

                self.bytecode = Vec::new();
                self.constants = Vec::new();
                self.functions = Vec::new();

                let outer_in_class_field = self.in_class_field_init;
                self.in_class_field_init = true;
                self.parse_assignment_expr()?;
                self.in_class_field_init = outer_in_class_field;

                let init_bc = std::mem::take(&mut self.bytecode);
                let init_consts = std::mem::take(&mut self.constants);
                let init_funcs = std::mem::take(&mut self.functions);

                self.bytecode = outer_bytecode;
                self.constants = outer_constants;
                self.functions = outer_functions;

                (init_bc, init_consts, init_funcs)
            } else {
                (Vec::new(), Vec::new(), Vec::new())
            };

            self.expect_semicolon()?;

            let kind = if is_private {
                if is_static {
                    ClassElementKind::StaticPrivateField
                } else {
                    ClassElementKind::PrivateField
                }
            } else if is_static {
                ClassElementKind::StaticField
            } else {
                ClassElementKind::Field
            };

            Ok(ClassElement {
                kind,
                name,
                name_atom,
                func_idx: 0,
                is_computed,
                computed_key_bytecode,
                computed_key_constants,
                computed_key_functions,
                field_init_bytecode: init_bytecode,
                field_init_constants: init_constants,
                field_init_functions: init_functions,
            })
        }
    }

    /// Parse a class property name (identifier, string, number, keyword).
    fn parse_class_property_name(&mut self) -> Result<String, ParseError> {
        match &self.current {
            Token::Ident(s) | Token::EscapedReserved(s) => {
                let s = s.clone();
                self.advance()?;
                Ok(s)
            }
            Token::String(s) => {
                let s = s.clone();
                self.advance()?;
                Ok(s)
            }
            Token::Number(n) | Token::LegacyOctal(n) => {
                let s = js_format_number(*n);
                self.advance()?;
                Ok(s)
            }
            Token::Get => {
                self.advance()?;
                Ok("get".to_owned())
            }
            Token::Set => {
                self.advance()?;
                Ok("set".to_owned())
            }
            tok if tok.is_keyword() => {
                let s = self.keyword_as_string();
                self.advance()?;
                Ok(s)
            }
            _ => Err(self.error_expected("class property name")),
        }
    }

    /// Convert the current keyword token to its string representation.
    fn keyword_as_string(&self) -> String {
        match &self.current {
            Token::Get => "get".to_owned(),
            Token::Set => "set".to_owned(),
            Token::Static => "static".to_owned(),
            Token::Let => "let".to_owned(),
            Token::Const => "const".to_owned(),
            Token::Class => "class".to_owned(),
            Token::Extends => "extends".to_owned(),
            Token::Super => "super".to_owned(),
            Token::New => "new".to_owned(),
            Token::Delete => "delete".to_owned(),
            Token::TypeOf => "typeof".to_owned(),
            Token::Void => "void".to_owned(),
            Token::In => "in".to_owned(),
            Token::InstanceOf => "instanceof".to_owned(),
            Token::Return => "return".to_owned(),
            Token::Yield => "yield".to_owned(),
            Token::Await => "await".to_owned(),
            Token::Async => "async".to_owned(),
            Token::This => "this".to_owned(),
            Token::Null => "null".to_owned(),
            Token::True => "true".to_owned(),
            Token::False => "false".to_owned(),
            tok => format!("{tok:?}").to_lowercase(),
        }
    }

    /// Check if the next token could be a property name (used for get/set disambiguation).
    fn peek_is_property_name(&mut self) -> bool {
        // We need to check if what follows `get`/`set` is a property name.
        // Save and restore parser state to peek at the next token.
        let saved_pos = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;

        let result = self.advance().is_ok() && {
            matches!(
                &self.current,
                Token::Ident(_)
                    | Token::EscapedReserved(_)
                    | Token::String(_)
                    | Token::Number(_)
                    | Token::LegacyOctal(_)
                    | Token::LBracket
                    | Token::PrivateName(_)
            ) || self.current.is_keyword()
        };

        self.lexer.restore_pos(saved_pos);
        self.current = saved_current;
        self.previous = saved_previous;
        self.had_newline = saved_had_newline;
        result
    }

    /// Intern a private name in the current class scope, returning the constant
    /// pool atom used as the property key.
    fn intern_private_name(&mut self, name: &str) -> u32 {
        // Always add the private name string to the CURRENT constant pool.
        // When inside a nested function body (e.g., a class method), the
        // constant pool is different from the class definition scope, so we
        // must add the string anew even if it was interned before.
        let key = format!("$$private_{name}");
        self.add_string_constant(&key)
    }

    /// Declare a private name in the innermost class scope so that
    /// references to it within the same class are considered valid.
    /// Called only for class element definitions (fields, methods,
    /// getters, setters), NOT for mere references like `obj.#x`.
    fn declare_private_name(&mut self, name: &str) {
        let key = format!("$$private_{name}");
        let atom = self.add_string_constant(&key);
        if let Some(scope) = self.private_name_scopes.last_mut()
            && !scope.iter().any(|(n, _)| n == name)
        {
            scope.push((name.to_owned(), atom));
        }
    }

    /// Record a private name reference for deferred validation.
    ///
    /// References are validated after the entire class body is parsed to
    /// allow forward references within a class. If there is no enclosing
    /// class scope at all, the error is raised immediately.
    fn validate_private_name_usage(&mut self, name: &str) -> Result<(), ParseError> {
        if self.private_name_scopes.is_empty() {
            return Err(self.error(&format!("private name #{name} is not defined")));
        }
        // Already declared in an enclosing (outer) class scope?
        // Only check scopes above the current one — the current scope may
        // still be collecting declarations.
        let depth = self.private_name_scopes.len();
        for scope in self.private_name_scopes[..depth.saturating_sub(1)]
            .iter()
            .rev()
        {
            if scope.iter().any(|(n, _)| n == name) {
                return Ok(());
            }
        }
        // Record reference for deferred validation against the current
        // (innermost) class scope.
        if let Some(refs) = self.private_name_refs.last_mut() {
            refs.push((name.to_owned(), self.lexer.line(), self.lexer.col()));
        }
        Ok(())
    }

    /// Synthesize a default constructor for a class.
    fn synthesize_default_ctor(
        &mut self,
        name: &str,
        is_derived: bool,
        _elements: &[ClassElement],
    ) -> Result<usize, ParseError> {
        // Save outer state
        let outer_bytecode = std::mem::take(&mut self.bytecode);
        let outer_constants = std::mem::take(&mut self.constants);
        let outer_template_entries = std::mem::take(&mut self.template_entries);
        let outer_locals = std::mem::take(&mut self.locals);
        let outer_next_local = self.next_local;
        let outer_label_count = self.label_count;
        let outer_label_offsets = std::mem::take(&mut self.label_offsets);
        let outer_functions = std::mem::take(&mut self.functions);

        self.bytecode = Vec::with_capacity(16);
        self.constants = Vec::new();
        self.locals = Vec::new();
        self.next_local = 0;
        self.label_count = 0;
        self.label_offsets = Vec::new();
        self.functions = Vec::new();

        if is_derived {
            // default derived: constructor(...args) { super(...args); }
            // Equivalent to:
            //   GetGlobal "arguments"  ; per-frame binding set up by the
            //                            runtime
            //   SuperCallSpread        ; calls the parent (resolved via
            //                            state.active_class_ctor) with
            //                            the elements of `arguments`
            //   Return                 ; constructor returns the
            //                            resulting object
            let args_idx = self.add_string_constant("arguments");
            self.emit_op(Op::GetGlobal);
            self.emit_u32(args_idx);
            self.emit_op(Op::SuperCallSpread);
            self.emit_op(Op::Return);
        } else {
            // default base: constructor() {}
            self.emit_op(Op::LoadUndefined);
            self.emit_op(Op::Return);
        }

        let func = ParsedFunction {
            bytecode: std::mem::take(&mut self.bytecode),
            constants: std::mem::take(&mut self.constants),
            arg_count: 0,
            fn_length: 0,
            var_count: self.next_local,
            is_strict: true, // class bodies are always strict
            name: name.to_owned(),
            imports: Vec::new(),
            exports: Vec::new(),
            is_module: false,
            functions: std::mem::take(&mut self.functions),
            is_generator: false,
            is_async: false,
            is_class_ctor: true,
            is_derived_ctor: is_derived,
            has_super_access: false,
            needs_with_scope: false,
            template_entries: std::mem::take(&mut self.template_entries),
            closure_vars: Vec::new(),
            captured_locals: Vec::new(),
            has_simple_params: true,
            is_arrow: false,
            source_text: String::new(),
        };

        // Restore outer state
        self.bytecode = outer_bytecode;
        self.constants = outer_constants;
        self.template_entries = outer_template_entries;
        self.locals = outer_locals;
        self.next_local = outer_next_local;
        self.label_count = outer_label_count;
        self.label_offsets = outer_label_offsets;

        let func_idx = outer_functions.len() + self.functions.len();
        // We need to add to the outer functions list
        let mut funcs = outer_functions;
        funcs.extend(std::mem::take(&mut self.functions));
        funcs.push(func);
        self.functions = funcs;

        Ok(func_idx)
    }

    /// Parse a block as a function body (for static blocks).
    fn parse_function_body_block(&mut self) -> Result<ParsedFunction, ParseError> {
        // Save outer state
        let outer_bytecode = std::mem::take(&mut self.bytecode);
        let outer_constants = std::mem::take(&mut self.constants);
        let outer_template_entries = std::mem::take(&mut self.template_entries);
        let outer_locals = std::mem::take(&mut self.locals);
        let outer_next_local = self.next_local;
        let outer_label_count = self.label_count;
        let outer_label_offsets = std::mem::take(&mut self.label_offsets);
        let outer_functions = std::mem::take(&mut self.functions);
        let outer_loop_stack = std::mem::take(&mut self.loop_stack);
        let outer_function_depth = self.function_depth;
        let outer_non_arrow_function_depth = self.non_arrow_function_depth;
        let outer_with_depth = self.with_depth;
        let outer_direct_with_depth = self.direct_with_depth;
        let outer_in_generator = self.in_generator;
        let outer_in_async = self.in_async;
        let outer_in_static_init = self.in_static_init;
        let outer_block_lexical_scopes = std::mem::take(&mut self.block_lexical_scopes);
        let mut outer_closure_vars = std::mem::take(&mut self.current_closure_vars);
        let mut outer_captured_locals = std::mem::take(&mut self.current_captured_locals);

        if self.function_depth > 0 {
            self.parent_scopes.push(ParentScope {
                locals: outer_locals.clone(),
                closure_vars: outer_closure_vars.clone(),
                captured_locals: outer_captured_locals.clone(),
            });
        }

        self.bytecode = Vec::with_capacity(64);
        self.constants = Vec::new();
        self.locals = Vec::new();
        self.next_local = 0;
        self.label_count = 0;
        self.label_offsets = Vec::new();
        self.functions = Vec::new();
        self.loop_stack = Vec::new();
        self.function_depth += 1;
        self.non_arrow_function_depth += 1;
        self.current_closure_vars = Vec::new();
        self.current_captured_locals = Vec::new();
        self.with_depth = 0;
        self.direct_with_depth = 0;
        // §15.7 ClassStaticBlockStatementList params are
        // [~Yield, +Await, ~Return] regardless of the enclosing function's
        // kind. Treat `yield` as an identifier (which then trips the
        // strict-mode reserved-word check since class bodies are strict),
        // treat `await` as the await operator, and reject `return`.
        self.in_generator = false;
        self.in_async = true;
        self.in_static_init = true;

        self.expect(&Token::LBrace)?;
        // Establish the static-block's lexical scope so `let x; let x;`
        // and `let x; var x;` are caught by check_block_{lexical,var}_name.
        self.block_lexical_scopes.push((Vec::new(), Vec::new()));
        while self.current != Token::RBrace && self.current != Token::Eof {
            self.parse_statement()?;
        }
        self.block_lexical_scopes.pop();
        self.expect(&Token::RBrace)?;

        self.emit_op(Op::LoadUndefined);
        self.emit_op(Op::Return);

        let func = ParsedFunction {
            bytecode: std::mem::take(&mut self.bytecode),
            constants: std::mem::take(&mut self.constants),
            arg_count: 0,
            fn_length: 0,
            var_count: self.next_local,
            is_strict: true,
            name: String::new(),
            imports: Vec::new(),
            exports: Vec::new(),
            is_module: false,
            functions: std::mem::take(&mut self.functions),
            is_generator: false,
            is_async: false,
            is_class_ctor: false,
            is_derived_ctor: false,
            has_super_access: false,
            needs_with_scope: false,
            template_entries: std::mem::take(&mut self.template_entries),
            closure_vars: std::mem::take(&mut self.current_closure_vars),
            captured_locals: std::mem::take(&mut self.current_captured_locals),
            has_simple_params: true, // updated below if non-simple
            is_arrow: false,
            source_text: String::new(),
        };

        self.pop_parent_scope(
            outer_function_depth,
            &mut outer_captured_locals,
            &mut outer_closure_vars,
        );

        // Restore outer state
        self.bytecode = outer_bytecode;
        self.constants = outer_constants;
        self.template_entries = outer_template_entries;
        self.locals = outer_locals;
        self.next_local = outer_next_local;
        self.label_count = outer_label_count;
        self.label_offsets = outer_label_offsets;
        self.functions = outer_functions;
        self.loop_stack = outer_loop_stack;
        self.function_depth = outer_function_depth;
        self.non_arrow_function_depth = outer_non_arrow_function_depth;
        self.with_depth = outer_with_depth;
        self.direct_with_depth = outer_direct_with_depth;
        self.in_generator = outer_in_generator;
        self.in_async = outer_in_async;
        self.in_static_init = outer_in_static_init;
        self.current_closure_vars = outer_closure_vars;
        self.current_captured_locals = outer_captured_locals;
        self.block_lexical_scopes = outer_block_lexical_scopes;

        Ok(func)
    }

    /// Synthesize a field initializer function for instance fields.
    /// This function will be called with `this` set to the new instance.
    fn synthesize_field_init(
        &mut self,
        fields: &[&ClassElement],
        _is_derived: bool,
    ) -> Result<usize, ParseError> {
        let outer_bytecode = std::mem::take(&mut self.bytecode);
        let outer_constants = std::mem::take(&mut self.constants);
        let outer_template_entries = std::mem::take(&mut self.template_entries);
        let outer_locals = std::mem::take(&mut self.locals);
        let outer_next_local = self.next_local;
        let outer_label_count = self.label_count;
        let outer_label_offsets = std::mem::take(&mut self.label_offsets);
        let outer_functions = std::mem::take(&mut self.functions);

        self.bytecode = Vec::with_capacity(64);
        self.constants = Vec::new();
        self.locals = Vec::new();
        self.next_local = 0;
        self.label_count = 0;
        self.label_offsets = Vec::new();
        self.functions = Vec::new();

        for field in fields {
            if field.is_computed {
                // Computed key: emit `this`, emit key expression, emit
                // init expression, then `SetElem`.
                // Stack progression:
                //   LoadThis                    -> [this]
                //   <key bytecode>              -> [this, key]
                //   <init bytecode or undef>    -> [this, key, value]
                //   SetElem                     -> [value]
                //   Pop                         -> []
                self.emit_op(Op::LoadThis);

                // Re-emit computed key bytecode with adjusted indices.
                let key_const_offset = self.constants.len();
                self.constants
                    .extend(field.computed_key_constants.iter().copied());
                let key_func_offset = self.functions.len();
                self.functions
                    .extend(field.computed_key_functions.iter().cloned());
                let adjusted_key = adjust_bytecode(
                    &field.computed_key_bytecode,
                    key_const_offset,
                    key_func_offset,
                );
                self.bytecode.extend_from_slice(&adjusted_key);

                // Initializer value (or undefined).
                if field.field_init_bytecode.is_empty() {
                    self.emit_op(Op::LoadUndefined);
                } else {
                    let const_offset = self.constants.len();
                    self.constants
                        .extend(field.field_init_constants.iter().copied());
                    let func_offset = self.functions.len();
                    self.functions
                        .extend(field.field_init_functions.iter().cloned());
                    let adjusted =
                        adjust_bytecode(&field.field_init_bytecode, const_offset, func_offset);
                    self.bytecode.extend_from_slice(&adjusted);
                }

                self.emit_op(Op::SetElem);
                self.emit_op(Op::Pop);
                continue;
            }

            // this.name = init_expr (or undefined)
            self.emit_op(Op::LoadThis);
            if field.field_init_bytecode.is_empty() {
                self.emit_op(Op::LoadUndefined);
            } else {
                // Re-emit the initializer bytecode with its constants
                let const_offset = self.constants.len();
                self.constants
                    .extend(field.field_init_constants.iter().copied());
                // Append nested functions
                let func_offset = self.functions.len();
                self.functions
                    .extend(field.field_init_functions.iter().cloned());
                // Rewrite the bytecode to adjust constant/function indices
                let adjusted =
                    adjust_bytecode(&field.field_init_bytecode, const_offset, func_offset);
                self.bytecode.extend_from_slice(&adjusted);
            }

            if field.kind == ClassElementKind::PrivateField {
                // Use DefinePrivateField — re-intern the private name in this
                // function's own constant pool since `field.name_atom` refers to
                // the outer (class-body) constant pool which is inaccessible here.
                let private_key = format!("$$private_{}", field.name);
                let atom = self.add_string_constant(&private_key);
                self.emit_op(Op::DefinePrivateField);
                self.emit_u32(atom);
            } else {
                // SetProp
                let atom = self.add_string_constant(&field.name);
                self.emit_op(Op::SetProp);
                self.emit_u32(atom);
                self.emit_op(Op::Pop);
            }
        }

        self.emit_op(Op::LoadUndefined);
        self.emit_op(Op::Return);

        let func = ParsedFunction {
            bytecode: std::mem::take(&mut self.bytecode),
            constants: std::mem::take(&mut self.constants),
            arg_count: 0,
            fn_length: 0,
            var_count: self.next_local,
            is_strict: true,
            name: ".field_init".to_owned(),
            imports: Vec::new(),
            exports: Vec::new(),
            is_module: false,
            functions: std::mem::take(&mut self.functions),
            is_generator: false,
            is_async: false,
            is_class_ctor: false,
            is_derived_ctor: false,
            has_super_access: false,
            needs_with_scope: false,
            template_entries: std::mem::take(&mut self.template_entries),
            closure_vars: Vec::new(),
            captured_locals: Vec::new(),
            has_simple_params: true,
            is_arrow: false,
            source_text: String::new(),
        };

        self.bytecode = outer_bytecode;
        self.constants = outer_constants;
        self.template_entries = outer_template_entries;
        self.locals = outer_locals;
        self.next_local = outer_next_local;
        self.label_count = outer_label_count;
        self.label_offsets = outer_label_offsets;
        let func_idx = outer_functions.len() + self.functions.len();
        let mut funcs = outer_functions;
        funcs.extend(std::mem::take(&mut self.functions));
        funcs.push(func);
        self.functions = funcs;

        Ok(func_idx)
    }

    /// Synthesize a static field/block initializer function.
    fn synthesize_static_init(&mut self, elements: &[&ClassElement]) -> Result<usize, ParseError> {
        let outer_bytecode = std::mem::take(&mut self.bytecode);
        let outer_constants = std::mem::take(&mut self.constants);
        let outer_template_entries = std::mem::take(&mut self.template_entries);
        let outer_locals = std::mem::take(&mut self.locals);
        let outer_next_local = self.next_local;
        let outer_label_count = self.label_count;
        let outer_label_offsets = std::mem::take(&mut self.label_offsets);
        let outer_functions = std::mem::take(&mut self.functions);

        self.bytecode = Vec::with_capacity(64);
        self.constants = Vec::new();
        self.locals = Vec::new();
        self.next_local = 0;
        self.label_count = 0;
        self.label_offsets = Vec::new();
        self.functions = Vec::new();

        for elem in elements {
            match elem.kind {
                ClassElementKind::StaticField | ClassElementKind::StaticPrivateField => {
                    if elem.is_computed {
                        // Computed static field: this[key] = value.
                        self.emit_op(Op::LoadThis);

                        let key_const_offset = self.constants.len();
                        self.constants
                            .extend(elem.computed_key_constants.iter().copied());
                        let key_func_offset = self.functions.len();
                        self.functions
                            .extend(elem.computed_key_functions.iter().cloned());
                        let adjusted_key = adjust_bytecode(
                            &elem.computed_key_bytecode,
                            key_const_offset,
                            key_func_offset,
                        );
                        self.bytecode.extend_from_slice(&adjusted_key);

                        if elem.field_init_bytecode.is_empty() {
                            self.emit_op(Op::LoadUndefined);
                        } else {
                            let const_offset = self.constants.len();
                            self.constants
                                .extend(elem.field_init_constants.iter().copied());
                            let func_offset = self.functions.len();
                            self.functions
                                .extend(elem.field_init_functions.iter().cloned());
                            let adjusted = adjust_bytecode(
                                &elem.field_init_bytecode,
                                const_offset,
                                func_offset,
                            );
                            self.bytecode.extend_from_slice(&adjusted);
                        }

                        self.emit_op(Op::SetElem);
                        self.emit_op(Op::Pop);
                        continue;
                    }

                    self.emit_op(Op::LoadThis);
                    if elem.field_init_bytecode.is_empty() {
                        self.emit_op(Op::LoadUndefined);
                    } else {
                        let const_offset = self.constants.len();
                        self.constants
                            .extend(elem.field_init_constants.iter().copied());
                        let func_offset = self.functions.len();
                        self.functions
                            .extend(elem.field_init_functions.iter().cloned());
                        let adjusted =
                            adjust_bytecode(&elem.field_init_bytecode, const_offset, func_offset);
                        self.bytecode.extend_from_slice(&adjusted);
                    }
                    if elem.kind == ClassElementKind::StaticPrivateField {
                        // Re-intern the private name into this function's
                        // constant pool (same issue as synthesize_field_init).
                        let private_key = format!("$$private_{}", elem.name);
                        let atom = self.add_string_constant(&private_key);
                        self.emit_op(Op::DefinePrivateField);
                        self.emit_u32(atom);
                    } else {
                        let atom = self.add_string_constant(&elem.name);
                        self.emit_op(Op::SetProp);
                        self.emit_u32(atom);
                        self.emit_op(Op::Pop);
                    }
                }
                ClassElementKind::StaticBlock => {
                    // Call the static block function with this = constructor
                    self.emit_op(Op::LoadThis);
                    self.emit_op(Op::MakeClosure);
                    #[allow(clippy::cast_possible_truncation)]
                    self.emit_u32(elem.func_idx as u32);
                    self.emit_op(Op::Call);
                    self.emit_u16(0);
                    self.emit_op(Op::Pop);
                }
                _ => {}
            }
        }

        self.emit_op(Op::LoadUndefined);
        self.emit_op(Op::Return);

        let func = ParsedFunction {
            bytecode: std::mem::take(&mut self.bytecode),
            constants: std::mem::take(&mut self.constants),
            arg_count: 0,
            fn_length: 0,
            var_count: self.next_local,
            is_strict: true,
            name: ".static_init".to_owned(),
            imports: Vec::new(),
            exports: Vec::new(),
            is_module: false,
            functions: std::mem::take(&mut self.functions),
            is_generator: false,
            is_async: false,
            is_class_ctor: false,
            is_derived_ctor: false,
            has_super_access: false,
            needs_with_scope: false,
            template_entries: std::mem::take(&mut self.template_entries),
            closure_vars: Vec::new(),
            captured_locals: Vec::new(),
            has_simple_params: true,
            is_arrow: false,
            source_text: String::new(),
        };

        self.bytecode = outer_bytecode;
        self.constants = outer_constants;
        self.template_entries = outer_template_entries;
        self.locals = outer_locals;
        self.next_local = outer_next_local;
        self.label_count = outer_label_count;
        self.label_offsets = outer_label_offsets;
        let func_idx = outer_functions.len() + self.functions.len();
        let mut funcs = outer_functions;
        funcs.extend(std::mem::take(&mut self.functions));
        funcs.push(func);
        self.functions = funcs;

        Ok(func_idx)
    }

    fn parse_parameter_list(&mut self) -> Result<Vec<ParamSpec>, ParseError> {
        let mut params: Vec<ParamSpec> = Vec::new();
        if !self.check(&Token::RParen) {
            loop {
                // Rest parameter
                if self.eat(&Token::DotDotDot)? {
                    let name = self.expect_identifier()?;
                    params.push(ParamSpec::Rest(name));
                    break;
                }
                // Destructuring parameter
                if self.check(&Token::LBracket) {
                    let pat = self.parse_array_pattern()?;
                    if self.eat(&Token::Eq)? {
                        let first_token = self.current.clone();
                        let had_newline = self.had_newline;
                        let lex_after_first = self.lexer.save_pos();
                        let bc_start = self.bytecode.len();
                        self.param_default_depth += 1;
                        let result = self.parse_assignment_expr();
                        self.param_default_depth -= 1;
                        result?;
                        self.bytecode.truncate(bc_start);
                        params.push(ParamSpec::PatternDefault(
                            pat,
                            DefaultExprRange {
                                lex_after_first,
                                first_token,
                                had_newline,
                            },
                        ));
                    } else {
                        params.push(ParamSpec::Pattern(pat));
                    }
                } else if self.check(&Token::LBrace) {
                    let pat = self.parse_object_pattern()?;
                    if self.eat(&Token::Eq)? {
                        let first_token = self.current.clone();
                        let had_newline = self.had_newline;
                        let lex_after_first = self.lexer.save_pos();
                        let bc_start = self.bytecode.len();
                        self.param_default_depth += 1;
                        let result = self.parse_assignment_expr();
                        self.param_default_depth -= 1;
                        result?;
                        self.bytecode.truncate(bc_start);
                        params.push(ParamSpec::PatternDefault(
                            pat,
                            DefaultExprRange {
                                lex_after_first,
                                first_token,
                                had_newline,
                            },
                        ));
                    } else {
                        params.push(ParamSpec::Pattern(pat));
                    }
                } else {
                    let name = self.expect_identifier()?;
                    if self.eat(&Token::Eq)? {
                        // Capture lexer position at the start of the default
                        // expression. We parse-and-discard here, then store
                        // the (start, end) range so the default can be
                        // re-parsed inside the inner function scope.
                        // After eating `=`, `self.current` holds the first
                        // token of the default expression, and the lexer is
                        // positioned just past that token. Capture both so
                        // we can re-parse the default inside the inner
                        // function scope.
                        let first_token = self.current.clone();
                        let had_newline = self.had_newline;
                        let lex_after_first = self.lexer.save_pos();
                        let bc_start = self.bytecode.len();
                        self.param_default_depth += 1;
                        let result = self.parse_assignment_expr();
                        self.param_default_depth -= 1;
                        result?;
                        // Discard the outer-scope bytecode emitted for the
                        // default; it will be re-emitted inside the inner
                        // function scope so that constant indices match.
                        self.bytecode.truncate(bc_start);
                        params.push(ParamSpec::IdentDefault(
                            name,
                            DefaultExprRange {
                                lex_after_first,
                                first_token,
                                had_newline,
                            },
                        ));
                    } else {
                        params.push(ParamSpec::Ident(name));
                    }
                }

                if !self.eat(&Token::Comma)? {
                    break;
                }
                if self.check(&Token::RParen) {
                    break; // trailing comma
                }
            }
        }
        Ok(params)
    }

    /// Peek ahead to check if the next token after the current identifier is `:`.
    ///
    /// Uses the lexer's save/restore mechanism for backtracking.
    fn peek_is_colon(&mut self) -> bool {
        let saved_pos = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;
        let result = self.advance().is_ok() && self.current == Token::Colon;
        self.lexer.restore_pos(saved_pos);
        self.current = saved_current;
        self.previous = saved_previous;
        self.had_newline = saved_had_newline;
        result
    }

    /// Check if the current position is a labelled function declaration:
    /// `label: function` or `label1: label2: function` etc.
    /// Uses lookahead by saving/restoring lexer position.
    fn is_labelled_function(&mut self) -> bool {
        // We're at an identifier and peek_is_colon() is true.
        // Save state and scan ahead through `ident :` pairs.
        let saved_pos = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;

        let result = (|| {
            self.advance().ok()?; // skip label ident
            self.advance().ok()?; // skip colon
            loop {
                if matches!(self.current, Token::Function) {
                    return Some(true);
                }
                if matches!(self.current, Token::Ident(_)) && self.peek_is_colon() {
                    self.advance().ok()?; // skip label ident
                    self.advance().ok()?; // skip colon
                } else {
                    return Some(false);
                }
            }
        })()
        .unwrap_or(false);

        // Restore state
        self.lexer.restore_pos(saved_pos);
        self.current = saved_current;
        self.previous = saved_previous;
        self.had_newline = saved_had_newline;
        result
    }

    /// Parse a labeled statement: `ident : statement`.
    ///
    /// The label name is stored so that `break label` can reference it.
    /// For loop/switch statements, the label is attached to the loop context.
    fn parse_labeled_statement(&mut self) -> Result<(), ParseError> {
        let label_name = self.expect_identifier()?;
        self.expect(&Token::Colon)?;

        // §14.13.1 Early Errors: a LabelledStatement must not contain a
        // LabelledStatement with a matching LabelIdentifier. Check the
        // current function's active labels (from loop_stack) for a clash.
        for ctx in &self.loop_stack {
            if let Some(existing) = &ctx.name
                && existing == &label_name
            {
                return Err(self.error(&format!(
                    "duplicate label '{label_name}' in nested labelled statement"
                )));
            }
        }

        // For loop/switch statements, the label is picked up via
        // `pending_label`. For non-loop statements (e.g. blocks), we push
        // a LoopContext so that `break label` can resolve the target.
        let is_loop_or_switch = matches!(
            self.current,
            Token::For | Token::While | Token::Do | Token::Switch
        );
        if is_loop_or_switch {
            self.pending_label = Some(label_name);
            let result = self.parse_non_lexical_statement();
            self.pending_label = None;
            result
        } else {
            let break_label = self.emit_label();
            self.loop_stack.push(LoopContext {
                break_label,
                continue_target: None,
                continue_label: None,
                name: Some(label_name),
                for_of_iter_slot: None,
                is_switch: false,
            });
            self.parse_non_lexical_statement()?;
            self.loop_stack.pop();
            self.patch_label(break_label);
            Ok(())
        }
    }

    fn parse_expression_statement(&mut self) -> Result<(), ParseError> {
        self.parse_expression()?;
        self.emit_op(Op::Pop);
        self.expect_semicolon()?;
        Ok(())
    }

    // -- Expression parsing (Pratt parser) --

    fn parse_expression(&mut self) -> Result<(), ParseError> {
        self.parse_assignment_expr()?;

        // Comma operator
        while self.eat(&Token::Comma)? {
            self.emit_op(Op::Pop);
            self.parse_assignment_expr()?;
        }
        Ok(())
    }

    fn parse_assignment_expr(&mut self) -> Result<(), ParseError> {
        // Inside a generator body, `yield` is a leading keyword that produces
        // an AssignmentExpression. Accept both `yield` (no operand → yields
        // undefined) and `yield expr`. `yield*` delegation is intentionally
        // rejected at parse time in this phase and falls through to the
        // normal expression path so tests that would require it fail
        // cleanly rather than silently misbehave.
        if self.in_generator && matches!(self.current, Token::Yield) {
            // §15.5: FormalParameters of a GeneratorFunction /
            // AsyncGeneratorFunction must not contain YieldExpression.
            if self.param_default_depth > 0 {
                return Err(
                    self.error("'yield' is not allowed in generator function parameter defaults")
                );
            }
            self.advance()?;
            // `yield*` delegation: lower to a `next`-loop that forwards the
            // received value and yields each result until the inner
            // iterator is done. A full spec implementation also forwards
            // `throw` via the inner's `throw` method; here we rely on the
            // outer generator's `Generator.prototype.throw` raising at the
            // yield site, which then unwinds out of the delegation — this
            // matches the "inner has no throw" spec branch.
            if matches!(self.current, Token::Star) {
                // Per spec, a LineTerminator may not appear between
                // `yield` and `*`.
                if self.had_newline {
                    return Err(self.error("line terminator not allowed between 'yield' and '*'"));
                }
                self.advance()?; // consume '*'
                self.parse_assignment_expr()?; // push <expr>
                self.emit_yield_star()?;
                return Ok(());
            }
            // Decide whether a value expression follows. `yield` followed by
            // a token that cannot start an expression (`;`, `)`, `]`, `,`,
            // `}`, or EOF) yields `undefined`.
            let has_operand = !matches!(
                self.current,
                Token::Semicolon
                    | Token::RParen
                    | Token::RBracket
                    | Token::Comma
                    | Token::RBrace
                    | Token::Eof
                    | Token::Colon
            );
            if has_operand {
                self.parse_assignment_expr()?;
            } else {
                self.emit_op(Op::LoadUndefined);
            }
            self.emit_op(Op::Yield);
            return Ok(());
        }

        // Detect array destructuring assignment: [a, b] = expr
        if self.check(&Token::LBracket) && self.is_destructuring_assignment_lhs() {
            return self.parse_array_destructuring_assignment();
        }

        // Detect object destructuring assignment: {x, y} = expr
        // (typically inside parentheses: ({x, y} = expr))
        if self.check(&Token::LBrace) && self.is_object_destructuring_assignment_lhs() {
            return self.parse_object_destructuring_assignment();
        }

        // Save bytecode position before parsing LHS so we can inspect what was emitted.
        let bc_start = self.bytecode.len();
        self.parse_conditional_expr()?;

        if self.current.is_assignment_op() {
            let op = self.current.clone();
            self.advance()?;

            let lhs = self.extract_lhs_target(bc_start);

            // In strict mode, assignment to eval/arguments or strict-mode
            // reserved words is a SyntaxError.
            if self.strict_mode
                && let LhsTarget::Global(const_idx) | LhsTarget::WithVar(const_idx) = &lhs
            {
                let name = self.get_constant_string(*const_idx);
                if name == "eval" || name == "arguments" {
                    return Err(self.error(&format!("assignment to '{name}' in strict mode")));
                }
                if is_strict_mode_reserved_word(&name) {
                    return Err(self.error(&format!(
                        "assignment to reserved word '{name}' in strict mode"
                    )));
                }
            }

            // Logical assignment operators (??=, ||=, &&=) are short-circuiting:
            // the RHS is not evaluated and no assignment occurs if the condition
            // is already satisfied.
            let is_logical_assign = matches!(
                op,
                Token::QuestionQuestionEq | Token::PipePipeEq | Token::AmpAmpEq
            );

            match lhs {
                LhsTarget::LocalInWith {
                    atom_idx,
                    local_idx,
                } => {
                    // The read was emitted as `WithGetLocal` because a `with`
                    // is in scope and may shadow the local. For assignment
                    // we need to route the write through the same chain
                    // (spec §13.5.4 / PutValue). Drop the read and re-emit
                    // a cached-base sequence.
                    self.bytecode.truncate(bc_start);
                    if op == Token::Eq {
                        self.emit_op(Op::ResolveWithBase);
                        self.emit_u32(atom_idx);
                        self.parse_assignment_expr()?;
                        // Stack: [base, rhs]
                        self.emit_op(Op::SetToBaseOrLocal);
                        self.emit_u32(atom_idx);
                        self.emit_u16(local_idx);
                    } else if is_logical_assign {
                        self.emit_op(Op::ResolveWithBase);
                        self.emit_u32(atom_idx);
                        self.emit_op(Op::Dup);
                        self.emit_op(Op::GetFromBaseOrLocal);
                        self.emit_u32(atom_idx);
                        self.emit_u16(local_idx);
                        let end_label = self.emit_label();
                        self.emit_op(Op::Dup);
                        self.emit_logical_assign_jump(&op, end_label);
                        self.emit_op(Op::Pop);
                        self.parse_assignment_expr()?;
                        self.emit_op(Op::SetToBaseOrLocal);
                        self.emit_u32(atom_idx);
                        self.emit_u16(local_idx);
                        let done_label = self.emit_label();
                        self.emit_op(Op::Jump);
                        self.emit_jump_placeholder(done_label);
                        self.patch_label(end_label);
                        self.emit_op(Op::Swap);
                        self.emit_op(Op::Pop);
                        self.patch_label(done_label);
                    } else {
                        self.emit_op(Op::ResolveWithBase);
                        self.emit_u32(atom_idx);
                        self.emit_op(Op::Dup);
                        self.emit_op(Op::GetFromBaseOrLocal);
                        self.emit_u32(atom_idx);
                        self.emit_u16(local_idx);
                        self.parse_assignment_expr()?;
                        self.emit_compound_op(&op);
                        self.emit_op(Op::SetToBaseOrLocal);
                        self.emit_u32(atom_idx);
                        self.emit_u16(local_idx);
                    }
                }
                LhsTarget::Local(idx) => {
                    // Inside a direct `with` block (in the current function),
                    // a local name may be shadowed by a with-scope property.
                    // Compound assignment must resolve the reference once
                    // (with-scope vs. local) and reuse it for the store, per
                    // spec §13.5.4 / PutValue semantics. Inherited-with in a
                    // parent function does not shadow our locals.
                    if op != Token::Eq && self.direct_with_depth > 0 {
                        let name_opt = self.local_name_at(idx);
                        if let Some(name) = name_opt {
                            let atom = self.add_string_constant(&name);
                            self.bytecode.truncate(bc_start);
                            self.emit_op(Op::ResolveWithBase);
                            self.emit_u32(atom);
                            self.emit_op(Op::Dup);
                            self.emit_op(Op::GetFromBaseOrLocal);
                            self.emit_u32(atom);
                            self.emit_u16(idx);
                            // Stack: [base, old_val]
                            if is_logical_assign {
                                let end_label = self.emit_label();
                                self.emit_op(Op::Dup);
                                self.emit_logical_assign_jump(&op, end_label);
                                self.emit_op(Op::Pop);
                                self.parse_assignment_expr()?;
                                self.emit_op(Op::SetToBaseOrLocal);
                                self.emit_u32(atom);
                                self.emit_u16(idx);
                                let done_label = self.emit_label();
                                self.emit_op(Op::Jump);
                                self.emit_jump_placeholder(done_label);
                                self.patch_label(end_label);
                                self.emit_op(Op::Swap);
                                self.emit_op(Op::Pop);
                                self.patch_label(done_label);
                            } else {
                                self.parse_assignment_expr()?;
                                self.emit_compound_op(&op);
                                self.emit_op(Op::SetToBaseOrLocal);
                                self.emit_u32(atom);
                                self.emit_u16(idx);
                            }
                            return Ok(());
                        }
                    }
                    if op == Token::Eq {
                        // Simple assignment: discard the GetLocal, emit RHS, then SetLocal.
                        self.bytecode.truncate(bc_start);
                        let func_count = self.functions.len();
                        let rhs_start = self.bytecode.len();
                        self.parse_assignment_expr()?;
                        // Infer function name from assignment target (NamedEvaluation).
                        if let Some(name) = self.local_name_at(idx) {
                            self.try_set_function_name(&name, func_count, rhs_start);
                        }
                    } else if is_logical_assign {
                        // Short-circuit: read current value, dup, check, maybe skip RHS+store.
                        // Stack after GetLocal: [old_val]
                        let end_label = self.emit_label();
                        self.emit_op(Op::Dup);
                        self.emit_logical_assign_jump(&op, end_label);
                        // Condition not met: pop old value, evaluate RHS, store it.
                        self.emit_op(Op::Pop);
                        self.parse_assignment_expr()?;
                        self.emit_op(Op::SetLocal);
                        self.emit_u16(idx);
                        self.patch_label(end_label);
                        return Ok(());
                    } else {
                        // Compound: keep the GetLocal (reads current value), emit RHS, apply op.
                        self.parse_assignment_expr()?;
                        self.emit_compound_op(&op);
                    }
                    self.emit_op(Op::SetLocal);
                    self.emit_u16(idx);
                }
                LhsTarget::VarRef(idx) => {
                    if op == Token::Eq {
                        self.bytecode.truncate(bc_start);
                        self.parse_assignment_expr()?;
                    } else if is_logical_assign {
                        let end_label = self.emit_label();
                        self.emit_op(Op::Dup);
                        self.emit_logical_assign_jump(&op, end_label);
                        self.emit_op(Op::Pop);
                        self.parse_assignment_expr()?;
                        self.emit_op(Op::SetVarRef);
                        self.emit_u16(idx);
                        self.patch_label(end_label);
                        return Ok(());
                    } else {
                        self.parse_assignment_expr()?;
                        self.emit_compound_op(&op);
                    }
                    self.emit_op(Op::SetVarRef);
                    self.emit_u16(idx);
                }
                LhsTarget::Global(const_idx) => {
                    if op == Token::Eq {
                        self.bytecode.truncate(bc_start);
                        let func_count = self.functions.len();
                        let rhs_start = self.bytecode.len();
                        self.parse_assignment_expr()?;
                        let name = self.get_constant_string(const_idx);
                        self.try_set_function_name(&name, func_count, rhs_start);
                    } else if is_logical_assign {
                        let end_label = self.emit_label();
                        self.emit_op(Op::Dup);
                        self.emit_logical_assign_jump(&op, end_label);
                        self.emit_op(Op::Pop);
                        self.parse_assignment_expr()?;
                        self.emit_set_global_idx(const_idx);
                        self.patch_label(end_label);
                        return Ok(());
                    } else {
                        self.parse_assignment_expr()?;
                        self.emit_compound_op(&op);
                    }
                    self.emit_set_global_idx(const_idx);
                }
                LhsTarget::WithVar(const_idx) => {
                    if op == Token::Eq {
                        // Simple assignment: discard the GetWithVar read, emit
                        // RHS, then WithPutVar.
                        self.bytecode.truncate(bc_start);
                        let func_count = self.functions.len();
                        let rhs_start = self.bytecode.len();
                        self.parse_assignment_expr()?;
                        let name = self.get_constant_string(const_idx);
                        self.try_set_function_name(&name, func_count, rhs_start);
                        self.emit_set_global_idx(const_idx);
                    } else if is_logical_assign {
                        // Cache the resolved base so short-circuit read and
                        // eventual store share the same reference.
                        self.bytecode.truncate(bc_start);
                        self.emit_op(Op::ResolveWithBase);
                        self.emit_u32(const_idx);
                        self.emit_op(Op::Dup);
                        self.emit_op(Op::GetFromWithBase);
                        self.emit_u32(const_idx);
                        // Stack: [base, old_val]
                        let end_label = self.emit_label();
                        self.emit_op(Op::Dup);
                        self.emit_logical_assign_jump(&op, end_label);
                        // Condition not met: discard old, eval RHS, store via base.
                        self.emit_op(Op::Pop);
                        // Stack: [base]
                        self.parse_assignment_expr()?;
                        // Stack: [base, new_val]
                        self.emit_op(Op::SetToWithBase);
                        self.emit_u32(const_idx);
                        let done_label = self.emit_label();
                        self.emit_op(Op::Jump);
                        self.emit_jump_placeholder(done_label);
                        // Short-circuit: stack has [base, old_val]; drop base.
                        self.patch_label(end_label);
                        self.emit_op(Op::Swap);
                        self.emit_op(Op::Pop);
                        self.patch_label(done_label);
                        return Ok(());
                    } else {
                        // Compound: cache base, read, eval RHS, apply, store.
                        // Before this point the existing WithGetVar emit has
                        // already read and pushed old_val. We replace that
                        // with the cached-base sequence so the store uses
                        // the same base even if the getter mutates the
                        // with-scope (spec §13.5.4).
                        self.bytecode.truncate(bc_start);
                        self.emit_op(Op::ResolveWithBase);
                        self.emit_u32(const_idx);
                        self.emit_op(Op::Dup);
                        self.emit_op(Op::GetFromWithBase);
                        self.emit_u32(const_idx);
                        // Stack: [base, old_val]
                        self.parse_assignment_expr()?;
                        // Stack: [base, old_val, rhs]
                        self.emit_compound_op(&op);
                        // Stack: [base, new_val]
                        self.emit_op(Op::SetToWithBase);
                        self.emit_u32(const_idx);
                    }
                }
                LhsTarget::Property { obj_end, atom_idx } => {
                    // Truncate the trailing GetProp, leaving the object on the stack.
                    self.bytecode.truncate(obj_end);
                    if op == Token::Eq {
                        self.parse_assignment_expr()?;
                    } else if is_logical_assign {
                        // Stack: [obj]
                        self.emit_op(Op::Dup);
                        self.emit_op(Op::GetProp);
                        self.emit_u32(atom_idx);
                        // Stack: [obj, old_val]
                        let end_label = self.emit_label();
                        self.emit_op(Op::Dup);
                        self.emit_logical_assign_jump(&op, end_label);
                        // Condition not met: pop old value, evaluate RHS, store.
                        // Stack: [obj, old_val]
                        self.emit_op(Op::Pop);
                        self.parse_assignment_expr()?;
                        // Stack: [obj, new_val]
                        // We need to SetProp but also leave the value on stack.
                        // Swap so obj is on top, then use Swap+SetProp pattern.
                        self.emit_op(Op::SetProp);
                        self.emit_u32(atom_idx);
                        let done_label = self.emit_label();
                        self.emit_op(Op::Jump);
                        self.emit_jump_placeholder(done_label);
                        // Short-circuit path: stack has [obj, old_val], remove obj from under.
                        self.patch_label(end_label);
                        self.emit_op(Op::Swap);
                        self.emit_op(Op::Pop);
                        self.patch_label(done_label);
                        return Ok(());
                    } else {
                        // Compound: duplicate the object, get old value, emit RHS, apply op.
                        self.emit_op(Op::Dup);
                        self.emit_op(Op::GetProp);
                        self.emit_u32(atom_idx);
                        self.parse_assignment_expr()?;
                        self.emit_compound_op(&op);
                    }
                    self.emit_op(Op::SetProp);
                    self.emit_u32(atom_idx);
                }
                LhsTarget::Element { elem_start } => {
                    // Truncate the trailing GetElem, leaving object and key on the stack.
                    self.bytecode.truncate(elem_start);
                    if op == Token::Eq {
                        // Simple: stack = [obj, key], emit RHS, SetElem
                        self.parse_assignment_expr()?;
                    } else if is_logical_assign {
                        // Stack: [obj, key]
                        self.emit_op(Op::Dup2); // [obj, key, obj, key]
                        self.emit_op(Op::GetElem); // [obj, key, old_val]
                        let end_label = self.emit_label();
                        self.emit_op(Op::Dup);
                        self.emit_logical_assign_jump(&op, end_label);
                        // Condition not met: pop old, eval RHS, SetElem
                        self.emit_op(Op::Pop); // [obj, key]
                        self.parse_assignment_expr()?; // [obj, key, new_val]
                        self.emit_op(Op::SetElem);
                        let done_label = self.emit_label();
                        self.emit_op(Op::Jump);
                        self.emit_jump_placeholder(done_label);
                        // Short-circuit: [obj, key, old_val] — remove obj, key
                        self.patch_label(end_label);
                        self.emit_op(Op::Swap); // [obj, old_val, key]
                        self.emit_op(Op::Pop); // [obj, old_val]
                        self.emit_op(Op::Swap); // [old_val, obj]
                        self.emit_op(Op::Pop); // [old_val]
                        self.patch_label(done_label);
                        return Ok(());
                    } else {
                        // Compound: stack = [obj, key]
                        self.emit_op(Op::Dup2); // [obj, key, obj, key]
                        self.emit_op(Op::GetElem); // [obj, key, old_val]
                        self.parse_assignment_expr()?; // [obj, key, old_val, rhs]
                        self.emit_compound_op(&op); // [obj, key, new_val]
                    }
                    self.emit_op(Op::SetElem);
                }
                LhsTarget::PrivateProperty { obj_end, atom_idx } => {
                    // Truncate the trailing PrivateGet, leaving the object on the stack.
                    self.bytecode.truncate(obj_end);
                    if op != Token::Eq {
                        self.emit_op(Op::Dup);
                        self.emit_op(Op::PrivateGet);
                        self.emit_u32(atom_idx);
                        if is_logical_assign {
                            let end_label = self.emit_label();
                            self.emit_op(Op::Dup);
                            self.emit_logical_assign_jump(&op, end_label);
                            self.emit_op(Op::Pop);
                            self.parse_assignment_expr()?;
                            self.emit_op(Op::PrivateSet);
                            self.emit_u32(atom_idx);
                            let done_label = self.emit_label();
                            self.emit_op(Op::Jump);
                            self.emit_jump_placeholder(done_label);
                            self.patch_label(end_label);
                            self.emit_op(Op::Swap);
                            self.emit_op(Op::Pop);
                            self.patch_label(done_label);
                            return Ok(());
                        }
                        self.parse_assignment_expr()?;
                        self.emit_compound_op(&op);
                    } else {
                        self.parse_assignment_expr()?;
                    }
                    self.emit_op(Op::PrivateSet);
                    self.emit_u32(atom_idx);
                }
                LhsTarget::Unknown => {
                    return Err(self.error("invalid assignment target"));
                }
            }
        }
        Ok(())
    }

    /// Inspect the bytecode emitted for the LHS expression to determine the
    /// assignment target (local variable slot, global name, property, or element).
    fn extract_lhs_target(&self, bc_start: usize) -> LhsTarget {
        let bc = &self.bytecode[bc_start..];
        if bc.len() == 3 && bc[0] == Op::GetLocal as u8 {
            let idx = u16::from_le_bytes([bc[1], bc[2]]);
            LhsTarget::Local(idx)
        } else if bc.len() == 3 && bc[0] == Op::GetVarRef as u8 {
            let idx = u16::from_le_bytes([bc[1], bc[2]]);
            LhsTarget::VarRef(idx)
        } else if bc.len() == 5 && bc[0] == Op::WithGetVar as u8 {
            let idx = u32::from_le_bytes([bc[1], bc[2], bc[3], bc[4]]);
            LhsTarget::WithVar(idx)
        } else if bc.len() == 5 && bc[0] == Op::GetGlobal as u8 {
            let idx = u32::from_le_bytes([bc[1], bc[2], bc[3], bc[4]]);
            LhsTarget::Global(idx)
        } else if bc.len() == 7 && bc[0] == Op::WithGetLocal as u8 {
            let atom_idx = u32::from_le_bytes([bc[1], bc[2], bc[3], bc[4]]);
            let local_idx = u16::from_le_bytes([bc[5], bc[6]]);
            LhsTarget::LocalInWith {
                atom_idx,
                local_idx,
            }
        } else if bc.len() >= 5 && bc[bc.len() - 5] == Op::GetProp as u8 {
            let tail = &bc[bc.len() - 4..];
            let atom_idx = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
            let obj_end = bc_start + bc.len() - 5;
            LhsTarget::Property { obj_end, atom_idx }
        } else if bc.len() >= 5 && bc[bc.len() - 5] == Op::PrivateGet as u8 {
            let tail = &bc[bc.len() - 4..];
            let atom_idx = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
            let obj_end = bc_start + bc.len() - 5;
            LhsTarget::PrivateProperty { obj_end, atom_idx }
        } else if !bc.is_empty() && bc[bc.len() - 1] == Op::GetElem as u8 {
            let elem_start = bc_start + bc.len() - 1;
            LhsTarget::Element { elem_start }
        } else {
            LhsTarget::Unknown
        }
    }

    /// Emit a store-back for prefix increment/decrement.
    ///
    /// After `Inc`/`Dec`, the new value is on the stack. We need to also store
    /// it back to the variable (local, global, or property).
    /// Emit prefix increment/decrement with proper store-back.
    ///
    /// At this point, `parse_unary_expr()` has been called and the LHS bytecode
    /// (ending with GetLocal/GetGlobal/GetProp) is emitted. We extract the target
    /// BEFORE emitting Inc/Dec so the trailing opcode is still the getter.
    fn emit_prefix_update(&mut self, bc_start: usize, increment: bool) -> Result<(), ParseError> {
        let target = self.extract_lhs_target(bc_start);
        if matches!(target, LhsTarget::Unknown) {
            return Err(self.error("invalid left-hand side expression in prefix operation"));
        }
        // In strict mode, ++eval / ++arguments / --eval / --arguments are SyntaxErrors.
        if self.strict_mode
            && let LhsTarget::Global(atom_idx) | LhsTarget::WithVar(atom_idx) = target
        {
            let name = self.get_constant_string(atom_idx);
            if name == "eval" || name == "arguments" {
                return Err(self.error(&format!(
                    "'++' / '--' may not be used on '{name}' in strict mode"
                )));
            }
        }
        match target {
            LhsTarget::Local(idx) => {
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                self.emit_op(Op::Dup);
                self.emit_op(Op::SetLocal);
                self.emit_u16(idx);
                self.emit_op(Op::Pop);
            }
            LhsTarget::VarRef(idx) => {
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                self.emit_op(Op::Dup);
                self.emit_op(Op::SetVarRef);
                self.emit_u16(idx);
                self.emit_op(Op::Pop);
            }
            LhsTarget::Global(atom_idx) | LhsTarget::WithVar(atom_idx) => {
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                self.emit_op(Op::Dup);
                self.emit_set_global_idx(atom_idx);
                self.emit_op(Op::Pop);
            }
            LhsTarget::Property { obj_end, atom_idx } => {
                // Rewrite: truncate the GetProp, re-emit as Dup(obj), GetProp, Inc, SetProp
                // Before truncation: [obj_code, GetProp <atom>]
                // After: [obj_code, Dup, GetProp <atom>, Inc/Dec, SetProp <atom>]
                self.bytecode.truncate(obj_end);
                self.emit_op(Op::Dup);
                self.emit_op(Op::GetProp);
                self.emit_u32(atom_idx);
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                // Stack: obj, new_value → SetProp pops both, pushes new_value
                self.emit_op(Op::SetProp);
                self.emit_u32(atom_idx);
            }
            LhsTarget::Element { elem_start } => {
                // Before: [obj_code, key_code, GetElem]
                // Truncate GetElem, re-emit as:
                //   [obj_code, key_code] → stack: ..., obj, key
                //   Dup2 → obj, key, obj, key
                //   GetElem → obj, key, old_value
                //   Inc/Dec → obj, key, new_value
                //   SetElem pushes new_value
                self.bytecode.truncate(elem_start);
                self.emit_op(Op::Dup2);
                self.emit_op(Op::GetElem);
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                self.emit_op(Op::SetElem);
            }
            LhsTarget::LocalInWith {
                atom_idx,
                local_idx,
            } => {
                // Stack already has the value from WithGetLocal. Drop it,
                // redo the resolve/get as a cached-base sequence, update,
                // and store.
                self.emit_op(Op::Pop);
                self.emit_op(Op::ResolveWithBase);
                self.emit_u32(atom_idx);
                self.emit_op(Op::Dup);
                self.emit_op(Op::GetFromBaseOrLocal);
                self.emit_u32(atom_idx);
                self.emit_u16(local_idx);
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                // Stack: [base, new_val]
                self.emit_op(Op::SetToBaseOrLocal);
                self.emit_u32(atom_idx);
                self.emit_u16(local_idx);
                // Stack: [new_val]
            }
            LhsTarget::PrivateProperty { .. } | LhsTarget::Unknown => {
                // Fallback: just emit Inc/Dec without store-back
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
            }
        }
        Ok(())
    }

    /// Emit postfix increment/decrement with proper store-back.
    ///
    /// For postfix `x++`, the OLD value should remain on the stack, but the
    /// variable should be updated to the new value.
    fn emit_postfix_update(&mut self, bc_start: usize, increment: bool) -> Result<(), ParseError> {
        let target = self.extract_lhs_target(bc_start);
        if matches!(target, LhsTarget::Unknown) {
            return Err(self.error("invalid left-hand side expression in postfix operation"));
        }
        // In strict mode, eval++ / arguments++ / eval-- / arguments-- are SyntaxErrors.
        if self.strict_mode
            && let LhsTarget::Global(atom_idx) | LhsTarget::WithVar(atom_idx) = target
        {
            let name = self.get_constant_string(atom_idx);
            if name == "eval" || name == "arguments" {
                return Err(self.error(&format!(
                    "'++' / '--' may not be used on '{name}' in strict mode"
                )));
            }
        }
        match target {
            LhsTarget::Local(idx) => {
                // Stack has: old_value
                // We need: old_value on stack, new_value stored in local
                // First coerce to numeric (postfix returns ToNumeric(old))
                self.emit_op(Op::ToNumeric);
                self.emit_op(Op::Dup);
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                self.emit_op(Op::SetLocal);
                self.emit_u16(idx);
                self.emit_op(Op::Pop);
                // Stack: old_value (as numeric)
            }
            LhsTarget::VarRef(idx) => {
                self.emit_op(Op::ToNumeric);
                self.emit_op(Op::Dup);
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                self.emit_op(Op::SetVarRef);
                self.emit_u16(idx);
                self.emit_op(Op::Pop);
            }
            LhsTarget::Global(atom_idx) | LhsTarget::WithVar(atom_idx) => {
                self.emit_op(Op::ToNumeric);
                self.emit_op(Op::Dup);
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                self.emit_set_global_idx(atom_idx);
                self.emit_op(Op::Pop);
            }
            LhsTarget::Property { obj_end, atom_idx } => {
                // For postfix obj.prop++:
                // Before: [obj_code, GetProp <atom>] → stack: old_value
                // Rewrite: truncate GetProp, re-emit:
                //   Dup(obj) → stack: obj, obj
                //   GetProp → stack: obj, old_value
                //   Pos → stack: obj, old_number_value
                //   Swap → stack: old_value, obj
                //   Dup → stack: old_value, obj, obj
                // This is tricky because we need old_value under obj.
                // Simpler: save old_value to a temp, then store new.
                // But we don't have temp registers. Instead:
                //   [obj_code, Dup, GetProp, Pos, Swap, Dup, GetProp, Inc/Dec, SetProp]
                // Actually too complex. Let's re-emit obj code.
                let obj_code = self.bytecode[bc_start..obj_end].to_vec();
                self.bytecode.truncate(bc_start);
                // Emit: obj_code, Dup, GetProp, Pos (coerce), then save old_value
                // Push obj, Dup → obj, obj
                self.bytecode.extend_from_slice(&obj_code);
                self.emit_op(Op::Dup);
                // GetProp → obj, value
                self.emit_op(Op::GetProp);
                self.emit_u32(atom_idx);
                // ToNumeric (coerce to numeric, preserving BigInt)
                self.emit_op(Op::ToNumeric);
                // Stack: obj, old_number. Swap → old_number, obj
                self.emit_op(Op::Swap);
                // Re-emit obj_code to push another obj reference
                // Actually, we already have obj on stack after swap.
                // Dup → old_number, obj, obj
                self.emit_op(Op::Dup);
                // GetProp → old_number, obj, value
                self.emit_op(Op::GetProp);
                self.emit_u32(atom_idx);
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                // Stack: old_number, obj, new_value
                // SetProp pops obj and new_value, pushes new_value
                self.emit_op(Op::SetProp);
                self.emit_u32(atom_idx);
                // Stack: old_number, new_value → Pop new_value
                self.emit_op(Op::Pop);
                // Stack: old_number (the postfix result)
            }
            LhsTarget::Element { elem_start } => {
                // Postfix elem++/elem--: need old value returned, new value stored.
                // Before: [obj_code, key_code, GetElem] → stack: old_value
                // Truncate GetElem and re-emit with store-back.
                self.bytecode.truncate(elem_start);
                // Stack: obj, key
                self.emit_op(Op::Dup2); // obj, key, obj, key
                self.emit_op(Op::GetElem); // obj, key, old_value
                self.emit_op(Op::ToNumeric); // obj, key, old_numeric
                // Save old_numeric in a temp local
                let tmp = self.declare_anonymous_local();
                self.emit_op(Op::SetLocal);
                self.emit_u16(tmp);
                // Stack: obj, key, old_numeric → pop old_numeric
                self.emit_op(Op::Pop);
                // Stack: obj, key
                self.emit_op(Op::GetLocal);
                self.emit_u16(tmp);
                // Stack: obj, key, old_numeric
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
                // Stack: obj, key, new_value
                self.emit_op(Op::SetElem); // stores new_value, pushes new_value
                self.emit_op(Op::Pop); // pop new_value
                // Push old value back
                self.emit_op(Op::GetLocal);
                self.emit_u16(tmp);
                // Stack: old_numeric (the postfix result)
            }
            _ => {
                // For other targets, just do the increment without store
                self.emit_op(Op::ToNumeric);
                if increment {
                    self.emit_op(Op::Inc);
                } else {
                    self.emit_op(Op::Dec);
                }
            }
        }
        Ok(())
    }

    /// Emit the short-circuit jump for logical assignment operators.
    /// For `??=`: jump if NOT nullish (keep current value).
    /// For `||=`: jump if truthy (keep current value).
    /// For `&&=`: jump if falsy (keep current value).
    fn emit_logical_assign_jump(&mut self, op: &Token, label: u32) {
        match op {
            Token::QuestionQuestionEq => {
                self.emit_op(Op::JumpIfNotNullish);
            }
            Token::PipePipeEq => {
                self.emit_op(Op::JumpIfTrue);
            }
            Token::AmpAmpEq => {
                self.emit_op(Op::JumpIfFalse);
            }
            _ => {}
        }
        self.emit_jump_placeholder(label);
    }

    fn emit_compound_op(&mut self, op: &Token) {
        match op {
            Token::PlusEq => self.emit_op(Op::Add),
            Token::MinusEq => self.emit_op(Op::Sub),
            Token::StarEq => self.emit_op(Op::Mul),
            Token::SlashEq => self.emit_op(Op::Div),
            Token::PercentEq => self.emit_op(Op::Mod),
            Token::StarStarEq => self.emit_op(Op::Pow),
            Token::AmpEq => self.emit_op(Op::BitAnd),
            Token::PipeEq => self.emit_op(Op::BitOr),
            Token::CaretEq => self.emit_op(Op::BitXor),
            Token::LtLtEq => self.emit_op(Op::Shl),
            Token::GtGtEq => self.emit_op(Op::Shr),
            Token::GtGtGtEq => self.emit_op(Op::UShr),
            _ => {}
        }
    }

    fn parse_conditional_expr(&mut self) -> Result<(), ParseError> {
        self.parse_binary_expr(0)?;

        if self.eat(&Token::Question)? {
            let false_label = self.emit_label();
            self.emit_op(Op::JumpIfFalse);
            self.emit_jump_placeholder(false_label);

            self.parse_assignment_expr()?;
            self.expect(&Token::Colon)?;

            let end_label = self.emit_label();
            self.emit_op(Op::Jump);
            self.emit_jump_placeholder(end_label);

            self.patch_label(false_label);
            self.parse_assignment_expr()?;
            self.patch_label(end_label);
        }
        Ok(())
    }

    fn parse_binary_expr(&mut self, min_prec: u8) -> Result<(), ParseError> {
        self.parse_binary_expr_inner(min_prec, false, false)
    }

    fn parse_binary_expr_inner(
        &mut self,
        min_prec: u8,
        parent_used_logical: bool,
        parent_used_nullish: bool,
    ) -> Result<(), ParseError> {
        self.parse_unary_expr()?;

        // Track whether logical (&&/||) or nullish (??) operators have been
        // used at this expression level, to detect illegal mixing.
        // Inherit from parent levels to catch cross-precedence mixing.
        let mut used_logical = parent_used_logical;
        let mut used_nullish = parent_used_nullish;

        loop {
            let prec = match self.current.precedence() {
                Some(p) if p >= min_prec => p,
                _ => break,
            };

            let op = self.current.clone();
            self.advance()?;

            // Handle short-circuit operators
            match &op {
                Token::AmpAmp => {
                    if used_nullish {
                        return Err(self.error(
                            "logical AND (&&) cannot be mixed with nullish coalescing operator \
                             (??) without parentheses",
                        ));
                    }
                    used_logical = true;
                    let end_label = self.emit_label();
                    self.emit_op(Op::Dup);
                    self.emit_op(Op::JumpIfFalse);
                    self.emit_jump_placeholder(end_label);
                    self.emit_op(Op::Pop);
                    self.parse_binary_expr_inner(prec + 1, used_logical, used_nullish)?;
                    self.patch_label(end_label);
                    continue;
                }
                Token::PipePipe => {
                    if used_nullish {
                        return Err(self.error(
                            "logical OR (||) cannot be mixed with nullish coalescing operator \
                             (??) without parentheses",
                        ));
                    }
                    used_logical = true;
                    let end_label = self.emit_label();
                    self.emit_op(Op::Dup);
                    self.emit_op(Op::JumpIfTrue);
                    self.emit_jump_placeholder(end_label);
                    self.emit_op(Op::Pop);
                    self.parse_binary_expr_inner(prec + 1, used_logical, used_nullish)?;
                    self.patch_label(end_label);
                    continue;
                }
                Token::QuestionQuestion => {
                    // Nullish coalescing cannot be mixed with && or || without
                    // parentheses (ES2020 spec restriction).
                    if used_logical {
                        return Err(self.error(
                            "nullish coalescing operator (??) cannot be mixed with logical AND \
                             (&&) or OR (||) without parentheses",
                        ));
                    }
                    used_nullish = true;
                    let end_label = self.emit_label();
                    self.emit_op(Op::Dup);
                    // Nullish coalescing: jump if NOT null/undefined (keep left value)
                    self.emit_op(Op::JumpIfNotNullish);
                    self.emit_jump_placeholder(end_label);
                    self.emit_op(Op::Pop);
                    self.parse_binary_expr_inner(prec + 1, used_logical, used_nullish)?;
                    self.patch_label(end_label);
                    continue;
                }
                _ => {}
            }

            // Right-associativity for **
            let next_prec = if op == Token::StarStar {
                prec
            } else {
                prec + 1
            };

            self.parse_binary_expr(next_prec)?;
            self.emit_binary_op(&op);
        }
        Ok(())
    }

    fn emit_binary_op(&mut self, op: &Token) {
        match op {
            Token::Plus => self.emit_op(Op::Add),
            Token::Minus => self.emit_op(Op::Sub),
            Token::Star => self.emit_op(Op::Mul),
            Token::Slash => self.emit_op(Op::Div),
            Token::Percent => self.emit_op(Op::Mod),
            Token::StarStar => self.emit_op(Op::Pow),
            Token::Amp => self.emit_op(Op::BitAnd),
            Token::Pipe => self.emit_op(Op::BitOr),
            Token::Caret => self.emit_op(Op::BitXor),
            Token::LtLt => self.emit_op(Op::Shl),
            Token::GtGt => self.emit_op(Op::Shr),
            Token::GtGtGt => self.emit_op(Op::UShr),
            Token::EqEq => self.emit_op(Op::Eq),
            Token::BangEq => self.emit_op(Op::Ne),
            Token::EqEqEq => self.emit_op(Op::StrictEq),
            Token::BangEqEq => self.emit_op(Op::StrictNe),
            Token::Lt => self.emit_op(Op::Lt),
            Token::Gt => self.emit_op(Op::Gt),
            Token::LtEq => self.emit_op(Op::Le),
            Token::GtEq => self.emit_op(Op::Ge),
            Token::InstanceOf => self.emit_op(Op::InstanceOf),
            Token::In => self.emit_op(Op::In),
            _ => {}
        }
    }

    /// The exponentiation operator `**` must not appear after a unary operator
    /// without parentheses, e.g. `-3 ** 2` is a SyntaxError.
    fn check_no_exponentiation(&self) -> Result<(), ParseError> {
        if self.current == Token::StarStar {
            return Err(self.error(
                "unary operator used immediately before exponentiation expression (use \
                 parentheses to disambiguate)",
            ));
        }
        Ok(())
    }

    fn parse_unary_expr(&mut self) -> Result<(), ParseError> {
        match &self.current {
            Token::Minus => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.check_no_exponentiation()?;
                self.emit_op(Op::Neg);
                Ok(())
            }
            Token::Plus => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.check_no_exponentiation()?;
                self.emit_op(Op::Pos);
                Ok(())
            }
            Token::Bang => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.check_no_exponentiation()?;
                self.emit_op(Op::Not);
                Ok(())
            }
            Token::Tilde => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.check_no_exponentiation()?;
                self.emit_op(Op::BitNot);
                Ok(())
            }
            Token::TypeOf => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.check_no_exponentiation()?;
                self.emit_op(Op::TypeOf);
                Ok(())
            }
            Token::Void => {
                self.advance()?;
                self.parse_unary_expr()?;
                self.check_no_exponentiation()?;
                self.emit_op(Op::Void);
                Ok(())
            }
            Token::Delete => {
                self.advance()?;
                let bc_start = self.bytecode.len();
                self.parse_unary_expr()?;
                self.check_no_exponentiation()?;
                // Analyze what was parsed to emit the correct delete form.
                let lhs = self.extract_lhs_target(bc_start);
                match lhs {
                    LhsTarget::PrivateProperty { .. } => {
                        // delete expr.#name is always a SyntaxError (class bodies
                        // are implicitly strict and private names are never
                        // deletable).
                        return Err(self.error(
                            "applying the 'delete' operator to a private name is not allowed",
                        ));
                    }
                    LhsTarget::Property { obj_end, atom_idx } => {
                        // delete obj.prop → truncate GetProp, push key string, emit DeleteProp
                        self.bytecode.truncate(obj_end);
                        let idx = self.add_string_constant(&self.get_constant_string(atom_idx));
                        self.emit_op(Op::LoadConst);
                        self.emit_u32(idx);
                        self.emit_op(Op::DeleteProp);
                    }
                    LhsTarget::Element { elem_start } => {
                        // delete obj[key] → truncate GetElem, emit DeleteProp
                        self.bytecode.truncate(elem_start);
                        self.emit_op(Op::DeleteProp);
                    }
                    LhsTarget::Local(_)
                    | LhsTarget::Global(_)
                    | LhsTarget::VarRef(_)
                    | LhsTarget::WithVar(_)
                        if self.strict_mode =>
                    {
                        return Err(self.error(
                            "deleting a variable identifier is not allowed in strict mode",
                        ));
                    }
                    LhsTarget::WithVar(atom_idx) => {
                        // delete varInWith → delete from with-scope chain or global
                        self.bytecode.truncate(bc_start);
                        self.emit_op(Op::WithDeleteVar);
                        self.emit_u32(atom_idx);
                    }
                    LhsTarget::Global(atom_idx) => {
                        // delete globalVar → in sloppy mode, try to delete from
                        // the global object and return the result. Non-configurable
                        // properties (NaN, Infinity, etc.) must return false.
                        self.bytecode.truncate(bc_start);
                        self.emit_op(Op::LoadThis);
                        let idx = self.add_string_constant(&self.get_constant_string(atom_idx));
                        self.emit_op(Op::LoadConst);
                        self.emit_u32(idx);
                        self.emit_op(Op::DeleteProp);
                    }
                    LhsTarget::Local(_) | LhsTarget::VarRef(_) => {
                        // delete localVar → always false (local bindings are not deletable)
                        self.bytecode.truncate(bc_start);
                        self.emit_op(Op::LoadFalse);
                    }
                    _ => {
                        // delete <other expr> → evaluate and discard, push true
                        self.emit_op(Op::Pop);
                        self.emit_op(Op::LoadTrue);
                    }
                }
                Ok(())
            }
            Token::Await if self.in_async => {
                // `await` is forbidden in class static blocks per §15.7.1
                // (ContainsAwait early error) even though they parse with
                // `+Await`. Reject before emitting the op.
                if self.in_static_init {
                    return Err(
                        self.error("'await' is not allowed in class static initialization blocks")
                    );
                }
                // §15.5: FormalParameters of an AsyncFunction /
                // AsyncGeneratorFunction must not contain AwaitExpression.
                if self.param_default_depth > 0 {
                    return Err(
                        self.error("'await' is not allowed in async function parameter defaults")
                    );
                }
                self.advance()?;
                self.parse_unary_expr()?;
                self.check_no_exponentiation()?;
                self.emit_op(Op::Await);
                Ok(())
            }
            Token::PlusPlus => {
                self.advance()?;
                let bc_start = self.bytecode.len();
                self.parse_unary_expr()?;
                self.emit_prefix_update(bc_start, true)?;
                Ok(())
            }
            Token::MinusMinus => {
                self.advance()?;
                let bc_start = self.bytecode.len();
                self.parse_unary_expr()?;
                self.emit_prefix_update(bc_start, false)?;
                Ok(())
            }
            _ => self.parse_postfix_expr(),
        }
    }

    // -- Template literal parsing --

    /// Parse an untagged template literal with expressions:
    /// `` `head${expr}middle${expr}tail` ``
    ///
    /// Lowers to a chain of string concatenation: `"head" + String(expr) + "middle" + ...`
    ///
    /// The current token must be `TemplateHead`.
    fn parse_untagged_template(&mut self) -> Result<(), ParseError> {
        // Extract the head cooked string.
        // Invalid escapes in untagged templates are syntax errors.
        let head_cooked = if let Token::TemplateHead { cooked, .. } = &self.current {
            match cooked {
                Some(c) => c.clone(),
                None => {
                    return Err(self.error("invalid escape sequence in template literal"));
                }
            }
        } else {
            return Err(self.error("expected template head"));
        };
        self.advance()?; // consume TemplateHead; now lexer is inside the expression

        // In untagged templates, invalid escapes are a syntax error
        // (the ES2018 tagged template literal revision only applies to tagged templates)

        // Emit the head string
        let head_idx = self.add_string_constant(&head_cooked);
        self.emit_op(Op::LoadConst);
        self.emit_u32(head_idx);

        // Parse the first expression
        self.parse_expression()?;

        // Convert expression result to string via Add with the head
        // The Add op with a string LHS does ToString on the RHS
        self.emit_op(Op::Add);

        // Now we expect either TemplateMiddle or TemplateTail
        // The `}` has been consumed by parse_expression stopping at it.
        // We need to tell the lexer to resume template scanning.
        self.resume_template_and_continue()?;

        Ok(())
    }

    /// After parsing an expression inside a template, resume the template lexer
    /// and handle middle/tail parts.
    fn resume_template_and_continue(&mut self) -> Result<(), ParseError> {
        // The parser should be at `}` (closing the template expression).
        // We tell the lexer to resume scanning the template from current position.
        if !self.check(&Token::RBrace) {
            return Err(self.error("expected '}' in template literal"));
        }

        // Resume template scanning: the lexer reads from the position after `}`
        // to produce the next template part.
        let template_tok = self.lexer.scan_template_continuation()?;
        self.current = template_tok;
        self.had_newline = self.lexer.had_newline();

        match &self.current {
            Token::TemplateTail { cooked, .. } => {
                // Final part - emit the tail string and concatenate
                let tail_str = match cooked {
                    Some(c) => c.clone(),
                    None => {
                        return Err(self.error("invalid escape sequence in template literal"));
                    }
                };
                self.advance()?;
                if !tail_str.is_empty() {
                    let tail_idx = self.add_string_constant(&tail_str);
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(tail_idx);
                    self.emit_op(Op::Add);
                }
                Ok(())
            }
            Token::TemplateMiddle { cooked, .. } => {
                // Middle part - emit string, parse next expression, concatenate
                let mid_str = match cooked {
                    Some(c) => c.clone(),
                    None => {
                        return Err(self.error("invalid escape sequence in template literal"));
                    }
                };
                self.advance()?; // consume TemplateMiddle

                if !mid_str.is_empty() {
                    let mid_idx = self.add_string_constant(&mid_str);
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(mid_idx);
                    self.emit_op(Op::Add);
                }

                // Parse next expression
                self.parse_expression()?;
                self.emit_op(Op::Add);

                // Recurse for more parts
                self.resume_template_and_continue()
            }
            _ => Err(self.error("expected template middle or tail")),
        }
    }

    /// Parse a tagged template literal.
    ///
    /// The function/expression is already on the stack. We emit:
    /// 1. `TemplateObject` (first arg — the frozen strings array)
    /// 2. Each expression argument
    /// 3. `Call` with `1 + expr_count` arguments
    ///
    /// For templates with expressions, we record the bytecode position
    /// before expressions, emit them, then splice the `TemplateObject`
    /// instruction in front so the stack order is correct.
    fn parse_tagged_template(&mut self) -> Result<(), ParseError> {
        let mut cooked_strings: Vec<Option<String>> = Vec::new();
        let mut raw_strings: Vec<String> = Vec::new();
        let mut expr_count: u16 = 0;

        match &self.current {
            Token::TemplateNoSub { .. } => {
                if let Token::TemplateNoSub { cooked, raw } =
                    std::mem::replace(&mut self.current, Token::Eof)
                {
                    cooked_strings.push(cooked);
                    raw_strings.push(raw);
                    self.advance()?;
                }
            }
            Token::TemplateHead { .. } => {
                if let Token::TemplateHead { cooked, raw } =
                    std::mem::replace(&mut self.current, Token::Eof)
                {
                    cooked_strings.push(cooked);
                    raw_strings.push(raw);
                    self.advance()?;
                }

                // Record bytecode position — we will splice TemplateObject here
                let splice_pos = self.bytecode.len();

                loop {
                    self.parse_expression()?;
                    expr_count += 1;

                    if !self.check(&Token::RBrace) {
                        return Err(self.error("expected '}' in template literal"));
                    }
                    let template_tok = self.lexer.scan_template_continuation()?;
                    self.current = template_tok;
                    self.had_newline = self.lexer.had_newline();

                    match std::mem::replace(&mut self.current, Token::Eof) {
                        Token::TemplateTail { cooked, raw } => {
                            cooked_strings.push(cooked);
                            raw_strings.push(raw);
                            self.advance()?;
                            break;
                        }
                        Token::TemplateMiddle { cooked, raw } => {
                            cooked_strings.push(cooked);
                            raw_strings.push(raw);
                            self.advance()?;
                        }
                        _ => return Err(self.error("expected template middle or tail")),
                    }
                }

                let template_idx = self.template_entries.len();
                self.template_entries.push(TemplateEntry {
                    cooked: cooked_strings,
                    raw: raw_strings,
                });

                // Build TemplateObject instruction to splice before expressions.
                // The instruction is 5 bytes (1 opcode + 4-byte u32 index).
                let mut tmpl_bytes: Vec<u8> = Vec::with_capacity(5);
                tmpl_bytes.push(Op::TemplateObject as u8);
                #[allow(clippy::cast_possible_truncation)]
                tmpl_bytes.extend_from_slice(&(template_idx as u32).to_le_bytes());
                let insert_len = tmpl_bytes.len();
                self.bytecode.splice(splice_pos..splice_pos, tmpl_bytes);

                // Adjust label offsets that reference positions at or after the
                // splice point, since we just shifted bytecode by `insert_len`.
                for entry in &mut self.label_offsets {
                    if entry.1 >= splice_pos {
                        entry.1 += insert_len;
                    }
                }

                self.emit_op(Op::Call);
                self.emit_u16(expr_count + 1);

                return Ok(());
            }
            _ => return Err(self.error("expected template literal")),
        }

        // No-substitution tagged template
        let template_idx = self.template_entries.len();
        self.template_entries.push(TemplateEntry {
            cooked: cooked_strings,
            raw: raw_strings,
        });

        #[allow(clippy::cast_possible_truncation)]
        {
            self.emit_op(Op::TemplateObject);
            self.emit_u32(template_idx as u32);
            self.emit_op(Op::Call);
            self.emit_u16(1);
        }

        Ok(())
    }

    fn parse_postfix_expr(&mut self) -> Result<(), ParseError> {
        let bc_start = self.bytecode.len();
        self.parse_call_expr()?;

        if !self.had_newline {
            if self.eat(&Token::PlusPlus)? {
                self.emit_postfix_update(bc_start, true)?;
            } else if self.eat(&Token::MinusMinus)? {
                self.emit_postfix_update(bc_start, false)?;
            }
        }
        Ok(())
    }

    fn parse_call_expr(&mut self) -> Result<(), ParseError> {
        self.parse_primary_expr()?;

        let mut in_optional_chain = false;
        loop {
            match &self.current {
                Token::LParen => {
                    self.advance()?;
                    let argc = self.parse_arguments_maybe_spread()?;
                    self.expect(&Token::RParen)?;
                    match argc {
                        Some(n) => {
                            self.emit_op(Op::Call);
                            self.emit_u16(n);
                        }
                        None => {
                            self.emit_op(Op::CallSpread);
                        }
                    }
                }
                Token::Dot => {
                    self.advance()?;
                    // Private field access: `obj.#field`
                    if let Token::PrivateName(ref pn) = self.current {
                        let pn = pn.clone();
                        self.validate_private_name_usage(&pn)?;
                        let atom = self.intern_private_name(&pn);
                        self.advance()?;
                        // Same treatment as public dot-access: when the
                        // private get is immediately followed by `(`, emit a
                        // method-call sequence so the receiver propagates
                        // explicitly through `CallMethod` instead of being
                        // recovered from a (possibly cleared) last_prop_receiver.
                        if self.check(&Token::LParen) {
                            self.emit_op(Op::Dup);
                            self.emit_op(Op::PrivateGet);
                            self.emit_u32(atom);
                            self.advance()?;
                            let argc = self.parse_arguments_maybe_spread()?;
                            self.expect(&Token::RParen)?;
                            match argc {
                                Some(n) => {
                                    self.emit_op(Op::CallMethod);
                                    self.emit_u16(n);
                                }
                                None => {
                                    self.emit_op(Op::CallMethodSpread);
                                }
                            }
                            continue;
                        }
                        self.emit_op(Op::PrivateGet);
                        self.emit_u32(atom);
                    } else {
                        let name = self.expect_identifier_or_keyword()?;
                        let atom_idx = self.add_string_constant(&name);
                        // If this property access is followed by `(`, emit
                        // a dedicated method-call sequence: Dup the
                        // receiver so it stays on the stack under the
                        // fetched method, then emit CallMethod, which pops
                        // args + method + receiver (bypassing
                        // last_prop_receiver, which is clobbered by nested
                        // GetProps in the argument list).
                        if self.check(&Token::LParen) {
                            self.emit_op(Op::Dup);
                            self.emit_op(Op::GetProp);
                            self.emit_u32(atom_idx);
                            self.advance()?; // consume `(`
                            let argc = self.parse_arguments_maybe_spread()?;
                            self.expect(&Token::RParen)?;
                            match argc {
                                Some(n) => {
                                    self.emit_op(Op::CallMethod);
                                    self.emit_u16(n);
                                }
                                None => {
                                    // Spread method-call: stack layout is
                                    // [recv, method, argsArr]. Use a
                                    // dedicated `CallMethodSpread` op that
                                    // pops argsArr, method, and receiver.
                                    self.emit_op(Op::CallMethodSpread);
                                }
                            }
                            continue;
                        }
                        self.emit_op(Op::GetProp);
                        self.emit_u32(atom_idx);
                    }
                }
                Token::LBracket => {
                    self.advance()?;
                    // Computed property access: `obj[expr]`
                    // If immediately followed by `(`, emit a method-call
                    // sequence so the receiver is preserved on the stack
                    // (same approach as the dot-access `obj.method()` case).
                    let bc_before_elem = self.bytecode.len();
                    self.parse_expression()?;
                    self.expect(&Token::RBracket)?;
                    if self.check(&Token::LParen) {
                        // Rewrite: insert Dup before the key expression so
                        // the stack is [recv, recv, key], then GetElem pops
                        // [recv, key] -> [recv, value].
                        self.bytecode.insert(bc_before_elem, Op::Dup as u8);
                        // Adjust label offsets that reference positions at or
                        // after the insertion point.
                        for entry in &mut self.label_offsets {
                            if entry.1 >= bc_before_elem {
                                entry.1 += 1;
                            }
                        }
                        self.emit_op(Op::GetElem);
                        self.advance()?; // consume `(`
                        let argc = self.parse_arguments_maybe_spread()?;
                        self.expect(&Token::RParen)?;
                        match argc {
                            Some(n) => {
                                self.emit_op(Op::CallMethod);
                                self.emit_u16(n);
                            }
                            None => {
                                self.emit_op(Op::CallMethodSpread);
                            }
                        }
                        continue;
                    }
                    self.emit_op(Op::GetElem);
                }
                Token::QuestionDot => {
                    // Optional chaining: if LHS is null/undefined, short-circuit to undefined.
                    // Emit: Dup, JumpIfNullish -> end_label, <access>, Jump -> done_label
                    // end_label: Pop (remove the non-null value), LoadUndefined
                    // done_label:
                    in_optional_chain = true;
                    let nullish_label = self.emit_label();
                    self.emit_op(Op::Dup);
                    self.emit_op(Op::JumpIfNullish);
                    self.emit_jump_placeholder(nullish_label);
                    // LHS is not null/undefined — perform the access normally.
                    self.advance()?;
                    if self.check(&Token::LParen) {
                        // optional call: ?.()
                        self.advance()?;
                        let argc = self.parse_arguments_maybe_spread()?;
                        self.expect(&Token::RParen)?;
                        match argc {
                            Some(n) => {
                                self.emit_op(Op::Call);
                                self.emit_u16(n);
                            }
                            None => {
                                self.emit_op(Op::CallSpread);
                            }
                        }
                    } else if self.check(&Token::LBracket) {
                        // optional computed access: ?.[expr]
                        self.advance()?;
                        self.parse_expression()?;
                        self.expect(&Token::RBracket)?;
                        self.emit_op(Op::GetElem);
                    } else {
                        // optional property access: ?.name
                        let name = self.expect_identifier_or_keyword()?;
                        let atom_idx = self.add_string_constant(&name);
                        self.emit_op(Op::GetProp);
                        self.emit_u32(atom_idx);
                    }
                    let done_label = self.emit_label();
                    self.emit_op(Op::Jump);
                    self.emit_jump_placeholder(done_label);
                    // nullish path: pop the null/undefined LHS, push undefined
                    self.patch_label(nullish_label);
                    self.emit_op(Op::Pop);
                    self.emit_op(Op::LoadUndefined);
                    self.patch_label(done_label);
                }
                // Tagged template: expr`...` or expr`...${...}...`
                // Reject tagged templates in optional chains (ES spec early error).
                Token::TemplateNoSub { .. } | Token::TemplateHead { .. } if in_optional_chain => {
                    return Err(self.error("tagged template cannot be used in an optional chain"));
                }
                Token::TemplateNoSub { .. } | Token::TemplateHead { .. } => {
                    self.parse_tagged_template()?;
                }
                _ => break,
            }
        }
        Ok(())
    }

    /// Parse a call argument list. Returns `Ok(Some(argc))` for an ordinary
    /// call (no spread), or `Ok(None)` if a spread element was encountered, in
    /// which case the bytecode now leaves a single arguments-array on the
    /// stack and the caller must emit `Op::CallSpread` instead of `Op::Call`.
    fn parse_arguments_maybe_spread(&mut self) -> Result<Option<u16>, ParseError> {
        // First, peek through the arguments to see if any spread is present.
        // Strategy: parse arguments lazily and switch modes upon seeing `...`.
        // We start in "normal" mode, accumulating bytecode for individual args.
        // If we see a spread, we switch to "array build" mode: we wrap the
        // already-parsed args into a NewArray, then for each subsequent
        // ordinary arg emit ArrayAppend, and for each spread emit
        // ArrayAppendSpread.
        let mut count: u16 = 0;
        let mut spread_mode = false;
        if !self.check(&Token::RParen) {
            loop {
                if self.check(&Token::DotDotDot) {
                    self.advance()?;
                    if !spread_mode {
                        // Wrap any already-pushed args into an array first.
                        self.emit_op(Op::NewArray);
                        self.emit_u16(count);
                        spread_mode = true;
                    }
                    self.parse_assignment_expr()?;
                    self.emit_op(Op::ArrayAppendSpread);
                } else {
                    self.parse_assignment_expr()?;
                    if spread_mode {
                        self.emit_op(Op::ArrayAppend);
                    } else {
                        count = count
                            .checked_add(1)
                            .ok_or_else(|| self.error("too many arguments"))?;
                    }
                }
                if !self.eat(&Token::Comma)? {
                    break;
                }
                if self.check(&Token::RParen) {
                    break; // trailing comma
                }
            }
        }
        if spread_mode {
            Ok(None)
        } else {
            Ok(Some(count))
        }
    }

    fn expect_identifier_or_keyword(&mut self) -> Result<String, ParseError> {
        // Allow keywords and contextual keywords as property names
        let name = match &self.current {
            Token::Ident(s) | Token::EscapedReserved(s) => s.clone(),
            Token::Get => "get".to_owned(),
            Token::Set => "set".to_owned(),
            Token::Of => "of".to_owned(),
            Token::From => "from".to_owned(),
            Token::As => "as".to_owned(),
            tok if tok.is_keyword() => format!("{tok:?}").to_lowercase(),
            _ => return Err(self.error_expected("identifier")),
        };
        self.advance()?;
        Ok(name)
    }

    fn parse_primary_expr(&mut self) -> Result<(), ParseError> {
        match &self.current {
            Token::Number(n) => {
                let val = *n;
                self.advance()?;
                self.emit_number(val);
                Ok(())
            }
            Token::LegacyOctal(n) => {
                if self.strict_mode {
                    return Err(self.error("legacy octal literals are not allowed in strict mode"));
                }
                let val = *n;
                self.advance()?;
                self.emit_number(val);
                Ok(())
            }
            Token::BigInt(s) => {
                let s = s.clone();
                self.advance()?;
                self.emit_bigint(&s);
                Ok(())
            }
            Token::String(s) => {
                let s = s.clone();
                self.advance()?;
                let idx = self.add_string_constant(&s);
                self.emit_op(Op::LoadConst);
                self.emit_u32(idx);
                Ok(())
            }
            Token::TemplateNoSub { .. } => {
                // Simple template with no substitutions — emit as string.
                // Invalid escapes in untagged templates are syntax errors.
                if let Token::TemplateNoSub { cooked, .. } = &self.current {
                    let s = match cooked {
                        Some(c) => c.clone(),
                        None => {
                            return Err(self.error("invalid escape sequence in template literal"));
                        }
                    };
                    self.advance()?;
                    let idx = self.add_string_constant(&s);
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(idx);
                    return Ok(());
                }
                unreachable!()
            }
            Token::TemplateHead { .. } => {
                // Untagged template with expressions: lower to string concat
                self.parse_untagged_template()?;
                Ok(())
            }
            Token::True => {
                self.advance()?;
                self.emit_op(Op::LoadTrue);
                Ok(())
            }
            Token::False => {
                self.advance()?;
                self.emit_op(Op::LoadFalse);
                Ok(())
            }
            Token::Null => {
                self.advance()?;
                self.emit_op(Op::LoadNull);
                Ok(())
            }
            Token::This => {
                self.advance()?;
                self.emit_op(Op::LoadThis);
                Ok(())
            }
            Token::EscapedReserved(name) => {
                let name = name.clone();
                // Always-reserved words cannot be identifier references.
                if is_reserved_word(&name) {
                    return Err(self.error(&format!(
                        "'{name}' is a reserved word and cannot be used as an identifier"
                    )));
                }
                // Strict-mode reserved words are only invalid in strict mode.
                if self.strict_mode && is_strict_mode_reserved_word(&name) {
                    return Err(self.error(&format!(
                        "'{name}' is not allowed as an identifier in strict mode"
                    )));
                }
                // Escaped `yield`/`await` restricted in generator/async contexts.
                if self.in_generator && name == "yield" {
                    return Err(self.error(
                        "'yield' is not allowed as an identifier inside generator functions",
                    ));
                }
                if self.in_async && name == "await" {
                    return Err(self
                        .error("'await' is not allowed as an identifier inside async functions"));
                }
                // In non-strict mode, treat as a normal identifier.
                self.advance()?;
                if !self.had_newline && self.check(&Token::Arrow) {
                    return self.parse_arrow_function(vec![name]);
                }
                self.emit_load_name(&name)?;
                Ok(())
            }
            Token::Ident(name) => {
                let name = name.clone();
                // Escaped keywords like \u0061wait ("await") / \u0079ield ("yield")
                // are restricted as identifier references in async/generator contexts.
                if self.in_async && name == "await" {
                    return Err(self
                        .error("'await' is not allowed as an identifier inside async functions"));
                }
                if self.in_generator && name == "yield" {
                    return Err(self.error(
                        "'yield' is not allowed as an identifier inside generator functions",
                    ));
                }
                self.advance()?;
                // Single-param arrow function: x => expr
                if !self.had_newline && self.check(&Token::Arrow) {
                    return self.parse_arrow_function(vec![name]);
                }
                self.emit_load_name(&name)?;
                Ok(())
            }
            // Contextual keywords used as variable references
            Token::Get | Token::Set | Token::Of | Token::From | Token::As => {
                let name = match &self.current {
                    Token::Get => "get",
                    Token::Set => "set",
                    Token::Of => "of",
                    Token::From => "from",
                    Token::As => "as",
                    _ => unreachable!(),
                }
                .to_owned();
                self.advance()?;
                if !self.had_newline && self.check(&Token::Arrow) {
                    return self.parse_arrow_function(vec![name]);
                }
                self.emit_load_name(&name)?;
                Ok(())
            }
            Token::LParen => {
                // Could be: (expr), or (params) => body
                let lparen_start = self.lexer.token_start;
                // Try to detect arrow function by peeking
                if let Some(params) = self.try_parse_arrow_params()? {
                    return self.parse_arrow_function_with_source(params, Some(lparen_start));
                }
                // Fallback: check for complex arrow params (destructuring, defaults)
                if self.is_arrow_with_complex_params() {
                    return self.parse_arrow_function_full_from(lparen_start);
                }
                self.advance()?;
                self.parse_expression()?;
                self.expect(&Token::RParen)?;
                Ok(())
            }
            Token::LBracket => self.parse_array_literal(),
            Token::LBrace => self.parse_object_literal(),
            Token::New => self.parse_new_expr(),
            Token::Function => self.parse_function_expression(),
            Token::Async => {
                // `async function ...` or `async () =>` or `async x =>`
                // in expression position.
                let async_start = self.lexer.token_start;
                self.advance()?;
                if self.check(&Token::Function) {
                    // async function expression (generator or not). Pass the
                    // `async` start so toString preserves the full source.
                    return self.parse_async_function_expression_from(async_start);
                }
                // Async arrow: set in_async for the arrow body.
                let outer_in_async = self.in_async;
                self.in_async = true;
                if self.check(&Token::LParen) {
                    if self.is_arrow_with_complex_params() {
                        let r = self.parse_arrow_function_full_from(async_start);
                        self.in_async = outer_in_async;
                        return r;
                    }
                    if let Some(params) = self.try_parse_arrow_params()? {
                        let r = self.parse_arrow_function_with_source(params, Some(async_start));
                        self.in_async = outer_in_async;
                        return r;
                    }
                }
                if let Token::Ident(_) = &self.current {
                    let name = self.expect_identifier()?;
                    if !self.had_newline && self.check(&Token::Arrow) {
                        let r =
                            self.parse_arrow_function_with_source(vec![name], Some(async_start));
                        self.in_async = outer_in_async;
                        return r;
                    }
                    self.in_async = outer_in_async;
                    self.emit_load_name(&name)?;
                    return Ok(());
                }
                // Bare `async` used as an identifier
                self.in_async = outer_in_async;
                self.emit_load_name("async")?;
                Ok(())
            }
            Token::Class => self.parse_class_expression(),
            Token::Super => self.parse_super_expression(),
            Token::PrivateName(pn) => {
                // `#name in obj` brand check — push the private atom for the
                // `In` binary op to detect and handle as `PrivateIn`.
                let pn = pn.clone();
                self.validate_private_name_usage(&pn)?;
                let atom = self.intern_private_name(&pn);
                self.advance()?;
                let idx = self.add_constant(JsValue::new_int(atom as i32));
                self.emit_op(Op::LoadConst);
                self.emit_u32(idx);
                Ok(())
            }
            // `yield` and `await` are valid identifiers in non-strict mode
            // outside generators/async functions.
            Token::Yield if !self.in_generator && !self.strict_mode => {
                self.advance()?;
                self.emit_load_name("yield")?;
                Ok(())
            }
            Token::Await if !self.in_async && !self.strict_mode => {
                self.advance()?;
                self.emit_load_name("await")?;
                Ok(())
            }
            // Regex literal: `/` in expression-start position means regex, not division.
            Token::Slash | Token::SlashEq => {
                let starts_with_eq = matches!(self.current, Token::SlashEq);
                let regex_tok = self.lexer.scan_regex_literal(starts_with_eq)?;
                if let Token::RegExp { pattern, flags } = regex_tok {
                    // Replace current token with the next one from the lexer.
                    self.current = self.lexer.next_token()?;
                    self.had_newline = self.lexer.had_newline();
                    self.validate_regex_literal(&pattern, &flags)?;
                    // Emit pattern and flags as string constants, then Regexp op.
                    let pat_idx = self.add_string_constant(&pattern);
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(pat_idx);
                    let flags_idx = self.add_string_constant(&flags);
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(flags_idx);
                    self.emit_op(Op::Regexp);
                    Ok(())
                } else {
                    Err(ParseError::UnexpectedToken(TokenDisplay::new(
                        self.current.clone(),
                    )))
                }
            }
            // Already-scanned regex token (shouldn't normally happen, but handle it).
            Token::RegExp { .. } => {
                if let Token::RegExp { pattern, flags } = self.current.clone() {
                    self.advance()?;
                    self.validate_regex_literal(&pattern, &flags)?;
                    let pat_idx = self.add_string_constant(&pattern);
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(pat_idx);
                    let flags_idx = self.add_string_constant(&flags);
                    self.emit_op(Op::LoadConst);
                    self.emit_u32(flags_idx);
                    self.emit_op(Op::Regexp);
                    Ok(())
                } else {
                    unreachable!()
                }
            }
            _ => Err(ParseError::UnexpectedToken(TokenDisplay::new(
                self.current.clone(),
            ))),
        }
    }

    /// Try to detect an arrow function parameter list at the current `(` token.
    ///
    /// This uses a heuristic: if we see `()` followed by `=>`, or a simple
    /// `(ident, ident, ...)` followed by `=>`, return the parameter names.
    /// Otherwise return `None` and leave the parser state unchanged.
    fn try_parse_arrow_params(&mut self) -> Result<Option<Vec<String>>, ParseError> {
        // Save lexer state for backtracking
        let saved_pos = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;

        self.advance()?; // skip '('

        let mut params = Vec::new();
        let is_arrow = if self.check(&Token::RParen) {
            // () => ...
            self.advance()?;
            !self.had_newline && self.check(&Token::Arrow)
        } else {
            // Try parsing as (ident, ident, ...) => ...
            let mut looks_like_params = true;
            loop {
                // Allow rest params
                if self.check(&Token::DotDotDot) {
                    self.advance()?;
                }
                if let Token::Ident(ref name) = self.current {
                    params.push(name.clone());
                    self.advance()?;
                    // Skip default value
                    if self.check(&Token::Eq) {
                        // Not a simple arrow detection - abort
                        looks_like_params = false;
                        break;
                    }
                } else {
                    looks_like_params = false;
                    break;
                }
                if self.check(&Token::RParen) {
                    self.advance()?;
                    break;
                }
                if !self.eat(&Token::Comma)? {
                    looks_like_params = false;
                    break;
                }
            }
            looks_like_params && !self.had_newline && self.check(&Token::Arrow)
        };

        if is_arrow {
            Ok(Some(params))
        } else {
            // Restore parser state
            self.lexer.restore_pos(saved_pos);
            self.current = saved_current;
            self.previous = saved_previous;
            self.had_newline = saved_had_newline;
            Ok(None)
        }
    }

    /// Detect whether the current `(` starts an arrow function with complex
    /// parameters (destructuring, defaults, rest patterns). Uses a
    /// bracket-balanced scan to find `) =>` without side effects.
    fn is_arrow_with_complex_params(&mut self) -> bool {
        let saved_pos = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;

        // We are currently at '(' — scan forward, balancing brackets,
        // until we find the matching ')'.
        let mut depth: u32 = 0;
        let mut found_arrow = false;
        // Advance past the '(' we're on
        if self.advance().is_ok() {
            depth = 1;
        }
        while depth > 0 {
            match &self.current {
                Token::LParen | Token::LBracket | Token::LBrace => depth += 1,
                Token::RParen | Token::RBracket | Token::RBrace => depth -= 1,
                Token::Eof => break,
                _ => {}
            }
            if depth == 0 {
                // We just consumed ')' — check if next is '=>' with no
                // line terminator (spec: [no LineTerminator here] =>).
                if self.advance().is_ok() && !self.had_newline && self.current == Token::Arrow {
                    found_arrow = true;
                }
                break;
            }
            if self.advance().is_err() {
                break;
            }
        }

        // Restore state unconditionally
        self.lexer.restore_pos(saved_pos);
        self.current = saved_current;
        self.previous = saved_previous;
        self.had_newline = saved_had_newline;

        found_arrow
    }

    /// Parse an arrow function with full parameter support (destructuring,
    /// defaults, rest). Assumes current token is `(`. `start_offset` is the
    /// byte position where the arrow's source text begins — the leading
    /// `(` for a plain arrow, or the `async` keyword for an async arrow.
    fn parse_arrow_function_full_from(&mut self, start_offset: usize) -> Result<(), ParseError> {
        self.expect(&Token::LParen)?;
        let params = self.parse_parameter_list()?;
        self.expect(&Token::RParen)?;
        self.expect(&Token::Arrow)?;

        // Arrow functions always use strict parameter semantics: no duplicates.
        let bound_names = collect_param_bound_names(&params);
        for i in 0..bound_names.len() {
            for j in (i + 1)..bound_names.len() {
                if bound_names[i] == bound_names[j] {
                    return Err(self.error(&format!(
                        "duplicate parameter name '{}' in arrow function",
                        bound_names[i]
                    )));
                }
            }
        }

        // Save outer parser state
        let outer_bytecode = std::mem::take(&mut self.bytecode);
        let outer_constants = std::mem::take(&mut self.constants);
        let outer_template_entries = std::mem::take(&mut self.template_entries);
        let outer_locals = std::mem::take(&mut self.locals);
        let outer_next_local = self.next_local;
        let outer_label_count = self.label_count;
        let outer_label_offsets = std::mem::take(&mut self.label_offsets);
        let outer_functions = std::mem::take(&mut self.functions);
        let outer_loop_stack = std::mem::take(&mut self.loop_stack);
        let outer_function_depth = self.function_depth;
        let outer_with_depth_gs = self.with_depth;
        let outer_direct_with_depth_gs = self.direct_with_depth;
        let mut outer_closure_vars_gs = std::mem::take(&mut self.current_closure_vars);
        let mut outer_captured_locals_gs = std::mem::take(&mut self.current_captured_locals);
        let outer_block_lexical_scopes_gs = std::mem::take(&mut self.block_lexical_scopes);

        if self.function_depth > 0 {
            self.parent_scopes.push(ParentScope {
                locals: outer_locals.clone(),
                closure_vars: outer_closure_vars_gs.clone(),
                captured_locals: outer_captured_locals_gs.clone(),
            });
        }

        self.bytecode = Vec::with_capacity(64);
        self.constants = Vec::new();
        self.locals = Vec::new();
        self.next_local = 0;
        self.label_count = 0;
        self.label_offsets = Vec::new();
        self.functions = Vec::new();
        self.loop_stack = Vec::new();
        self.function_depth += 1;
        self.current_closure_vars = Vec::new();
        self.current_captured_locals = Vec::new();
        let parent_had_with_gs = outer_with_depth_gs > 0;
        self.with_depth = if parent_had_with_gs { 1 } else { 0 };
        self.direct_with_depth = 0;

        // Parameters were parsed before the scope switch, so any
        // destructuring-default bytecode references constant indices from the
        // outer scope.  Copy the outer constants into the inner pool so those
        // indices remain valid.
        let has_destructuring_defaults = params.iter().any(|p| {
            matches!(p, ParamSpec::Pattern(pat) if pattern_has_default(pat))
                || matches!(p, ParamSpec::PatternDefault(..))
        });
        if has_destructuring_defaults {
            self.constants = outer_constants.clone();
        }

        // Declare parameters and collect destructuring ops
        let mut destructure_ops: Vec<(u16, BindingPattern)> = Vec::new();
        let mut default_ops: Vec<(u16, DefaultExprRange)> = Vec::new();
        for param in &params {
            match param {
                ParamSpec::Ident(name) | ParamSpec::Rest(name) => {
                    self.declare_local(name);
                }
                ParamSpec::IdentDefault(name, range) => {
                    let slot = self.declare_local(name);
                    default_ops.push((slot, range.clone()));
                }
                ParamSpec::Pattern(pat) => {
                    let slot = self.declare_anonymous_local();
                    destructure_ops.push((slot, pat.clone()));
                }
                ParamSpec::PatternDefault(pat, range) => {
                    let slot = self.declare_anonymous_local();
                    default_ops.push((slot, range.clone()));
                    destructure_ops.push((slot, pat.clone()));
                }
            }
        }

        // Emit default-value initializers
        if !default_ops.is_empty() {
            let saved_lex = self.lexer.save_pos();
            let saved_current2 = self.current.clone();
            let saved_previous2 = self.previous.clone();
            let saved_had_newline2 = self.had_newline;

            for (slot, range) in &default_ops {
                self.emit_op(Op::GetLocal);
                self.emit_u16(*slot);
                self.emit_op(Op::LoadUndefined);
                self.emit_op(Op::StrictEq);
                let skip = self.emit_label();
                self.emit_op(Op::JumpIfFalse);
                self.emit_jump_placeholder(skip);

                self.lexer.restore_pos(range.lex_after_first.clone());
                self.current = range.first_token.clone();
                self.had_newline = range.had_newline;
                self.parse_assignment_expr()?;

                self.emit_op(Op::SetLocal);
                self.emit_u16(*slot);
                self.emit_op(Op::Pop);
                self.patch_label(skip);
            }

            self.lexer.restore_pos(saved_lex);
            self.current = saved_current2;
            self.previous = saved_previous2;
            self.had_newline = saved_had_newline2;
        }

        // Emit destructuring code
        for (slot, pat) in &destructure_ops {
            self.compile_destructuring(pat, *slot)?;
        }

        let is_async = self.in_async;
        let ret_op = if is_async {
            Op::ReturnAsync
        } else {
            Op::Return
        };

        if self.check(&Token::LBrace) {
            self.expect(&Token::LBrace)?;
            // Check for "use strict" directive in arrow body with non-simple params
            if let Token::String(ref s) = self.current
                && s == "use strict"
            {
                let is_simple = params.iter().all(|p| matches!(p, ParamSpec::Ident(_)));
                if !is_simple {
                    return Err(self.error(
                        "illegal 'use strict' directive in function with non-simple parameter list",
                    ));
                }
            }
            self.block_lexical_scopes.push((Vec::new(), Vec::new()));
            while self.current != Token::RBrace && self.current != Token::Eof {
                self.parse_statement()?;
            }
            if let Some((_lexical, var_names)) = self.block_lexical_scopes.pop()
                && let Some(parent) = self.block_lexical_scopes.last_mut()
            {
                parent.1.extend(var_names);
            }
            self.expect(&Token::RBrace)?;
            self.emit_op(Op::LoadUndefined);
            self.emit_op(ret_op);
        } else {
            self.parse_assignment_expr()?;
            self.emit_op(ret_op);
        }

        #[allow(clippy::cast_possible_truncation)]
        let computed_fn_length = compute_fn_length(&params);
        let end_offset = self.lexer.token_end;
        let arrow_source_text = self.slice_source(start_offset, end_offset);
        let func = ParsedFunction {
            bytecode: std::mem::take(&mut self.bytecode),
            constants: std::mem::take(&mut self.constants),
            arg_count: params.len() as u16,
            fn_length: computed_fn_length,
            var_count: self.next_local,
            is_strict: self.strict_mode,
            name: String::new(),
            imports: Vec::new(),
            exports: Vec::new(),
            is_module: false,
            functions: std::mem::take(&mut self.functions),
            is_generator: false,
            is_async,
            is_class_ctor: false,
            is_derived_ctor: false,
            has_super_access: false,
            needs_with_scope: parent_had_with_gs,
            template_entries: std::mem::take(&mut self.template_entries),
            closure_vars: std::mem::take(&mut self.current_closure_vars),
            captured_locals: std::mem::take(&mut self.current_captured_locals),
            has_simple_params: true, // updated below if non-simple
            // Preserve the existing `is_arrow: false` behavior for complex
            // arrows until we audit the `prototype`/`SetFunctionName` paths
            // that may depend on it; the captured `source_text` is still
            // sufficient for `Function.prototype.toString`.
            is_arrow: false,
            source_text: arrow_source_text,
        };

        self.pop_parent_scope(
            outer_function_depth,
            &mut outer_captured_locals_gs,
            &mut outer_closure_vars_gs,
        );

        self.bytecode = outer_bytecode;
        self.constants = outer_constants;
        self.template_entries = outer_template_entries;
        self.locals = outer_locals;
        self.next_local = outer_next_local;
        self.label_count = outer_label_count;
        self.label_offsets = outer_label_offsets;
        self.loop_stack = outer_loop_stack;
        self.function_depth = outer_function_depth;
        self.with_depth = outer_with_depth_gs;
        self.direct_with_depth = outer_direct_with_depth_gs;
        self.current_closure_vars = outer_closure_vars_gs;
        self.current_captured_locals = outer_captured_locals_gs;
        self.block_lexical_scopes = outer_block_lexical_scopes_gs;

        let func_idx = outer_functions.len();
        self.functions = outer_functions;
        self.functions.push(func);

        self.emit_op(Op::MakeClosure);
        #[allow(clippy::cast_possible_truncation)]
        self.emit_u32(func_idx as u32);
        Ok(())
    }

    fn parse_object_literal(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip {
        self.emit_op(Op::NewObject);

        // Track `__proto__: value` data properties to enforce the §B.3.1
        // early error: an ObjectLiteral may contain at most one
        // `PropertyDefinition : PropertyName : AssignmentExpression` whose
        // PropertyName is the literal `"__proto__"`.
        let mut proto_data_count: u32 = 0;

        if !self.check(&Token::RBrace) {
            if self.parse_property_definition()? {
                proto_data_count += 1;
            }
            while self.eat(&Token::Comma)? {
                if self.check(&Token::RBrace) {
                    break; // trailing comma
                }
                if self.parse_property_definition()? {
                    proto_data_count += 1;
                }
            }
        }

        if proto_data_count > 1 {
            return Err(self.error("Duplicate __proto__ fields are not allowed in object literals"));
        }

        self.expect(&Token::RBrace)?;
        Ok(())
    }

    /// Parse a single PropertyDefinition. Returns `Ok(true)` if the
    /// definition was a non-computed `"__proto__": AssignmentExpression`
    /// data property (used by `parse_object_literal` to enforce the §B.3.1
    /// duplicate-`__proto__` early error), `Ok(false)` otherwise.
    fn parse_property_definition(&mut self) -> Result<bool, ParseError> {
        // Capture the byte offset at the beginning of the property so that
        // method definitions (`name() { ... }`, `*name() { ... }`,
        // `async name() { ... }`, `get name() { ... }`, etc.) preserve the
        // full source text — modifier plus name plus body — for
        // `Function.prototype.toString`.
        let property_start = self.lexer.token_start;

        // Handle generator method shorthand: *name() { ... }
        if self.eat(&Token::Star)? {
            let name = self.parse_property_name_string()?;
            let idx = self.add_string_constant(&name);
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
            let outer_in_class_method = self.in_class_method;
            self.in_class_method = true;
            let func = self.parse_method_body_from(&name, true, false, property_start)?;
            self.in_class_method = outer_in_class_method;
            let func_idx = self.functions.len();
            self.functions.push(func);
            self.emit_op(Op::MakeClosure);
            #[allow(clippy::cast_possible_truncation)]
            self.emit_u32(func_idx as u32);
            self.emit_op(Op::DefineProperty);
            return Ok(false);
        }

        // Handle computed property names: [expr]: value, [expr]() {}, [expr]
        if self.eat(&Token::LBracket)? {
            self.parse_assignment_expr()?;
            self.expect(&Token::RBracket)?;
            // Per spec 13.2.5.4: `ComputedPropertyName` evaluates the
            // expression, then calls ToPropertyKey. Do the coercion now —
            // before evaluating the value — so any user `toString`/`valueOf`
            // runs before the value expression.
            self.emit_op(Op::ToPropertyKey);
            if self.check(&Token::LParen) {
                // Computed method shorthand: [expr]() { ... }
                let outer_in_class_method = self.in_class_method;
                self.in_class_method = true;
                let func =
                    self.parse_method_body_from("<computed>", false, false, property_start)?;
                self.in_class_method = outer_in_class_method;
                let func_idx = self.functions.len();
                self.functions.push(func);
                self.emit_op(Op::MakeClosure);
                #[allow(clippy::cast_possible_truncation)]
                self.emit_u32(func_idx as u32);
                // Computed property names never trigger the __proto__
                // special case (§B.3.1 only applies to the colon form
                // with a literal PropertyName).
                self.emit_op(Op::DefineOwnProperty);
            } else {
                self.expect(&Token::Colon)?;
                self.parse_assignment_expr()?;
                // Same rationale as above for computed `[expr]: v`.
                self.emit_op(Op::DefineOwnProperty);
            }
            // Computed-key `__proto__` does not participate in the §B.3.1
            // duplicate-`__proto__` rule.
            return Ok(false);
        }

        // Handle spread: {...expr} copies all own enumerable properties
        if self.eat(&Token::DotDotDot)? {
            self.parse_assignment_expr()?;
            self.emit_op(Op::ObjectSpread);
            return Ok(false);
        }

        // Property name (identifier, string, or number)
        // Note: `get` and `set` are contextual keywords. They act as getter/setter
        // prefixes only when followed by a property name (not `:` or `,` or `}`).
        // `key_is_ident` tracks whether the key token was an identifier-like
        // token so we can reject non-identifier shorthand properties like `{0}`.
        // `key_is_keyword_token` tracks whether the token was an actual keyword
        // token (Token::Get, Token::Set, Token::Async) vs an identifier that
        // happens to spell a keyword — escaped keywords must not be treated as
        // contextual keywords per spec §12.1.
        let mut key_is_ident = false;
        let mut key_is_keyword_token = false;
        let key = match &self.current {
            Token::Ident(s) | Token::EscapedReserved(s) => {
                key_is_ident = true;
                let s = s.clone();
                self.advance()?;
                s
            }
            Token::String(s) => {
                let s = s.clone();
                self.advance()?;
                s
            }
            Token::Number(n) | Token::LegacyOctal(n) => {
                let s = format!("{n}");
                self.advance()?;
                s
            }
            Token::Get | Token::Set => {
                key_is_ident = true;
                key_is_keyword_token = true;
                let s = if self.current == Token::Get {
                    "get"
                } else {
                    "set"
                };
                let s = s.to_owned();
                self.advance()?;
                s
            }
            tok if tok.is_keyword() => {
                key_is_ident = true;
                key_is_keyword_token = true;
                let s = format!("{tok:?}").to_lowercase();
                self.advance()?;
                s
            }
            _ => return Err(self.error_expected("property name")),
        };

        // Check for getter/setter: `get propName() { ... }` or `set propName(val) { ... }`
        // The `get`/`set`/`async` keyword must NOT contain escape sequences (spec §12.1).
        if (key == "get" || key == "set") && self.is_property_name_start() {
            if !key_is_keyword_token {
                return Err(self.error(
                    "keyword 'get'/'set' must not contain escape sequences when used as accessor",
                ));
            }
            self.parse_getter_setter_method(&key, property_start)?;
            return Ok(false);
        }

        // Check for async method: `async name() { ... }` or `async *name() { ... }`
        if key == "async"
            && !self.had_newline
            && (self.current == Token::Star || self.is_property_name_start())
        {
            if !key_is_keyword_token {
                return Err(self.error(
                    "keyword 'async' must not contain escape sequences in method definition",
                ));
            }
            if self.current == Token::Star {
                // async generator method: `async *name() { ... }`
                self.advance()?;
                self.parse_async_method_shorthand(true, property_start)?;
                return Ok(false);
            }
            self.parse_async_method_shorthand(false, property_start)?;
            return Ok(false);
        }

        // Check for generator method: `*name() { ... }`
        // (handled later if we get a `*` token)

        // Check for method shorthand: `name() { ... }`
        if self.check(&Token::LParen) {
            self.parse_method_shorthand(&key, property_start)?;
            return Ok(false);
        }

        let is_proto_data = if self.eat(&Token::Colon)? {
            // key: value
            let idx = self.add_string_constant(&key);
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
            let func_count_before = self.functions.len();
            let bc_pos_before = self.bytecode.len();
            self.parse_assignment_expr()?;
            self.try_set_function_name(&key, func_count_before, bc_pos_before);
            self.emit_op(Op::DefineProperty);
            // `"__proto__": expr` — counted for the §B.3.1 duplicate check.
            key == "__proto__"
        } else {
            // Shorthand: { x } => { x: x }
            // Only identifier-like tokens are valid as shorthand properties.
            if !key_is_ident {
                return Err(self.error("shorthand property requires an identifier"));
            }
            // Always-reserved words cannot be IdentifierReferences.
            if is_reserved_word(&key) {
                return Err(self.error(&format!(
                    "'{key}' is a reserved word and cannot be used as shorthand property"
                )));
            }
            // `x` is used as an IdentifierReference, so strict-mode
            // reserved words (implements, interface, let, etc.) are
            // forbidden in strict mode.
            self.check_strict_reserved_word(&key)?;
            let idx = self.add_string_constant(&key);
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
            self.emit_load_name(&key)?;
            // Shorthand `__proto__` is an IdentifierReference, not a
            // data property of the colon form — it should create an own
            // `"__proto__"` property, NOT set [[Prototype]]. Emit the
            // no-special-case variant so the runtime's __proto__
            // handling is skipped.
            if key == "__proto__" {
                self.emit_op(Op::DefineOwnProperty);
            } else {
                self.emit_op(Op::DefineProperty);
            }
            // Shorthand `__proto__` is an IdentifierReference, not a data
            // property; it does NOT participate in the duplicate rule.
            false
        };
        Ok(is_proto_data)
    }

    /// Check if the current token can start a property name.
    fn is_property_name_start(&self) -> bool {
        matches!(
            &self.current,
            Token::Ident(_)
                | Token::EscapedReserved(_)
                | Token::String(_)
                | Token::Number(_)
                | Token::LegacyOctal(_)
                | Token::LBracket
                | Token::Get
                | Token::Set
        ) || self.current.is_keyword()
    }

    /// Parse a getter or setter method in an object literal.
    ///
    /// The `get`/`set` keyword has already been consumed. We parse the property name,
    /// parameter list, and body using `parse_function_body`.
    fn parse_getter_setter_method(
        &mut self,
        accessor: &str,
        source_start: usize,
    ) -> Result<(), ParseError> {
        // Handle computed property name: get [expr]() { ... }
        let is_computed = self.check(&Token::LBracket);
        let prop_name_opt = if is_computed {
            self.advance()?; // skip [
            self.parse_assignment_expr()?;
            self.expect(&Token::RBracket)?;
            None
        } else {
            let prop_name = self.parse_property_name_string()?;
            let idx = self.add_string_constant(&prop_name);
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
            Some(prop_name)
        };

        // Spec §15.4 SetFunctionName(closure, propKey, "get" | "set"):
        // function name is "get propName" / "set propName" for non-computed
        // keys; for computed keys it falls through to runtime inference.
        let func_name = match &prop_name_opt {
            Some(name) => format!("{accessor} {name}"),
            None => accessor.to_string(),
        };
        // Validate getter has no params, setter has exactly one param.
        if accessor == "get" {
            // Peek: expect ( )
            if self.check(&Token::LParen) {
                let saved_pos = self.lexer.save_pos();
                let saved_current = self.current.clone();
                let saved_prev = self.previous.clone();
                let saved_nl = self.had_newline;
                self.advance()?; // skip (
                if !self.check(&Token::RParen) {
                    return Err(self.error("getter must have zero parameters"));
                }
                // Restore and let parse_method_body handle normal parsing
                self.lexer.restore_pos(saved_pos);
                self.current = saved_current;
                self.previous = saved_prev;
                self.had_newline = saved_nl;
            }
        }
        // Getter/setter methods in object literals allow `super` property access.
        let outer_in_class_method = self.in_class_method;
        self.in_class_method = true;
        let func = self.parse_method_body_from(&func_name, false, false, source_start)?;
        self.in_class_method = outer_in_class_method;
        let func_idx = self.functions.len();
        self.functions.push(func);
        self.emit_op(Op::MakeClosure);
        #[allow(clippy::cast_possible_truncation)]
        self.emit_u32(func_idx as u32);

        if accessor == "get" {
            self.emit_op(Op::DefineGetter);
        } else {
            self.emit_op(Op::DefineSetter);
        }
        Ok(())
    }

    /// Parse a method shorthand `name() { ... }` in an object literal.
    fn parse_method_shorthand(
        &mut self,
        name: &str,
        source_start: usize,
    ) -> Result<(), ParseError> {
        let idx = self.add_string_constant(name);
        self.emit_op(Op::LoadConst);
        self.emit_u32(idx);

        // Object method shorthand allows `super` property access per ES2015+.
        let outer_in_class_method = self.in_class_method;
        self.in_class_method = true;
        let func = self.parse_method_body_from(name, false, false, source_start)?;
        self.in_class_method = outer_in_class_method;
        let func_idx = self.functions.len();
        self.functions.push(func);
        self.emit_op(Op::MakeClosure);
        #[allow(clippy::cast_possible_truncation)]
        self.emit_u32(func_idx as u32);

        self.emit_op(Op::DefineProperty);
        Ok(())
    }

    /// Parse an async method shorthand `async name() { ... }` in an object literal.
    /// The `async` keyword has already been consumed.
    fn parse_async_method_shorthand(
        &mut self,
        is_generator: bool,
        source_start: usize,
    ) -> Result<(), ParseError> {
        let name = self.parse_property_name_string()?;
        let idx = self.add_string_constant(&name);
        self.emit_op(Op::LoadConst);
        self.emit_u32(idx);

        // Object method shorthand allows `super` property access per ES2015+.
        let outer_in_class_method = self.in_class_method;
        self.in_class_method = true;
        // Parse the method body with proper generator/async flags.
        let func = self.parse_method_body_from(&name, is_generator, true, source_start)?;
        self.in_class_method = outer_in_class_method;
        let func_idx = self.functions.len();
        self.functions.push(func);
        self.emit_op(Op::MakeClosure);
        #[allow(clippy::cast_possible_truncation)]
        self.emit_u32(func_idx as u32);

        self.emit_op(Op::DefineProperty);
        Ok(())
    }

    /// Parse a property name and return it as a string.
    fn parse_property_name_string(&mut self) -> Result<String, ParseError> {
        match &self.current {
            Token::Ident(s) | Token::EscapedReserved(s) => {
                let s = s.clone();
                self.advance()?;
                Ok(s)
            }
            Token::String(s) => {
                let s = s.clone();
                self.advance()?;
                Ok(s)
            }
            Token::Number(n) | Token::LegacyOctal(n) => {
                let s = js_format_number(*n);
                self.advance()?;
                Ok(s)
            }
            tok if tok.is_keyword() => {
                let s = format!("{tok:?}").to_lowercase();
                self.advance()?;
                Ok(s)
            }
            Token::LBracket => {
                // Computed property name - consume but return a placeholder
                self.advance()?;
                self.parse_assignment_expr()?;
                self.expect(&Token::RBracket)?;
                Ok("__computed__".to_owned())
            }
            _ => Err(self.error_expected("property name")),
        }
    }

    fn parse_array_literal(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip [
        let mut count: u16 = 0;
        let mut spread_mode = false;

        if !self.check(&Token::RBracket) {
            loop {
                // Trailing comma / end
                if self.check(&Token::RBracket) {
                    break;
                }
                // Elision (hole) before any element. Use the
                // `Uninitialized` sentinel so `NewArray` knows to skip the
                // slot — i.e. `0 in [,1]` is `false` and the inherited
                // accessor at index 0 (if any) fires on read.
                if self.check(&Token::Comma) {
                    if spread_mode {
                        self.emit_op(Op::LoadUninitialized);
                        self.emit_op(Op::ArrayAppend);
                    } else {
                        self.emit_op(Op::LoadUninitialized);
                        count = count
                            .checked_add(1)
                            .ok_or_else(|| self.error("too many array elements"))?;
                    }
                } else if self.check(&Token::DotDotDot) {
                    self.advance()?;
                    if !spread_mode {
                        self.emit_op(Op::NewArray);
                        self.emit_u16(count);
                        spread_mode = true;
                    }
                    self.parse_assignment_expr()?;
                    self.emit_op(Op::ArrayAppendSpread);
                } else {
                    self.parse_assignment_expr()?;
                    if spread_mode {
                        self.emit_op(Op::ArrayAppend);
                    } else {
                        count = count
                            .checked_add(1)
                            .ok_or_else(|| self.error("too many array elements"))?;
                    }
                }

                if !self.eat(&Token::Comma)? {
                    break;
                }
            }
        }

        self.expect(&Token::RBracket)?;
        if !spread_mode {
            self.emit_op(Op::NewArray);
            self.emit_u16(count);
        }
        Ok(())
    }

    fn parse_new_expr(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'new'

        // Handle `new.target` meta-property
        if self.check(&Token::Dot) {
            self.advance()?; // skip '.'
            if matches!(&self.current, Token::Ident(s) if s == "target") {
                if self.lexer.last_ident_had_escape {
                    return Err(self.error(
                        "the 'target' contextual keyword must not contain unicode escape sequences",
                    ));
                }
                self.advance()?; // skip 'target'
                self.emit_op(Op::LoadNewTarget);
                return Ok(());
            }
            // Not "target" after the dot - this is an error
            return Err(self.error("expected 'target' after 'new.'"));
        }

        // Parse nested `new` first — grammar `NewExpression: new NewExpression`
        // — so `new new Foo()` works (inner `new Foo()` has Arguments and binds
        // its `CallNew`; outer `new` then constructs the result).
        if self.current == Token::New {
            self.parse_new_expr()?;
        } else {
            self.parse_primary_expr()?;
        }

        // Consume member-access suffix (`.name`, `[expr]`) that binds
        // tighter than `new` per grammar
        // `MemberExpression: MemberExpression . IdentifierName | MemberExpression [ Expression ]`.
        // Stop at `(` since that is the `new MemberExpression Arguments`
        // form and belongs to *this* `new` operator.
        loop {
            match &self.current {
                Token::Dot => {
                    self.advance()?;
                    if let Token::PrivateName(ref pn) = self.current {
                        let pn = pn.clone();
                        self.validate_private_name_usage(&pn)?;
                        let atom = self.intern_private_name(&pn);
                        self.advance()?;
                        self.emit_op(Op::PrivateGet);
                        self.emit_u32(atom);
                    } else {
                        let name = self.expect_identifier_or_keyword()?;
                        let atom_idx = self.add_string_constant(&name);
                        self.emit_op(Op::GetProp);
                        self.emit_u32(atom_idx);
                    }
                }
                Token::LBracket => {
                    self.advance()?;
                    self.parse_expression()?;
                    self.expect(&Token::RBracket)?;
                    self.emit_op(Op::GetElem);
                }
                _ => break,
            }
        }

        // Arguments
        if self.eat(&Token::LParen)? {
            match self.parse_arguments_maybe_spread()? {
                Some(argc) => {
                    self.expect(&Token::RParen)?;
                    self.emit_op(Op::CallNew);
                    self.emit_u16(argc);
                }
                None => {
                    // Spread in new: emit CallNewSpread
                    self.expect(&Token::RParen)?;
                    self.emit_op(Op::CallNewSpread);
                }
            }
        } else {
            self.emit_op(Op::CallNew);
            self.emit_u16(0);
        }
        Ok(())
    }

    /// Parse `super(...)` call or `super.prop` / `super[expr]` access.
    fn parse_super_expression(&mut self) -> Result<(), ParseError> {
        self.advance()?; // skip 'super'

        if self.check(&Token::LParen) {
            // super() is only valid in derived class constructors.
            if !self.in_class_ctor {
                return Err(self.error("'super()' is only valid in a class constructor"));
            }
            if !self.in_derived_ctor {
                return Err(
                    self.error("'super()' is only valid in a constructor of a derived class")
                );
            }
            // super(...args) - constructor call
            self.advance()?; // skip '('
            match self.parse_arguments_maybe_spread()? {
                Some(argc) => {
                    self.expect(&Token::RParen)?;
                    self.emit_op(Op::SuperCall);
                    self.emit_u16(argc);
                }
                None => {
                    self.expect(&Token::RParen)?;
                    self.emit_op(Op::SuperCallSpread);
                }
            }
        } else if self.eat(&Token::Dot)? {
            // super.prop is only valid in class methods.
            if !self.in_class_method {
                return Err(self.error("'super' property access is only valid in class methods"));
            }
            let name = self.expect_identifier()?;
            let atom = self.add_string_constant(&name);
            self.emit_op(Op::SuperGet);
            self.emit_u32(atom);
        } else if self.eat(&Token::LBracket)? {
            // super[expr] is only valid in class methods.
            if !self.in_class_method {
                return Err(self.error("'super' property access is only valid in class methods"));
            }
            self.parse_expression()?;
            self.expect(&Token::RBracket)?;
            self.emit_op(Op::SuperGetComputed);
        } else {
            return Err(self.error("'super' keyword must be followed by '(' or '.'"));
        }
        Ok(())
    }

    // -- Variable resolution --

    /// Pre-scan remaining tokens to find `var X` declarations and hoist them
    /// as locals. Uses a fresh lexer from the current position.
    ///
    /// Scans until EOF at script level, or until balanced `}` at function
    /// body level (controlled by `stop_on_close_brace`).
    fn hoist_var_declarations(&mut self) {
        // Save the current lexer state so we can scan ahead without
        // affecting the real parser state.
        let saved_lex = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;

        // Scan tokens using a temporary lexer run from the saved position.
        // We iterate tokens from `self.lexer` and collect var names.
        let mut names: Vec<String> = Vec::new();
        // Treat the current token as the first one to consider.
        let mut cur = self.current.clone();
        let mut brace_depth = 0i32;

        // Track whether we are inside any nested function/method/class body,
        // because `var` inside a nested function belongs to that function's
        // scope, not ours.
        let mut function_depth: i32 = 0;

        loop {
            match &cur {
                Token::Eof => break,
                Token::LBrace => brace_depth += 1,
                Token::RBrace => {
                    brace_depth -= 1;
                    if brace_depth < 0 {
                        break;
                    }
                }
                Token::Function => {
                    // Skip the entire function body; the nested function's
                    // own hoist pass handles its `var` declarations.
                    function_depth += 1;
                }
                Token::Var if function_depth == 0 => {
                    // Parse identifier names following `var`
                    if let Ok(next) = self.lexer.next_token() {
                        cur = next;
                        #[allow(clippy::while_let_loop)]
                        loop {
                            if let Token::Ident(ref n) = cur {
                                names.push(n.clone());
                            } else {
                                break;
                            }
                            // Skip past this declarator's initializer until
                            // we see a top-level comma (next declarator),
                            // top-level semicolon (end of statement), or a
                            // top-level closing bracket (caller-provided
                            // boundary, e.g. `)` in a for-init). Semicolons
                            // and braces nested inside a function expression
                            // initializer must NOT terminate the scan.
                            let mut depth = 0i32;
                            loop {
                                match self.lexer.next_token() {
                                    Ok(Token::Comma) if depth == 0 => break,
                                    Ok(Token::Semicolon) if depth == 0 => {
                                        cur = Token::Semicolon;
                                        break;
                                    }
                                    Ok(Token::Eof) | Err(_) => {
                                        cur = Token::Semicolon;
                                        break;
                                    }
                                    Ok(Token::LParen) | Ok(Token::LBrace) | Ok(Token::LBracket) => {
                                        depth += 1;
                                    }
                                    Ok(Token::RParen) | Ok(Token::RBrace) | Ok(Token::RBracket) => {
                                        if depth == 0 {
                                            cur = Token::Semicolon;
                                            break;
                                        }
                                        depth -= 1;
                                    }
                                    _ => {}
                                }
                            }
                            if cur == Token::Semicolon {
                                break;
                            }
                            // Read next identifier after comma
                            match self.lexer.next_token() {
                                Ok(n) => cur = n,
                                Err(_) => break,
                            }
                        }
                        continue;
                    }
                    break;
                }
                _ => {}
            }

            match self.lexer.next_token() {
                Ok(n) => {
                    // Track closing braces for function bodies
                    if function_depth > 0 && matches!(n, Token::RBrace) && brace_depth > 0 {
                        // This closes a nested scope; decrement function_depth
                        // only when brace_depth returns to the level where
                        // the function started. Simplified: decrement when
                        // we hit RBrace inside a function.
                        function_depth -= 1;
                    }
                    cur = n;
                }
                Err(_) => break,
            }
        }

        // Restore lexer state
        self.lexer.restore_pos(saved_lex);
        self.current = saved_current;
        self.previous = saved_previous;
        self.had_newline = saved_had_newline;

        // At function scope, hoisted vars become locals. At script (top)
        // scope, they live on the globals object instead, so we initialize
        // them to undefined immediately so that pre-declaration reads do
        // not raise a ReferenceError.
        if self.function_depth == 0 {
            for name in names {
                let atom = self.add_string_constant(&name);
                self.emit_op(Op::LoadUndefined);
                self.emit_op(Op::SetGlobal);
                self.emit_u32(atom);
                self.emit_op(Op::Pop);
            }
        } else {
            for name in names {
                self.declare_local(&name);
            }
        }
    }

    // -- Destructuring assignment --

    /// Check if the current `[` starts a destructuring assignment rather than
    /// an array literal. Uses a bracket-balanced scan to see if `] =` follows.
    fn is_destructuring_assignment_lhs(&mut self) -> bool {
        let saved_pos = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;

        let mut depth: u32 = 0;
        let mut found = false;

        if self.advance().is_ok() {
            depth = 1; // inside [
        }
        while depth > 0 {
            match &self.current {
                Token::LBracket | Token::LBrace | Token::LParen => depth += 1,
                Token::RBracket | Token::RBrace | Token::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        // Just consumed ']'
                        if self.advance().is_ok() && self.current == Token::Eq {
                            found = true;
                        }
                        break;
                    }
                }
                Token::Eof => break,
                _ => {}
            }
            if self.advance().is_err() {
                break;
            }
        }

        self.lexer.restore_pos(saved_pos);
        self.current = saved_current;
        self.previous = saved_previous;
        self.had_newline = saved_had_newline;
        found
    }

    /// Check if the current `{` starts an object destructuring assignment.
    /// Uses a bracket-balanced scan to see if `} =` follows.
    fn is_object_destructuring_assignment_lhs(&mut self) -> bool {
        let saved_pos = self.lexer.save_pos();
        let saved_current = self.current.clone();
        let saved_previous = self.previous.clone();
        let saved_had_newline = self.had_newline;

        let mut depth: u32 = 0;
        let mut found = false;

        if self.advance().is_ok() {
            depth = 1; // inside {
        }
        while depth > 0 {
            match &self.current {
                Token::LBracket | Token::LBrace | Token::LParen => depth += 1,
                Token::RBracket | Token::RBrace | Token::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        if self.advance().is_ok() && self.current == Token::Eq {
                            found = true;
                        }
                        break;
                    }
                }
                Token::Eof => break,
                _ => {}
            }
            if self.advance().is_err() {
                break;
            }
        }

        self.lexer.restore_pos(saved_pos);
        self.current = saved_current;
        self.previous = saved_previous;
        self.had_newline = saved_had_newline;
        found
    }

    /// Parse an array destructuring assignment: `[a, b, ...rest] = expr`.
    /// The value of the entire expression is the RHS value.
    fn parse_array_destructuring_assignment(&mut self) -> Result<(), ParseError> {
        let pattern = self.parse_array_assign_pattern()?;
        self.expect(&Token::Eq)?;
        self.parse_assignment_expr()?;

        // Store RHS in a temp, destructure, then leave RHS on stack
        let rhs_slot = self.declare_anonymous_local();
        self.emit_op(Op::Dup);
        self.emit_op(Op::SetLocal);
        self.emit_u16(rhs_slot);
        self.emit_op(Op::Pop);
        self.compile_assign_destructuring(&pattern, rhs_slot)?;
        Ok(())
    }

    /// Parse an object destructuring assignment: `{x, y} = expr`.
    /// Called when we know the `{` starts a destructuring assignment (e.g.,
    /// inside `({x, y} = expr)` after the parser detected the pattern).
    fn parse_object_destructuring_assignment(&mut self) -> Result<(), ParseError> {
        let pattern = self.parse_object_assign_pattern()?;
        self.expect(&Token::Eq)?;
        self.parse_assignment_expr()?;

        let rhs_slot = self.declare_anonymous_local();
        self.emit_op(Op::Dup);
        self.emit_op(Op::SetLocal);
        self.emit_u16(rhs_slot);
        self.emit_op(Op::Pop);
        self.compile_assign_destructuring(&pattern, rhs_slot)?;
        Ok(())
    }

    /// Parse array pattern for assignment (targets are assignment targets, not declarations).
    /// Unlike declaration patterns, assignment targets may also be member
    /// expressions such as `x.y` or `x[0]`.
    fn parse_array_assign_pattern(&mut self) -> Result<BindingPattern, ParseError> {
        self.expect(&Token::LBracket)?;
        let mut elements: Vec<ArrayPatternElement> = Vec::new();
        let mut rest: Option<Box<BindingTarget>> = None;

        while !self.check(&Token::RBracket) {
            if self.eat(&Token::Comma)? {
                elements.push(ArrayPatternElement::Hole);
                continue;
            }
            if self.eat(&Token::DotDotDot)? {
                let target = self.parse_assign_target()?;
                rest = Some(Box::new(target));
                break;
            }
            let target = self.parse_assign_target()?;
            let default = if self.eat(&Token::Eq)? {
                self.parse_default_bytecode()?
            } else {
                None
            };
            elements.push(ArrayPatternElement::Element { target, default });

            if !self.eat(&Token::Comma)? {
                break;
            }
        }
        self.expect(&Token::RBracket)?;
        Ok(BindingPattern::Array { elements, rest })
    }

    /// Parse object pattern for assignment (targets are assignment targets).
    fn parse_object_assign_pattern(&mut self) -> Result<BindingPattern, ParseError> {
        self.expect(&Token::LBrace)?;
        let mut properties: Vec<ObjectPatternProperty> = Vec::new();
        let mut rest: Option<String> = None;

        while !self.check(&Token::RBrace) {
            if self.eat(&Token::DotDotDot)? {
                let name = self.expect_identifier()?;
                rest = Some(name);
                break;
            }
            let mut key_is_escaped_reserved = false;
            let (key, computed_key_bytecode) = if self.eat(&Token::LBracket)? {
                let bc_start = self.bytecode.len();
                self.parse_assignment_expr()?;
                let computed_bc = self.bytecode[bc_start..].to_vec();
                self.bytecode.truncate(bc_start);
                self.expect(&Token::RBracket)?;
                ("__computed__".to_owned(), Some(computed_bc))
            } else {
                let (k, escaped) = self.parse_destructuring_property_key()?;
                key_is_escaped_reserved = escaped;
                (k, None)
            };

            let target = if self.eat(&Token::Colon)? {
                self.parse_assign_target()?
            } else {
                if is_reserved_word(&key)
                    || (key_is_escaped_reserved
                        && self.strict_mode
                        && is_strict_mode_reserved_word(&key))
                {
                    return Err(self.error(&format!(
                        "'{key}' is a reserved word and cannot be used as an identifier"
                    )));
                }
                self.check_strict_binding_name(&key)?;
                self.check_strict_reserved_word(&key)?;
                self.check_contextual_binding_name(&key)?;
                BindingTarget::Ident(key.clone())
            };
            let default = if self.eat(&Token::Eq)? {
                self.parse_default_bytecode()?
            } else {
                None
            };
            properties.push(ObjectPatternProperty {
                key,
                target,
                default,
                computed_key_bytecode,
            });

            if !self.eat(&Token::Comma)? {
                break;
            }
        }
        self.expect(&Token::RBrace)?;
        Ok(BindingPattern::Object { properties, rest })
    }

    /// Parse an assignment target for destructuring assignment. Accepts
    /// identifiers, nested patterns, and member expressions (`x.y`, `x[0]`).
    fn parse_assign_target(&mut self) -> Result<BindingTarget, ParseError> {
        if self.check(&Token::LBracket) {
            // At the start of a target, `[` introduces a nested array
            // destructuring pattern (not a computed member expression).
            let pat = self.parse_array_assign_pattern()?;
            return Ok(BindingTarget::Pattern(Box::new(pat)));
        }
        if self.check(&Token::LBrace) {
            let pat = self.parse_object_assign_pattern()?;
            return Ok(BindingTarget::Pattern(Box::new(pat)));
        }

        // Try parsing as an identifier, possibly followed by member access.
        if let Token::Ident(name) = &self.current {
            let name = name.clone();
            self.advance()?;

            if !self.check(&Token::Dot) && !self.check(&Token::LBracket) {
                self.check_strict_binding_name(&name)?;
                return Ok(BindingTarget::Ident(name));
            }

            // Member expression chain (e.g. `x.y`, `x[0]`, `a.b.c`).
            // Emit all the bytecode, including the final GetProp/GetElem.
            // Then strip the last GetProp/GetElem from the captured bytecode
            // so that compile_assign_target can emit SetProp/SetElem instead.
            let bc_start = self.bytecode.len();
            if let Some(idx) = self.resolve_local(&name) {
                self.emit_op(Op::GetLocal);
                self.emit_u16(idx);
            } else if self.function_depth > 0 {
                if let Some(cv_idx) = self.resolve_closure_var(&name) {
                    self.emit_op(Op::GetVarRef);
                    self.emit_u16(cv_idx);
                } else {
                    let atom = self.add_string_constant(&name);
                    self.emit_op(Op::GetGlobal);
                    self.emit_u32(atom);
                }
            } else {
                let atom = self.add_string_constant(&name);
                self.emit_op(Op::GetGlobal);
                self.emit_u32(atom);
            }

            let mut last_is_elem = false;
            let mut last_prop_atom: u32 = 0;
            let mut bc_before_last_accessor = self.bytecode.len();

            loop {
                if self.eat(&Token::Dot)? {
                    bc_before_last_accessor = self.bytecode.len();
                    let prop = self.expect_identifier_or_keyword()?;
                    last_prop_atom = self.add_string_constant(&prop);
                    last_is_elem = false;
                    self.emit_op(Op::GetProp);
                    self.emit_u32(last_prop_atom);
                } else if self.eat(&Token::LBracket)? {
                    bc_before_last_accessor = self.bytecode.len();
                    self.parse_assignment_expr()?;
                    last_is_elem = true;
                    self.emit_op(Op::GetElem);
                    self.expect(&Token::RBracket)?;
                } else {
                    break;
                }
            }

            // Strip the last GetProp/GetElem. For named access, this is
            // `GetProp <u32>` (5 bytes). For elem access, this is `GetElem`
            // (1 byte), but the key expression bytecode is already in the
            // captured range and must remain.
            let object_bytecode = if last_is_elem {
                // Remove trailing GetElem (1 byte); keep key expression
                let end = self.bytecode.len() - 1; // skip GetElem byte
                self.bytecode[bc_start..end].to_vec()
            } else {
                // Remove trailing GetProp + u32 atom (5 bytes)
                self.bytecode[bc_start..bc_before_last_accessor].to_vec()
            };
            self.bytecode.truncate(bc_start);

            return Ok(BindingTarget::MemberExpr {
                object_bytecode,
                is_elem: last_is_elem,
                prop_atom: last_prop_atom,
            });
        }

        // Handle keywords-as-identifiers for non-strict mode
        let name = self.expect_identifier()?;
        self.check_strict_binding_name(&name)?;
        Ok(BindingTarget::Ident(name))
    }

    /// Emit destructuring assignment code. Unlike `compile_destructuring` which
    /// declares new locals, this assigns to existing variables.
    fn compile_assign_destructuring(
        &mut self,
        pattern: &BindingPattern,
        source_slot: u16,
    ) -> Result<(), ParseError> {
        match pattern {
            BindingPattern::Array { elements, rest } => {
                self.compile_array_destructure_iter(elements, rest.as_deref(), source_slot, true)?;
            }
            BindingPattern::Object { properties, rest } => {
                // RequireObjectCoercible: throw TypeError for null/undefined.
                self.emit_op(Op::GetLocal);
                self.emit_u16(source_slot);
                self.emit_op(Op::CheckObjectCoercible);
                for p in properties {
                    self.emit_op(Op::GetLocal);
                    self.emit_u16(source_slot);
                    if let Some(ref computed_bc) = p.computed_key_bytecode {
                        self.bytecode.extend_from_slice(computed_bc);
                        self.emit_op(Op::GetElem);
                    } else {
                        let key_idx = self.add_string_constant(&p.key);
                        self.emit_op(Op::GetProp);
                        self.emit_u32(key_idx);
                    }
                    if let BindingTarget::Ident(name) = &p.target {
                        self.emit_default_if_undefined_named(p.default.as_ref(), name);
                    } else {
                        self.emit_default_if_undefined(p.default.as_ref());
                    }
                    self.compile_assign_target(&p.target)?;
                }
                if let Some(rest_name) = rest {
                    self.emit_object_rest(source_slot, properties, rest_name, true)?;
                }
            }
        }
        Ok(())
    }

    /// Assign a value (on TOS) to an existing variable or nested pattern,
    /// for destructuring assignment (not declaration).
    fn compile_assign_target(&mut self, target: &BindingTarget) -> Result<(), ParseError> {
        match target {
            BindingTarget::Ident(name) => {
                if let Some(idx) = self.resolve_local(name) {
                    self.emit_op(Op::SetLocal);
                    self.emit_u16(idx);
                    self.emit_op(Op::Pop);
                } else if self.function_depth > 0 {
                    if let Some(cv_idx) = self.resolve_closure_var(name) {
                        self.emit_op(Op::SetVarRef);
                        self.emit_u16(cv_idx);
                        self.emit_op(Op::Pop);
                    } else {
                        self.emit_set_global(name);
                        self.emit_op(Op::Pop);
                    }
                } else {
                    self.emit_set_global(name);
                    self.emit_op(Op::Pop);
                }
                Ok(())
            }
            BindingTarget::Pattern(pat) => {
                let slot = self.declare_anonymous_local();
                self.emit_op(Op::SetLocal);
                self.emit_u16(slot);
                self.emit_op(Op::Pop);
                self.compile_assign_destructuring(pat, slot)
            }
            BindingTarget::MemberExpr {
                object_bytecode,
                is_elem,
                prop_atom,
            } => {
                // Value to assign is on TOS. Save it to a temp local, emit
                // the object (and key for elem access), push value, then
                // SetProp/SetElem.
                let tmp = self.declare_anonymous_local();
                self.emit_op(Op::SetLocal);
                self.emit_u16(tmp);
                self.emit_op(Op::Pop);

                // Emit the object evaluation bytecode. For named access this
                // leaves `... obj` on the stack. For element access it leaves
                // `... obj key`.
                self.bytecode.extend_from_slice(object_bytecode);

                // Push the saved value
                self.emit_op(Op::GetLocal);
                self.emit_u16(tmp);

                if *is_elem {
                    // Stack: ... obj key value
                    // SetElem pops value, key, obj; pushes value
                    self.emit_op(Op::SetElem);
                    self.emit_op(Op::Pop);
                } else {
                    // Stack: ... obj value
                    // SetProp pops value, obj; pushes value
                    self.emit_op(Op::SetProp);
                    self.emit_u32(*prop_atom);
                    self.emit_op(Op::Pop);
                }
                Ok(())
            }
        }
    }

    // -- Destructuring patterns --

    /// Parse an array destructuring pattern: `[a, , b = 1, ...rest]`.
    /// Assumes current token is `[`.
    fn parse_array_pattern(&mut self) -> Result<BindingPattern, ParseError> {
        self.expect(&Token::LBracket)?;
        let mut elements: Vec<ArrayPatternElement> = Vec::new();
        let mut rest: Option<Box<BindingTarget>> = None;

        while !self.check(&Token::RBracket) {
            if self.eat(&Token::Comma)? {
                // Elision/hole.
                elements.push(ArrayPatternElement::Hole);
                continue;
            }
            if self.eat(&Token::DotDotDot)? {
                let target = self.parse_binding_target()?;
                rest = Some(Box::new(target));
                break;
            }
            let target = self.parse_binding_target()?;
            let default = if self.eat(&Token::Eq)? {
                self.parse_default_bytecode()?
            } else {
                None
            };
            elements.push(ArrayPatternElement::Element { target, default });

            if !self.eat(&Token::Comma)? {
                break;
            }
        }
        self.expect(&Token::RBracket)?;
        Ok(BindingPattern::Array { elements, rest })
    }

    /// Parse an object destructuring pattern: `{x, y: alias, z = 1, ...rest}`.
    /// Assumes current token is `{`.
    /// Parse a property key in a destructuring pattern. Handles identifiers,
    /// strings, numbers, and contextual keywords (`get`, `set`, `of`, etc.).
    fn parse_destructuring_property_key(&mut self) -> Result<(String, bool), ParseError> {
        match &self.current {
            Token::EscapedReserved(s) => {
                let s = s.clone();
                self.advance()?;
                Ok((s, true))
            }
            Token::Ident(s) => {
                let s = s.clone();
                self.advance()?;
                Ok((s, false))
            }
            Token::String(s) => {
                let s = s.clone();
                self.advance()?;
                Ok((s, false))
            }
            Token::Number(n) | Token::LegacyOctal(n) => {
                let s = format!("{n}");
                self.advance()?;
                Ok((s, false))
            }
            Token::Get => {
                self.advance()?;
                Ok(("get".to_owned(), false))
            }
            Token::Set => {
                self.advance()?;
                Ok(("set".to_owned(), false))
            }
            Token::Of => {
                self.advance()?;
                Ok(("of".to_owned(), false))
            }
            Token::As => {
                self.advance()?;
                Ok(("as".to_owned(), false))
            }
            Token::From => {
                self.advance()?;
                Ok(("from".to_owned(), false))
            }
            Token::Async => {
                self.advance()?;
                Ok(("async".to_owned(), false))
            }
            tok if tok.is_keyword() => {
                let s = format!("{tok:?}").to_lowercase();
                self.advance()?;
                Ok((s, false))
            }
            _ => Err(self.error_expected("property name in destructuring pattern")),
        }
    }

    fn parse_object_pattern(&mut self) -> Result<BindingPattern, ParseError> {
        self.expect(&Token::LBrace)?;
        let mut properties: Vec<ObjectPatternProperty> = Vec::new();
        let mut rest: Option<String> = None;

        while !self.check(&Token::RBrace) {
            if self.eat(&Token::DotDotDot)? {
                let name = self.expect_identifier()?;
                rest = Some(name);
                break;
            }
            // Handle computed property keys: { [expr]: target }
            let mut key_is_escaped_reserved = false;
            let (key, computed_key_bytecode) = if self.eat(&Token::LBracket)? {
                let bc_start = self.bytecode.len();
                self.parse_assignment_expr()?;
                let computed_bc = self.bytecode[bc_start..].to_vec();
                self.bytecode.truncate(bc_start);
                self.expect(&Token::RBracket)?;
                ("__computed__".to_owned(), Some(computed_bc))
            } else {
                let k = match &self.current {
                    Token::EscapedReserved(s) => {
                        key_is_escaped_reserved = true;
                        let s = s.clone();
                        self.advance()?;
                        s
                    }
                    Token::Ident(s) => {
                        let s = s.clone();
                        self.advance()?;
                        s
                    }
                    Token::String(s) => {
                        let s = s.clone();
                        self.advance()?;
                        s
                    }
                    Token::Number(n) | Token::LegacyOctal(n) => {
                        let s = format!("{n}");
                        self.advance()?;
                        s
                    }
                    // Contextual keywords valid as property names
                    Token::Get => {
                        self.advance()?;
                        "get".to_owned()
                    }
                    Token::Set => {
                        self.advance()?;
                        "set".to_owned()
                    }
                    Token::Of => {
                        self.advance()?;
                        "of".to_owned()
                    }
                    Token::As => {
                        self.advance()?;
                        "as".to_owned()
                    }
                    Token::From => {
                        self.advance()?;
                        "from".to_owned()
                    }
                    Token::Async => {
                        self.advance()?;
                        "async".to_owned()
                    }
                    tok if tok.is_keyword() => {
                        let s = format!("{tok:?}").to_lowercase();
                        self.advance()?;
                        s
                    }
                    _ => return Err(self.error_expected("property name in destructuring pattern")),
                };
                (k, None)
            };

            let target = if self.eat(&Token::Colon)? {
                self.parse_binding_target()?
            } else {
                // Shorthand {x} equivalent to {x: x} — the key must be a valid
                // BindingIdentifier, so reserved words are not allowed (whether
                // escaped like `bre\u0061k` or un-escaped keyword tokens like
                // `default`).
                if is_reserved_word(&key)
                    || (key_is_escaped_reserved
                        && self.strict_mode
                        && is_strict_mode_reserved_word(&key))
                {
                    return Err(self.error(&format!(
                        "'{key}' is a reserved word and cannot be used as an identifier"
                    )));
                }
                BindingTarget::Ident(key.clone())
            };
            let default = if self.eat(&Token::Eq)? {
                self.parse_default_bytecode()?
            } else {
                None
            };
            properties.push(ObjectPatternProperty {
                key,
                target,
                default,
                computed_key_bytecode,
            });

            if !self.eat(&Token::Comma)? {
                break;
            }
        }
        self.expect(&Token::RBrace)?;
        Ok(BindingPattern::Object { properties, rest })
    }

    /// Parse a nested binding target: either an identifier or a nested pattern.
    fn parse_binding_target(&mut self) -> Result<BindingTarget, ParseError> {
        if self.check(&Token::LBracket) {
            let pat = self.parse_array_pattern()?;
            Ok(BindingTarget::Pattern(Box::new(pat)))
        } else if self.check(&Token::LBrace) {
            let pat = self.parse_object_pattern()?;
            Ok(BindingTarget::Pattern(Box::new(pat)))
        } else {
            let name = self.expect_identifier()?;
            self.check_strict_binding_name(&name)?;
            Ok(BindingTarget::Ident(name))
        }
    }

    /// Emit destructuring code. The RHS value has been stored into local
    /// slot `source_slot`. After this call, the assigned local variables
    /// contain the destructured values.
    fn compile_destructuring(
        &mut self,
        pattern: &BindingPattern,
        source_slot: u16,
    ) -> Result<(), ParseError> {
        match pattern {
            BindingPattern::Array { elements, rest } => {
                self.compile_array_destructure_iter(elements, rest.as_deref(), source_slot, false)?;
            }
            BindingPattern::Object { properties, rest } => {
                // RequireObjectCoercible: throw TypeError if the source value
                // is null or undefined (ES spec 7.2.1).
                self.emit_op(Op::GetLocal);
                self.emit_u16(source_slot);
                self.emit_op(Op::CheckObjectCoercible);
                for p in properties {
                    self.emit_op(Op::GetLocal);
                    self.emit_u16(source_slot);
                    if let Some(ref computed_bc) = p.computed_key_bytecode {
                        // Computed key: emit the expression, then GetElem
                        self.bytecode.extend_from_slice(computed_bc);
                        self.emit_op(Op::GetElem);
                    } else {
                        let key_idx = self.add_string_constant(&p.key);
                        self.emit_op(Op::GetProp);
                        self.emit_u32(key_idx);
                    }
                    if let BindingTarget::Ident(name) = &p.target {
                        self.emit_default_if_undefined_named(p.default.as_ref(), name);
                    } else {
                        self.emit_default_if_undefined(p.default.as_ref());
                    }
                    self.compile_target_assign(&p.target)?;
                }
                if let Some(rest_name) = rest {
                    self.emit_object_rest(source_slot, properties, rest_name, false)?;
                }
            }
        }
        Ok(())
    }

    /// Parse a default expression and capture its bytecode together with
    /// any constants and nested functions it references. Returns `Some` with
    /// the captured `DefaultBytecode`.
    fn parse_default_bytecode(&mut self) -> Result<Option<DefaultBytecode>, ParseError> {
        let bc_start = self.bytecode.len();
        let func_start = self.functions.len();
        self.parse_assignment_expr()?;
        let code = self.bytecode[bc_start..].to_vec();
        self.bytecode.truncate(bc_start);
        // Keep constants in the pool — don't truncate them. The bytecodes
        // use absolute indices into the current constant pool and since
        // `emit_default_if_undefined` re-emits within the same function
        // scope in the common case, the indices remain valid. For cross-
        // scope emission (e.g. class field init), the field_init_bytecode
        // path already handles constant relocation separately.
        //
        // Captured functions DO need to be removed since their indices
        // may shift when other functions are added between capture and emit.
        let functions = self.functions[func_start..].to_vec();
        self.functions.truncate(func_start);
        Ok(Some(DefaultBytecode {
            code,
            functions,
            func_start,
        }))
    }

    /// After a value is pushed onto the stack, if a default-expression was
    /// provided, replace undefined with the default.
    /// If the last parsed expression created a new anonymous function at the
    /// top level (i.e. the bytecode ends with `MakeClosure`), set its name.
    /// This implements ES2015 function name inference for
    /// `var f = function() {}`, `let f = () => {}`, etc.
    fn try_set_function_name(
        &mut self,
        name: &str,
        func_count_before: usize,
        bc_pos_before: usize,
    ) {
        // Only set the name if a new function was added and the bytecode ends
        // with `MakeClosure <u32>` (5 bytes: 1 op + 4 idx).
        //
        // Per ES2015+, `IsAnonymousFunctionDefinition` only holds when the
        // expression is *directly* a function/arrow/class expression — NOT when
        // wrapped in a comma, conditional, or other compound expression. We
        // enforce this by verifying the emitted expression is exactly 5 bytes
        // (a single `MakeClosure` instruction) or, for anonymous class
        // expressions, scanning for `ClassCreate`.
        if self.functions.len() > func_count_before && self.bytecode.len() >= 5 {
            let bc_len = self.bytecode.len();
            let expr_size = bc_len - bc_pos_before;
            let op_pos = bc_len - 5;
            if self.bytecode[op_pos] == Op::MakeClosure as u8 && expr_size == 5 {
                let func_idx = u32::from_le_bytes([
                    self.bytecode[op_pos + 1],
                    self.bytecode[op_pos + 2],
                    self.bytecode[op_pos + 3],
                    self.bytecode[op_pos + 4],
                ]) as usize;
                if func_idx < self.functions.len() && self.functions[func_idx].name.is_empty() {
                    self.functions[func_idx].name = name.to_string();
                }
                return;
            }
        }
        // For anonymous class expressions: scan backwards through the
        // bytecode emitted for the class to find `ClassCreate <u32>` and
        // set the constructor function's name. Only do this if the expression
        // starts right at bc_pos_before.
        if self.functions.len() > func_count_before {
            self.try_set_class_name(name, func_count_before, bc_pos_before);
        }
    }

    /// Scan backward through recently emitted bytecode to find a `ClassCreate`
    /// opcode and set the constructor function's name for anonymous classes.
    fn try_set_class_name(&mut self, name: &str, func_count_before: usize, bc_pos_before: usize) {
        let bc = &self.bytecode;
        if bc.len() < 5 {
            return;
        }
        // Search backwards for ClassCreate opcode, but only within the
        // expression that was just emitted (from bc_pos_before onwards).
        let search_start = bc_pos_before;
        for pos in (search_start..bc.len().saturating_sub(4)).rev() {
            if bc[pos] == Op::ClassCreate as u8 {
                let func_idx =
                    u32::from_le_bytes([bc[pos + 1], bc[pos + 2], bc[pos + 3], bc[pos + 4]])
                        as usize;
                if func_idx >= func_count_before
                    && func_idx < self.functions.len()
                    && self.functions[func_idx].name.is_empty()
                {
                    self.functions[func_idx].name = name.to_string();
                }
                return;
            }
        }
    }

    fn emit_default_if_undefined_named(&mut self, default: Option<&DefaultBytecode>, name: &str) {
        let Some(default) = default else { return };
        let func_count_before = self.functions.len();
        self.emit_default_inner(default);
        // For IsAnonymousFunctionDefinition, we need the size of the
        // original default expression (stored in default.code), not including
        // the jump-if-not-undefined wrapping.
        let default_code_len = default.code.len();
        // The default inner emits a JumpIfNotNullish + code + jump_target.
        // The actual expression bytecode is `default.code.len()` bytes.
        // We pass a synthetic bc_pos so that `expr_size == 5` holds only when
        // the captured default expression was exactly a MakeClosure.
        let synthetic_bc_pos = self.bytecode.len() - default_code_len;
        self.try_set_function_name(name, func_count_before, synthetic_bc_pos);
    }

    fn emit_default_if_undefined(&mut self, default: Option<&DefaultBytecode>) {
        let Some(default) = default else { return };
        self.emit_default_inner(default);
    }

    fn emit_default_inner(&mut self, default: &DefaultBytecode) {
        // Stack: value
        // if value === undefined, pop and push default, else keep value.
        // Implement with: Dup, LoadUndefined, StrictEq, JumpIfFalse skip,
        //                 Pop, <default>, :skip
        self.emit_op(Op::Dup);
        self.emit_op(Op::LoadUndefined);
        self.emit_op(Op::StrictEq);
        let skip_label = self.emit_label();
        self.emit_op(Op::JumpIfFalse);
        self.emit_jump_placeholder(skip_label);
        self.emit_op(Op::Pop);
        // Re-emit the default bytecodes. Constants are kept in the enclosing
        // pool so their indices are already correct — no constant relocation.
        // Only functions need relocation since their indices may have shifted.
        let func_new_start = self.functions.len();
        self.functions.extend(default.functions.iter().cloned());
        let func_delta = func_new_start.wrapping_sub(default.func_start);
        if func_delta != 0 {
            let adjusted = adjust_bytecode(&default.code, 0, func_delta);
            self.bytecode.extend_from_slice(&adjusted);
        } else {
            self.bytecode.extend_from_slice(&default.code);
        }
        self.patch_label(skip_label);
    }

    /// Assign the value currently on top of the stack to a binding target.
    /// The value is consumed.
    fn compile_target_assign(&mut self, target: &BindingTarget) -> Result<(), ParseError> {
        match target {
            BindingTarget::Ident(name) => {
                let idx = self.declare_local(name);
                self.emit_op(Op::SetLocal);
                self.emit_u16(idx);
                self.emit_op(Op::Pop);
                Ok(())
            }
            BindingTarget::Pattern(pat) => {
                // Stash the value into a fresh temp, recurse.
                let slot = self.declare_anonymous_local();
                self.emit_op(Op::SetLocal);
                self.emit_u16(slot);
                self.emit_op(Op::Pop);
                self.compile_destructuring(pat, slot)
            }
            BindingTarget::MemberExpr { .. } => {
                // MemberExpr should not appear in declaration patterns;
                // delegate to compile_assign_target which handles it.
                self.compile_assign_target(target)
            }
        }
    }

    /// Emit iterator-based array destructuring.
    ///
    /// Per the spec, array destructuring uses the iterator protocol
    /// (`Symbol.iterator` / `.next()`) rather than numeric indexing.
    /// This handles both declaration (`compile_destructuring`) and
    /// assignment (`compile_assign_destructuring`) forms.
    fn compile_array_destructure_iter(
        &mut self,
        elements: &[ArrayPatternElement],
        rest: Option<&BindingTarget>,
        source_slot: u16,
        is_assignment: bool,
    ) -> Result<(), ParseError> {
        // 1. Get the iterator: iter = GetIterator(source)
        self.emit_op(Op::GetLocal);
        self.emit_u16(source_slot);
        self.emit_op(Op::GetIterator);
        let iter_slot = self.declare_anonymous_local();
        self.emit_op(Op::SetLocal);
        self.emit_u16(iter_slot);
        self.emit_op(Op::Pop);

        // 2. Track done state: done = false
        let done_slot = self.declare_anonymous_local();
        self.emit_op(Op::LoadFalse);
        self.emit_op(Op::SetLocal);
        self.emit_u16(done_slot);
        self.emit_op(Op::Pop);

        // Temp slot for iterator results
        let result_slot = self.declare_anonymous_local();

        // 3. For each element, advance the iterator
        for elem in elements {
            match elem {
                ArrayPatternElement::Hole => {
                    // Elision: advance iterator if not done
                    self.emit_iter_advance_if_not_done(iter_slot, done_slot, result_slot);
                }
                ArrayPatternElement::Element { target, default } => {
                    // Advance iterator, get value (or undefined if done)
                    self.emit_iter_advance_if_not_done(iter_slot, done_slot, result_slot);

                    // Extract value from result (or undefined if done)
                    // If done, push undefined; else push result.value
                    self.emit_op(Op::GetLocal);
                    self.emit_u16(done_slot);
                    let has_value_label = self.emit_label();
                    self.emit_op(Op::JumpIfFalse);
                    self.emit_jump_placeholder(has_value_label);
                    // done=true: push undefined
                    self.emit_op(Op::LoadUndefined);
                    let after_value_label = self.emit_label();
                    self.emit_op(Op::Jump);
                    self.emit_jump_placeholder(after_value_label);
                    // done=false: push result.value
                    self.patch_label(has_value_label);
                    self.emit_op(Op::GetLocal);
                    self.emit_u16(result_slot);
                    let value_idx = self.add_string_constant("value");
                    self.emit_op(Op::GetProp);
                    self.emit_u32(value_idx);
                    self.patch_label(after_value_label);

                    // Apply default if value is undefined, with function
                    // name inference when target is an identifier
                    if let BindingTarget::Ident(name) = target {
                        self.emit_default_if_undefined_named(default.as_ref(), name);
                    } else {
                        self.emit_default_if_undefined(default.as_ref());
                    }

                    // Assign to target
                    if is_assignment {
                        self.compile_assign_target(target)?;
                    } else {
                        self.compile_target_assign(target)?;
                    }
                }
            }
        }

        // 4. Handle rest element
        if let Some(rest_target) = rest {
            // Collect remaining iterator values into an array
            self.emit_rest_from_iterator(iter_slot, done_slot)?;
            if is_assignment {
                self.compile_assign_target(rest_target)?;
            } else {
                self.compile_target_assign(rest_target)?;
            }
        } else {
            // No rest: close the iterator if not done
            self.emit_iter_close_if_not_done(iter_slot, done_slot);
        }

        Ok(())
    }

    /// Emit code to advance the iterator one step, updating done_slot.
    /// Stores the result in result_slot.
    fn emit_iter_advance_if_not_done(&mut self, iter_slot: u16, done_slot: u16, result_slot: u16) {
        // if (done) skip
        self.emit_op(Op::GetLocal);
        self.emit_u16(done_slot);
        let skip_label = self.emit_label();
        self.emit_op(Op::JumpIfTrue);
        self.emit_jump_placeholder(skip_label);

        // result = iter.next()
        self.emit_op(Op::GetLocal);
        self.emit_u16(iter_slot);
        self.emit_op(Op::IteratorNext);
        self.emit_op(Op::SetLocal);
        self.emit_u16(result_slot);
        self.emit_op(Op::Pop);

        // done = result.done
        self.emit_op(Op::GetLocal);
        self.emit_u16(result_slot);
        let done_idx = self.add_string_constant("done");
        self.emit_op(Op::GetProp);
        self.emit_u32(done_idx);
        self.emit_op(Op::SetLocal);
        self.emit_u16(done_slot);
        self.emit_op(Op::Pop);

        self.patch_label(skip_label);
    }

    /// Emit code to collect remaining iterator values into a new array.
    /// Leaves the array on the stack.
    fn emit_rest_from_iterator(
        &mut self,
        iter_slot: u16,
        done_slot: u16,
    ) -> Result<(), ParseError> {
        let arr_slot = self.declare_anonymous_local();
        let idx_slot = self.declare_anonymous_local();

        // arr = []
        self.emit_op(Op::NewArray);
        self.emit_u16(0);
        self.emit_op(Op::SetLocal);
        self.emit_u16(arr_slot);
        self.emit_op(Op::Pop);

        // idx = 0
        self.emit_number(0.0);
        self.emit_op(Op::SetLocal);
        self.emit_u16(idx_slot);
        self.emit_op(Op::Pop);

        // loop:
        let loop_start = self.bytecode.len();

        // if done, break
        self.emit_op(Op::GetLocal);
        self.emit_u16(done_slot);
        let exit_label = self.emit_label();
        self.emit_op(Op::JumpIfTrue);
        self.emit_jump_placeholder(exit_label);

        // result = iter.next()
        let result_slot = self.declare_anonymous_local();
        self.emit_op(Op::GetLocal);
        self.emit_u16(iter_slot);
        self.emit_op(Op::IteratorNext);
        self.emit_op(Op::SetLocal);
        self.emit_u16(result_slot);
        self.emit_op(Op::Pop);

        // done = result.done
        self.emit_op(Op::GetLocal);
        self.emit_u16(result_slot);
        let done_idx = self.add_string_constant("done");
        self.emit_op(Op::GetProp);
        self.emit_u32(done_idx);
        self.emit_op(Op::SetLocal);
        self.emit_u16(done_slot);
        self.emit_op(Op::Pop);

        // if done, break
        self.emit_op(Op::GetLocal);
        self.emit_u16(done_slot);
        let exit_label2 = self.emit_label();
        self.emit_op(Op::JumpIfTrue);
        self.emit_jump_placeholder(exit_label2);

        // arr[idx] = result.value
        self.emit_op(Op::GetLocal);
        self.emit_u16(arr_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(idx_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(result_slot);
        let value_idx = self.add_string_constant("value");
        self.emit_op(Op::GetProp);
        self.emit_u32(value_idx);
        self.emit_op(Op::SetElem);
        self.emit_op(Op::Pop);

        // idx++
        self.emit_op(Op::GetLocal);
        self.emit_u16(idx_slot);
        self.emit_op(Op::Inc);
        self.emit_op(Op::SetLocal);
        self.emit_u16(idx_slot);
        self.emit_op(Op::Pop);

        // jump to loop_start
        self.emit_op(Op::Jump);
        #[allow(clippy::cast_possible_truncation)]
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.patch_label(exit_label);
        self.patch_label(exit_label2);

        // Leave the array on the stack
        self.emit_op(Op::GetLocal);
        self.emit_u16(arr_slot);
        Ok(())
    }

    /// Emit code to close the iterator if it is not done (call `.return()`).
    fn emit_iter_close_if_not_done(&mut self, iter_slot: u16, done_slot: u16) {
        // if done, skip
        self.emit_op(Op::GetLocal);
        self.emit_u16(done_slot);
        let skip_label = self.emit_label();
        self.emit_op(Op::JumpIfTrue);
        self.emit_jump_placeholder(skip_label);

        // Call iter.return() as a method call using CallMethod.
        // Stack layout for CallMethod(0): [receiver, function]
        // First get the return method
        self.emit_op(Op::GetLocal);
        self.emit_u16(iter_slot);
        let return_idx = self.add_string_constant("return");
        self.emit_op(Op::GetProp);
        self.emit_u32(return_idx);
        // Check if return method exists (is not undefined/null)
        self.emit_op(Op::Dup);
        self.emit_op(Op::LoadUndefined);
        self.emit_op(Op::StrictEq);
        let no_return_label = self.emit_label();
        self.emit_op(Op::JumpIfTrue);
        self.emit_jump_placeholder(no_return_label);
        // Stack: [return_fn] — set up for CallMethod: need [receiver, fn]
        self.emit_op(Op::GetLocal);
        self.emit_u16(iter_slot);
        self.emit_op(Op::Swap);
        self.emit_op(Op::CallMethod);
        self.emit_u16(0); // 0 args
        // Spec §7.4.6 IteratorClose step 9: throw TypeError if the
        // return value is not an object. The op pops the result.
        self.emit_op(Op::IteratorCloseValidate);
        let done_label = self.emit_label();
        self.emit_op(Op::Jump);
        self.emit_jump_placeholder(done_label);
        // No return method: just pop the undefined
        self.patch_label(no_return_label);
        self.emit_op(Op::SilentPop);
        self.patch_label(done_label);

        self.patch_label(skip_label);
    }

    /// Emit IteratorClose for a for-of break: call `iter.return()` if it
    /// exists. This is called when `break` exits a for-of loop, to close
    /// the iterator per ES2024 14.7.5.13 step 4.b.
    fn emit_iterator_close_for_break(&mut self, iter_slot: u16) {
        // Get iter.return
        self.emit_op(Op::GetLocal);
        self.emit_u16(iter_slot);
        let return_idx = self.add_string_constant("return");
        self.emit_op(Op::GetProp);
        self.emit_u32(return_idx);
        // Check if return method exists (is not undefined/null)
        self.emit_op(Op::Dup);
        self.emit_op(Op::LoadUndefined);
        self.emit_op(Op::StrictEq);
        let no_return_label = self.emit_label();
        self.emit_op(Op::JumpIfTrue);
        self.emit_jump_placeholder(no_return_label);
        // Also check for null
        self.emit_op(Op::Dup);
        self.emit_op(Op::LoadNull);
        self.emit_op(Op::StrictEq);
        let null_label = self.emit_label();
        self.emit_op(Op::JumpIfTrue);
        self.emit_jump_placeholder(null_label);
        // Call iter.return() with receiver
        self.emit_op(Op::GetLocal);
        self.emit_u16(iter_slot);
        self.emit_op(Op::Swap);
        self.emit_op(Op::CallMethod);
        self.emit_u16(0);
        // Use SilentPop so iterator-close doesn't clobber the eval
        // completion value (last_pop) from the loop body.
        self.emit_op(Op::SilentPop);
        let done_label = self.emit_label();
        self.emit_op(Op::Jump);
        self.emit_jump_placeholder(done_label);
        // No return method: pop the duplicate
        self.patch_label(no_return_label);
        self.patch_label(null_label);
        self.emit_op(Op::SilentPop);
        self.patch_label(done_label);
    }

    /// Emit code that creates a rest object from `source`, excluding the
    /// keys listed in `excluded_props`. The resulting object is pushed onto
    /// the stack and then assigned to the local variable named `rest_name`.
    fn emit_object_rest(
        &mut self,
        source_slot: u16,
        excluded_props: &[ObjectPatternProperty],
        rest_name: &str,
        is_assignment: bool,
    ) -> Result<(), ParseError> {
        // Strategy: result = {}; keys = Object.keys(source);
        // for (i = 0; i < keys.length; i++) {
        //   k = keys[i];
        //   if (k !== "excl1" && k !== "excl2" && ...) result[k] = source[k];
        // }
        // rest_name = result;
        let result_slot = self.declare_anonymous_local();
        let keys_slot = self.declare_anonymous_local();
        let i_slot = self.declare_anonymous_local();
        let k_slot = self.declare_anonymous_local();

        // result = {}
        self.emit_op(Op::NewObject);
        self.emit_op(Op::SetLocal);
        self.emit_u16(result_slot);
        self.emit_op(Op::Pop);

        // keys = Object.keys(source)
        let object_const = self.add_string_constant("Object");
        self.emit_op(Op::GetGlobal);
        self.emit_u32(object_const);
        let keys_const = self.add_string_constant("keys");
        self.emit_op(Op::GetProp);
        self.emit_u32(keys_const);
        self.emit_op(Op::GetLocal);
        self.emit_u16(source_slot);
        self.emit_op(Op::Call);
        self.emit_u16(1);
        self.emit_op(Op::SetLocal);
        self.emit_u16(keys_slot);
        self.emit_op(Op::Pop);

        // i = 0
        self.emit_number(0.0);
        self.emit_op(Op::SetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::Pop);

        let loop_start = self.bytecode.len();
        // cond: i < keys.length
        self.emit_op(Op::GetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(keys_slot);
        let len_const = self.add_string_constant("length");
        self.emit_op(Op::GetProp);
        self.emit_u32(len_const);
        self.emit_op(Op::Lt);
        let exit_label = self.emit_label();
        self.emit_op(Op::JumpIfFalse);
        self.emit_jump_placeholder(exit_label);

        // k = keys[i]
        self.emit_op(Op::GetLocal);
        self.emit_u16(keys_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::GetElem);
        self.emit_op(Op::SetLocal);
        self.emit_u16(k_slot);
        self.emit_op(Op::Pop);

        // Check if k is in the excluded list. For each excluded key, emit:
        // k !== "key" && ...
        // If any match, skip the copy.
        let skip_copy_label = self.emit_label();
        for prop in excluded_props {
            self.emit_op(Op::GetLocal);
            self.emit_u16(k_slot);
            let key_const = self.add_string_constant(&prop.key);
            self.emit_op(Op::LoadConst);
            self.emit_u32(key_const);
            self.emit_op(Op::StrictEq);
            self.emit_op(Op::JumpIfTrue);
            self.emit_jump_placeholder(skip_copy_label);
        }

        // result[k] = source[k]
        self.emit_op(Op::GetLocal);
        self.emit_u16(result_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(k_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(source_slot);
        self.emit_op(Op::GetLocal);
        self.emit_u16(k_slot);
        self.emit_op(Op::GetElem);
        self.emit_op(Op::SetElem);
        self.emit_op(Op::Pop);

        self.patch_label(skip_copy_label);

        // i++
        self.emit_op(Op::GetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::Inc);
        self.emit_op(Op::SetLocal);
        self.emit_u16(i_slot);
        self.emit_op(Op::Pop);

        self.emit_op(Op::Jump);
        #[allow(clippy::cast_possible_truncation)]
        let offset = loop_start as i32 - self.bytecode.len() as i32 - 4;
        self.emit_i32(offset);

        self.patch_label(exit_label);

        // Assign result to rest target.
        self.emit_op(Op::GetLocal);
        self.emit_u16(result_slot);
        if is_assignment {
            // For destructuring assignment, use the same variable
            // resolution as regular assignments (handles globals, closure
            // vars, and locals correctly).
            self.compile_assign_target(&BindingTarget::Ident(rest_name.to_owned()))?;
        } else {
            // For destructuring declarations, declare a new local.
            let rest_idx = self.declare_local(rest_name);
            self.emit_op(Op::SetLocal);
            self.emit_u16(rest_idx);
            self.emit_op(Op::Pop);
        }
        Ok(())
    }

    fn declare_local(&mut self, name: &str) -> u16 {
        // Check if already declared
        for local in &self.locals {
            if local.name == name {
                return local.index;
            }
        }
        let idx = self.next_local;
        self.locals.push(LocalVar {
            name: name.to_owned(),
            index: idx,
        });
        self.next_local += 1;
        idx
    }

    /// Allocate a fresh anonymous local slot with a unique internal name.
    fn declare_anonymous_local(&mut self) -> u16 {
        let idx = self.next_local;
        self.locals.push(LocalVar {
            name: format!(".tmp{idx}"),
            index: idx,
        });
        self.next_local += 1;
        idx
    }

    /// Pop the parent scope snapshot pushed when entering a nested function
    /// and propagate captured_locals and transitive closure_vars back to the
    /// outer scope's state vectors.
    #[allow(clippy::ptr_arg)]
    fn pop_parent_scope(
        &mut self,
        outer_function_depth: u32,
        outer_captured_locals: &mut Vec<bool>,
        outer_closure_vars: &mut Vec<ClosureVarDesc>,
    ) {
        if outer_function_depth > 0
            && let Some(popped) = self.parent_scopes.pop()
        {
            for (i, &captured) in popped.captured_locals.iter().enumerate() {
                if captured && i < outer_captured_locals.len() {
                    outer_captured_locals[i] = true;
                }
            }
            for cv in popped.closure_vars {
                if !outer_closure_vars
                    .iter()
                    .any(|existing| existing.name == cv.name)
                {
                    outer_closure_vars.push(cv);
                }
            }
        }
    }

    fn resolve_local(&self, name: &str) -> Option<u16> {
        for local in self.locals.iter().rev() {
            if local.name == name {
                return Some(local.index);
            }
        }
        None
    }

    /// Get the name of a local variable by its slot index (reverse lookup).
    fn local_name_at(&self, idx: u16) -> Option<String> {
        self.locals
            .iter()
            .find(|l| l.index == idx)
            .map(|l| l.name.clone())
    }

    /// Try to resolve a variable name through parent scopes for closure capture.
    ///
    /// If the name is found in an enclosing function's locals (or closure_vars),
    /// this creates the necessary `ClosureVarDesc` entries in both the current
    /// function and any intermediate functions (transitive capture), marks the
    /// originating local as captured, and returns the closure_var index in the
    /// current function.
    fn resolve_closure_var(&mut self, name: &str) -> Option<u16> {
        if self.parent_scopes.is_empty() {
            return None;
        }

        // Check if already resolved as a closure var in the current function.
        for (i, cv) in self.current_closure_vars.iter().enumerate() {
            if cv.name == name {
                #[allow(clippy::cast_possible_truncation)]
                return Some(i as u16);
            }
        }

        // Search parent scopes from innermost to outermost.
        let depth = self.parent_scopes.len();
        let mut found_depth = None;
        let mut found_local_idx = 0u16;
        let mut found_in_closure_vars = false;
        let mut found_cv_idx = 0u16;

        for i in (0..depth).rev() {
            // Check the parent's locals.
            for local in self.parent_scopes[i].locals.iter().rev() {
                if local.name == name {
                    found_depth = Some(i);
                    found_local_idx = local.index;
                    found_in_closure_vars = false;
                    break;
                }
            }
            if found_depth.is_some() {
                break;
            }
            // Check the parent's own closure_vars (transitive capture).
            for (cv_i, cv) in self.parent_scopes[i].closure_vars.iter().enumerate() {
                if cv.name == name {
                    found_depth = Some(i);
                    #[allow(clippy::cast_possible_truncation)]
                    {
                        found_cv_idx = cv_i as u16;
                    }
                    found_in_closure_vars = true;
                    break;
                }
            }
            if found_depth.is_some() {
                break;
            }
        }

        let found_depth = found_depth?;

        // Mark the originating local as captured.
        if !found_in_closure_vars {
            let cap = &mut self.parent_scopes[found_depth].captured_locals;
            let idx = found_local_idx as usize;
            if idx >= cap.len() {
                cap.resize(idx + 1, false);
            }
            cap[idx] = true;
        }

        // Build the chain of ClosureVarDesc entries from the found scope
        // up to the current function. Each intermediate scope needs its own
        // closure_var entry for transitive capture.
        let immediate_parent = depth - 1;

        if found_depth == immediate_parent {
            // Direct capture from immediate parent.
            let cv = ClosureVarDesc {
                name: name.to_owned(),
                is_local: !found_in_closure_vars,
                parent_idx: if found_in_closure_vars {
                    found_cv_idx
                } else {
                    found_local_idx
                },
            };
            self.current_closure_vars.push(cv);
            #[allow(clippy::cast_possible_truncation)]
            Some((self.current_closure_vars.len() - 1) as u16)
        } else {
            // Transitive capture: must add closure_var entries to each
            // intermediate scope in the parent_scopes stack.
            let mut prev_is_local = !found_in_closure_vars;
            let mut prev_idx = if found_in_closure_vars {
                found_cv_idx
            } else {
                found_local_idx
            };

            for scope_i in (found_depth + 1)..depth {
                // Check if this intermediate scope already has it.
                let existing = self.parent_scopes[scope_i]
                    .closure_vars
                    .iter()
                    .position(|cv| cv.name == name);
                if let Some(pos) = existing {
                    #[allow(clippy::cast_possible_truncation)]
                    {
                        prev_idx = pos as u16;
                    }
                    prev_is_local = false;
                } else {
                    let cv = ClosureVarDesc {
                        name: name.to_owned(),
                        is_local: prev_is_local,
                        parent_idx: prev_idx,
                    };
                    self.parent_scopes[scope_i].closure_vars.push(cv);
                    #[allow(clippy::cast_possible_truncation)]
                    {
                        prev_idx = (self.parent_scopes[scope_i].closure_vars.len() - 1) as u16;
                    }
                    prev_is_local = false;
                }
            }

            // Finally add to the current function's closure vars.
            let cv = ClosureVarDesc {
                name: name.to_owned(),
                is_local: prev_is_local,
                parent_idx: prev_idx,
            };
            self.current_closure_vars.push(cv);
            #[allow(clippy::cast_possible_truncation)]
            Some((self.current_closure_vars.len() - 1) as u16)
        }
    }

    fn emit_load_name(&mut self, name: &str) -> Result<(), ParseError> {
        // Class field initializers may not reference `arguments` (ES2024 §15.7).
        if self.in_class_field_init && name == "arguments" {
            return Err(self.error("'arguments' is not allowed in class field initializers"));
        }
        // Class `static { ... }` blocks may not reference `arguments`
        // (ES2024 §15.7.1 — ContainsArguments early error).
        if self.in_static_init && name == "arguments" {
            return Err(
                self.error("'arguments' is not allowed in class static initialization blocks")
            );
        }
        if let Some(idx) = self.resolve_local(name) {
            if self.direct_with_depth > 0 {
                // A direct `with` in the *current* function wraps this
                // reference's lookup with an object-env that may shadow
                // the local. Inherited-with (from an outer function)
                // does NOT shadow our locals because our function env
                // is innermost at call time.
                let atom = self.add_string_constant(name);
                self.emit_op(Op::WithGetLocal);
                self.emit_u32(atom);
                self.emit_u16(idx);
            } else {
                self.emit_op(Op::GetLocal);
                self.emit_u16(idx);
            }
        } else if self.function_depth > 0 {
            if let Some(cv_idx) = self.resolve_closure_var(name) {
                self.emit_op(Op::GetVarRef);
                self.emit_u16(cv_idx);
            } else {
                let atom_idx = self.add_string_constant(name);
                if self.with_depth > 0 {
                    self.emit_op(Op::WithGetVar);
                } else {
                    self.emit_op(Op::GetGlobal);
                }
                self.emit_u32(atom_idx);
            }
        } else {
            let atom_idx = self.add_string_constant(name);
            if self.with_depth > 0 {
                self.emit_op(Op::WithGetVar);
            } else {
                self.emit_op(Op::GetGlobal);
            }
            self.emit_u32(atom_idx);
        }
        Ok(())
    }

    /// Emit a global variable store, using `WithPutVar` when inside a `with`
    /// block so the runtime can check the with-scope chain first.
    fn emit_set_global(&mut self, name: &str) {
        let atom = self.add_string_constant(name);
        self.emit_set_global_idx(atom);
    }

    /// Emit a global variable store using a pre-existing constant pool index.
    ///
    /// When inside a strict-mode function, emits `SetGlobalStrict` which
    /// throws `ReferenceError` for undeclared variables (ES 8.1.1.4.5).
    fn emit_set_global_idx(&mut self, atom: u32) {
        if self.with_depth > 0 {
            self.emit_op(Op::WithPutVar);
        } else if self.strict_mode && self.function_depth > 0 {
            self.emit_op(Op::SetGlobalStrict);
        } else {
            self.emit_op(Op::SetGlobal);
        }
        self.emit_u32(atom);
    }

    // -- Bytecode emission helpers --

    /// Emit `LoadUndefined; Pop` to reset the completion value to `undefined`.
    /// Used at the start of control flow statement bodies so that empty bodies
    /// produce `undefined` as the statement completion value (per ES2015+).
    fn emit_completion_reset(&mut self) {
        self.emit_op(Op::LoadUndefined);
        self.emit_op(Op::Pop);
    }

    fn emit_op(&mut self, op: Op) {
        self.bytecode.push(op as u8);
    }

    fn emit_u16(&mut self, val: u16) {
        self.bytecode.extend_from_slice(&val.to_le_bytes());
    }

    fn emit_u32(&mut self, val: u32) {
        self.bytecode.extend_from_slice(&val.to_le_bytes());
    }

    fn emit_i32(&mut self, val: i32) {
        self.bytecode.extend_from_slice(&val.to_le_bytes());
    }

    fn emit_bigint(&mut self, text: &str) {
        // The text may include radix prefixes (0x, 0o, 0b) or be plain decimal.
        let parsed: Option<i128> =
            if let Some(rest) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                i128::from_str_radix(rest, 16).ok()
            } else if let Some(rest) = text.strip_prefix("0o").or_else(|| text.strip_prefix("0O")) {
                i128::from_str_radix(rest, 8).ok()
            } else if let Some(rest) = text.strip_prefix("0b").or_else(|| text.strip_prefix("0B")) {
                i128::from_str_radix(rest, 2).ok()
            } else {
                JsBigInt::parse_decimal(text)
            };
        let val = parsed.unwrap_or(0);
        let value = if val >= i128::from(i32::MIN) && val <= i128::from(i32::MAX) {
            #[allow(clippy::cast_possible_truncation)]
            JsValue::new_short_big_int(val as i32)
        } else {
            let bi = Box::new(JsBigInt::new(val));
            let ptr = Box::into_raw(bi).cast::<u8>();
            JsValue::new_ptr(JsTag::BigInt, ptr)
        };
        let idx = self.add_constant(value);
        self.emit_op(Op::LoadConst);
        self.emit_u32(idx);
    }

    fn emit_number(&mut self, val: f64) {
        // Optimize small integers
        if val.fract() == 0.0 && val >= f64::from(i32::MIN) && val <= f64::from(i32::MAX) {
            #[allow(clippy::cast_possible_truncation)]
            let ival = val as i32;
            let idx = self.add_constant(JsValue::new_int(ival));
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
        } else {
            let idx = self.add_constant(JsValue::new_float64(val));
            self.emit_op(Op::LoadConst);
            self.emit_u32(idx);
        }
    }

    fn add_constant(&mut self, val: JsValue) -> u32 {
        // Check for duplicates
        for (i, existing) in self.constants.iter().enumerate() {
            if *existing == val {
                #[allow(clippy::cast_possible_truncation)]
                return i as u32;
            }
        }
        let idx = self.constants.len();
        self.constants.push(val);
        #[allow(clippy::cast_possible_truncation)]
        {
            idx as u32
        }
    }

    /// Retrieve a string from the constant pool by index.
    fn get_constant_string(&self, idx: u32) -> String {
        if let Some(val) = self.constants.get(idx as usize)
            && val.is_string()
            && let Some(ptr) = val.as_ptr()
        {
            let js_str = ptr.cast::<JsString>();
            return unsafe { &*js_str }.to_string();
        }
        String::new()
    }

    fn add_string_constant(&mut self, s: &str) -> u32 {
        // Check for existing string constant with the same content.
        for (i, existing) in self.constants.iter().enumerate() {
            if existing.is_string()
                && let Some(ptr) = existing.as_ptr()
            {
                let js_str = ptr.cast::<JsString>();
                if (unsafe { &*js_str }).eq_str(s) {
                    #[allow(clippy::cast_possible_truncation)]
                    return i as u32;
                }
            }
        }
        // Allocate a JsString on the heap and leak it so the pointer remains
        // valid for the lifetime of the constant pool. The constant pool is
        // never freed during normal execution, so this is acceptable.
        let js_str = Box::new(JsString::from(s));
        let ptr = Box::into_raw(js_str).cast::<u8>();
        let val = JsValue::new_ptr(JsTag::String, ptr);
        let idx = self.constants.len();
        self.constants.push(val);
        #[allow(clippy::cast_possible_truncation)]
        {
            idx as u32
        }
    }

    /// Allocate a forward-jump label. The caller must subsequently call
    /// [`Self::emit_jump_placeholder`] to record the i32 operand position,
    /// and [`Self::patch_label`] to fill it in.
    fn emit_label(&mut self) -> u32 {
        let id = self.label_count;
        self.label_count += 1;
        id
    }

    /// Emit an i32(0) placeholder for a forward jump and record its bytecode
    /// position under the given label so that [`Self::patch_label`] can find it.
    fn emit_jump_placeholder(&mut self, label: u32) {
        let operand_pos = self.bytecode.len();
        self.label_offsets.push((label, operand_pos));
        self.emit_i32(0);
    }

    fn patch_label(&mut self, label: u32) {
        let current_pos = self.bytecode.len();

        // Patch ALL references to this label (there may be multiple forward jumps).
        for &(id, operand_start) in &self.label_offsets {
            if id == label && operand_start + 4 <= self.bytecode.len() {
                let offset = current_pos as i32 - (operand_start as i32 + 4);
                let bytes = offset.to_le_bytes();
                self.bytecode[operand_start] = bytes[0];
                self.bytecode[operand_start + 1] = bytes[1];
                self.bytecode[operand_start + 2] = bytes[2];
                self.bytecode[operand_start + 3] = bytes[3];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Result<ParsedFunction, ParseError> {
        let mut parser = Parser::new(src.as_bytes())?;
        parser.parse_script()
    }

    fn parse_ok(src: &str) -> ParsedFunction {
        parse(src).unwrap_or_else(|e| panic!("parse error for `{src}`: {e}"))
    }

    #[test]
    fn test_should_parse_empty_script() {
        let result = parse_ok("");
        assert!(result.bytecode.contains(&(Op::Halt as u8)));
    }

    #[test]
    fn test_should_parse_number_literal() {
        let result = parse_ok("42;");
        assert!(!result.constants.is_empty());
    }

    #[test]
    fn test_should_parse_string_literal() {
        let result = parse_ok("\"hello\";");
        assert!(!result.bytecode.is_empty());
    }

    #[test]
    fn test_should_parse_boolean_literals() {
        let result = parse_ok("true; false;");
        assert!(result.bytecode.contains(&(Op::LoadTrue as u8)));
        assert!(result.bytecode.contains(&(Op::LoadFalse as u8)));
    }

    #[test]
    fn test_should_parse_null_literal() {
        let result = parse_ok("null;");
        assert!(result.bytecode.contains(&(Op::LoadNull as u8)));
    }

    #[test]
    fn test_should_parse_var_declaration() {
        // Top-level `var` binds to the globals, not a local slot.
        let result = parse_ok("var x = 42;");
        assert!(result.bytecode.contains(&(Op::SetGlobal as u8)));
    }

    #[test]
    fn test_should_parse_let_declaration() {
        // Top-level `let` binds to the globals so nested functions can find it.
        let result = parse_ok("let x = 1;");
        assert!(result.bytecode.contains(&(Op::SetGlobal as u8)));
    }

    #[test]
    fn test_should_parse_const_declaration() {
        // Top-level `const` binds to the globals so nested functions can find it.
        let result = parse_ok("const x = 1;");
        assert!(result.bytecode.contains(&(Op::SetGlobal as u8)));
    }

    #[test]
    fn test_should_parse_multiple_declarations() {
        // Top-level `var` declarations bind to globals.
        let result = parse_ok("var a = 1, b = 2;");
        assert!(result.bytecode.contains(&(Op::SetGlobal as u8)));
    }

    #[test]
    fn test_should_parse_binary_expression() {
        let result = parse_ok("1 + 2;");
        assert!(result.bytecode.contains(&(Op::Add as u8)));
    }

    #[test]
    fn test_should_parse_chained_binary() {
        let result = parse_ok("1 + 2 * 3;");
        assert!(result.bytecode.contains(&(Op::Mul as u8)));
        assert!(result.bytecode.contains(&(Op::Add as u8)));
    }

    #[test]
    fn test_should_parse_comparison() {
        let result = parse_ok("1 < 2;");
        assert!(result.bytecode.contains(&(Op::Lt as u8)));
    }

    #[test]
    fn test_should_parse_strict_equality() {
        let result = parse_ok("a === b;");
        assert!(result.bytecode.contains(&(Op::StrictEq as u8)));
    }

    #[test]
    fn test_should_parse_unary_negation() {
        let result = parse_ok("-x;");
        assert!(result.bytecode.contains(&(Op::Neg as u8)));
    }

    #[test]
    fn test_should_parse_logical_not() {
        let result = parse_ok("!x;");
        assert!(result.bytecode.contains(&(Op::Not as u8)));
    }

    #[test]
    fn test_should_parse_typeof() {
        let result = parse_ok("typeof x;");
        assert!(result.bytecode.contains(&(Op::TypeOf as u8)));
    }

    #[test]
    fn test_should_parse_void() {
        let result = parse_ok("void 0;");
        assert!(result.bytecode.contains(&(Op::Void as u8)));
    }

    #[test]
    fn test_should_parse_if_statement() {
        let result = parse_ok("if (true) { 1; }");
        assert!(result.bytecode.contains(&(Op::JumpIfFalse as u8)));
    }

    #[test]
    fn test_should_parse_if_else() {
        let result = parse_ok("if (true) { 1; } else { 2; }");
        assert!(result.bytecode.contains(&(Op::Jump as u8)));
    }

    #[test]
    fn test_should_parse_while_loop() {
        let result = parse_ok("while (true) { 1; }");
        assert!(result.bytecode.contains(&(Op::JumpIfFalse as u8)));
    }

    #[test]
    fn test_should_parse_do_while() {
        let result = parse_ok("do { 1; } while (true);");
        assert!(result.bytecode.contains(&(Op::JumpIfTrue as u8)));
    }

    #[test]
    fn test_should_parse_for_loop() {
        let result = parse_ok("for (var i = 0; i < 10; i++) { 1; }");
        assert!(!result.bytecode.is_empty());
    }

    #[test]
    fn test_should_parse_return() {
        let result = parse_ok("function f() { return 42; }");
        assert!(!result.functions.is_empty());
        assert!(result.functions[0].bytecode.contains(&(Op::Return as u8)));
    }

    #[test]
    fn test_should_parse_return_empty() {
        let result = parse_ok("function f() { return; }");
        assert!(!result.functions.is_empty());
        assert!(
            result.functions[0]
                .bytecode
                .contains(&(Op::LoadUndefined as u8))
        );
        assert!(result.functions[0].bytecode.contains(&(Op::Return as u8)));
    }

    #[test]
    fn test_should_reject_toplevel_return() {
        let mut parser = Parser::new(b"return 42;").unwrap();
        assert!(parser.parse_script().is_err());
    }

    #[test]
    fn test_should_parse_throw() {
        let result = parse_ok("throw new Error();");
        assert!(result.bytecode.contains(&(Op::Throw as u8)));
    }

    #[test]
    fn test_should_parse_try_catch() {
        let result = parse_ok("try { 1; } catch (e) { 2; }");
        assert!(result.bytecode.contains(&(Op::PushCatch as u8)));
        assert!(result.bytecode.contains(&(Op::PopCatch as u8)));
    }

    #[test]
    fn test_should_parse_try_finally() {
        let result = parse_ok("try { 1; } finally { 2; }");
        assert!(result.bytecode.contains(&(Op::EnterFinally as u8)));
    }

    #[test]
    fn test_should_parse_function_call() {
        let result = parse_ok("foo(1, 2);");
        assert!(result.bytecode.contains(&(Op::Call as u8)));
    }

    #[test]
    fn test_should_parse_member_access() {
        let result = parse_ok("a.b;");
        assert!(result.bytecode.contains(&(Op::GetProp as u8)));
    }

    #[test]
    fn test_should_parse_computed_access() {
        let result = parse_ok("a[0];");
        assert!(result.bytecode.contains(&(Op::GetElem as u8)));
    }

    #[test]
    fn test_should_parse_new_expression() {
        let result = parse_ok("new Foo(1);");
        assert!(result.bytecode.contains(&(Op::CallNew as u8)));
    }

    #[test]
    fn test_should_parse_object_literal() {
        let result = parse_ok("var o = {a: 1, b: 2};");
        assert!(result.bytecode.contains(&(Op::NewObject as u8)));
    }

    #[test]
    fn test_should_parse_array_literal() {
        let result = parse_ok("var a = [1, 2, 3];");
        assert!(result.bytecode.contains(&(Op::NewArray as u8)));
    }

    #[test]
    fn test_should_parse_ternary() {
        let result = parse_ok("true ? 1 : 2;");
        assert!(result.bytecode.contains(&(Op::JumpIfFalse as u8)));
    }

    #[test]
    fn test_should_parse_logical_and() {
        let result = parse_ok("a && b;");
        // Short-circuit: Dup + JumpIfFalse
        assert!(result.bytecode.contains(&(Op::Dup as u8)));
    }

    #[test]
    fn test_should_parse_logical_or() {
        let result = parse_ok("a || b;");
        assert!(result.bytecode.contains(&(Op::JumpIfTrue as u8)));
    }

    #[test]
    fn test_should_parse_this() {
        let result = parse_ok("this;");
        assert!(result.bytecode.contains(&(Op::LoadThis as u8)));
    }

    #[test]
    fn test_should_parse_parenthesized_expr() {
        let result = parse_ok("(1 + 2) * 3;");
        assert!(result.bytecode.contains(&(Op::Add as u8)));
        assert!(result.bytecode.contains(&(Op::Mul as u8)));
    }

    #[test]
    fn test_should_parse_empty_block() {
        let result = parse_ok("{}");
        assert!(result.bytecode.contains(&(Op::Halt as u8)));
    }

    #[test]
    fn test_should_parse_semicolons() {
        let result = parse_ok(";;;");
        // Only Halt should be emitted
        assert_eq!(result.bytecode, vec![Op::Halt as u8]);
    }

    #[test]
    fn test_should_parse_asi() {
        // ASI after return (must be inside a function)
        let result = parse_ok("function f() { return\n42 }");
        assert!(!result.functions.is_empty());
        assert!(result.functions[0].bytecode.contains(&(Op::Return as u8)));
    }

    #[test]
    fn test_should_parse_switch() {
        let result = parse_ok("switch (x) { case 1: break; default: break; }");
        assert!(result.bytecode.contains(&(Op::StrictEq as u8)));
    }

    #[test]
    fn test_should_parse_increment() {
        let result = parse_ok("x++;");
        assert!(result.bytecode.contains(&(Op::Inc as u8)));
    }

    #[test]
    fn test_should_parse_prefix_decrement() {
        let result = parse_ok("--x;");
        assert!(result.bytecode.contains(&(Op::Dec as u8)));
    }

    #[test]
    fn test_should_reject_unterminated_block() {
        let result = parse("{ 1;");
        assert!(result.is_err());
    }

    #[test]
    fn test_should_reject_unexpected_token() {
        let result = parse(")");
        assert!(result.is_err());
    }

    #[test]
    fn test_should_parse_use_strict() {
        let result = parse_ok("\"use strict\"; var x = 1;");
        assert!(result.is_strict);
    }

    #[test]
    fn test_should_parse_complex_expression() {
        let result = parse_ok("var result = (a + b) * c - d / e % f;");
        assert!(!result.bytecode.is_empty());
    }

    #[test]
    fn test_should_parse_nested_calls() {
        let result = parse_ok("foo(bar(1), baz(2));");
        // Should have multiple Call opcodes
        let call_count = result
            .bytecode
            .iter()
            .filter(|&&b| b == Op::Call as u8)
            .count();
        assert!(call_count >= 2);
    }

    #[test]
    fn test_should_parse_chained_member_access() {
        let result = parse_ok("a.b.c.d;");
        let prop_count = result
            .bytecode
            .iter()
            .filter(|&&b| b == Op::GetProp as u8)
            .count();
        assert_eq!(prop_count, 3);
    }

    // -- Module import/export tests --

    #[test]
    fn test_should_parse_import_named() {
        let result = parse_ok("import { x, y } from 'module';");
        assert!(result.is_module);
        assert!(result.is_strict);
        assert_eq!(result.imports.len(), 2);
        assert_eq!(result.imports[0].1, "module");
        assert_eq!(result.imports[1].1, "module");
    }

    #[test]
    fn test_should_parse_import_default() {
        let result = parse_ok("import foo from 'bar';");
        assert!(result.is_module);
        assert_eq!(result.imports.len(), 1);
        assert_eq!(result.imports[0].0, "foo");
        assert_eq!(result.imports[0].1, "bar");
    }

    #[test]
    fn test_should_parse_import_namespace() {
        let result = parse_ok("import * as ns from 'mod';");
        assert!(result.is_module);
        assert_eq!(result.imports.len(), 1);
        assert_eq!(result.imports[0].0, "ns");
    }

    #[test]
    fn test_should_parse_import_side_effect() {
        let result = parse_ok("import 'polyfill';");
        assert!(result.is_module);
        assert_eq!(result.imports.len(), 1);
        assert_eq!(result.imports[0].1, "polyfill");
    }

    #[test]
    fn test_should_parse_import_with_alias() {
        let result = parse_ok("import { x as y } from 'mod';");
        assert!(result.is_module);
        assert_eq!(result.imports.len(), 1);
        assert_eq!(result.imports[0].0, "y");
    }

    #[test]
    fn test_should_parse_export_named() {
        let result = parse_ok("var x = 1; export { x };");
        assert!(result.is_module);
        assert_eq!(result.exports.len(), 1);
        assert_eq!(result.exports[0].0, "x");
    }

    #[test]
    fn test_should_parse_export_default() {
        let result = parse_ok("export default 42;");
        assert!(result.is_module);
        assert_eq!(result.exports.len(), 1);
        assert_eq!(result.exports[0].0, "default");
    }

    #[test]
    fn test_should_parse_export_var() {
        let result = parse_ok("export var x = 1;");
        assert!(result.is_module);
        assert!(!result.exports.is_empty());
    }

    #[test]
    fn test_should_parse_export_let() {
        let result = parse_ok("export let x = 1;");
        assert!(result.is_module);
        assert!(!result.exports.is_empty());
    }

    #[test]
    fn test_should_parse_export_const() {
        let result = parse_ok("export const x = 1;");
        assert!(result.is_module);
        assert!(!result.exports.is_empty());
    }

    #[test]
    fn test_should_parse_export_function() {
        let result = parse_ok("export function foo() {}");
        assert!(result.is_module);
        assert!(!result.exports.is_empty());
    }

    #[test]
    fn test_should_parse_export_default_function() {
        let result = parse_ok("export default function foo() {}");
        assert!(result.is_module);
        assert_eq!(result.exports[0].0, "default");
    }

    // -- Function parsing tests --

    #[test]
    fn test_should_parse_function_declaration() {
        let result = parse_ok("function foo() { return 1; }");
        assert!(result.bytecode.contains(&(Op::MakeClosure as u8)));
        assert_eq!(result.functions.len(), 1);
        assert_eq!(result.functions[0].name, "foo");
    }

    #[test]
    fn test_should_parse_function_with_params() {
        let result = parse_ok("function add(a, b) { return a; }");
        assert_eq!(result.functions.len(), 1);
        assert_eq!(result.functions[0].arg_count, 2);
    }

    #[test]
    fn test_should_parse_function_expression() {
        let result = parse_ok("var f = function() { return 1; };");
        assert!(result.bytecode.contains(&(Op::MakeClosure as u8)));
        assert!(!result.functions.is_empty());
    }

    #[test]
    fn test_should_parse_named_function_expression() {
        let result = parse_ok("var f = function factorial(n) { return n; };");
        assert_eq!(result.functions[0].name, "factorial");
    }

    #[test]
    fn test_should_parse_arrow_function_expression_body() {
        let result = parse_ok("var f = x => x;");
        assert!(result.bytecode.contains(&(Op::MakeClosure as u8)));
        assert!(!result.functions.is_empty());
    }

    #[test]
    fn test_should_parse_arrow_function_block_body() {
        let result = parse_ok("var f = (x) => { return x; };");
        assert!(result.bytecode.contains(&(Op::MakeClosure as u8)));
        assert!(!result.functions.is_empty());
    }

    #[test]
    fn test_should_parse_arrow_no_params() {
        let result = parse_ok("var f = () => 42;");
        assert!(!result.functions.is_empty());
        assert_eq!(result.functions[0].arg_count, 0);
    }

    #[test]
    fn test_should_parse_arrow_multiple_params() {
        let result = parse_ok("var f = (a, b) => a;");
        assert!(!result.functions.is_empty());
        assert_eq!(result.functions[0].arg_count, 2);
    }

    #[test]
    fn test_should_not_be_module_without_import_export() {
        let result = parse_ok("var x = 1;");
        assert!(!result.is_module);
    }

    #[test]
    fn test_should_parse_import_default_and_named() {
        let result = parse_ok("import def, { x } from 'mod';");
        assert!(result.is_module);
        assert!(result.imports.len() >= 2);
    }

    #[test]
    fn test_should_parse_export_star() {
        let result = parse_ok("export * from 'mod';");
        assert!(result.is_module);
    }

    #[test]
    fn test_should_parse_export_named_with_alias() {
        let result = parse_ok("var x = 1; export { x as y };");
        assert!(result.is_module);
        assert_eq!(result.exports[0].0, "y");
        assert_eq!(result.exports[0].1, "x");
    }

    #[test]
    fn test_should_parse_function_with_rest_params() {
        let result = parse_ok("function f(...args) { return args; }");
        assert_eq!(result.functions[0].arg_count, 1);
    }
}
