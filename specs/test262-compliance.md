# Test262 Full Compliance Spec

## Current State

- **329 passed**, 161 failed, 2361 skipped out of 2851 scanned tests
- Scanning 43 directories under `language/literals`, `language/expressions`, `language/statements`
- Engine supports: arithmetic, bitwise, comparison, logical ops, var/let/const, if/while/for, functions, typeof, objects, strings

## Root Cause Analysis

### Category A: Test Runner Over-Skipping (false skips)

These tests are skipped by the runner but should be runnable with engine fixes:

| Skip Reason | Count | Root Cause | Fix |
|---|---|---|---|
| `unsupported flag: generated` | ~843 | Runner treats `generated` as unsupported flag, but it's just metadata | Remove from `UNSUPPORTED_FLAGS` |
| `unsupported flag: onlyStrict` | 149 | Runner skips strict-only tests | Remove from `UNSUPPORTED_FLAGS`; run test normally (our engine already enforces some strict semantics) |
| `unsupported flag: noStrict` | 135 | Runner skips noStrict tests | Remove from `UNSUPPORTED_FLAGS` |
| `uses new Constructor()` | 414 | Pattern `new X(...)` detected in source | Implement `new` operator properly (Task B1) |
| `uses try/catch` | 164 | Pattern `try {` detected in source | Implement try/catch/throw properly (Task B2) |
| `uses NaN/Infinity globals` | 108 | Pattern `NaN`/`Infinity` detected | Add global constants (Task B3) |
| `uses eval()` | 128 | Pattern `eval(` detected | Implement eval() (Task B4) |
| `uses global conversion functions` | 64 | `Boolean()`/`Number()`/`String()` detected | Implement as callable functions (Task B5) |
| `uses delete operator` | 63 | `delete ` detected | Implement delete (Task B6) |
| `uses with statement` | 197 | `with ` detected | Implement with (Task B7) |
| `uses built-in methods` | 18 | `.length`/`.toString()`/etc detected | Implement core prototype methods (Task B8) |
| `uses built-in objects` | 103 | `Math.`/`JSON.`/`Number.` detected | Wire built-in objects to globals (Task B9) |
| `uses for-in` | 6 | for-in loops | Implement for-in (Task B10) |
| `uses for-of` | 29 | for-of loops | Implement for-of with iterators (Task B11) |
| `uses switch` | 1 | switch statement | Fix switch implementation (Task B12) |
| `uses prototype chain` | 4 | `.prototype`/`__proto__` | Implement prototype chain (Task B13) |
| `unsupported feature: destructuring-binding` | 470 | Feature flag | Implement destructuring (Task C1) |
| `unsupported feature: destructuring-assignment` | 90 | Feature flag | Implement destructuring (Task C1) |
| `unsupported feature: BigInt` | 135 | Feature flag | Implement BigInt (Task C2) |
| `unsupported feature: Symbol.iterator` | 94 | Feature flag | Implement Symbol + iterators (Task C3) |
| `unsupported feature: generators` | 86 | Feature flag | Implement generators (Task C4) |
| `unsupported feature: class-fields-private` | 52 | Feature flag | Implement private fields (Task C5) |
| `unsupported feature: arrow-function` | in skip list | Feature flag | Remove from skip list (already implemented!) |
| `unsupported feature: let` | in skip list | Feature flag | Remove (already implemented) |
| `unsupported feature: const` | 4 | Feature flag | Remove (already implemented) |
| `unsupported feature: optional-chaining` | 4 | Feature flag | Remove (already implemented) |
| `unsupported feature: coalesce-expression` | 22 | Feature flag | Remove (already implemented) |
| `unsupported feature: numeric-separator-literal` | 65 | Feature flag | Remove (already implemented) |
| `unsupported feature: template` | in skip list | Feature flag | Implement template literals (Task C6) |
| `unsupported feature: default-parameters` | in skip list | Feature flag | Implement default params (Task C7) |
| `unsupported feature: rest-parameters` | in skip list | Feature flag | Implement rest params (Task C8) |
| `unsupported feature: spread` | in skip list | Feature flag | Implement spread (Task C9) |
| `unsupported feature: super` | in skip list | Feature flag | Implement super (Task C10) |

### Category B: 161 Test Failures (engine bugs)

