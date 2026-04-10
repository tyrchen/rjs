# Full Parity Implementation Plan: rjs vs QuickJS

## Executive Summary

**Current state**: 12,710 passed, 5,006 failed, 2,754 skipped (total: 20,470 tests scanned).
**Target**: Feature parity with QuickJS; all non-SharedArrayBuffer/Atomics tests passing.

### Root Cause Distribution

| Category | Count | % of failures |
|---|---|---|
| Unexpected exception (assertion fails) | 2,396 | 47.9% |
| Missing harness functions (ReferenceError) | 908 | 18.1% |
| Expected parse error not raised (early errors) | 979 | 19.5% |
| Parse error on valid code | 342 | 6.8% |
| TypeError (runtime) | 280 | 5.6% |
| InternalError (VM bugs) | 61 | 1.2% |
| Timeout | 26 | 0.5% |
| Other | 14 | 0.3% |

### Skipped Tests (2,754)

| Reason | Count |
|---|---|
| `.call()/.apply()` detected in source | 2,270 |
| Reflect | 146 |
| SharedArrayBuffer | 110 |
| Proxy | 51 |
| new.target | 34 |
| tail-call-optimization | 27 |
| RegExp | 21 |
| `__proto__` | 19 |
| module | 18 |
| WeakMap | 17 |
| `new Function()`/`new RegExp()` | 14 |
| WeakSet | 11 |
| Other | 16 |

### Phase Impact Summary

| Phase | Description | Est. Tests Unlocked | Effort | Cumulative |
|---|---|---|---|---|
| 0 | Test runner fixes (remove skip for .call/.apply, load harness files) | +2,500 | S | ~15,210 |
| 1 | Quick parser/runtime fixes (almost-working features) | +600 | M | ~15,810 |
| 2 | Missing built-in methods (fill method tables) | +1,200 | L | ~17,010 |
| 3 | Property descriptor enforcement | +400 | M | ~17,410 |
| 4 | Early error detection (strict mode, duplicate bindings) | +979 | L | ~18,389 |
| 5 | eval / Function constructor | +100 | M | ~18,489 |
| 6 | RegExp as runtime object | +200 | L | ~18,689 |
| 7 | Proxy / Reflect | +300 | XL | ~18,989 |
| 8 | Async/await + async generators | +350 | XL | ~19,339 |
| 9 | Modules (import/export) | +50 | L | ~19,389 |
| 10 | WeakMap/WeakSet/WeakRef/FinalizationRegistry | +50 | M | ~19,439 |
| 11 | Remaining edge cases and spec compliance | +500 | XL | ~19,939 |

---

## Phase 0: Test Runner Fixes

**Impact: ~+2,500 tests | Effort: S**

The single biggest improvement. The test runner currently skips 2,270 tests because it detects `.call(` or `.apply(` in the source text, but rjs already implements `Function.prototype.call` and `Function.prototype.apply` (MethodId::FunctionCall, FunctionApply). It also uses an inline minimal harness that is missing key test262 helper functions.

### 0.1 Remove `.call/.apply` skip

- **File**: `apps/test262-runner/src/main.rs`
- **Change**: Remove the `source.contains(".call(")` and `source.contains(".apply(")` check from `should_skip()` (lines 349-352).
- **Why**: rjs implements FunctionCall and FunctionApply (methods.rs lines 600-601). The skip was added before these were implemented.

### 0.2 Remove `new RegExp()`/`new Function()` skip

- **File**: `apps/test262-runner/src/main.rs`
- **Change**: Remove the check at line 338-339 that skips tests containing `new RegExp(` or `new Function(`.
- **Why**: Even tests that mention these constructors may not require them to pass (string matching is too broad). Tests that actually need them will fail naturally and be counted.

### 0.3 Remove `__proto__` skip

- **File**: `apps/test262-runner/src/main.rs`
- **Change**: Remove line 342-344 (`__proto__` skip).
- **Why**: Many tests that mention `__proto__` are testing other features. Let them run and fail on their own merits.

### 0.4 Load real test262 harness files

- **File**: `apps/test262-runner/src/main.rs`
- **Change**: For each test's `includes:` metadata field, load the actual harness file from `vendors/test262/harness/` and prepend it to the test source. Key harness files:
  - `assert.js` — provides `assert`, `assert.sameValue`, `assert.notSameValue`, `assert.throws`
  - `propertyHelper.js` — provides `verifyProperty`, `verifyWritable`, etc.
  - `testTypedArray.js` — provides `TypedArray` abstract reference, `testWithTypedArrayConstructors`
  - `isConstructor.js` — provides `isConstructor` helper
  - `detachArrayBuffer.js` — provides `$DETACHBUFFER`
  - `byteConversionValues.js` — provides byte conversion data
  - `compareArray.js` — provides `compareArray`
  - `dateConstants.js` — provides date test constants
  - `nans.js` — provides NaN test helpers
  - `asyncHelpers.js` — provides async test helpers
  - `deepEqual.js` — provides deep equality
- **Implementation**: Parse the `includes:` YAML field (already partially done with `meta.includes`), load each file from `vendors/test262/harness/`, and prepend to the test source before the minimal harness.
- **Impact**: This alone fixes ~500+ ReferenceError failures (`isConstructor`, `TypedArray`, `byteConversionValues`, etc.)

### 0.5 Remove `globalThis` from UNSUPPORTED_FEATURES

- **File**: `apps/test262-runner/src/main.rs`
- **Change**: Remove `"globalThis"` from `UNSUPPORTED_FEATURES` (if `globalThis` is now implemented in the runtime).
- **QuickJS ref**: `globalThis` is a property on the global object pointing to itself.
- **rjs check**: Verify `globalThis` is available in the runtime; if not, add it in `resolve_global_var`.

### 0.6 Remove `AggregateError` from UNSUPPORTED_FEATURES

- **File**: `apps/test262-runner/src/main.rs`
- **Change**: If AggregateError constructor is implemented, remove the skip.
- **rjs check**: AggregateError is a subclass of Error with an `errors` property.

---

## Phase 1: Quick Parser/Runtime Fixes

**Impact: ~+600 tests | Effort: M**

These are bugs in features that mostly work but have specific failure modes.

### 1.1 Fix `for-of` with `async` identifier ambiguity

