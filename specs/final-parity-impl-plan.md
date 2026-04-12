# Final Parity Implementation Plan: Exhaustive Test262 Failure Analysis

## Executive Summary

**Current state** (as of 2026-04-10):
- **27,031 passed**, **9,081 failed**, **1,143 skipped** (total: 37,255 tests)
- Language tests: 17,252 passed, 2,363 failed, 144 skipped
- Built-in tests: ~9,779 passed, ~6,718 failed, ~999 skipped

### Error Type Distribution

| Error Type | Count | % |
|---|---|---|
| Unexpected exception (assertion failure) | 8,257 | 90.9% |
| Expected parse error not raised (early errors) | 735 | 8.1% |
| Child killed by signal (crash/OOM) | 46 | 0.5% |
| Timeout (infinite loop) | 43 | 0.5% |

### Top-Level Failure Distribution

| Category | Failed | Key Issues |
|---|---|---|
| TypedArray (+ TypedArrayConstructors) | 1,978 | Resizable buffers, detached buffer checks, species, property model |
| Array | 928 | Generic object coercion, fromAsync, species constructor |
| RegExp | 755 | Regex literal parsing, modifiers, unicodeSets, named groups, exec edge cases |
| Object | 600 | defineProperty ToPropertyKey, create, property descriptors |
| String | 483 | Method edge cases, locale methods |
| language/statements | 903 | with, class elements, for-of break, early errors |
| language/expressions | 1,167 | dstr fn-name, class, super, compound-assignment, early errors |
| Iterator | 354 | Iterator helpers not implemented |
| Promise | 220 | Species, microtask ordering, allSettled/all/any/race edge cases |
| Date | 207 | Formatting, locale, setter edge cases |
| Function | 197 | toString source preservation, bind, length/name |
| DataView | 174 | Resizable buffer support |
| Math | 123 | Property descriptor model (not real objects) |
| Set / Map | 138 | Species, property model, method edge cases |
| Symbol | 57 | Well-known symbols, Symbol.for/keyFor edge cases |
| Reflect | 48 | Method implementations incomplete |
| WeakMap / WeakSet | 68 | Iterable constructor, property model |
| BigInt | 39 | asIntN/asUintN edge cases |
| NativeErrors | 50 | Property model, prototype chain |
| Other | ~300 | JSON, Error, FinalizationRegistry, WeakRef, etc. |

---

## Root Cause Analysis

### Theme A: Regex Literal Parsing (est. ~800 tests)

**What's broken**: The lexer (`crates/parser/src/lexer.rs`, `scan_slash()`) always treats `/` as division operator. It never scans regex literals. This means `var r = /foo/;`, `/\t/.exec(...)`, and any code using regex literal syntax fails with "unexpected token: /".

**How many tests affected**: ~800+ tests across:
- `built-ins/RegExp/` (286 direct + 63 exec + 31 test = ~380)
- `language/statementList/` (20 tests are regex literal syntax tests)
- `built-ins/String/prototype/match|replace|split|search` (many use regex literals)
- `language/expressions/` scattered tests using regex literals

**QuickJS reference**: `quickjs.c:21972` `js_parse_regexp()` - scans regex body between `/` markers, handles character classes `[...]`, escape sequences. Called from parser at lines 24242, 26200 when context indicates regex (after `=`, `,`, `(`, `[`, `!`, `~`, operators, keywords, semicolons, or at statement start).

**rjs fix**:
1. Add `scan_regex_literal()` to `crates/parser/src/lexer.rs` that scans `/pattern/flags`
2. Add context-aware disambiguation in the parser: when a `/` is encountered in expression-start position (not after an identifier, `)`, `]`, or number literal), parse as regex literal instead of division
3. Emit `Token::RegExp { pattern, flags }` to the parser
4. In the bytecode compiler, compile regex literals into `new RegExp(pattern, flags)` calls

**Effort**: L (regex/division disambiguation is the hard part)

---

### Theme B: Built-in Property Model (est. ~1,400 tests)