| Failure Reason | Count | Root Cause | Fix |
|---|---|---|---|
| Expected parse error but succeeded | 120 | Parser too permissive | Task D1: Make parser reject invalid syntax |
| Assertion failures | 52 | Missing type coercion in operators | Task D2: Implement full type coercion |
| Timeout/infinite loop | 18 | Bugs in loop condition evaluation | Task D3: Debug specific tests |
| Stack underflow | 11 | Bytecode emission bugs for compound assignment on computed properties | Task D4: Fix compound assignment on `obj[key]` |
| Lex errors on valid strings | ~30 | Lexer doesn't handle some Unicode escape forms | Task D5: Fix lexer escape handling |
| Missing globals (String, Function, etc.) | ~15 | No global constructor bindings | Covered by Task B5 |
| Parser rejecting valid syntax | ~10 | `let` as identifier, `get`/`set` in objects, labeled statements | Task D6: Fix parser edge cases |

## Implementation Tasks (Priority Order)

### Tier 1: Fix Runner + Quick Wins (est. +800 tests unlocked)

#### T1.1: Fix test runner false skips
- Remove `generated`, `onlyStrict`, `noStrict` from `UNSUPPORTED_FLAGS`
- Remove `numeric-separator-literal`, `coalesce-expression`, `let`, `const`, `optional-chaining`, `arrow-function` from `UNSUPPORTED_FEATURES`
- Remove source-pattern skips for patterns we now handle (try/catch after B2, new after B1, etc.)

#### T1.2: Fix parser accepting invalid syntax (120 failures)
- Track `let`/`const` bindings and reject duplicate declarations in same scope
- Reject `class` as expression statement in non-strict contexts where invalid
- Reject assignment to non-assignable targets (e.g., `1 = 2`, `"x" = 3`)
- Reject `0` prefixed octal literals in strict mode
- Reject duplicate parameter names in strict mode
- Reject `eval`/`arguments` as assignment targets in strict mode

### Tier 2: Core Language Features (est. +600 tests unlocked)

#### T2.1: try/catch/throw/finally (164 skips + enables most assertion tests)
**Parser**: Already emits `Op::PushCatch`, `Op::PopCatch`, `Op::Throw`, `Op::GetException`, `Op::EnterFinally`, `Op::LeaveFinally`.

**Interpreter**: Add to `VmState`:
```rust
struct CatchHandler {
    catch_pc: usize,      // PC to jump to on exception
    stack_depth: usize,    // Stack depth to restore
    finally_pc: Option<usize>, // PC of finally block (if any)
}
catch_stack: Vec<CatchHandler>,
current_exception: JsValue,
```

When `Op::Throw` executes:
1. Pop the thrown value
2. If `catch_stack` is empty, return `Err(JsError::Exception)` and store value
3. Otherwise, pop the nearest `CatchHandler`, restore stack depth, push thrown value, jump to `catch_pc`

When any `Err(JsError::*)` occurs in the interpreter:
1. Convert to a JS exception value
2. Follow same path as throw

`Op::PushCatch <offset>`: Push `CatchHandler { catch_pc: pc + offset, stack_depth: stack.len() }`
`Op::PopCatch`: Pop the handler (try block completed normally)
`Op::GetException`: Push `current_exception` onto stack

#### T2.2: `new` operator (414 skips)
**Parser**: Already emits `Op::New <u16 argc>`.

**Interpreter**:
1. Pop constructor + args from stack
2. If constructor is a user-defined function:
   a. Create a new empty object
   b. Set its prototype to `constructor.prototype` (if exists, otherwise `Object.prototype`)
   c. Execute the function with `this` = new object
   d. If function returns an object, use that; otherwise use the new object
3. If constructor is a built-in (Test262Error, Error, etc.):
   a. Create an object with a `message` property from first argument
4. Push the result object

For Test262Error specifically (used by all tests):
- Create an object with `message` property set to the first argument