- **Error**: `parse error: expected ;, got Of` (7 tests)
- **Root cause**: Parser sees `async` as a keyword when parsing `for (async of ...)` and doesn't handle `async` as a valid binding identifier in sloppy mode.
- **File**: `crates/parser/src/parser.rs`
- **QuickJS ref**: `js_parse_for_in_of` handles `async` as an identifier when not followed by `function`.
- **Fix**: When parsing `for(...)`, if the token after the variable name is `of`, treat `async` as an identifier, not a keyword.

### 1.2 Fix `await` as identifier in non-async context

- **Error**: `parse error: expected (, got Await` (19 tests)
- **Root cause**: Parser always treats `await` as a keyword. In non-async functions and sloppy mode, `await` is a valid identifier.
- **File**: `crates/parser/src/parser.rs`, `crates/parser/src/lexer.rs`
- **QuickJS ref**: `await` is only a reserved word inside async functions.
- **Fix**: Track whether we're inside an async function context. Only treat `await` as keyword inside async contexts.

### 1.3 Fix `yield` as identifier in non-generator context

- **Error**: `ReferenceError: yield is not defined` (59 tests)
- **Root cause**: Same issue as `await` — `yield` treated as keyword everywhere instead of only in generators.
- **File**: `crates/parser/src/parser.rs`
- **Fix**: Track generator context; `yield` is an identifier outside generators (in sloppy mode).

### 1.4 Fix computed property names in destructuring

- **Error**: `parse error: expected ], got [` (34 tests)
- **Root cause**: Destructuring parser doesn't handle computed property keys like `[expr]` in array patterns.
- **File**: `crates/parser/src/parser.rs`
- **QuickJS ref**: `js_parse_destructuring_element` ~line 28500
- **Fix**: When parsing array destructuring, allow `[expr]` as a target.

### 1.5 Fix `super[expr]` (computed super property access)

- **Error**: `super[expr] is not yet supported` (6 tests)
- **File**: `crates/parser/src/parser.rs` or `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `OP_get_super_value` opcode handles both `super.prop` and `super[expr]`.
- **Fix**: Implement computed super property access in the parser and wire to `GetSuperValue` opcode.

### 1.6 Fix `arguments` object in generators and methods

- **Error**: `ReferenceError: arguments is not defined` (11 tests)
- **Root cause**: Generator functions and object methods don't create an `arguments` binding.
- **File**: `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `OP_special_object` with `SPECIAL_OBJECT_ARGUMENTS` type.
- **Fix**: Ensure `arguments` is created in the scope for all non-arrow functions, including generators and methods.

### 1.7 Fix `instanceof` with user-defined constructors

- **Error**: `TypeError: right-hand side of 'instanceof' is not callable` (13 tests)
- **Root cause**: `instanceof` checks for callable but not all function types are recognized as callable (bound functions, constructor functions defined via `function F() {}`).
- **File**: `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_operator_instanceof` checks `[[HasInstance]]` internal method.
- **Fix**: In the `InstanceOf` opcode handler, check if RHS has a `prototype` property and walk the prototype chain. Support `Symbol.hasInstance`.

### 1.8 Fix `new` with spread arguments

- **Error**: `spread arguments are not supported in 'new' expressions` (3 tests)
- **File**: `crates/parser/src/parser.rs`
- **QuickJS ref**: Parser handles `new F(...args)` the same as `F(...args)`.
- **Fix**: Allow spread syntax in `new` expression arguments.

### 1.9 Fix `Object.keys` on non-object (should coerce)

- **Error**: `TypeError: Object.keys called on non-object` (90 tests)
- **Root cause**: `Object.keys` throws for non-objects instead of converting to object first (ES2015+: `Object.keys("hello")` returns `["0","1","2","3","4"]`).
- **File**: `crates/vm/src/interpreter.rs` (ObjectKeys dispatch)
- **QuickJS ref**: `js_object_keys` calls `JS_ToObject` first.
- **Fix**: Add `ToObject` coercion at the start of Object.keys/values/entries.

### 1.10 Fix private field `#` identifier lexing for Unicode

- **Error**: `lex error: expected identifier after #` (100+ tests)
- **Root cause**: The lexer doesn't handle Unicode escape sequences after `#` in private field names, and doesn't handle certain Unicode characters that are valid identifiers.
- **File**: `crates/parser/src/lexer.rs`
- **QuickJS ref**: `js_parse_private_symbol` handles Unicode escapes.
- **Fix**: After `#`, accept Unicode escape sequences (`\u{...}` and `\uXXXX`) and Unicode identifier characters.

### 1.11 Fix regex literal parsing after certain tokens

- **Error**: `unexpected token: /` (13 tests)
- **Root cause**: Lexer doesn't correctly distinguish `/` (division) from `/pattern/` (regex) after certain tokens like `)` or `]`.
- **File**: `crates/parser/src/lexer.rs`
- **Fix**: Implement proper regex/division disambiguation based on preceding token context.

### 1.12 Fix numeric separator support

- **Error**: 7 tests in `language/literals/numeric/numeric-separators`
- **Root cause**: Parser doesn't handle `_` as numeric separator in literal parsing.
- **File**: `crates/parser/src/lexer.rs`
- **QuickJS ref**: Lexer accepts `_` between digits.
- **Fix**: Allow `_` between digits in number literals (not at start/end, not consecutive).

### 1.13 Fix `lexical declarations are not allowed in single-statement context`

- **Error**: 12 tests
- **Root cause**: Parser incorrectly rejects `let`/`const` in places where they should be allowed (e.g., inside `for` init).
- **File**: `crates/parser/src/parser.rs`
- **Fix**: Review where lexical declarations are rejected; ensure they're allowed in block contexts and for-loop init.

### 1.14 Fix InternalError: function index out of bounds

- **Error**: 61 tests with `InternalError: function index 25/0/26/31 out of bounds`
- **Root cause**: Bytecode compiler references function indices that don't exist — likely a bug in closure/class compilation where inner functions aren't properly added to the constant pool.
- **File**: `crates/vm/src/bytecode.rs`, `crates/parser/src/parser.rs`
- **Fix**: Audit `FClosure` opcode emission for class methods with `super`, `eval` references, or nested arrows.

### 1.15 Fix timeouts (26 tests)

- **Root cause**: Likely infinite loops in iterator protocol, generator resume, or recursive patterns.
- **File**: `crates/vm/src/interpreter.rs`
- **Fix**: Add fuel/instruction counter to VM loop. Investigate specific tests for infinite loops caused by incorrect bytecode generation (e.g., wrong branch targets).