**What's broken**: Built-in objects (Math, JSON, constructors like Set, Map, Array, etc.) are implemented as tagged `BuiltinFn` values dispatched through `MethodId`, not as real `JsObject` instances. This means:

1. `Object.getOwnPropertyDescriptor(Set, "length")` returns `undefined` (constructor `.length` not exposed)
2. `Object.getOwnPropertyDescriptor(Set, "name")` returns `undefined` (constructor `.name` not exposed)
3. `Object.getOwnPropertyDescriptor(Math, "E")` returns `undefined` (Math constants not own properties)
4. `verifyProperty()` checks fail on all built-in functions/constructors
5. `Object.getOwnPropertyDescriptor(Array.prototype, "map")` returns `undefined` (method descriptors missing)

**How many tests affected**: ~1,400 tests
- `/name.js` tests: ~456
- `/length.js` tests: ~410
- `prop-desc.js` tests: ~325
- Additional `verifyProperty` / `verifyWritable` / `verifyConfigurable` tests: ~200+

**QuickJS reference**: QuickJS creates real `JSObject` instances for every built-in. Properties are added with `JS_SetPropertyStr` / `JS_DefinePropertyValueStr` with correct attributes during initialization (`js_math_obj_init`, `js_array_funcs`, etc.).

**rjs fix**:
1. During runtime initialization, create real `JsObject` instances for every built-in namespace (Math, JSON) and constructor (Array, Set, Map, etc.)
2. Add `.length` (non-writable, non-enumerable, configurable) and `.name` (non-writable, non-enumerable, configurable) properties to every built-in function
3. Add `.prototype` property to constructors with correct attributes
4. Add `Symbol.species` getter to Array, Map, Set, Promise, RegExp, TypedArray, ArrayBuffer
5. Migrate from `BuiltinFn` dispatch to property-on-object dispatch for built-in property access

**Effort**: XL (fundamental architecture change - need to create ~200+ JsObject instances with correct property descriptors)

---

### Theme C: With Statement Scope Capture (est. ~124 tests)

**What's broken**: The `with` statement pushes objects onto `state.with_stack`, and variable lookup checks this stack. However:

1. The `with_stack` is NOT propagated to child function frames (all new frames start with `with_stack: Vec::new()`). So closures created inside `with` cannot access the with-scope.
2. The `set_with_stack_property` function only sets properties on existing keys but doesn't create new ones on the with object when the property doesn't exist.
3. Compound assignments inside `with` don't correctly handle the case where getter deletes the property.

**How many tests affected**: 124 tests
- `language/statements/with/`: 98 tests (91 runtime, 6 parse errors, 1 timeout)
- `language/expressions/compound-assignment/`: 26+ tests involving `with`

**QuickJS reference**: `quickjs.c` uses `OP_with_get_var` / `OP_with_put_var` opcodes that dynamically resolve through the scope chain including with objects. Closures capture `var_refs` which include with-scope references. The with object is part of the environment record chain, not a separate stack.

**rjs fix**:
1. Propagate `with_stack` to child function frames (closures capture the with scope)
2. In `set_with_stack_property`, when property doesn't exist on any with-scope object, create it on the innermost with object (per spec)
3. Fix compound assignment to re-evaluate the reference after the getter side effect

**Effort**: M

---

### Theme D: Early Error Detection (est. ~735 tests)

**What's broken**: The parser does not detect many cases that the spec requires as early (parse-time) errors. The test runner reports "expected parse error but parsing succeeded" for 735 tests.

**Subcategories**:

| Early Error Category | Count | Description |
|---|---|---|
| Destructuring assignment invalid targets | 95 | `[arguments] = []` in strict mode, `[eval] = []`, yield/await as binding |
| Arrow function parameter errors | 65 | Duplicate params, yield/await as param names |
| Object method-definition errors | 41 | Duplicate params in strict, escaped keywords (`async` as `\u0061sync`) |
| Class element errors | 124 | Invalid private names, `arguments` in field initializers, `#constructor` |
| If/while/for with function declarations | 46 | `if (true) async function f() {}` (not allowed) |
| Block-scope redeclaration | 15 | `let x; let x;` in same block |
| Strict mode reserved words | 20 | `yield`, `eval`, `arguments` as identifiers in strict |
| Numeric separator errors | 7 | `0_0`, `0_8`, trailing separator |
| String escape in strict | 10 | Legacy octal escapes `\1` in strict mode |
| For-in/for-of invalid LHS | 21 | Invalid left-hand side in for-in/for-of |
| Generator/async errors | 28 | `yield` in non-generator, `await` in wrong context |
| Optional chaining + template | 6 | `a?.b\`template\`` is a parse error |
| Labeled statement errors | 8 | Duplicate labels, label on declaration |
| Punctuator/whitespace errors | 10 | Various whitespace/BOM handling |
| Other | ~239 | Scattered parse errors |

**QuickJS reference**: Early errors are checked throughout the parser via `js_parse_check_duplicate_parameter`, `JS_ThrowSyntaxError`, strict mode checks, `AllPrivateNamesValid`, etc.

**rjs fix**: Add early error checks in `crates/parser/src/parser.rs`:
1. Strict mode: track strict mode flag, reject `eval`/`arguments` as binding targets, reject legacy octal escapes
2. Duplicate parameter detection in strict mode and arrow functions
3. Private name validation (all `#name` must be declared in enclosing class)
4. Function declaration in statement position validation
5. For-in/for-of LHS validation
6. Reserved word detection in context (yield in generators, await in async)
7. Numeric separator validation
8. Optional chaining template literal check

**Effort**: L

---

### Theme E: Function Name Inference (est. ~87 tests)

**What's broken**: When anonymous functions are assigned to variables or properties, the spec requires the function's `.name` property to be set to the variable/property name. rjs does not implement `SetFunctionName` for:
- `var f = () => {}` (f.name should be "f")
- `var f = function() {}` (f.name should be "f")
- Destructuring: `[arrow = () => {}]` (arrow.name should be "arrow")
- Object properties: `{method() {}}` (method.name should be "method")
- Class fields and methods

**How many tests affected**: 87 tests with "fn-name" in the path

**QuickJS reference**: `js_function_set_properties` in `quickjs.c` calls `JS_DefinePropertyValue(ctx, func_obj, JS_ATOM_name, ...)`. During assignment/declaration, `js_set_function_name` is called.

**rjs fix**:
1. Add `.name` property to all user-defined functions during creation
2. Implement `SetFunctionName` logic in the bytecode compiler for assignment patterns
3. Handle destructuring default value name inference

**Effort**: M

---

### Theme F: For-Of Break/Continue Stack Corruption (est. ~118 tests)

**What's broken**: `break` inside a `for-of` loop causes "InternalError: stack underflow". The iterator cleanup code (IteratorClose) corrupts the stack when exiting early. `continue` may also be affected.

**How many tests affected**: ~118 tests in `language/statements/for-of/` plus scattered tests elsewhere that use for-of with break/continue/return.

**QuickJS reference**: QuickJS uses `OP_iterator_close` / `OP_iterator_close_return` opcodes with proper stack balancing. The `close_scopes` function in the bytecode emitter tracks which iterators need closing on break/continue.

**rjs fix**:
1. Fix the bytecode emitter to properly balance the stack when emitting break/continue inside for-of
2. Ensure IteratorClose is called before the break jump
3. Handle the case where IteratorClose itself throws

**Effort**: M

---

### Theme G: Object.defineProperty / Object.create ToPropertyKey (est. ~405 tests)

**What's broken**: `Object.defineProperty(obj, key, desc)` does not call `ToString`/`valueOf` on the `key` argument to convert it to a property key. When `key` is an object with `toString()`, it should be coerced. Similarly, `Object.create` with property descriptors doesn't handle coercion.

**How many tests affected**: ~405 tests
- `built-ins/Object/defineProperty/`: 235 tests
- `built-ins/Object/defineProperties/`: 121 tests
- `built-ins/Object/create/`: 49 tests

**QuickJS reference**: `quickjs.c:14144` `JS_ToPropertyKeyInternal` - calls `JS_ToPrimitive(ctx, val, HINT_STRING)` which tries `toString()` then `valueOf()`.

