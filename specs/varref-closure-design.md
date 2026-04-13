# VarRef Closure Capture Architecture

Design spec for proper closure variable capture using QuickJS-style VarRef indirection cells.

## Problem Statement

rjs currently captures closure variables by copying locals at closure-creation time or by
exporting/importing through the global variable map. Neither approach correctly handles:

- **Shared mutable bindings**: Two closures created in the same scope that read/write the
  same variable must see each other's mutations.
- **Loop `let` bindings**: Each iteration of `for (let i = 0; ...)` must create a fresh
  binding visible only to closures created in that iteration.
- **Arrow `this`**: Arrow functions must lexically capture `this` from their enclosing
  function, not from the call site.
- **Block-scoped `let`/`const`**: Variables declared with `let`/`const` inside blocks must
  be detached (closed over) when the block exits, while `var` variables live for the entire
  function.

QuickJS solves all of these with a single mechanism: **`JSVarRef`** -- an indirection cell
that starts pointing at a stack slot and is "detached" (copied to the heap) when the
declaring scope exits.

## Architecture Overview

```
 Before scope exit:                After scope exit (detached):

 +-----------+                     +-----------+
 | VarRef    |                     | VarRef    |
 |  .value --+---> stack[3]       |  .value --+---> heap cell (owned)
 +-----------+                     +-----------+
       ^                                 ^
       |                                 |
  closure.var_refs[0]               closure.var_refs[0]
```

## Detailed Design

### 1. VarRef Cell

A `VarRef` is a heap-allocated indirection cell. Multiple closures can share the same
`VarRef` for the same binding.

```rust
/// Indirection cell for a captured variable.
///
/// While the declaring scope is live, `value` points into the frame's
/// `locals` array (via raw pointer). When the scope exits, the value is
/// copied to `detached_value` and `value` is redirected there.
///
/// QuickJS reference: `JSVarRef` in quickjs.h
pub struct VarRef {
    /// The current value. Starts as a pointer to a stack local;
    /// becomes a pointer to `detached_value` after detachment.
    value: *mut JsValue,
    /// Storage for the detached value (heap-owned copy).
    detached_value: JsValue,
    /// Whether this VarRef has been detached from the stack.
    is_detached: bool,
}

impl VarRef {
    /// Create a new VarRef pointing at the given stack slot.
    fn new_on_stack(slot: *mut JsValue) -> Self {
        Self {
            value: slot,
            detached_value: JsValue::UNDEFINED,
            is_detached: false,
        }
    }

    /// Read the current value (follows the indirection).
    fn get(&self) -> JsValue {
        // SAFETY: value always points to a valid JsValue --
        // either a live stack slot or self.detached_value.
        unsafe { *self.value }
    }

    /// Write a new value (follows the indirection).
    fn set(&mut self, val: JsValue) {
        unsafe { *self.value = val; }
    }

    /// Detach from the stack: copy the current value into owned storage
    /// and redirect the pointer. Called when the declaring scope exits.
    fn detach(&mut self) {
        if !self.is_detached {
            self.detached_value = unsafe { *self.value };
            self.value = std::ptr::addr_of_mut!(self.detached_value);
            self.is_detached = true;
        }
    }
}
```

VarRefs are reference-counted (`Rc<RefCell<VarRef>>`) so multiple closures can share them.
They are stored in a per-closure `var_refs: Vec<Rc<RefCell<VarRef>>>` array.

### 2. Compiler Capture Analysis

The compiler (parser) must detect which variables are captured by inner functions and emit
VarRef-based opcodes instead of direct local access.

#### 2.1 Analysis Pass

After parsing a function body but before emitting bytecode, scan all nested function
definitions for variable references:

1. For each nested function, collect all `GetLocal`/`SetLocal` references that target
   variables in an outer scope (parent, grandparent, etc.).
2. Mark those variables as **captured** in the declaring function's metadata.
3. For each captured variable, assign a **var_ref index** in the declaring function.

Data structures:

```rust
/// Added to ParsedFunction:
struct ClosureVar {
    /// Name of the captured variable (for debugging).
    name: String,
    /// Whether this variable comes from the immediate parent or a further ancestor.
    /// If from a further ancestor, the parent must also have a VarRef for it
    /// (transitive capture).
    is_local: bool,
    /// For is_local=true: the local slot index in the parent function.
    /// For is_local=false: the var_ref index in the parent function.
    parent_idx: u16,
    /// Whether this is a let/const binding (needs block-scope detachment).
    is_lexical: bool,
}

/// Added to ParsedFunction:
pub closure_vars: Vec<ClosureVar>,
/// Bitmap of local slots that are captured by at least one inner function.
pub captured_locals: Vec<bool>,
```

#### 2.2 Opcode Emission

For variables in the current function that are captured:
- Replace `GetLocal <idx>` with `GetVarRef <var_ref_idx>` (read through indirection cell).
- Replace `SetLocal <idx>` with `SetVarRef <var_ref_idx>` (write through indirection cell).

For variables accessed from an inner function:
- The inner function uses `GetVarRef <idx>` / `SetVarRef <idx>` where `idx` is the
  position in its own `closure_vars` array.

QuickJS reference: `resolve_scope_var` in quickjs.c -- walks the scope chain and
converts `ScopeGetVar`/`ScopePutVar` into either `GetLocal`/`SetLocal` (not captured)
or `GetVarRef`/`SetVarRef` (captured).

### 3. Closure Creation (MakeClosure)

When `MakeClosure` executes, it creates the closure's VarRef array by either:

1. **Reusing** an existing VarRef from the parent (for transitive captures where
   `is_local=false` in the `ClosureVar`), or
2. **Creating** a new VarRef pointing at the parent's local slot (for direct captures
   where `is_local=true` in the `ClosureVar`).

```
exec_make_closure:
    let func = &functions[func_idx];
    let mut var_refs = Vec::with_capacity(func.closure_vars.len());
    for cv in &func.closure_vars {
        if cv.is_local {
            // Direct capture: create VarRef pointing at parent's stack slot.
            // If the parent already has a VarRef for this slot (because another
            // closure also captured it), reuse that VarRef instead.
            let vr = get_or_create_var_ref(state, cv.parent_idx);
            var_refs.push(vr);
        } else {
            // Transitive capture: reuse parent's VarRef.
            let vr = state.var_refs[cv.parent_idx as usize].clone();
            var_refs.push(vr);
        }
    }
    // Store var_refs on the closure object.
```

This is equivalent to QuickJS's `js_closure` function (~line 18300 in quickjs.c).

### 4. Scope Exit Detachment (close_var_refs)

When a function returns or a block scope exits, all VarRefs that point into the
about-to-be-destroyed stack frame must be detached.

#### 4.1 Function Return

At the end of `call_parsed_function`, before the frame is dropped:

```
close_var_refs(state):
    for vr in &state.active_var_refs {
        vr.borrow_mut().detach();
    }
```

The `active_var_refs` list tracks all VarRefs created during this function's execution
that point into its local slots.

#### 4.2 Block Scope Exit

For `let`/`const` variables declared inside blocks (`if`, `for`, `{ }`, etc.), the
compiler must emit a `CloseLocals` instruction at the block's exit point that detaches
VarRefs for the block-scoped variables:

```
Op::CloseLocals <first_local> <count>
    for each local in first_local..first_local+count:
        if local has an active VarRef:
            var_ref.detach()
```

This handles the critical `for (let i = 0; ...)` case: each iteration creates fresh
locals for the loop variable, and `CloseLocals` at the end of each iteration detaches
them so closures created during that iteration retain their own copy.

QuickJS reference: `close_var_refs` in quickjs.c -- walks the active VarRef list and
detaches any whose stack slot falls within the closing range.

### 5. Arrow Function `this` Capture

Arrow functions must lexically inherit `this` from their enclosing function. With VarRef,
this becomes straightforward:

1. The compiler treats `this` as a synthetic local variable (e.g., slot 0 or a dedicated
   hidden local `.this`) in every function that contains arrow functions.
2. Arrow function definitions include `.this` in their `closure_vars`.
3. When the arrow function accesses `this`, it reads through `GetVarRef` for the `.this`
   capture slot.
4. `MakeClosure` for the arrow function creates/reuses a VarRef pointing at the parent's
   `.this` local.

This eliminates the need for special `this`-inheritance logic in the call dispatcher --
it falls out naturally from the VarRef mechanism.

QuickJS reference: In QuickJS, `this` is stored as `var_refs[0]` in arrow functions.
The `resolve_scope_var` pass recognizes `this` as a special variable and routes it
through VarRef capture.

