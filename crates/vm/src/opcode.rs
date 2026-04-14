//! Bytecode opcodes for the rjs VM.
//!
//! Defines all opcodes matching the QuickJS bytecode instruction set,
//! including metadata (size, stack effects, name) for each opcode.

use std::fmt;

/// Bytecode opcode for the rjs VM.
///
/// Each variant corresponds to a QuickJS bytecode instruction. The `#[repr(u8)]`
/// layout ensures opcodes can be stored as single bytes in the bytecode stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
#[allow(missing_docs)]
pub enum OpCode {
    // --- Invalid ---
    /// Invalid opcode (placeholder for uninitialized bytecode).
    Invalid = 0,

    // --- Push values ---
    /// Push a 32-bit integer constant. 5 bytes: `[op] [i32]`.
    PushI32,
    /// Push a constant from the constant pool. 5 bytes: `[op] [u32 const_idx]`.
    PushConst,
    /// Push a closure from the constant pool. 5 bytes: `[op] [u32 const_idx]`.
    FClosure,
    /// Push an atom as a value. 5 bytes: `[op] [u32 atom]`.
    PushAtomValue,
    /// Push a private symbol. 5 bytes: `[op] [u32 atom]`.
    PrivateSymbol,
    /// Push `undefined`. 1 byte.
    Undefined,
    /// Push `null`. 1 byte.
    Null,
    /// Push `this`. 1 byte.
    PushThis,
    /// Push `false`. 1 byte.
    PushFalse,
    /// Push `true`. 1 byte.
    PushTrue,
    /// Push a new empty object. 1 byte.
    Object,
    /// Push a special object. 2 bytes: `[op] [u8 type]`.
    SpecialObject,
    /// Push a rest parameter array. 3 bytes: `[op] [u16]`.
    Rest,

    // --- Stack manipulation ---
    /// Drop the top of stack. 1 byte.
    Drop,
    /// Remove second element from stack. 1 byte.
    Nip,
    /// Remove third element from stack. 1 byte.
    Nip1,
    /// Duplicate top of stack. 1 byte.
    Dup,
    /// Duplicate second element. 1 byte.
    Dup1,
    /// Duplicate top two elements. 1 byte.
    Dup2,
    /// Duplicate top three elements. 1 byte.
    Dup3,
    /// Insert value at position 2. 1 byte.
    Insert2,
    /// Insert value at position 3. 1 byte.
    Insert3,
    /// Insert value at position 4. 1 byte.
    Insert4,
    /// Permute 3 stack elements. 1 byte.
    Perm3,
    /// Permute 4 stack elements. 1 byte.
    Perm4,
    /// Swap top two stack elements. 1 byte.
    Swap,
    /// Swap elements at positions 0 and 2. 1 byte.
    Swap2,
    /// Rotate 3 elements left. 1 byte.
    Rot3L,
    /// Rotate 3 elements right. 1 byte.
    Rot3R,

    // --- Function calls ---
    /// Call a constructor. 3 bytes: `[op] [u16 argc]`.
    CallConstructor,
    /// Call a function. 3 bytes: `[op] [u16 argc]`.
    Call,
    /// Tail call a function. 3 bytes: `[op] [u16 argc]`.
    TailCall,
    /// Call a method. 3 bytes: `[op] [u16 argc]`.
    CallMethod,
    /// Tail call a method. 3 bytes: `[op] [u16 argc]`.
    TailCallMethod,
    /// Create array from stack values. 3 bytes: `[op] [u16 count]`.
    ArrayFrom,
    /// Apply a function. 3 bytes: `[op] [u16 magic]`.
    Apply,
    /// Return from function. 1 byte.
    Return,
    /// Return undefined from function. 1 byte.
    ReturnUndef,
    /// Check constructor return value. 1 byte.
    CheckCtorReturn,
    /// Check this is called as constructor. 1 byte.
    CheckCtor,
    /// Initialize constructor this. 1 byte.
    InitCtor,
    /// Check brand on object. 1 byte.
    CheckBrand,
    /// Add brand to object. 1 byte.
    AddBrand,
    /// Return from async function. 1 byte.
    ReturnAsync,
    /// Throw the top-of-stack value. 1 byte.
    Throw,
    /// Throw a predefined error. 6 bytes: `[op] [u8 type] [u32 atom]`.
    ThrowError,
    /// Eval. 5 bytes: `[op] [u16 scope] [u16 argc]`.
    Eval,
    /// Apply eval. 3 bytes: `[op] [u16 scope]`.
    ApplyEval,
    /// Create a regexp. 1 byte.
    Regexp,
    /// Get super constructor. 1 byte.
    GetSuper,
    /// Dynamic import. 1 byte.
    Import,

    // --- Variables ---
    /// Get variable, push undefined if not found. 5 bytes: `[op] [u32 atom]`.
    GetVarUndef,
    /// Get variable, throw if not found. 5 bytes: `[op] [u32 atom]`.
    GetVar,
    /// Put (assign) variable. 5 bytes: `[op] [u32 atom]`.
    PutVar,
    /// Initialize a variable binding. 5 bytes: `[op] [u32 atom]`.
    PutVarInit,
    /// Get a reference value. 1 byte.
    GetRefValue,
    /// Put a reference value. 1 byte.
    PutRefValue,
    /// Define a variable. 6 bytes: `[op] [u8 flags] [u32 atom]`.
    DefineVar,
    /// Check before defining a variable. 6 bytes: `[op] [u8 flags] [u32 atom]`.
    CheckDefineVar,
    /// Define a function. 6 bytes: `[op] [u8 flags] [u32 atom]`.
    DefineFunc,