**rjs fix**:
1. In `dispatch_object_define_property`, call `js_value_to_property_key` on the property name argument (already exists as a function, just not called in this path)
2. Same for `dispatch_object_define_properties` and `dispatch_object_create`

**Effort**: S

---

### Theme H: instanceof for Non-Standard Objects (est. ~17 tests + cascading)

**What's broken**: `new RegExp() instanceof RegExp` returns `false`. The `instanceof` operator uses a hardcoded class-ID check rather than walking the prototype chain and checking `Symbol.hasInstance` / `Constructor.prototype`. Only Array, Object, Error, and a few others are handled.

**How many tests affected**: ~17 direct `instanceof` tests + many cascading failures where tests check `x instanceof Constructor`

**QuickJS reference**: `quickjs.c` `js_operator_instanceof` calls `JS_OrdinaryHasInstance` which does `O = F.prototype; while (V = V.__proto__) if (V === O) return true`.

**rjs fix**:
1. Implement proper prototype-chain-walking `instanceof`
2. Check `Symbol.hasInstance` first (if present)
3. Fall back to `OrdinaryHasInstance` (walk prototype chain)

**Effort**: M

---

### Theme I: Iterator Helpers Not Implemented (est. ~354 tests)

**What's broken**: `Iterator` global constructor and `Iterator.prototype` helper methods (`map`, `filter`, `take`, `drop`, `flatMap`, `reduce`, `toArray`, `forEach`, `some`, `every`, `find`, `zip`, `zipKeyed`, `concat`, `from`) are not implemented. `typeof Iterator` returns `"undefined"`.

**How many tests affected**: 354 tests in `built-ins/Iterator/`

**QuickJS reference**: QuickJS implements Iterator helpers per the TC39 proposal.

**rjs fix**:
1. Create `Iterator` constructor as a built-in
2. Implement `Iterator.prototype` methods (map, filter, take, drop, flatMap, reduce, toArray, forEach, some, every, find)
3. Implement `Iterator.from`, `Iterator.zip`, `Iterator.zipKeyed`, `Iterator.concat`

**Effort**: L

---

### Theme J: Array.fromAsync Not Implemented (est. ~95 tests)

**What's broken**: `typeof Array.fromAsync` returns `"undefined"`. The method is not implemented.

**How many tests affected**: 95 tests in `built-ins/Array/fromAsync/`

**rjs fix**: Implement `Array.fromAsync` following the spec. Requires working async iteration.

**Effort**: M

---

### Theme K: Resizable ArrayBuffer (est. ~178 tests)

**What's broken**: `ArrayBuffer.prototype.resize` is not implemented. Resizable ArrayBuffers (`new ArrayBuffer(n, {maxByteLength: m})`) are not supported.

**How many tests affected**: ~178 tests across TypedArray, DataView, ArrayBuffer

**QuickJS reference**: QuickJS supports resizable ArrayBuffers.

**rjs fix**:
1. Add `maxByteLength` option to ArrayBuffer constructor
2. Implement `ArrayBuffer.prototype.resize`
3. Implement `ArrayBuffer.prototype.resizable` getter
4. Update TypedArray/DataView to handle resizable backing buffers (bounds checking on each access)

**Effort**: L

---

### Theme L: Detached Buffer Checks (est. ~285 tests)

**What's broken**: Many TypedArray and DataView operations don't properly check if the underlying ArrayBuffer has been detached. Tests that use `$DETACHBUFFER` or transfer operations expect TypeError when accessing detached buffers.

**How many tests affected**: ~285 tests

**rjs fix**:
1. Add `detached` flag to ArrayBuffer internal representation
2. Implement `structuredClone` / `ArrayBuffer.prototype.transfer` for detaching
3. Add detached-buffer checks at the start of every TypedArray/DataView operation

**Effort**: M

---

### Theme M: Object.prototype.toString for Built-ins (est. ~116 tests)

**What's broken**: `Object.prototype.toString.call(Math)` returns `""` instead of `"[object Math]"`. Built-in namespaces and constructors don't have `Symbol.toStringTag` or proper `[[Class]]` tagging, so `Object.prototype.toString` can't identify them.