#### T2.3: Global constants and functions (108 skips)
Add to `exec_get_global`:
```
"NaN" -> JsValue::new_float64(f64::NAN)
"Infinity" -> JsValue::new_float64(f64::INFINITY)
"undefined" -> JsValue::UNDEFINED
"isNaN" -> built-in function
"isFinite" -> built-in function
"parseInt" -> built-in function
"parseFloat" -> built-in function
"Boolean" -> built-in constructor/function
"Number" -> built-in constructor/function
"String" -> built-in constructor/function
"Object" -> built-in constructor
"Array" -> built-in constructor
"Error" -> built-in constructor
"TypeError" -> built-in constructor
"RangeError" -> built-in constructor
"ReferenceError" -> built-in constructor
"SyntaxError" -> built-in constructor
"Test262Error" -> built-in constructor (for test harness)
"Math" -> object with math methods
```

Built-in functions can be represented as special JsValues with a `BuiltinId`:
```rust
#[derive(Debug, Clone, Copy)]
enum BuiltinId {
    IsNaN, IsFinite, ParseInt, ParseFloat,
    BooleanCtor, NumberCtor, StringCtor,
    ObjectCtor, ArrayCtor,
    ErrorCtor, TypeErrorCtor, RangeErrorCtor, ...
    MathAbs, MathFloor, MathCeil, ...
}
```

Store as `JsValue::new_int(-(builtin_id as i32 + 100))` or use a dedicated tag.

When `Op::Call` encounters a built-in function ID, dispatch to the Rust implementation.

#### T2.4: eval() (128 skips)
When `Op::Call` is executed with the `eval` built-in:
1. Get the argument (a string)
2. Parse it with `Parser::new(source)`
3. Execute the resulting bytecode in the CURRENT scope (same locals)
4. Return the result

This is "direct eval" - the most common pattern in Test262 tests.

#### T2.5: Type coercion in operators (52 assertion failures)
In the interpreter's arithmetic/comparison handlers, implement ECMAScript's `ToPrimitive`, `ToNumber`, `ToString`:

**Add operator**:
- Both int/float: numeric addition (already works)
- Either string: string concatenation (convert other to string)
- Bool `true` + Bool `true`: coerce to numbers (1 + 1 = 2)
- `null` coerces to `0`, `undefined` coerces to `NaN`

**Comparison operators**:
- String comparison: lexicographic
- Mixed types: coerce to numbers via `ToNumber`
- `null`/`undefined` comparisons per spec

**Equality operators**:
- `==`: Abstract equality (null == undefined, bool coerces to number, string coerces to number)
- `===`: No coercion (already mostly works, but need int/float cross-comparison)

Use the existing `rjs_builtins::coerce` module functions.

#### T2.6: String operations
- String `+` concatenation: when either operand is a string, convert other to string and concatenate
- String `.length` property: return the string length
- String comparison: `<`, `>`, `<=`, `>=` should compare lexicographically
- `toString()` method: convert value to string representation