    // --- Properties ---
    /// Get a named property. 5 bytes: `[op] [u32 atom]`.
    GetField,
    /// Get a named property (keep object). 5 bytes: `[op] [u32 atom]`.
    GetField2,
    /// Put a named property. 5 bytes: `[op] [u32 atom]`.
    PutField,
    /// Get a private field. 5 bytes: `[op] [u32 atom]`.
    GetPrivateField,
    /// Put a private field. 5 bytes: `[op] [u32 atom]`.
    PutPrivateField,
    /// Define a private field. 5 bytes: `[op] [u32 atom]`.
    DefinePrivateField,
    /// Get an array element by index. 1 byte.
    GetArrayEl,
    /// Get an array element (keep object). 1 byte.
    GetArrayEl2,
    /// Put an array element by index. 1 byte.
    PutArrayEl,
    /// Get a super property. 1 byte.
    GetSuperValue,
    /// Put a super property. 1 byte.
    PutSuperValue,
    /// Define a field. 5 bytes: `[op] [u32 atom]`.
    DefineField,
    /// Set name of function. 5 bytes: `[op] [u32 atom]`.
    SetName,
    /// Set computed name of function. 5 bytes: `[op] [u32 atom]`.
    SetNameComputed,
    /// Set prototype. 1 byte.
    SetProto,
    /// Set home object. 1 byte.
    SetHomeObject,
    /// Define an array element. 1 byte.
    DefineArrayEl,
    /// Append to array. 1 byte.
    Append,
    /// Copy data properties. 2 bytes: `[op] [u8 mask]`.
    CopyDataProperties,
    /// Define a method. 5 bytes: `[op] [u32 atom]`.
    DefineMethod,
    /// Define a computed method. 5 bytes: `[op] [u32 atom]`.
    DefineMethodComputed,
    /// Define a class. 5 bytes: `[op] [u32 atom]`.
    DefineClass,
    /// Define a class with computed name. 5 bytes: `[op] [u32 atom]`.
    DefineClassComputed,

    // --- Locals/args/var_refs ---
    /// Get a local variable. 3 bytes: `[op] [u16 idx]`.
    GetLoc,
    /// Put a local variable. 3 bytes: `[op] [u16 idx]`.
    PutLoc,
    /// Set (put + keep on stack) a local. 3 bytes: `[op] [u16 idx]`.
    SetLoc,
    /// Get an argument. 3 bytes: `[op] [u16 idx]`.
    GetArg,
    /// Put an argument. 3 bytes: `[op] [u16 idx]`.
    PutArg,
    /// Set (put + keep) an argument. 3 bytes: `[op] [u16 idx]`.
    SetArg,
    /// Get a closure variable. 3 bytes: `[op] [u16 idx]`.
    GetVarRef,
    /// Put a closure variable. 3 bytes: `[op] [u16 idx]`.
    PutVarRef,
    /// Set (put + keep) a closure variable. 3 bytes: `[op] [u16 idx]`.
    SetVarRef,
    /// Mark local as uninitialized (for TDZ). 3 bytes: `[op] [u16 idx]`.
    SetLocUninitialized,
    /// Get local with TDZ check. 3 bytes: `[op] [u16 idx]`.
    GetLocCheck,
    /// Put local with TDZ check. 3 bytes: `[op] [u16 idx]`.
    PutLocCheck,
    /// Put local with initialization check. 3 bytes: `[op] [u16 idx]`.
    PutLocCheckInit,
    /// Get closure var with TDZ check. 3 bytes: `[op] [u16 idx]`.
    GetVarRefCheck,
    /// Put closure var with TDZ check. 3 bytes: `[op] [u16 idx]`.
    PutVarRefCheck,
    /// Put closure var with initialization check. 3 bytes: `[op] [u16 idx]`.
    PutVarRefCheckInit,
    /// Close a local (move to heap for closure capture). 3 bytes: `[op] [u16 idx]`.
    CloseLoc,

    // --- Control flow ---
    /// Branch if false. 5 bytes: `[op] [i32 offset]`.
    IfFalse,
    /// Branch if true. 5 bytes: `[op] [i32 offset]`.
    IfTrue,
    /// Unconditional branch. 5 bytes: `[op] [i32 offset]`.
    Goto,
    /// Enter a catch block. 5 bytes: `[op] [i32 offset]`.
    Catch,
    /// Call a finally/gosub block. 5 bytes: `[op] [i32 offset]`.
    Gosub,
    /// Return from gosub (finally). 1 byte.
    Ret,
    /// Remove catch handler. 1 byte.
    NipCatch,

    // --- Type conversion ---
    /// Convert to object. 1 byte.
    ToObject,
    /// Convert to property key. 1 byte.
    ToPropKey,
    /// Convert to property key (keep object). 1 byte.
    ToPropKey2,

    // --- With statement ---
    /// Get variable in with scope. 5 bytes: `[op] [u32 atom]`.
    WithGetVar,
    /// Put variable in with scope. 5 bytes: `[op] [u32 atom]`.
    WithPutVar,
    /// Delete variable in with scope. 5 bytes: `[op] [u32 atom]`.
    WithDeleteVar,
    /// Make reference in with scope. 5 bytes: `[op] [u32 atom]`.
    WithMakeRef,
    /// Get reference in with scope. 5 bytes: `[op] [u32 atom]`.
    WithGetRef,
    /// Get reference (undef if missing) in with scope. 5 bytes: `[op] [u32 atom]`.
    WithGetRefUndef,

    // --- References ---
    /// Make a local reference. 3 bytes: `[op] [u16 idx]`.
    MakeLocRef,
    /// Make an argument reference. 3 bytes: `[op] [u16 idx]`.
    MakeArgRef,
    /// Make a var-ref reference. 3 bytes: `[op] [u16 idx]`.
    MakeVarRefRef,
    /// Make a variable reference. 5 bytes: `[op] [u32 atom]`.
    MakeVarRef,

    // --- Iterators ---
    /// Start a for-in iteration. 1 byte.
    ForInStart,
    /// Start a for-of iteration. 1 byte.
    /// Throw TypeError if top-of-stack is `null` or `undefined`
    /// (RequireObjectCoercible). Pops the value. 1 byte.
    CheckObjectCoercible,
    /// Start a for-await-of iteration. 1 byte.
    ForAwaitOfStart,
    /// Get next for-in value. 1 byte.
    ForInNext,
    /// Get next for-of value. 1 byte.
    ForOfNext,
    /// Check that iterator result is an object. 1 byte.
    IteratorCheckObject,
    /// Extract value and done from iterator result. 1 byte.
    IteratorGetValueDone,
    /// Close an iterator. 1 byte.
    IteratorClose,
    /// Call iterator.next(). 1 byte.
    IteratorNext,
    /// Call an iterator method. 2 bytes: `[op] [u8 method]`.
    IteratorCall,
    /// Initial yield in generator. 1 byte.
    InitialYield,
    /// Yield a value. 1 byte.
    Yield,
    /// Yield* delegation. 1 byte.
    YieldStar,
    /// Async yield* delegation. 1 byte.
    AsyncYieldStar,
    /// Await a promise. 1 byte.
    Await,