**How many tests affected**: ~116 tests checking `Object.prototype.toString` results

**rjs fix**:
1. Add `Symbol.toStringTag` property to Math ("Math"), JSON ("JSON"), and all built-in prototypes
2. When built-in objects are real JsObjects (Theme B), set the internal class tag

**Effort**: S (once Theme B is done)

---

### Theme N: Function.prototype.toString Source Preservation (est. ~62 tests)

**What's broken**: `(function foo() {}).toString()` returns `"function () { [native code] }"` instead of the original source text. User-defined functions lose their source representation after compilation.

**How many tests affected**: 62 tests in `built-ins/Function/prototype/toString/`

**QuickJS reference**: QuickJS stores the source text slice `(source, source_len)` on each `JSFunctionBytecode`.

**rjs fix**:
1. Store source text range (start, end offsets) in the compiled function bytecode
2. Keep a reference to the original source text
3. In `Function.prototype.toString`, reconstruct from stored range

**Effort**: M

---

### Theme O: Completion Values / Timeouts (est. ~43 tests)

**What's broken**: 43 tests timeout, mostly involving completion value semantics (`cptn-abrupt-empty`). These tests use `eval()` to check completion values of statements like `eval("if (true) { 1; }")` returning `1`. The VM may be entering infinite loops when processing certain control flow patterns via eval.

**How many tests affected**: 43 timeouts + 21 cptn tests

**rjs fix**:
1. Fix eval completion value handling for if/while/do-while/switch/try statements
2. Ensure break/continue with empty completion doesn't loop

**Effort**: M

---

### Theme P: Arguments Object Aliasing (est. ~16 tests)

**What's broken**: In sloppy mode, modifying a named parameter should be reflected in `arguments[i]` and vice versa. Currently `function foo(a) { a = 42; return arguments[0]; }` returns the original value instead of 42.

**How many tests affected**: ~16 tests in `language/arguments-object/`

**QuickJS reference**: QuickJS uses `JS_CLASS_MAPPED_ARGUMENTS` with `var_refs` that point to the same storage as parameter locals.

**rjs fix**:
1. In sloppy mode, create a "mapped" arguments object where indexed properties alias the corresponding parameter locals
2. In strict mode, arguments is a plain copy (current behavior is correct for strict)

**Effort**: M

---

### Theme Q: Super Property Access Edge Cases (est. ~53 tests)

**What's broken**: Various super property access edge cases fail:
- `super.x = 8` on frozen prototype should throw TypeError
- Super spread arguments `super(...args)` edge cases
- Super in eval contexts

**How many tests affected**: ~53 tests in `language/expressions/super/`

**rjs fix**: Fix super property reference to properly handle strict mode, frozen prototypes, and spread patterns.

**Effort**: M

---

### Theme R: Promise Spec Compliance (est. ~220 tests)

**What's broken**: Promise tests fail due to:
1. Missing `Symbol.species` on Promise constructor (affects `then`, `catch`, `finally` subclassing)
2. Promise.allSettled/all/any/race don't properly handle the PromiseCapability executor protocol
3. Microtask ordering may be incorrect in some edge cases
4. `proto-from-ctor-realm` tests (cross-realm not supported)

**How many tests affected**: 220 tests

**rjs fix**:
1. Add `Symbol.species` to Promise
2. Fix Promise combinator methods (allSettled, all, any, race) executor protocol
3. Verify microtask ordering

**Effort**: L

---

### Theme S: Class Element Edge Cases (est. ~367 tests)

**What's broken**: Various class element features have edge cases:
1. Private field/method brand checks in eval contexts (causes crashes - "child killed by signal")
2. `arguments` in class field initializers should be early error
3. Decorator syntax (20 tests)
4. Private field optional chaining `obj?.#field`
5. Async/generator class methods with destructuring

**How many tests affected**: ~367 tests across `language/statements/class/elements/` and `language/expressions/class/elements/`