---

## Phase 2: Missing Built-in Methods

**Impact: ~+1,200 tests | Effort: L**

Fill in method tables to reach feature parity with QuickJS. Most of the 2,396 "unexpected exception" failures come from assertions in test code that call built-in methods which don't work correctly or are missing entirely.

### 2.1 Object built-in gaps

**rjs has**: Object.keys, Object.values, Object.create, Object.defineProperty, Object.getPrototypeOf, Object.assign, Object.entries, Object.defineProperties, Object.getOwnPropertyDescriptor, Object.getOwnPropertyDescriptors, Object.getOwnPropertyNames, Object.setPrototypeOf, Object.is, Object.hasOwn, Object.freeze, Object.seal, Object.isFrozen, Object.isSealed, Object.preventExtensions, Object.isExtensible, Object.fromEntries

**Missing vs QuickJS**:
- `Object.getOwnPropertySymbols` — returns symbol-keyed own properties
- `Object.groupBy` — ES2024, groups array elements by key
- **Proto methods**: `__defineGetter__`, `__defineSetter__`, `__lookupGetter__`, `__lookupSetter__` (Annex B)
- `Object.prototype.toLocaleString` — defaults to calling `toString`
- **Fix**: Implement as additional MethodId variants
- **Files**: `crates/vm/src/methods.rs`, `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_object_funcs[]`, `js_object_proto_funcs[]`
- **Impact**: ~30 tests

### 2.2 Function.prototype completeness

**rjs has**: call, apply, bind, toString

**Missing vs QuickJS**:
- `Function.prototype[Symbol.hasInstance]` — used by `instanceof`
- Function `name` and `length` as proper configurable properties (not just computed on access)
- `Function.prototype.constructor` pointing to Function
- **Files**: `crates/vm/src/methods.rs`, `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_function_proto_funcs[]`
- **Impact**: ~40 tests

### 2.3 Array built-in gaps

**rjs has**: All major Array prototype methods and static methods.

**Missing/buggy**:
- `Array.prototype[Symbol.iterator]` — alias for `values`, needed for `for-of`
- `Array.prototype[Symbol.unscopables]` — object listing methods that should be excluded from `with`
- `Array.prototype.toLocaleString` — calls `toLocaleString` on each element
- `Array.prototype.constructor` property
- `Array[Symbol.species]` — used by methods like `map`, `filter` to create result
- Correct `Array.isArray` for Proxy-wrapped arrays
- **Files**: `crates/vm/src/methods.rs`, `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_array_proto_funcs[]`, `js_array_funcs[]`
- **Impact**: ~50 tests

### 2.4 String built-in gaps

**rjs has**: Most String prototype methods.

**Missing vs QuickJS**:
- `String.prototype[Symbol.iterator]` — needed for `for-of` on strings, spread `[...str]`
- `String.prototype.isWellFormed` — ES2024
- `String.prototype.toWellFormed` — ES2024
- `String.prototype.matchAll` — requires RegExp
- `String.prototype.substr` — Annex B legacy method
- `String.prototype.toLocaleLowerCase`/`toLocaleUpperCase` — locale-aware casing
- HTML wrapper methods: `anchor`, `big`, `blink`, `bold`, `fixed`, `fontcolor`, `fontsize`, `italics`, `link`, `small`, `strike`, `sub`, `sup`
- **Files**: `crates/vm/src/methods.rs`, `crates/builtins/src/string_ops.rs`
- **QuickJS ref**: `js_string_proto_funcs[]`
- **Impact**: ~30 tests

### 2.5 Number built-in gaps

**rjs has**: All Number static methods and prototype methods.

**Missing vs QuickJS**:
- `Number.prototype.toLocaleString`
- `Number.EPSILON`, `Number.MAX_SAFE_INTEGER`, `Number.MIN_SAFE_INTEGER`, `Number.MAX_VALUE`, `Number.MIN_VALUE`, `Number.NEGATIVE_INFINITY`, `Number.POSITIVE_INFINITY`, `Number.NaN` as proper properties
- **Files**: `crates/vm/src/methods.rs`, `crates/builtins/src/number.rs`
- **QuickJS ref**: `js_number_funcs[]`, `js_number_proto_funcs[]`
- **Impact**: ~15 tests

### 2.6 TypedArray method completeness + correctness

**rjs has**: Most TypedArray prototype methods (set, subarray, slice, fill, copyWithin, indexOf, etc.)

**Gaps that cause 1,295 prototype failures**:
- `TypedArray.prototype[Symbol.iterator]` — alias for `values`, CRITICAL for `for-of` on typed arrays
- `TypedArray.prototype[Symbol.toStringTag]` — getter that returns the constructor name
- `TypedArray.prototype.buffer` / `byteLength` / `byteOffset` — need to be getter properties, not methods
- `TypedArray.prototype.length` — getter property
- Most methods don't properly validate: (a) receiver is a TypedArray, (b) buffer is not detached, (c) BigInt vs non-BigInt type safety
- `TypedArray.from()` and `TypedArray.of()` don't properly use species constructor
- Many methods incorrectly handle BigInt typed arrays (BigInt64Array, BigUint64Array)
- Missing: `TypedArray.prototype.toString` should delegate to `Array.prototype.toString`
- **Files**: `crates/vm/src/methods.rs`, `crates/vm/src/interpreter.rs` (TypedArray dispatch)
- **QuickJS ref**: `js_typed_array_base_proto_funcs[]`, `js_typed_array_base_funcs[]`
- **Impact**: ~800 tests (this is the single biggest win in Phase 2)

### 2.7 Map/Set method completeness

**rjs has**: Map: get, set, has, delete, clear, keys, values, entries, forEach. Set: add, has, delete, clear, values, entries, forEach.

**Missing vs QuickJS**:
- `Map.prototype.size` as a getter property (not a method)
- `Set.prototype.size` as a getter property
- `Map.prototype[Symbol.iterator]` — alias for `entries`
- `Set.prototype[Symbol.iterator]` — alias for `values`
- `Set.prototype.keys` — alias for `values`
- `Map/Set[Symbol.toStringTag]`
- `Map/Set[Symbol.species]`
- **Set methods (ES2025)**: `isDisjointFrom`, `isSubsetOf`, `isSupersetOf`, `intersection`, `difference`, `symmetricDifference`, `union`
- `Map.prototype.getOrInsert` / `getOrInsertComputed` (stage 3)
- Map/Set constructors need to accept iterables properly
- **Files**: `crates/vm/src/methods.rs`, `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_map_proto_funcs[]`, `js_set_proto_funcs[]`
- **Impact**: ~100 tests