### 6. Block Scoping with VarRef

`let` and `const` declarations inside blocks need special treatment:

#### 6.1 Temporal Dead Zone (TDZ)

Variables declared with `let`/`const` must throw `ReferenceError` when accessed before
their declaration. Implementation:

1. Initialize the local slot to a sentinel value (`JsValue::TDZ_SENTINEL` or a
   special uninitialized marker).
2. `GetVarRef` / `GetVarRefCheck` checks for the sentinel and throws if found.
3. The actual `let`/`const` initializer writes the real value via `SetVarRef`.

#### 6.2 Loop Scoping

For `for (let i = 0; i < n; i++)`:

1. At the start of each iteration body, emit `CloseLocals` for the previous iteration's
   loop variables (detaches old VarRefs).
2. Allocate fresh locals for the loop variables.
3. Copy the updated values from the previous iteration into the fresh locals.

This ensures each iteration's closures capture an independent copy of `i`.

#### 6.3 Switch/Block Scoping

For `{ let x = 1; ... }` blocks:

1. The compiler tracks the first local index and count of block-scoped variables.
2. At block exit, emit `CloseLocals <first> <count>`.
3. After `CloseLocals`, the local slots are available for reuse by subsequent blocks.

## Implementation Phases

### Phase 1: Core VarRef Infrastructure (Priority: High)

1. Add `VarRef` struct to `crates/vm/src/` (new file `var_ref.rs`).
2. Add `var_refs: Vec<Rc<RefCell<VarRef>>>` to `CallFrame`.
3. Add `active_var_refs: Vec<Rc<RefCell<VarRef>>>` to `CallFrame` for tracking.
4. Implement `GetVarRef` / `SetVarRef` opcode handlers in the interpreter.
5. Implement `close_var_refs` called at function return.

### Phase 2: Compiler Capture Analysis (Priority: High)

1. Add `ClosureVar` and `captured_locals` to `ParsedFunction`.
2. Implement capture analysis in the parser: after parsing each function body, walk
   nested functions to detect captured variables.
3. Emit `GetVarRef`/`SetVarRef` for captured variable access.
4. Emit `MakeClosure` with closure_var metadata.

### Phase 3: Block Scoping (Priority: Medium)

1. Add `CloseLocals` opcode.
2. Emit `CloseLocals` at block exit for `let`/`const` variables.
3. Implement `for (let ...)` per-iteration copy semantics.
4. TDZ sentinel value for `let`/`const` before initialization.

### Phase 4: Arrow `this` (Priority: Medium)

1. Treat `this` as a capturable `.this` hidden local.
2. Arrow function `closure_vars` includes `.this`.
3. Remove special-case arrow `this` inheritance from call dispatcher.

### Phase 5: Optimization (Priority: Low)

1. Short-form opcodes: `GetVarRef0`..`GetVarRef3`, `SetVarRef0`..`SetVarRef3`.
2. Avoid VarRef allocation for variables captured but never mutated after capture
   (copy capture optimization).
3. Inline VarRef access for non-detached refs (fast path).

## QuickJS Reference Map

| QuickJS | rjs equivalent |
|---------|---------------|
| `JSVarRef` struct | `VarRef` struct |
| `JSClosureVar` | `ClosureVar` |
| `js_closure` (create closure) | `exec_make_closure` |
| `close_var_refs` (detach on scope exit) | `close_var_refs` |
| `resolve_scope_var` (compiler analysis) | capture analysis pass in parser |
| `OP_get_var_ref` / `OP_put_var_ref` | `GetVarRef` / `SetVarRef` |
| `get_var_ref` runtime helper | `VarRef::get` |
| `put_var_ref` runtime helper | `VarRef::set` |
| `OP_close_loc` | `CloseLocals` |

## Test262 Impact Estimate

Based on the remaining-gaps analysis, proper VarRef implementation would unlock:

- ~200 tests: closure mutation visibility (shared bindings)
- ~150 tests: `for (let ...)` loop capture
- ~100 tests: arrow function `this` in nested contexts
- ~50 tests: TDZ enforcement for `let`/`const`
- ~50 tests: block-scoped closures in switch/if blocks

**Total estimated impact: ~550 additional test262 passes.**