**rjs fix**:
1. Fix private field brand check in eval (the crash is likely a stack overflow or assertion failure)
2. Add early error: `arguments` in class field initializers
3. Fix private field access through optional chaining
4. Fix async generator methods in class contexts

**Effort**: L

---

### Theme T: TypedArray Method Completeness (est. ~1,350 tests after B/K/L)

**What's broken**: After fixing property model (B), resizable buffers (K), and detached checks (L), remaining TypedArray failures are:
1. `TypedArray.from` / `TypedArray.of` edge cases
2. TypedArray constructor species handling
3. TypedArrayConstructors internal methods (DefineOwnProperty, Set, etc.)
4. BigInt TypedArray variants

**How many tests affected**: ~1,350 (after subtracting B/K/L overlaps)

**rjs fix**: Comprehensive TypedArray method review and edge case fixes.

**Effort**: L

---

### Theme U: String Method Edge Cases (est. ~483 tests)

**What's broken**: String methods work for basic cases but fail edge cases:
1. Locale-aware methods (toLocaleLowerCase, toLocaleUpperCase, etc.)
2. RegExp-based methods (match, replace, split, search) when passed regex literals (blocked by Theme A)
3. Unicode edge cases in toLowerCase/toUpperCase
4. Property descriptors on String.prototype methods (Theme B)

**How many tests affected**: 483 tests

**rjs fix**: Most will be fixed by Theme A (regex literals) and Theme B (property model). Remaining: locale methods and Unicode case mapping.

**Effort**: M (after A and B)

---

### Theme V: Identifier Unicode Support (est. ~46 tests)

**What's broken**: Identifiers using Unicode characters from recent Unicode versions (10.0+) are not recognized. The lexer's identifier character tables may be outdated.

**How many tests affected**: 46 tests in `language/identifiers/`

**rjs fix**: Update Unicode character tables in the lexer to Unicode 15.0+.

**Effort**: S

---

### Theme W: Miscellaneous Gaps

| Subcategory | Count | Description | Effort |
|---|---|---|---|
| Hashbang comments | 11 | `#!` at start of file not recognized | S |
| White-space/line-terminator | 30 | Various Unicode whitespace handling | S |
| RegExp modifiers (v flag) | 70 | `(?i:...)` inline flag groups | L |
| RegExp unicodeSets | 48 | `v` flag with set operations | L |
| RegExp named groups | 10 | `(?<name>...)` capture groups | M |
| RegExp.escape | 6 | Static method not implemented | S |
| FinalizationRegistry | 19 | Edge cases in cleanup callbacks | M |
| WeakRef | 14 | Deref timing, property model | S |
| BigInt asIntN/asUintN | 22 | Edge cases | S |
| JSON.stringify edge cases | 11 | Replacer/space handling | S |
| JSON.parse edge cases | 10 | Reviver function handling | S |
| Date formatting | 207 | Various Date method edge cases | L |
| Reflect methods | 48 | Some methods incomplete | M |
| Proxy | 0 (skipped) | Not tested, but not implemented | XL |
| Decorators | 20 | Stage 3 proposal, partial | L |
| Crash/signal tests | 46 | Private field eval, various | M |
| For-in enumeration order | 35 | Property enumeration edge cases | M |
| delete operator edge cases | 11 | delete in strict mode, with, etc. | S |
| Optional chaining edge cases | 14 | Template literal, parse errors | S |

---

## Implementation Phases

Ordered by (tests unlocked / effort) ratio. Each phase is independently landable.

### Phase 1: Quick Wins (est. +800 tests | Effort: S-M)

**1.1 Fix regex literal parsing** [Theme A partial]
- Add `scan_regex_literal()` to lexer with context-aware `/` disambiguation
- This alone unblocks ~400+ tests that use regex literals
- Files: `crates/parser/src/lexer.rs`, `crates/parser/src/parser.rs`

**1.2 Fix Object.defineProperty ToPropertyKey** [Theme G]
- Call `js_value_to_property_key` on property name argument
- Files: `crates/vm/src/interpreter.rs` (3 functions)
- Unblocks: ~405 tests

### Phase 2: For-Of Control Flow + With Scope (est. +242 tests | Effort: M)