### 2.8 Promise method correctness

**rjs has**: Promise.resolve, reject, all, allSettled, any, race, then, catch, finally

**Gaps (210 failures)**:
- `Promise.prototype.then` doesn't properly create new Promise via species constructor
- `Promise.all`/`allSettled`/`any`/`race` don't properly handle non-iterable arguments
- `Promise.try` — ES2025, wraps sync/async function in Promise
- `Promise.withResolvers` — ES2024, returns `{promise, resolve, reject}`
- `Promise[Symbol.species]` getter
- `Promise.prototype[Symbol.toStringTag]`
- Promise subclassing doesn't work (super constructor not callable)
- **Files**: `crates/vm/src/interpreter.rs` (Promise dispatch)
- **QuickJS ref**: `js_promise_funcs[]`, `js_promise_proto_funcs[]`
- **Impact**: ~150 tests

### 2.9 DataView method completeness

**rjs has**: Basic DataView with get/set for some types.

**Missing (180 failures)**:
- `DataView.prototype.buffer` / `byteLength` / `byteOffset` as getter properties
- `DataView.prototype[Symbol.toStringTag]`
- BigInt accessors: `getBigInt64`, `getBigUint64`, `setBigInt64`, `setBigUint64`
- Float16 support: `getFloat16`, `setFloat16` (if QuickJS supports it)
- Proper endianness handling for all types
- Detached buffer checks
- **Files**: `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_dataview_proto_funcs[]`
- **Impact**: ~120 tests

### 2.10 ArrayBuffer method completeness

**rjs has**: Basic ArrayBuffer construction and `slice`.

**Missing (66 failures)**:
- `ArrayBuffer.prototype.byteLength` as getter
- `ArrayBuffer.prototype.maxByteLength` as getter (resizable)
- `ArrayBuffer.prototype.resizable` as getter
- `ArrayBuffer.prototype.detached` as getter
- `ArrayBuffer.prototype.resize` method
- `ArrayBuffer.prototype.transfer` / `transferToFixedLength` / `transferToImmutable`
- `ArrayBuffer.prototype[Symbol.toStringTag]`
- `ArrayBuffer.isView` static method
- `ArrayBuffer[Symbol.species]`
- **Files**: `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_array_buffer_funcs[]`, `js_array_buffer_proto_funcs[]`
- **Impact**: ~60 tests

### 2.11 Date method correctness

**rjs has**: Most Date methods implemented.

**Gaps (214 failures)**:
- `Date.prototype[Symbol.toPrimitive]` — must be a function property, not just internal dispatch
- `Date.prototype.constructor` property
- Date methods need proper property descriptors (name, length, configurable, writable, enumerable)
- Date constructor needs to handle: `new Date()`, `new Date(value)`, `new Date(string)`, `new Date(y,m,d,h,min,s,ms)` — all cases correctly
- `Date.prototype.toLocaleDateString` / `toLocaleString` / `toLocaleTimeString` — locale handling
- Many methods don't properly handle invalid date (return NaN)
- **Files**: `crates/vm/src/date.rs`, `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_date_proto_funcs[]`
- **Impact**: ~100 tests

### 2.12 Generator/GeneratorFunction completeness

**rjs has**: Basic generator functionality.

**Missing (32 failures)**:
- `GeneratorFunction.prototype.constructor` property
- `Generator.prototype[Symbol.toStringTag]` = "Generator"
- `GeneratorFunction.prototype[Symbol.toStringTag]` = "GeneratorFunction"
- Generator `throw` method — resuming generator with thrown exception
- Generator `return` method — closing generator early
- Proper function `name` and `length` for generator functions
- **Files**: `crates/vm/src/generator.rs`, `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_generator_proto_funcs[]`, `js_generator_function_proto_funcs[]`
- **Impact**: ~30 tests

### 2.13 Symbol built-in completeness

**rjs has**: Basic Symbol support.

**Missing**:
- `Symbol.for()` / `Symbol.keyFor()` — global symbol registry
- `Symbol.prototype.description` getter
- `Symbol.prototype.toString` / `valueOf` / `[Symbol.toPrimitive]`
- `Symbol.prototype[Symbol.toStringTag]` = "Symbol"
- Well-known symbols as properties on Symbol: `Symbol.iterator`, `Symbol.toPrimitive`, `Symbol.toStringTag`, `Symbol.hasInstance`, `Symbol.species`, `Symbol.isConcatSpreadable`, `Symbol.unscopables`, `Symbol.match`, `Symbol.replace`, `Symbol.search`, `Symbol.split`, `Symbol.asyncIterator`, `Symbol.matchAll`
- **Files**: `crates/vm/src/interpreter.rs`, `crates/core/src/symbol.rs`
- **QuickJS ref**: `js_symbol_funcs[]`, `js_symbol_proto_funcs[]`
- **Impact**: ~20 tests (but enables many more via well-known symbols)

### 2.14 BigInt built-in methods

**rjs has**: Basic BigInt with arithmetic.

**Missing**:
- `BigInt.asUintN(bits, bigint)` / `BigInt.asIntN(bits, bigint)`
- `BigInt.prototype.toString(radix)`
- `BigInt.prototype.valueOf()`
- `BigInt.prototype[Symbol.toStringTag]` = "BigInt"
- Proper error messages for BigInt arithmetic operations (no mixing with Number)
- **Files**: `crates/core/src/bigint.rs`, `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_bigint_funcs[]`, `js_bigint_proto_funcs[]`
- **Impact**: ~20 tests

### 2.15 Error type hierarchy and properties

**rjs has**: Error constructor, basic error types.