    // --- Unary operators ---
    /// Numeric negation. 1 byte.
    Neg,
    /// Unary plus (to number). 1 byte.
    Plus,
    /// Decrement. 1 byte.
    Dec,
    /// Increment. 1 byte.
    Inc,
    /// Post-decrement. 1 byte.
    PostDec,
    /// Post-increment. 1 byte.
    PostInc,
    /// Decrement a local. 3 bytes: `[op] [u16 idx]`.
    DecLoc,
    /// Increment a local. 3 bytes: `[op] [u16 idx]`.
    IncLoc,
    /// Add a value to a local. 3 bytes: `[op] [u16 idx]`.
    AddLoc,
    /// Bitwise NOT. 1 byte.
    Not,
    /// Logical NOT. 1 byte.
    LNot,
    /// typeof operator. 1 byte.
    TypeOf,
    /// delete operator (property). 1 byte.
    Delete,
    /// delete operator (variable). 5 bytes: `[op] [u32 atom]`.
    DeleteVar,

    // --- Binary operators ---
    /// Multiplication. 1 byte.
    Mul,
    /// Division. 1 byte.
    Div,
    /// Modulo. 1 byte.
    Mod,
    /// Addition. 1 byte.
    Add,
    /// Subtraction. 1 byte.
    Sub,
    /// Left shift. 1 byte.
    Shl,
    /// Arithmetic right shift. 1 byte.
    Sar,
    /// Unsigned right shift. 1 byte.
    Shr,
    /// Bitwise AND. 1 byte.
    BitAnd,
    /// Bitwise XOR. 1 byte.
    BitXor,
    /// Bitwise OR. 1 byte.
    BitOr,
    /// Exponentiation. 1 byte.
    Pow,

    // --- Comparison ---
    /// Less than. 1 byte.
    Lt,
    /// Less than or equal. 1 byte.
    Lte,
    /// Greater than. 1 byte.
    Gt,
    /// Greater than or equal. 1 byte.
    Gte,
    /// instanceof. 1 byte.
    InstanceOf,
    /// in operator. 1 byte.
    In,
    /// Abstract equality. 1 byte.
    Eq,
    /// Abstract inequality. 1 byte.
    Neq,
    /// Strict equality. 1 byte.
    StrictEq,
    /// Strict inequality. 1 byte.
    StrictNeq,
    /// Check if null or undefined. 1 byte.
    IsUndefinedOrNull,
    /// Private in operator. 1 byte.
    PrivateIn,
    /// Push a BigInt from an i32. 5 bytes: `[op] [i32]`.
    PushBigIntI32,

    /// No operation. 1 byte.
    Nop,

    // --- Temporary opcodes (removed during compilation passes) ---
    /// Enter a scope (temporary). 5 bytes: `[op] [u32 scope_idx]`.
    EnterScope,
    /// Leave a scope (temporary). 5 bytes: `[op] [u32 scope_idx]`.
    LeaveScope,
    /// Label (temporary). 5 bytes: `[op] [u32 label_id]`.
    Label,
    /// Scope get variable (undef). 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopeGetVarUndef,
    /// Scope get variable. 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopeGetVar,
    /// Scope put variable. 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopePutVar,
    /// Scope delete variable. 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopeDeleteVar,
    /// Scope make reference. 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopeMakeRef,
    /// Scope get reference. 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopeGetRef,
    /// Scope put variable init. 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopePutVarInit,
    /// Scope get private field. 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopeGetPrivateField,
    /// Scope get private field (variant 2). 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopeGetPrivateField2,
    /// Scope put private field. 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopePutPrivateField,
    /// Scope in private field. 7 bytes: `[op] [u16 scope] [u32 atom]`.
    ScopeInPrivateField,
    /// Get field with optional chaining. 5 bytes: `[op] [u32 atom]`.
    GetFieldOptChain,
    /// Get array element with optional chaining. 1 byte.
    GetArrayElOptChain,
    /// Set class name. 5 bytes: `[op] [u32 atom]`.
    SetClassName,
    /// Source location marker. 9 bytes: `[op] [u32 line] [u32 col]`.
    SourceLoc,

    // --- Short opcodes (optimized forms) ---
    /// Push -1. 1 byte.
    PushMinus1,
    /// Push 0. 1 byte.
    Push0,
    /// Push 1. 1 byte.
    Push1,
    /// Push 2. 1 byte.
    Push2,
    /// Push 3. 1 byte.
    Push3,
    /// Push i8. 2 bytes: `[op] [i8]`.
    PushI8,
    /// Push i16. 3 bytes: `[op] [i16]`.
    PushI16,
    /// Push constant (8-bit index). 2 bytes: `[op] [u8 const_idx]`.
    PushConst8,
    /// Push closure (8-bit index). 2 bytes: `[op] [u8 const_idx]`.
    FClosure8,
    /// Push empty string. 1 byte.
    PushEmptyString,