**2.1 Fix for-of break/continue stack corruption** [Theme F]
- Fix bytecode emitter stack balancing for break/continue inside for-of
- Files: `crates/vm/src/bytecode.rs`, `crates/vm/src/interpreter.rs`
- Unblocks: ~118 tests

**2.2 Fix with statement scope capture** [Theme C]
- Propagate `with_stack` to child function frames
- Fix `set_with_stack_property` for new properties
- Files: `crates/vm/src/interpreter.rs`
- Unblocks: ~124 tests

### Phase 3: Built-in Object Model Overhaul (est. +1,400 tests | Effort: XL)

**3.1 Create real JsObject instances for all built-ins** [Theme B]
- Math, JSON, Reflect as namespace objects with own properties
- All constructors (Array, Set, Map, Promise, etc.) as callable JsObjects
- Constructor `.length`, `.name`, `.prototype` with correct attributes
- Method `.length`, `.name` with correct attributes
- Symbol.species getters on applicable constructors

**3.2 Fix Object.prototype.toString** [Theme M]
- Add `Symbol.toStringTag` to built-in prototypes

**3.3 Fix instanceof** [Theme H]
- Implement prototype-chain-walking instanceof
- Check `Symbol.hasInstance`

### Phase 4: Early Error Detection (est. +735 tests | Effort: L)

**4.1 Strict mode errors**
- `eval`/`arguments` as binding targets
- Legacy octal escape sequences
- Duplicate parameter names
- Reserved words as identifiers

**4.2 Class element errors**
- Invalid private names (`AllPrivateNamesValid`)
- `arguments` in field initializers
- `#constructor` as private name

**4.3 Statement position errors**
- Async function declarations in if/while/for body
- Function declarations in non-block positions
- Labeled declarations

**4.4 Destructuring errors**
- Invalid assignment targets in strict mode
- yield/await as binding identifiers in wrong context

### Phase 5: Function Properties + Arguments (est. +165 tests | Effort: M)

**5.1 Function name inference** [Theme E]
- Implement `SetFunctionName` in bytecode compiler
- Handle variable declaration, assignment, destructuring patterns

**5.2 Function.prototype.toString** [Theme N]
- Store source text range in bytecode
- Reconstruct source on toString()

**5.3 Arguments object aliasing** [Theme P]
- Implement mapped arguments in sloppy mode

### Phase 6: Iterator Helpers + Array.fromAsync (est. +449 tests | Effort: L)

**6.1 Iterator constructor and helpers** [Theme I]
- `Iterator` global, `Iterator.prototype` methods
- `Iterator.from`, `Iterator.zip`, `Iterator.zipKeyed`, `Iterator.concat`

**6.2 Array.fromAsync** [Theme J]
- Implement async iteration + Array.fromAsync

### Phase 7: RegExp Completeness (est. +200 tests | Effort: L)

**7.1 RegExp modifiers** (`(?i:...)` inline flag groups)
**7.2 UnicodeSets** (`v` flag with set operations)
**7.3 Named groups** (`(?<name>...)`)
**7.4 RegExp.escape**

### Phase 8: TypedArray / ArrayBuffer Completeness (est. +500 tests | Effort: L)

**8.1 Resizable ArrayBuffer** [Theme K]
**8.2 Detached buffer checks** [Theme L]
**8.3 TypedArray method edge cases** [Theme T]

### Phase 9: Promise + Class + Async Edge Cases (est. +640 tests | Effort: L)

**9.1 Promise spec compliance** [Theme R]
**9.2 Class element edge cases** [Theme S]
**9.3 Super property access** [Theme Q]

### Phase 10: Date, String, Remaining Built-ins (est. +500 tests | Effort: L)

**10.1 Date methods** (formatting, locale, setters)
**10.2 String locale methods**
**10.3 Reflect methods completion**
**10.4 WeakMap/WeakSet/WeakRef/FinalizationRegistry edge cases**
**10.5 BigInt, JSON, Error edge cases**

### Phase 11: Completion Values + Crash Fixes (est. +89 tests | Effort: M)