**Missing**:
- `Error.prototype.toString` — proper implementation per spec
- `Error.prototype.name` / `Error.prototype.message` as writable+configurable properties
- `Error.prototype.constructor` property
- `Error.isError()` static method
- All error subtypes (TypeError, RangeError, SyntaxError, URIError, EvalError, ReferenceError) need proper prototype chains: `TypeError.prototype.__proto__ === Error.prototype`
- Error subtype constructors need `.name` set correctly on prototype
- Error `.stack` property
- `AggregateError` — constructor with `errors` iterable, `.errors` property
- **Files**: `crates/vm/src/interpreter.rs`, `crates/core/src/error.rs`
- **QuickJS ref**: `js_error_proto_funcs[]`, `js_error_funcs[]`
- **Impact**: ~40 tests

### 2.16 Global functions

**rjs has**: parseInt, parseFloat, isNaN, isFinite

**Missing vs QuickJS**:
- `eval()` — see Phase 5
- `encodeURI` / `decodeURI` / `encodeURIComponent` / `decodeURIComponent`
- `escape` / `unescape` (Annex B)
- `queueMicrotask`
- `globalThis` — global object self-reference
- Proper `NaN`, `Infinity`, `undefined` as non-writable, non-enumerable, non-configurable globals
- `[Symbol.toStringTag]` = "global" on global object
- **Files**: `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_global_funcs[]`
- **Impact**: ~20 tests

---

## Phase 3: Property Descriptor Enforcement

**Impact: ~+400 tests | Effort: M**

Many "unexpected exception" failures occur because property attributes (configurable, enumerable, writable) are not correctly set or enforced.

### 3.1 Built-in function properties

- All built-in functions must have:
  - `name`: value is the function name, writable: false, enumerable: false, configurable: true
  - `length`: value is the formal parameter count, writable: false, enumerable: false, configurable: true
- Currently, rjs sets these as default data properties (writable, enumerable, configurable).
- **Fix**: When creating built-in method values, set proper flags.
- **Files**: `crates/vm/src/methods.rs`, `crates/vm/src/interpreter.rs`
- **Impact**: ~150 tests (many test262 tests check `verifyProperty(fn, "name", {...})`)

### 3.2 Object.defineProperty enforcement

- Non-configurable property changes must be properly rejected
- Converting between data and accessor descriptors must be blocked for non-configurable properties
- Reducing writable from `true` to `false` is allowed on non-configurable properties
- Setting value on non-configurable, non-writable property must throw if value differs
- **Files**: `crates/vm/src/interpreter.rs` (`apply_property_descriptor`)
- **QuickJS ref**: `JS_DefineProperty` (~500 lines of validation logic)
- **Impact**: ~80 tests

### 3.3 Object.freeze / Object.seal enforcement

- Frozen objects: all own properties become non-configurable and non-writable
- Sealed objects: all own properties become non-configurable
- Assignment to frozen property must throw in strict mode
- Adding new properties must throw
- Need to properly walk all own properties (including symbol-keyed)
- **Files**: `crates/core/src/object.rs`, `crates/vm/src/interpreter.rs`
- **Impact**: ~40 tests

### 3.4 Constructor `.prototype` property

- Every constructor function must have a `.prototype` property with:
  - writable: true (for most), enumerable: false, configurable: false
- The prototype object must have a `.constructor` property pointing back to the constructor:
  - writable: true, enumerable: false, configurable: true
- This applies to all built-in constructors: Object, Array, Function, Error types, Date, RegExp, Promise, Map, Set, Symbol, BigInt, etc.
- **Files**: `crates/vm/src/interpreter.rs`
- **Impact**: ~80 tests

### 3.5 Accessor properties (getter/setter) on built-ins

- Properties like `TypedArray.prototype.length`, `Map.prototype.size`, `Set.prototype.size`, `ArrayBuffer.prototype.byteLength`, `DataView.prototype.buffer` must be accessor properties (getters), not data properties.
- **Files**: `crates/vm/src/methods.rs`, `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `JS_CGETSET_DEF` macros in built-in tables
- **Impact**: ~50 tests

---

## Phase 4: Early Error Detection (Strict Mode, Duplicate Bindings)

**Impact: ~+979 tests | Effort: L**

979 tests expect a parse error but parsing succeeds. These are "early errors" that the spec requires to be detected at parse time.

### 4.1 Duplicate bindings in switch/case blocks

- **Error**: 63 tests in `language/statements/switch/syntax`
- **Root cause**: Lexical declarations (let/const, class, async function, generators) cannot duplicate names within a switch case block.
- **Fix**: Track declared names per switch block scope; reject duplicates.
- **File**: `crates/parser/src/parser.rs`
- **QuickJS ref**: `js_parse_var` checks for redeclaration errors
- **Impact**: 63 tests

### 4.2 `await`/`yield` as identifier in restricted contexts

- **Error**: 404 tests in class elements (biggest sub-category)
- **Root cause**: Inside async methods/generators, `await` and `yield` cannot be used as binding identifiers, label identifiers, or identifier references. The parser accepts them.
- **Fix**: When parsing inside async/generator context, reject `await`/`yield` as identifiers.
- **File**: `crates/parser/src/parser.rs`
- **QuickJS ref**: Uses `JS_PARSE_FLAG_IS_GENERATOR` and `JS_PARSE_FLAG_IS_ASYNC` flags
- **Impact**: ~400 tests

### 4.3 Early errors in destructuring assignment targets

- **Error**: 50 tests in `language/expressions/assignment/dstr`
- **Root cause**: Invalid destructuring targets (like `({a: 0+0} = obj)`) are not rejected at parse time.
- **Fix**: Validate that assignment targets in destructuring are valid LeftHandSideExpressions.
- **File**: `crates/parser/src/parser.rs`
- **Impact**: 50 tests

### 4.4 `arguments` and `eval` restrictions in strict mode

- Inside strict mode or class bodies:
  - `arguments` cannot be used as a binding name
  - `eval` cannot be used as a binding name
  - `delete` on a bare identifier is a syntax error
  - Duplicate parameter names are forbidden
  - Octal literals are forbidden
  - `with` statement is a syntax error
- **File**: `crates/parser/src/parser.rs`
- **Impact**: ~80 tests

### 4.5 `super` outside methods

- `super.prop` and `super()` outside class methods should be early errors
- `super()` only allowed in derived class constructors
- Arrow functions in class field initializers cannot contain `arguments` (but this is an engine-specific rule)
- **File**: `crates/parser/src/parser.rs`
- **Impact**: ~30 tests

### 4.6 Class body early errors

- Duplicate `#private` names (detected at parse time)
- `constructor` cannot be a generator or async generator
- `constructor` cannot be a getter or setter
- Static `prototype` method/field is forbidden
- `#constructor` private name is forbidden
- **File**: `crates/parser/src/parser.rs`
- **Impact**: ~100 tests