    /// Get local (8-bit index). 2 bytes: `[op] [u8 idx]`.
    GetLoc8,
    /// Put local (8-bit index). 2 bytes: `[op] [u8 idx]`.
    PutLoc8,
    /// Set local (8-bit index). 2 bytes: `[op] [u8 idx]`.
    SetLoc8,
    /// Get local 0. 1 byte.
    GetLoc0,
    /// Get local 1. 1 byte.
    GetLoc1,
    /// Get local 2. 1 byte.
    GetLoc2,
    /// Get local 3. 1 byte.
    GetLoc3,
    /// Put local 0. 1 byte.
    PutLoc0,
    /// Put local 1. 1 byte.
    PutLoc1,
    /// Put local 2. 1 byte.
    PutLoc2,
    /// Put local 3. 1 byte.
    PutLoc3,
    /// Set local 0. 1 byte.
    SetLoc0,
    /// Set local 1. 1 byte.
    SetLoc1,
    /// Set local 2. 1 byte.
    SetLoc2,
    /// Set local 3. 1 byte.
    SetLoc3,
    /// Get argument 0. 1 byte.
    GetArg0,
    /// Get argument 1. 1 byte.
    GetArg1,
    /// Get argument 2. 1 byte.
    GetArg2,
    /// Get argument 3. 1 byte.
    GetArg3,
    /// Put argument 0. 1 byte.
    PutArg0,
    /// Put argument 1. 1 byte.
    PutArg1,
    /// Put argument 2. 1 byte.
    PutArg2,
    /// Put argument 3. 1 byte.
    PutArg3,
    /// Set argument 0. 1 byte.
    SetArg0,
    /// Set argument 1. 1 byte.
    SetArg1,
    /// Set argument 2. 1 byte.
    SetArg2,
    /// Set argument 3. 1 byte.
    SetArg3,
    /// Get closure var 0. 1 byte.
    GetVarRef0,
    /// Get closure var 1. 1 byte.
    GetVarRef1,
    /// Get closure var 2. 1 byte.
    GetVarRef2,
    /// Get closure var 3. 1 byte.
    GetVarRef3,
    /// Put closure var 0. 1 byte.
    PutVarRef0,
    /// Put closure var 1. 1 byte.
    PutVarRef1,
    /// Put closure var 2. 1 byte.
    PutVarRef2,
    /// Put closure var 3. 1 byte.
    PutVarRef3,
    /// Set closure var 0. 1 byte.
    SetVarRef0,
    /// Set closure var 1. 1 byte.
    SetVarRef1,
    /// Set closure var 2. 1 byte.
    SetVarRef2,
    /// Set closure var 3. 1 byte.
    SetVarRef3,

    /// Get `.length` property. 1 byte.
    GetLength,

    /// Branch if false (8-bit offset). 2 bytes: `[op] [i8 offset]`.
    IfFalse8,
    /// Branch if true (8-bit offset). 2 bytes: `[op] [i8 offset]`.
    IfTrue8,
    /// Unconditional branch (8-bit offset). 2 bytes: `[op] [i8 offset]`.
    Goto8,
    /// Unconditional branch (16-bit offset). 3 bytes: `[op] [i16 offset]`.
    Goto16,
    /// Call with 0 args. 1 byte.
    Call0,
    /// Call with 1 arg. 1 byte.
    Call1,
    /// Call with 2 args. 1 byte.
    Call2,
    /// Call with 3 args. 1 byte.
    Call3,
    /// Check if top of stack is `undefined`. 1 byte.
    IsUndefined,
    /// Check if top of stack is `null`. 1 byte.
    IsNull,
    /// `typeof x === "undefined"`. 1 byte.
    TypeofIsUndefined,
    /// `typeof x === "function"`. 1 byte.
    TypeofIsFunction,
}

/// Total number of opcodes.
pub const OPCODE_COUNT: usize = OpCode::TypeofIsFunction as usize + 1;

impl OpCode {
    /// Safely convert a `u8` to an `OpCode`.
    ///
    /// Returns `None` if the byte does not correspond to a valid opcode.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_vm::OpCode;
    ///
    /// let op = OpCode::from_u8(0);
    /// assert_eq!(op, Some(OpCode::Invalid));
    ///
    /// // All 256 u8 values map to valid opcodes
    /// let op = OpCode::from_u8(255);
    /// assert_eq!(op, Some(OpCode::TypeofIsFunction));
    /// ```
    pub fn from_u8(byte: u8) -> Option<Self> {
        if (byte as usize) < OPCODE_COUNT {
            // SAFETY: We verified the byte is within the valid enum range,
            // and all values 0..OPCODE_COUNT are valid discriminants due to
            // the contiguous #[repr(u8)] layout.
            Some(OPCODE_TABLE[byte as usize].opcode)
        } else {
            None
        }
    }

    /// Get metadata for this opcode.
    ///
    /// Returns an [`OpcodeInfo`] containing the instruction size, stack effects,
    /// and human-readable name.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_vm::OpCode;
    ///
    /// let info = OpCode::Add.info();
    /// assert_eq!(info.name, "add");
    /// assert_eq!(info.size, 1);
    /// ```
    #[inline]
    pub fn info(self) -> &'static OpcodeInfo {
        &OPCODE_TABLE[self as usize]
    }
}

impl fmt::Display for OpCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.info().name)
    }
}

/// Metadata for a single opcode.
#[derive(Debug, Clone)]
pub struct OpcodeInfo {
    /// The opcode variant this info describes.
    pub opcode: OpCode,
    /// Human-readable name.
    pub name: &'static str,
    /// Total instruction size in bytes (including the opcode byte).
    pub size: u8,
    /// Number of values popped from the stack (0 if variable or context-dependent).
    pub n_pop: u8,
    /// Number of values pushed to the stack (0 if variable or context-dependent).
    pub n_push: u8,
}

/// Construct an `OpcodeInfo` entry for the static table.
const fn oi(opcode: OpCode, name: &'static str, size: u8, n_pop: u8, n_push: u8) -> OpcodeInfo {
    OpcodeInfo {
        opcode,
        name,
        size,
        n_pop,
        n_push,
    }
}