#### T2.7: delete operator (63 skips)
`delete obj.prop` should remove the property from the object and return `true`.
`delete identifier` in non-strict mode returns `true` for global vars (but doesn't actually delete), `false` otherwise.

### Tier 3: Control Flow & Syntax (est. +300 tests unlocked)

#### T3.1: switch statement (1 skip + needed by many tests)
Parser already partially handles switch. Interpreter needs:
- Evaluate the discriminant
- For each case, evaluate the case expression and compare with `===`
- Fall through to next case if no break
- Default case handling

#### T3.2: for-in statement (6 skips)
`for (var key in obj)` iterates over enumerable property names.
- Parser: handle `for (var x in expr)` syntax
- Interpreter: iterate over object's `simple_props` keys

#### T3.3: with statement (197 skips)
`with (obj) { ... }` makes obj's properties available as variables.
This is complex and deprecated in strict mode. For non-strict tests:
- Push a "with scope" that's checked before local/global lookup
- Remove after the with block

#### T3.4: Labeled statements + break/continue with labels
Some tests use `label: for/while` with `break label` / `continue label`.

#### T3.5: Fix lexer Unicode escape handling (~30 failures)
- Handle `\u{HHHHH}` escapes in strings (5+ hex digits for supplementary planes)
- Handle lone surrogates in `\uHHHH` escapes correctly
- Handle line continuations in all string types

### Tier 4: Object System (est. +500 tests unlocked)

#### T4.1: Prototype chain
Every object has a `__proto__` link to its prototype. Property lookup traverses the chain:
```
obj.x -> obj.simple_props["x"] -> obj.__proto__.simple_props["x"] -> ...
```

Default prototypes:
- `Object.prototype` (base of all objects)
- `Function.prototype` (for functions)
- `Array.prototype` (for arrays)
- Error prototypes for each error type

#### T4.2: instanceof operator
`a instanceof B` checks if `B.prototype` exists in `a`'s prototype chain.

#### T4.3: Object.keys/values/entries, Object.create, Object.defineProperty
Needed by many tests.

#### T4.4: Array operations
Arrays need `.length`, `.push()`, `.pop()`, indexing with `[]`, and proper `typeof` ("object").

### Tier 5: Advanced Features (est. +600 tests unlocked)

#### T5.1: Destructuring (470 + 90 skips)
- Array destructuring: `var [a, b] = [1, 2]`
- Object destructuring: `var {x, y} = {x: 1, y: 2}`
- Nested: `var {a: [b, c]} = {a: [1, 2]}`
- Defaults: `var {x = 1} = {}`
- Rest: `var [first, ...rest] = [1, 2, 3]`

#### T5.2: Template literals (feature flag)
- Template strings with expressions: `` `hello ${name}` ``
- Tagged templates: `` tag`text ${expr}` ``

#### T5.3: Default/rest parameters
- `function f(x = 1) {}`
- `function f(...args) {}`

#### T5.4: Spread syntax
- `f(...args)`
- `[...arr]`
- `{...obj}`

#### T5.5: Classes
- Class declarations and expressions
- Constructor, methods, static methods
- Extends and super
- Private fields (#name)

#### T5.6: Generators and iterators
- `function*` generator functions
- `yield` expression
- `Symbol.iterator` protocol
- `for-of` loop

#### T5.7: BigInt (135 skips)
- BigInt literal syntax (`123n`)
- BigInt arithmetic operations
- BigInt comparison

### Tier 6: Symbols, Async, Proxies (est. +200 tests unlocked)

#### T6.1: Symbol
- `Symbol()` constructor
- Well-known symbols: `Symbol.iterator`, `Symbol.toPrimitive`, `Symbol.toStringTag`
- Symbol property keys

#### T6.2: Async/await
- async functions
- await expression
- Promise integration

#### T6.3: Proxy/Reflect
- Proxy handler traps
- Reflect methods

## Implementation Order (Maximum Test Impact)

| Phase | Tasks | Est. New Passes | Cumulative |
|---|---|---|---|
| P1 | T1.1 (fix runner) + T1.2 (fix parser strictness) | +200 | ~530 |
| P2 | T2.1 (try/catch) + T2.2 (new) + T2.3 (globals) | +400 | ~930 |
| P3 | T2.4 (eval) + T2.5 (coercion) + T2.6 (strings) | +250 | ~1180 |
| P4 | T2.7 (delete) + T3.1-T3.5 (control flow) | +200 | ~1380 |
| P5 | T4.1-T4.4 (object system) | +300 | ~1680 |
| P6 | T5.1-T5.4 (destructuring, templates, rest/spread) | +400 | ~2080 |
| P7 | T5.5-T5.7 (classes, generators, BigInt) | +350 | ~2430 |
| P8 | T6.1-T6.3 (symbols, async, proxies) | +200 | ~2630 |
| P9 | Remaining edge cases, compliance fixes | +200 | ~2830 |

## Key Architectural Decisions

### Built-in Function Dispatch
Use a `BuiltinId` enum stored in JsValue. When the interpreter calls a function and detects a built-in ID, dispatch to a Rust function. This avoids needing to compile JS for built-in behavior.

### Prototype Chain
Add `proto: Option<*mut JsObject>` to `JsObject`. Property lookup: check `simple_props` first, then walk `proto` chain. This is the V8/QuickJS approach.

### Error Objects
All Error types are just objects with `message` and `name` properties. `new Error("msg")` creates `{ message: "msg", name: "Error" }`. `instanceof Error` checks prototype chain.

### eval() Implementation
Parse the eval argument as a script, execute in a new VmState that shares the parent's locals array (direct eval has access to enclosing scope). Return the completion value.

### String Concatenation
When `Add` encounters a string operand:
1. Coerce the other operand to string (`ToString`)
2. Allocate a new JsString with the concatenated content
3. Return as `JsValue::new_ptr(JsTag::String, ...)`

Use the existing `JsString::concat()` method from `rjs_core`.