### 4.7 `let` as identifier in strict mode

- `let` is not a reserved word but cannot be used as a declaration name in strict mode
- **File**: `crates/parser/src/parser.rs`
- **Impact**: ~20 tests

### 4.8 Block-scoped function declarations

- Function declarations inside blocks (non-strict) have Annex B semantics
- In strict mode, function declarations inside blocks are block-scoped
- Lexical declarations in single-statement contexts should be rejected
- **File**: `crates/parser/src/parser.rs`
- **Impact**: ~20 tests

### 4.9 Numeric literal early errors

- Numeric separators: no leading/trailing/consecutive `_`
- Legacy octal (`0777`) not allowed in strict mode or template literals
- `0o` prefix for octal, `0b` prefix for binary, `0x` for hex must have at least one digit after prefix
- **File**: `crates/parser/src/lexer.rs`
- **Impact**: ~10 tests

---

## Phase 5: eval / Function Constructor

**Impact: ~+100 tests | Effort: M**

### 5.1 Direct eval

- `eval(code)` must parse and execute code in the current scope
- Direct eval (called as `eval(...)`) has access to the enclosing scope
- Must properly handle strict mode propagation
- **Files**: `crates/vm/src/interpreter.rs` (Eval opcode handler), `crates/parser/src/parser.rs`
- **QuickJS ref**: `OP_eval` opcode, `JS_EvalInternal`
- **Impact**: ~60 tests (compound-assignment tests that use eval, class element eval tests)

### 5.2 Indirect eval

- `(0, eval)(code)` executes in global scope
- `var e = eval; e(code)` is indirect
- **QuickJS ref**: `JS_EvalInternal` with `eval_type` parameter
- **Impact**: ~20 tests

### 5.3 Function constructor

- `new Function("a", "b", "return a + b")` must work
- Must parse the body as a function body
- Currently skipped in test runner
- **Files**: `crates/vm/src/interpreter.rs`
- **QuickJS ref**: `js_function_constructor`
- **Impact**: ~20 tests

---

## Phase 6: RegExp as Runtime Object

**Impact: ~+200 tests | Effort: L**

### 6.1 RegExp constructor

- `new RegExp(pattern, flags)` creates a RegExp object
- `RegExp(pattern)` without `new` also creates (or returns if already RegExp)
- `/pattern/flags` literal should create a RegExp object (currently works for matching but not as an object)
- **Files**: `crates/vm/src/interpreter.rs`, `crates/regexp/src/`
- **QuickJS ref**: `js_regexp_constructor`

### 6.2 RegExp prototype methods

- `RegExp.prototype.exec(string)` — returns match array or null
- `RegExp.prototype.test(string)` — returns boolean
- `RegExp.prototype.toString()` — returns `/pattern/flags`
- `RegExp.prototype[Symbol.match](string)` — called by `String.prototype.match`
- `RegExp.prototype[Symbol.matchAll](string)` — called by `String.prototype.matchAll`
- `RegExp.prototype[Symbol.replace](string, replacement)` — called by `String.prototype.replace`
- `RegExp.prototype[Symbol.search](string)` — called by `String.prototype.search`
- `RegExp.prototype[Symbol.split](string)` — called by `String.prototype.split`
- **QuickJS ref**: `js_regexp_proto_funcs[]`

### 6.3 RegExp instance properties

- `source`, `flags`, `global`, `ignoreCase`, `multiline`, `dotAll`, `unicode`, `sticky` — getter properties
- `lastIndex` — writable data property
- **QuickJS ref**: Properties defined in `JS_AddIntrinsicRegExp`

### 6.4 RegExp flag support

- `d` (hasIndices), `g` (global), `i` (ignoreCase), `m` (multiline), `s` (dotAll), `u` (unicode), `v` (unicodeSets), `y` (sticky)
- **QuickJS ref**: `libregexp.c`

---

## Phase 7: Proxy / Reflect

**Impact: ~+300 tests | Effort: XL**

### 7.1 Proxy constructor

- `new Proxy(target, handler)` creates a proxy object
- All fundamental object operations must be intercepted:
  - `get`, `set`, `has`, `deleteProperty`, `ownKeys`, `getOwnPropertyDescriptor`, `defineProperty`, `getPrototypeOf`, `setPrototypeOf`, `isExtensible`, `preventExtensions`, `apply`, `construct`
- `Proxy.revocable(target, handler)` returns `{proxy, revoke}`
- **Files**: New `crates/vm/src/proxy.rs` or extend interpreter
- **QuickJS ref**: `js_proxy_call_handler`, `JS_CreateProxy` (~1000 lines)

### 7.2 Reflect object

- Static methods mirroring Proxy traps:
  - `Reflect.apply`, `Reflect.construct`, `Reflect.defineProperty`, `Reflect.deleteProperty`, `Reflect.get`, `Reflect.getOwnPropertyDescriptor`, `Reflect.getPrototypeOf`, `Reflect.has`, `Reflect.isExtensible`, `Reflect.ownKeys`, `Reflect.preventExtensions`, `Reflect.set`, `Reflect.setPrototypeOf`
- **QuickJS ref**: `js_reflect_funcs[]`

### 7.3 Test runner changes

- Remove `Proxy` and `Reflect` from `UNSUPPORTED_FEATURES`
- **Impact**: Unlocks 146 + 51 = 197 currently-skipped tests plus additional failing tests

---

## Phase 8: Async/Await + Async Generators

**Impact: ~+350 tests | Effort: XL**

### 8.1 Async functions

- `async function f() {}` must return a Promise
- `await expr` suspends execution, schedules continuation as microtask
- Async arrow functions: `async (x) => { await x; }`
- Async methods: `{ async method() {} }`
- Error handling: uncaught exceptions reject the returned Promise
- **Files**: `crates/vm/src/interpreter.rs`, `crates/parser/src/parser.rs`, `crates/vm/src/bytecode.rs`
- **QuickJS ref**: `OP_await`, `OP_return_async`, `JS_AsyncFunctionResume` (~500 lines)
- **Dependencies**: Promise (Phase 2.8)

### 8.2 Async generators