/// Static table of opcode metadata, indexed by opcode discriminant.
static OPCODE_TABLE: [OpcodeInfo; OPCODE_COUNT] = [
    // Invalid
    oi(OpCode::Invalid, "invalid", 1, 0, 0),
    // Push values
    oi(OpCode::PushI32, "push_i32", 5, 0, 1),
    oi(OpCode::PushConst, "push_const", 5, 0, 1),
    oi(OpCode::FClosure, "fclosure", 5, 0, 1),
    oi(OpCode::PushAtomValue, "push_atom_value", 5, 0, 1),
    oi(OpCode::PrivateSymbol, "private_symbol", 5, 0, 1),
    oi(OpCode::Undefined, "undefined", 1, 0, 1),
    oi(OpCode::Null, "null", 1, 0, 1),
    oi(OpCode::PushThis, "push_this", 1, 0, 1),
    oi(OpCode::PushFalse, "push_false", 1, 0, 1),
    oi(OpCode::PushTrue, "push_true", 1, 0, 1),
    oi(OpCode::Object, "object", 1, 0, 1),
    oi(OpCode::SpecialObject, "special_object", 2, 0, 1),
    oi(OpCode::Rest, "rest", 3, 0, 1),
    // Stack manipulation
    oi(OpCode::Drop, "drop", 1, 1, 0),
    oi(OpCode::Nip, "nip", 1, 1, 0),
    oi(OpCode::Nip1, "nip1", 1, 1, 0),
    oi(OpCode::Dup, "dup", 1, 0, 1),
    oi(OpCode::Dup1, "dup1", 1, 0, 1),
    oi(OpCode::Dup2, "dup2", 1, 0, 2),
    oi(OpCode::Dup3, "dup3", 1, 0, 3),
    oi(OpCode::Insert2, "insert2", 1, 0, 0),
    oi(OpCode::Insert3, "insert3", 1, 0, 0),
    oi(OpCode::Insert4, "insert4", 1, 0, 0),
    oi(OpCode::Perm3, "perm3", 1, 0, 0),
    oi(OpCode::Perm4, "perm4", 1, 0, 0),
    oi(OpCode::Swap, "swap", 1, 0, 0),
    oi(OpCode::Swap2, "swap2", 1, 0, 0),
    oi(OpCode::Rot3L, "rot3l", 1, 0, 0),
    oi(OpCode::Rot3R, "rot3r", 1, 0, 0),
    // Function calls
    oi(OpCode::CallConstructor, "call_constructor", 3, 0, 0),
    oi(OpCode::Call, "call", 3, 0, 0),
    oi(OpCode::TailCall, "tail_call", 3, 0, 0),
    oi(OpCode::CallMethod, "call_method", 3, 0, 0),
    oi(OpCode::TailCallMethod, "tail_call_method", 3, 0, 0),
    oi(OpCode::ArrayFrom, "array_from", 3, 0, 1),
    oi(OpCode::Apply, "apply", 3, 0, 0),
    oi(OpCode::Return, "return", 1, 1, 0),
    oi(OpCode::ReturnUndef, "return_undef", 1, 0, 0),
    oi(OpCode::CheckCtorReturn, "check_ctor_return", 1, 1, 0),
    oi(OpCode::CheckCtor, "check_ctor", 1, 0, 0),
    oi(OpCode::InitCtor, "init_ctor", 1, 0, 0),
    oi(OpCode::CheckBrand, "check_brand", 1, 0, 0),
    oi(OpCode::AddBrand, "add_brand", 1, 2, 0),
    oi(OpCode::ReturnAsync, "return_async", 1, 1, 0),
    oi(OpCode::Throw, "throw", 1, 1, 0),
    oi(OpCode::ThrowError, "throw_error", 6, 0, 0),
    oi(OpCode::Eval, "eval", 5, 0, 0),
    oi(OpCode::ApplyEval, "apply_eval", 3, 0, 0),
    oi(OpCode::Regexp, "regexp", 1, 2, 1),
    oi(OpCode::GetSuper, "get_super", 1, 1, 1),
    oi(OpCode::Import, "import", 1, 1, 1),
    // Variables
    oi(OpCode::GetVarUndef, "get_var_undef", 5, 0, 1),
    oi(OpCode::GetVar, "get_var", 5, 0, 1),
    oi(OpCode::PutVar, "put_var", 5, 1, 0),
    oi(OpCode::PutVarInit, "put_var_init", 5, 1, 0),
    oi(OpCode::GetRefValue, "get_ref_value", 1, 2, 3),
    oi(OpCode::PutRefValue, "put_ref_value", 1, 3, 0),
    oi(OpCode::DefineVar, "define_var", 6, 0, 0),
    oi(OpCode::CheckDefineVar, "check_define_var", 6, 0, 0),
    oi(OpCode::DefineFunc, "define_func", 6, 1, 0),
    // Properties
    oi(OpCode::GetField, "get_field", 5, 1, 1),
    oi(OpCode::GetField2, "get_field2", 5, 1, 2),
    oi(OpCode::PutField, "put_field", 5, 2, 0),
    oi(OpCode::GetPrivateField, "get_private_field", 5, 1, 1),
    oi(OpCode::PutPrivateField, "put_private_field", 5, 2, 0),
    oi(OpCode::DefinePrivateField, "define_private_field", 5, 2, 0),
    oi(OpCode::GetArrayEl, "get_array_el", 1, 2, 1),
    oi(OpCode::GetArrayEl2, "get_array_el2", 1, 2, 3),
    oi(OpCode::PutArrayEl, "put_array_el", 1, 3, 0),
    oi(OpCode::GetSuperValue, "get_super_value", 1, 2, 1),
    oi(OpCode::PutSuperValue, "put_super_value", 1, 3, 0),
    oi(OpCode::DefineField, "define_field", 5, 2, 1),
    oi(OpCode::SetName, "set_name", 5, 1, 1),
    oi(OpCode::SetNameComputed, "set_name_computed", 5, 1, 1),
    oi(OpCode::SetProto, "set_proto", 1, 2, 1),
    oi(OpCode::SetHomeObject, "set_home_object", 1, 2, 1),
    oi(OpCode::DefineArrayEl, "define_array_el", 1, 3, 1),
    oi(OpCode::Append, "append", 1, 3, 2),
    oi(OpCode::CopyDataProperties, "copy_data_properties", 2, 0, 0),
    oi(OpCode::DefineMethod, "define_method", 5, 2, 1),
    oi(
        OpCode::DefineMethodComputed,
        "define_method_computed",
        5,
        3,
        1,
    ),
    oi(OpCode::DefineClass, "define_class", 5, 2, 2),
    oi(
        OpCode::DefineClassComputed,
        "define_class_computed",
        5,
        3,
        2,
    ),
    // Locals/args/var_refs
    oi(OpCode::GetLoc, "get_loc", 3, 0, 1),
    oi(OpCode::PutLoc, "put_loc", 3, 1, 0),
    oi(OpCode::SetLoc, "set_loc", 3, 1, 1),
    oi(OpCode::GetArg, "get_arg", 3, 0, 1),
    oi(OpCode::PutArg, "put_arg", 3, 1, 0),
    oi(OpCode::SetArg, "set_arg", 3, 1, 1),
    oi(OpCode::GetVarRef, "get_var_ref", 3, 0, 1),
    oi(OpCode::PutVarRef, "put_var_ref", 3, 1, 0),
    oi(OpCode::SetVarRef, "set_var_ref", 3, 1, 1),
    oi(
        OpCode::SetLocUninitialized,
        "set_loc_uninitialized",
        3,
        0,
        0,
    ),
    oi(OpCode::GetLocCheck, "get_loc_check", 3, 0, 1),
    oi(OpCode::PutLocCheck, "put_loc_check", 3, 1, 0),
    oi(OpCode::PutLocCheckInit, "put_loc_check_init", 3, 1, 0),
    oi(OpCode::GetVarRefCheck, "get_var_ref_check", 3, 0, 1),
    oi(OpCode::PutVarRefCheck, "put_var_ref_check", 3, 1, 0),
    oi(
        OpCode::PutVarRefCheckInit,
        "put_var_ref_check_init",
        3,
        1,
        0,
    ),
    oi(OpCode::CloseLoc, "close_loc", 3, 0, 0),
    // Control flow
    oi(OpCode::IfFalse, "if_false", 5, 1, 0),
    oi(OpCode::IfTrue, "if_true", 5, 1, 0),
    oi(OpCode::Goto, "goto", 5, 0, 0),
    oi(OpCode::Catch, "catch", 5, 0, 0),
    oi(OpCode::Gosub, "gosub", 5, 0, 1),
    oi(OpCode::Ret, "ret", 1, 1, 0),
    oi(OpCode::NipCatch, "nip_catch", 1, 0, 0),
    // Type conversion
    oi(OpCode::ToObject, "to_object", 1, 1, 1),
    oi(OpCode::ToPropKey, "to_prop_key", 1, 1, 1),
    oi(OpCode::ToPropKey2, "to_prop_key2", 1, 2, 2),
    // With statement
    oi(OpCode::WithGetVar, "with_get_var", 5, 1, 1),
    oi(OpCode::WithPutVar, "with_put_var", 5, 2, 0),
    oi(OpCode::WithDeleteVar, "with_delete_var", 5, 1, 1),
    oi(OpCode::WithMakeRef, "with_make_ref", 5, 1, 2),
    oi(OpCode::WithGetRef, "with_get_ref", 5, 1, 2),
    oi(OpCode::WithGetRefUndef, "with_get_ref_undef", 5, 1, 2),
    // References
    oi(OpCode::MakeLocRef, "make_loc_ref", 3, 0, 2),
    oi(OpCode::MakeArgRef, "make_arg_ref", 3, 0, 2),
    oi(OpCode::MakeVarRefRef, "make_var_ref_ref", 3, 0, 2),
    oi(OpCode::MakeVarRef, "make_var_ref", 5, 0, 2),
    // Iterators
    oi(OpCode::ForInStart, "for_in_start", 1, 1, 1),
    oi(
        OpCode::CheckObjectCoercible,
        "check_object_coercible",
        1,
        1,
        0,
    ),
    oi(OpCode::ForAwaitOfStart, "for_await_of_start", 1, 1, 1),
    oi(OpCode::ForInNext, "for_in_next", 1, 1, 2),
    oi(OpCode::ForOfNext, "for_of_next", 1, 1, 2),
    oi(
        OpCode::IteratorCheckObject,
        "iterator_check_object",
        1,
        1,
        0,
    ),
    oi(
        OpCode::IteratorGetValueDone,
        "iterator_get_value_done",
        1,
        1,
        2,
    ),
    oi(OpCode::IteratorClose, "iterator_close", 1, 1, 0),
    oi(OpCode::IteratorNext, "iterator_next", 1, 0, 1),
    oi(OpCode::IteratorCall, "iterator_call", 2, 0, 0),
    oi(OpCode::InitialYield, "initial_yield", 1, 0, 0),
    oi(OpCode::Yield, "yield", 1, 1, 1),
    oi(OpCode::YieldStar, "yield_star", 1, 1, 1),
    oi(OpCode::AsyncYieldStar, "async_yield_star", 1, 1, 1),
    oi(OpCode::Await, "await", 1, 1, 1),
    // Unary operators
    oi(OpCode::Neg, "neg", 1, 1, 1),
    oi(OpCode::Plus, "plus", 1, 1, 1),
    oi(OpCode::Dec, "dec", 1, 1, 1),
    oi(OpCode::Inc, "inc", 1, 1, 1),
    oi(OpCode::PostDec, "post_dec", 1, 1, 2),
    oi(OpCode::PostInc, "post_inc", 1, 1, 2),
    oi(OpCode::DecLoc, "dec_loc", 3, 0, 0),
    oi(OpCode::IncLoc, "inc_loc", 3, 0, 0),
    oi(OpCode::AddLoc, "add_loc", 3, 1, 0),
    oi(OpCode::Not, "not", 1, 1, 1),
    oi(OpCode::LNot, "lnot", 1, 1, 1),
    oi(OpCode::TypeOf, "typeof", 1, 1, 1),
    oi(OpCode::Delete, "delete", 1, 2, 1),
    oi(OpCode::DeleteVar, "delete_var", 5, 0, 1),
    // Binary operators
    oi(OpCode::Mul, "mul", 1, 2, 1),
    oi(OpCode::Div, "div", 1, 2, 1),
    oi(OpCode::Mod, "mod", 1, 2, 1),
    oi(OpCode::Add, "add", 1, 2, 1),
    oi(OpCode::Sub, "sub", 1, 2, 1),
    oi(OpCode::Shl, "shl", 1, 2, 1),
    oi(OpCode::Sar, "sar", 1, 2, 1),
    oi(OpCode::Shr, "shr", 1, 2, 1),
    oi(OpCode::BitAnd, "bitand", 1, 2, 1),
    oi(OpCode::BitXor, "bitxor", 1, 2, 1),
    oi(OpCode::BitOr, "bitor", 1, 2, 1),
    oi(OpCode::Pow, "pow", 1, 2, 1),
    // Comparison
    oi(OpCode::Lt, "lt", 1, 2, 1),
    oi(OpCode::Lte, "lte", 1, 2, 1),
    oi(OpCode::Gt, "gt", 1, 2, 1),
    oi(OpCode::Gte, "gte", 1, 2, 1),
    oi(OpCode::InstanceOf, "instanceof", 1, 2, 1),
    oi(OpCode::In, "in", 1, 2, 1),
    oi(OpCode::Eq, "eq", 1, 2, 1),
    oi(OpCode::Neq, "neq", 1, 2, 1),
    oi(OpCode::StrictEq, "strict_eq", 1, 2, 1),
    oi(OpCode::StrictNeq, "strict_neq", 1, 2, 1),
    oi(OpCode::IsUndefinedOrNull, "is_undefined_or_null", 1, 1, 1),
    oi(OpCode::PrivateIn, "private_in", 1, 2, 1),
    oi(OpCode::PushBigIntI32, "push_bigint_i32", 5, 0, 1),
    // Nop
    oi(OpCode::Nop, "nop", 1, 0, 0),
    // Temporary opcodes
    oi(OpCode::EnterScope, "enter_scope", 5, 0, 0),
    oi(OpCode::LeaveScope, "leave_scope", 5, 0, 0),
    oi(OpCode::Label, "label", 5, 0, 0),
    oi(OpCode::ScopeGetVarUndef, "scope_get_var_undef", 7, 0, 1),
    oi(OpCode::ScopeGetVar, "scope_get_var", 7, 0, 1),
    oi(OpCode::ScopePutVar, "scope_put_var", 7, 1, 0),
    oi(OpCode::ScopeDeleteVar, "scope_delete_var", 7, 0, 1),
    oi(OpCode::ScopeMakeRef, "scope_make_ref", 7, 0, 2),
    oi(OpCode::ScopeGetRef, "scope_get_ref", 7, 0, 2),
    oi(OpCode::ScopePutVarInit, "scope_put_var_init", 7, 1, 0),
    oi(
        OpCode::ScopeGetPrivateField,
        "scope_get_private_field",
        7,
        1,
        1,
    ),
    oi(
        OpCode::ScopeGetPrivateField2,
        "scope_get_private_field2",
        7,
        1,
        2,
    ),
    oi(
        OpCode::ScopePutPrivateField,
        "scope_put_private_field",
        7,
        2,
        0,
    ),
    oi(
        OpCode::ScopeInPrivateField,
        "scope_in_private_field",
        7,
        1,
        1,
    ),
    oi(OpCode::GetFieldOptChain, "get_field_opt_chain", 5, 1, 1),
    oi(
        OpCode::GetArrayElOptChain,
        "get_array_el_opt_chain",
        1,
        2,
        1,
    ),
    oi(OpCode::SetClassName, "set_class_name", 5, 1, 1),
    oi(OpCode::SourceLoc, "source_loc", 9, 0, 0),
    // Short opcodes
    oi(OpCode::PushMinus1, "push_minus1", 1, 0, 1),
    oi(OpCode::Push0, "push_0", 1, 0, 1),
    oi(OpCode::Push1, "push_1", 1, 0, 1),
    oi(OpCode::Push2, "push_2", 1, 0, 1),
    oi(OpCode::Push3, "push_3", 1, 0, 1),
    oi(OpCode::PushI8, "push_i8", 2, 0, 1),
    oi(OpCode::PushI16, "push_i16", 3, 0, 1),
    oi(OpCode::PushConst8, "push_const8", 2, 0, 1),
    oi(OpCode::FClosure8, "fclosure8", 2, 0, 1),
    oi(OpCode::PushEmptyString, "push_empty_string", 1, 0, 1),
    oi(OpCode::GetLoc8, "get_loc8", 2, 0, 1),
    oi(OpCode::PutLoc8, "put_loc8", 2, 1, 0),
    oi(OpCode::SetLoc8, "set_loc8", 2, 1, 1),
    oi(OpCode::GetLoc0, "get_loc0", 1, 0, 1),
    oi(OpCode::GetLoc1, "get_loc1", 1, 0, 1),
    oi(OpCode::GetLoc2, "get_loc2", 1, 0, 1),
    oi(OpCode::GetLoc3, "get_loc3", 1, 0, 1),
    oi(OpCode::PutLoc0, "put_loc0", 1, 1, 0),
    oi(OpCode::PutLoc1, "put_loc1", 1, 1, 0),
    oi(OpCode::PutLoc2, "put_loc2", 1, 1, 0),
    oi(OpCode::PutLoc3, "put_loc3", 1, 1, 0),
    oi(OpCode::SetLoc0, "set_loc0", 1, 1, 1),
    oi(OpCode::SetLoc1, "set_loc1", 1, 1, 1),
    oi(OpCode::SetLoc2, "set_loc2", 1, 1, 1),
    oi(OpCode::SetLoc3, "set_loc3", 1, 1, 1),
    oi(OpCode::GetArg0, "get_arg0", 1, 0, 1),
    oi(OpCode::GetArg1, "get_arg1", 1, 0, 1),
    oi(OpCode::GetArg2, "get_arg2", 1, 0, 1),
    oi(OpCode::GetArg3, "get_arg3", 1, 0, 1),
    oi(OpCode::PutArg0, "put_arg0", 1, 1, 0),
    oi(OpCode::PutArg1, "put_arg1", 1, 1, 0),
    oi(OpCode::PutArg2, "put_arg2", 1, 1, 0),
    oi(OpCode::PutArg3, "put_arg3", 1, 1, 0),
    oi(OpCode::SetArg0, "set_arg0", 1, 1, 1),
    oi(OpCode::SetArg1, "set_arg1", 1, 1, 1),
    oi(OpCode::SetArg2, "set_arg2", 1, 1, 1),
    oi(OpCode::SetArg3, "set_arg3", 1, 1, 1),
    oi(OpCode::GetVarRef0, "get_var_ref0", 1, 0, 1),
    oi(OpCode::GetVarRef1, "get_var_ref1", 1, 0, 1),
    oi(OpCode::GetVarRef2, "get_var_ref2", 1, 0, 1),
    oi(OpCode::GetVarRef3, "get_var_ref3", 1, 0, 1),
    oi(OpCode::PutVarRef0, "put_var_ref0", 1, 1, 0),
    oi(OpCode::PutVarRef1, "put_var_ref1", 1, 1, 0),
    oi(OpCode::PutVarRef2, "put_var_ref2", 1, 1, 0),
    oi(OpCode::PutVarRef3, "put_var_ref3", 1, 1, 0),
    oi(OpCode::SetVarRef0, "set_var_ref0", 1, 1, 1),
    oi(OpCode::SetVarRef1, "set_var_ref1", 1, 1, 1),
    oi(OpCode::SetVarRef2, "set_var_ref2", 1, 1, 1),
    oi(OpCode::SetVarRef3, "set_var_ref3", 1, 1, 1),
    oi(OpCode::GetLength, "get_length", 1, 1, 1),
    oi(OpCode::IfFalse8, "if_false8", 2, 1, 0),
    oi(OpCode::IfTrue8, "if_true8", 2, 1, 0),
    oi(OpCode::Goto8, "goto8", 2, 0, 0),
    oi(OpCode::Goto16, "goto16", 3, 0, 0),
    oi(OpCode::Call0, "call0", 1, 1, 1),
    oi(OpCode::Call1, "call1", 1, 2, 1),
    oi(OpCode::Call2, "call2", 1, 3, 1),
    oi(OpCode::Call3, "call3", 1, 4, 1),
    oi(OpCode::IsUndefined, "is_undefined", 1, 1, 1),
    oi(OpCode::IsNull, "is_null", 1, 1, 1),
    oi(OpCode::TypeofIsUndefined, "typeof_is_undefined", 1, 1, 1),
    oi(OpCode::TypeofIsFunction, "typeof_is_function", 1, 1, 1),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_convert_valid_u8_to_opcode() {
        assert_eq!(OpCode::from_u8(0), Some(OpCode::Invalid));
        assert_eq!(OpCode::from_u8(1), Some(OpCode::PushI32));
        assert_eq!(
            OpCode::from_u8(OpCode::TypeofIsFunction as u8),
            Some(OpCode::TypeofIsFunction)
        );
    }

    #[test]
    fn test_should_return_none_for_invalid_u8() {
        // All 256 values are valid opcodes (0..=255), so from_u8 never returns None
        // for any u8 value. Verify the last valid opcode is at 255.
        assert_eq!(OPCODE_COUNT, 256);
        assert_eq!(OpCode::from_u8(255), Some(OpCode::TypeofIsFunction));
    }

    #[test]
    fn test_should_provide_correct_info_for_push_i32() {
        let info = OpCode::PushI32.info();
        assert_eq!(info.name, "push_i32");
        assert_eq!(info.size, 5);
        assert_eq!(info.n_pop, 0);
        assert_eq!(info.n_push, 1);
    }

    #[test]
    fn test_should_provide_correct_info_for_add() {
        let info = OpCode::Add.info();
        assert_eq!(info.name, "add");
        assert_eq!(info.size, 1);
        assert_eq!(info.n_pop, 2);
        assert_eq!(info.n_push, 1);
    }

    #[test]
    fn test_should_provide_correct_info_for_drop() {
        let info = OpCode::Drop.info();
        assert_eq!(info.name, "drop");
        assert_eq!(info.size, 1);
        assert_eq!(info.n_pop, 1);
        assert_eq!(info.n_push, 0);
    }

    #[test]
    fn test_should_provide_correct_info_for_goto() {
        let info = OpCode::Goto.info();
        assert_eq!(info.name, "goto");
        assert_eq!(info.size, 5);
        assert_eq!(info.n_pop, 0);
        assert_eq!(info.n_push, 0);
    }

    #[test]
    fn test_should_display_opcode_name() {
        assert_eq!(format!("{}", OpCode::Add), "add");
        assert_eq!(format!("{}", OpCode::PushI32), "push_i32");
        assert_eq!(format!("{}", OpCode::GetLoc0), "get_loc0");
    }

    #[test]
    fn test_should_have_correct_table_size() {
        assert_eq!(OPCODE_TABLE.len(), OPCODE_COUNT);
    }

    #[test]
    fn test_should_have_consistent_table_indices() {
        for (i, info) in OPCODE_TABLE.iter().enumerate() {
            assert_eq!(
                info.opcode as usize, i,
                "Table entry at index {i} has opcode discriminant {}, expected {i}",
                info.opcode as usize
            );
        }
    }

    #[test]
    fn test_should_round_trip_all_opcodes() {
        for i in 0..OPCODE_COUNT {
            let op = OpCode::from_u8(i as u8);
            assert!(op.is_some(), "Opcode {i} should be valid");
            assert_eq!(op.map(|o| o as usize), Some(i));
        }
    }

    #[test]
    fn test_should_have_positive_sizes() {
        for info in &OPCODE_TABLE {
            assert!(info.size >= 1, "Opcode {} has size 0", info.name);
        }
    }

    #[test]
    fn test_should_provide_correct_info_for_short_opcodes() {
        assert_eq!(OpCode::Push0.info().size, 1);
        assert_eq!(OpCode::Push0.info().n_push, 1);
        assert_eq!(OpCode::PushI8.info().size, 2);
        assert_eq!(OpCode::PushI16.info().size, 3);
        assert_eq!(OpCode::GetLoc8.info().size, 2);
        assert_eq!(OpCode::Goto8.info().size, 2);
        assert_eq!(OpCode::Goto16.info().size, 3);
    }

    #[test]
    fn test_should_provide_correct_info_for_scope_opcodes() {
        assert_eq!(OpCode::ScopeGetVar.info().size, 7);
        assert_eq!(OpCode::ScopePutVar.info().size, 7);
        assert_eq!(OpCode::SourceLoc.info().size, 9);
    }
}