**11.1 Eval completion values** [Theme O]
**11.2 Crash fixes** (private field eval brand checks)

### Phase 12: Unicode + Whitespace + Misc (est. +100 tests | Effort: S)

**12.1 Identifier Unicode tables** [Theme V]
**12.2 Hashbang comments**
**12.3 Whitespace/line-terminator handling**
**12.4 Optional chaining edge cases**

---

## Phase Impact Summary

| Phase | Description | Est. Tests Unlocked | Effort | Cumulative Pass |
|---|---|---|---|---|
| 1 | Quick wins (regex literals, ToPropertyKey) | +800 | M | ~27,831 |
| 2 | For-of control flow + with scope | +242 | M | ~28,073 |
| 3 | Built-in object model overhaul | +1,400 | XL | ~29,473 |
| 4 | Early error detection | +735 | L | ~30,208 |
| 5 | Function properties + arguments | +165 | M | ~30,373 |
| 6 | Iterator helpers + Array.fromAsync | +449 | L | ~30,822 |
| 7 | RegExp completeness | +200 | L | ~31,022 |
| 8 | TypedArray/ArrayBuffer completeness | +500 | L | ~31,522 |
| 9 | Promise + class + async edge cases | +640 | L | ~32,162 |
| 10 | Date, String, remaining built-ins | +500 | L | ~32,662 |
| 11 | Completion values + crash fixes | +89 | M | ~32,751 |
| 12 | Unicode + whitespace + misc | +100 | S | ~32,851 |

**Projected final state**: ~32,851 passing / ~37,255 total (~88.2%)

Remaining ~4,404 would be:
- ~1,143 currently skipped (Proxy, SharedArrayBuffer, modules, etc.)
- ~1,500 Proxy-dependent tests (if Proxy is never implemented)
- ~1,761 edge cases requiring very deep spec compliance

---

## Files Modified Per Theme

| Theme | Primary Files |
|---|---|
| A (Regex) | `crates/parser/src/lexer.rs`, `crates/parser/src/parser.rs`, `crates/vm/src/bytecode.rs` |
| B (Property Model) | `crates/vm/src/interpreter.rs`, `crates/vm/src/methods.rs`, `crates/core/src/` |
| C (With) | `crates/vm/src/interpreter.rs` |
| D (Early Errors) | `crates/parser/src/parser.rs`, `crates/parser/src/lexer.rs` |
| E (Fn Name) | `crates/vm/src/bytecode.rs`, `crates/vm/src/interpreter.rs` |
| F (For-Of) | `crates/vm/src/bytecode.rs`, `crates/vm/src/interpreter.rs` |
| G (ToPropertyKey) | `crates/vm/src/interpreter.rs` |
| H (instanceof) | `crates/vm/src/interpreter.rs` |
| I (Iterator) | `crates/vm/src/interpreter.rs`, `crates/vm/src/methods.rs` |
| J (fromAsync) | `crates/vm/src/interpreter.rs`, `crates/vm/src/methods.rs` |
| K (Resizable) | `crates/core/src/`, `crates/vm/src/` |
| L (Detached) | `crates/vm/src/interpreter.rs` |
| M (toString) | `crates/vm/src/interpreter.rs` |
| N (Fn toString) | `crates/vm/src/bytecode.rs`, `crates/vm/src/interpreter.rs` |
| O (Completion) | `crates/vm/src/interpreter.rs` |
| P (Arguments) | `crates/vm/src/interpreter.rs` |
| Q (Super) | `crates/vm/src/interpreter.rs` |
| R (Promise) | `crates/vm/src/interpreter.rs`, `crates/vm/src/methods.rs` |
| S (Class) | `crates/parser/src/parser.rs`, `crates/vm/src/bytecode.rs`, `crates/vm/src/interpreter.rs` |
| T (TypedArray) | `crates/vm/src/interpreter.rs`, `crates/vm/src/methods.rs` |
| U (String) | `crates/vm/src/interpreter.rs`, `crates/vm/src/methods.rs` |
| V (Unicode) | `crates/parser/src/lexer.rs`, `crates/unicode/src/` |