- `async function* gen() { yield await expr; }`
- Returns AsyncIterator with `next()` returning Promise
- `for await (const x of asyncIterable) {}`
- **QuickJS ref**: `OP_async_yield_star`, `JS_AsyncGeneratorResolve`
- **Dependencies**: Phase 8.1 + generators

### 8.3 `for-await-of`

- Parser already has `ForAwaitOfStart` opcode
- Need runtime implementation
- **Dependencies**: Phase 8.1

---

## Phase 9: Modules (import/export)

**Impact: ~+50 tests | Effort: L**

### 9.1 Module parsing

- `import x from "module"`, `import {a, b} from "module"`, `import * as ns from "module"`
- `export default expr`, `export { a, b }`, `export function f() {}`, `export const x = 1`
- `export * from "module"`, `export { a as b } from "module"`
- **File**: `crates/parser/src/parser.rs`, `crates/core/src/module.rs`
- **QuickJS ref**: `js_parse_import`, `js_parse_export`

### 9.2 Module execution

- Module namespace objects
- Live bindings (exports are live references)
- Circular dependency handling
- `import.meta` support
- **Files**: `crates/vm/src/interpreter.rs`, `crates/core/src/module.rs`

### 9.3 Dynamic import

- `import("module")` returns a Promise
- **QuickJS ref**: `OP_import` opcode

### 9.4 Test runner changes

- Remove `module` from `UNSUPPORTED_FLAGS`
- Handle module-type tests differently (parse as module, not script)

---

## Phase 10: WeakMap/WeakSet/WeakRef/FinalizationRegistry

**Impact: ~+50 tests | Effort: M**

### 10.1 WeakMap

- Constructor: `new WeakMap(iterable)`
- Methods: `get`, `set`, `has`, `delete`
- Keys must be objects (or unregistered symbols in ES2023+)
- Weak reference semantics: entries are removed when key is GC'd
- **QuickJS ref**: `js_weak_map_proto_funcs[]`

### 10.2 WeakSet

- Constructor: `new WeakSet(iterable)`
- Methods: `add`, `has`, `delete`
- **QuickJS ref**: `js_weak_set_proto_funcs[]`

### 10.3 WeakRef

- Constructor: `new WeakRef(target)`
- Method: `deref()` — returns target or undefined if GC'd
- **QuickJS ref**: `js_weak_ref_*` functions

### 10.4 FinalizationRegistry

- Constructor: `new FinalizationRegistry(callback)`
- Methods: `register(target, heldValue, unregisterToken)`, `unregister(unregisterToken)`
- Callback invoked after target is GC'd
- **QuickJS ref**: `js_finrec_*` functions

### 10.5 Test runner changes

- Remove WeakMap, WeakSet, WeakRef, FinalizationRegistry from `UNSUPPORTED_FEATURES`

---

## Phase 11: Remaining Edge Cases and Spec Compliance

**Impact: ~+500 tests | Effort: XL**

### 11.1 Property enumeration order

- Numeric indices first (ascending), then string keys (insertion order), then symbol keys (insertion order)
- `for-in` must walk prototype chain
- `Object.keys`/`values`/`entries` must follow this order
- **Files**: `crates/core/src/object.rs`

### 11.2 `with` statement correctness

- 98 with-statement failures
- `with(obj) { x }` must look up `x` on `obj` first, then in enclosing scope
- Assignments inside `with` must go to the right target
- `Symbol.unscopables` must be respected
- **Files**: `crates/vm/src/interpreter.rs` (WithGetVar, WithPutVar opcodes)
- **QuickJS ref**: `OP_with_get_var`, `OP_with_put_var`

### 11.3 TDZ (Temporal Dead Zone) enforcement

- Accessing `let`/`const` before declaration must throw ReferenceError
- Currently, TDZ checks exist (`GetLocCheck`, `SetLocUninitialized`) but may not be correctly emitted for all cases
- **Files**: `crates/vm/src/bytecode.rs`, `crates/parser/src/parser.rs`

### 11.4 Prototype chain correctness

- `Object.getPrototypeOf(Object.prototype)` === `null`
- `Object.getPrototypeOf(Array.prototype)` === `Object.prototype`
- All built-in prototypes must form correct chains
- `instanceof` must walk prototype chain correctly
- **Files**: `crates/vm/src/interpreter.rs`

### 11.5 `typeof` correctness

- `typeof null` === `"object"`
- `typeof function(){}` === `"function"`
- `typeof Symbol()` === `"symbol"`
- `typeof 1n` === `"bigint"`
- `typeof undeclaredVar` === `"undefined"` (not a ReferenceError)
- **Files**: `crates/vm/src/interpreter.rs`

### 11.6 Correct toString/valueOf/Symbol.toPrimitive coercion

- ToPrimitive algorithm must check `[Symbol.toPrimitive]` first, then `valueOf`/`toString` depending on hint
- `+obj` uses "number" hint
- `${obj}` uses "string" hint
- `obj + ""` uses "default" hint
- **Files**: `crates/vm/src/interpreter.rs`, `crates/builtins/src/coerce.rs`

### 11.7 Iterator protocol completeness

- `Symbol.iterator` must be used for all iterable protocols
- `iterator.return()` must be called on `break`/`return` from `for-of`
- `iterator.throw()` for generator delegation (`yield*`)
- Spread syntax (`[...iter]`, `f(...iter)`) must use iterator protocol
- Destructuring assignment must use iterator protocol for arrays
- **Files**: `crates/vm/src/interpreter.rs`

### 11.8 Class features edge cases

- Class heritage evaluation order
- Static class blocks (`static { ... }`)
- Computed property names in class bodies
- Private fields with `in` operator: `#field in obj`
- Method `.name` property for class methods
- `new.target` inside constructors
- **Files**: `crates/parser/src/parser.rs`, `crates/vm/src/bytecode.rs`, `crates/vm/src/interpreter.rs`

### 11.9 Tail call optimization (optional)

- 27 tests skipped for `tail-call-optimization`
- This is optional in the spec and most engines don't implement it
- **Recommendation**: Keep skipped; implement only if aiming for 100% compliance.

### 11.10 Error message and type correctness

- Many tests check specific error types (TypeError vs RangeError vs SyntaxError)
- Ensure operations throw the correct error type per spec
- **Files**: Throughout the codebase

### 11.11 JSON.parse / JSON.stringify edge cases

- `JSON.stringify` with replacer function
- `JSON.stringify` with space (indentation)
- `JSON.stringify` with `toJSON` method on values
- `JSON.parse` with reviver function
- `JSON.rawJSON` / `JSON.isRawJSON` (ES2024)
- BigInt serialization error
- **Files**: `crates/builtins/src/json.rs`
- **QuickJS ref**: `js_json_funcs[]`

### 11.12 Tagged templates

- Template literal tag function receives: array of strings (with `.raw` property), interpolated values
- The strings array should be frozen
- **Files**: `crates/vm/src/interpreter.rs`

---

## Implementation Order and Dependencies

```
Phase 0 (test runner) ─────────────────────────────── immediate, no deps
Phase 1 (parser fixes) ────────────────────────────── no deps
Phase 2 (built-in methods) ────────────────────────── no deps
Phase 3 (property descriptors) ────────────────────── Phase 2 (needs built-ins to exist)
Phase 4 (early errors) ────────────────────────────── no deps, parser-only
Phase 5 (eval) ────────────────────────────────────── Phase 1 (parser), Phase 3 (descriptors)
Phase 6 (RegExp) ──────────────────────────────────── Phase 2.4 (String methods depend on RegExp)
Phase 7 (Proxy/Reflect) ──────────────────────────── Phase 3 (descriptors), Phase 2 (built-ins)
Phase 8 (async/await) ─────────────────────────────── Phase 2.8 (Promise), Phase 1 (parser)
Phase 9 (modules) ─────────────────────────────────── Phase 8 (top-level await), Phase 5 (eval)
Phase 10 (WeakMap etc.) ───────────────────────────── Phase 7 (Proxy may use WeakMap internally)
Phase 11 (edge cases) ─────────────────────────────── all prior phases
```

Phases 0, 1, 2, 3, 4 can largely be done in parallel. Phase 0 is the highest-ROI item.

---

## Key Files Reference

| File | Purpose | Lines |
|---|---|---|
| `crates/vm/src/interpreter.rs` | Main VM interpreter, built-in dispatch | 12,950 |
| `crates/parser/src/parser.rs` | JavaScript parser | 7,813 |
| `crates/parser/src/lexer.rs` | Tokenizer/lexer | 2,095 |
| `crates/core/src/object.rs` | Object model, property flags, shapes | 1,352 |
| `crates/vm/src/methods.rs` | Built-in method registry and dispatch | 1,287 |
| `crates/vm/src/date.rs` | Date built-in implementation | 1,163 |
| `crates/vm/src/opcode.rs` | OpCode definitions | 1,108 |
| `crates/vm/src/bytecode.rs` | Bytecode compiler | 656 |
| `crates/vm/src/generator.rs` | Generator implementation | varies |
| `crates/core/src/runtime.rs` | Runtime state, job queue | 657 |
| `crates/builtins/src/json.rs` | JSON parse/stringify | 592 |
| `crates/builtins/src/math.rs` | Math built-in | 586 |
| `crates/builtins/src/string_ops.rs` | String operations | 599 |
| `crates/builtins/src/number.rs` | Number operations | 670 |
| `apps/test262-runner/src/main.rs` | Test runner | 746 |

## QuickJS Reference Functions

| Area | QuickJS Function/Table | Location in quickjs.c |
|---|---|---|
| Object static | `js_object_funcs[]` | ~line 40617 |
| Object proto | `js_object_proto_funcs[]` | ~line 40643 |
| Function proto | `js_function_proto_funcs[]` | ~line 40998 |
| Error proto | `js_error_proto_funcs[]` | ~line 41156 |
| Array static | `js_array_funcs[]` | ~line 41544 |
| Array proto | `js_array_proto_funcs[]` | ~line 44386 |
| Number static | `js_number_funcs[]` | ~line 44513 |
| Number proto | `js_number_proto_funcs[]` | ~line 44677 |
| String static | `js_string_funcs[]` | ~line 46472 |
| String proto | `js_string_proto_funcs[]` | ~line 46478 |
| Math static | `js_math_funcs[]` | ~line 47034 |
| RegExp proto | `js_regexp_proto_funcs[]` | ~line 48713 |
| JSON static | `js_json_funcs[]` | ~line 49795 |
| Reflect static | `js_reflect_funcs[]` | ~line 49968 |
| Proxy static | `js_proxy_funcs[]` | ~line 50922 |
| Symbol static | `js_symbol_funcs[]` | ~line 51102 |
| Symbol proto | `js_symbol_proto_funcs[]` | ~line 51069 |
| Map proto | `js_map_proto_funcs[]` | ~line 52565 |
| Set proto | `js_set_proto_funcs[]` | ~line 52589 |
| WeakMap proto | `js_weak_map_proto_funcs[]` | ~line 52615 |
| WeakSet proto | `js_weak_set_proto_funcs[]` | ~line 52627 |
| Generator proto | `js_generator_proto_funcs[]` | ~line 52703 |
| Promise static | `js_promise_funcs[]` | ~line 53811 |
| Promise proto | `js_promise_proto_funcs[]` | ~line 53823 |
| AsyncGenerator proto | `js_async_generator_proto_funcs[]` | ~line 54039 |
| Global functions | `js_global_funcs[]` | ~line 54416 |
| Date static | `js_date_funcs[]` | ~line 55512 |
| Date proto | `js_date_proto_funcs[]` | ~line 55518 |
| BigInt static | `js_bigint_funcs[]` | ~line 55780 |
| BigInt proto | `js_bigint_proto_funcs[]` | ~line 55785 |
| ArrayBuffer static | `js_array_buffer_funcs[]` | ~line 56411 |
| ArrayBuffer proto | `js_array_buffer_proto_funcs[]` | ~line 56820 |
| TypedArray base static | `js_typed_array_base_funcs[]` | ~line 58572 |
| TypedArray base proto | `js_typed_array_base_proto_funcs[]` | ~line 58578 |
| DataView proto | `js_dataview_proto_funcs[]` | ~line 59296 |
| Property define | `JS_DefineProperty` | ~line 8500 |
| Proxy handler | `js_proxy_call_handler` | ~line 50200 |
| Async resume | `JS_AsyncFunctionResume` | ~line 53400 |
| Eval | `JS_EvalInternal` | ~line 37000 |
| Module | `js_parse_import`/`js_parse_export` | ~line 32000 |
