# Remaining Gaps: Comprehensive rjs vs QuickJS Comparison

## 1. Executive Summary

**Current state** (as of Phase G): **6,896 passed**, 7,144 failed, 6,238 skipped out of **20,278 total** test262 tests scanned. Pass rate is 34% of total, 49% of non-skipped. The rjs engine covers basic language semantics, destructuring, for-in/for-of, generators, classes, Promise, Map/Set, BigInt/Symbol, TypedArray/ArrayBuffer/DataView, Date, tagged templates, and GC. The test262 runner scans 63 curated directories.

**Assessment**: rjs has reached solid foundational coverage. The major remaining gaps fall into three categories:
1. **Missing built-in methods and objects** (Proxy, Reflect, WeakMap/WeakSet, WeakRef, RegExp object, JSON with runtime, Function.prototype, many Array/String/Object methods)
2. **Language feature completeness issues** (async/await, async generators, modules, eval, optional chaining edge cases, property descriptor compliance)
3. **Spec compliance gaps** (property enumeration order, frozen/sealed enforcement, TDZ, strict mode, correct error types)

---

## 2. Gap Inventory

### A. Language Features (Parser + Runtime)

#### A1. Destructuring — IMPLEMENTED (basic)
- **Status**: Array patterns, object patterns, nested patterns, rest elements, default values in declarations and params all work.
- **Gaps**:
  - Computed property keys in destructuring: `let {[expr]: x} = obj` — **not implemented**
  - Destructuring with `for-in` (only `for-of` is wired)
  - Nested rest in array: `let [a, ...[b, c]] = arr` — untested
  - Assignment destructuring to member expressions: `({a: obj.x} = src)` — **not implemented**
  - QuickJS ref: `js_parse_destructuring_element` in quickjs.c ~line 28500
  - Effort: **M** | Impact: ~30 tests

#### A2. for-in / for-of — IMPLEMENTED (basic)
- **Status**: Both work for arrays and objects with simple patterns.
- **Gaps**:
  - `for-in` does not respect property enumeration order (numeric keys first, then insertion order)
  - `for-in` does not walk prototype chain for enumerable properties
  - `for-of` does not call `[Symbol.iterator]` on arbitrary objects — hardcoded for arrays/strings/Maps/Sets/generators
  - `for-of` with `return`/`break` does not call `iterator.return()` (iterator close)
  - QuickJS ref: `OP_for_in_start`, `OP_for_in_next`, `OP_for_of_start` in quickjs.c
  - Effort: **M** | Impact: ~80 tests

#### A3. Optional Chaining (`?.`) — IMPLEMENTED in parser
- **Status**: Lexer produces `QuestionDot` token, parser handles `a?.b`, `a?.[b]`, `a?.()`.
- **Gaps**:
  - Short-circuiting may not propagate correctly through chains like `a?.b.c.d` (should short-circuit the whole chain)
  - `delete a?.b` should short-circuit to `true` for nullish
  - QuickJS ref: `OP_check_undefined_or_null`, `OP_if_true8` sequences
  - Effort: **S** | Impact: ~15 tests

#### A4. Nullish Coalescing (`??`) — IMPLEMENTED
- **Status**: Works. No known gaps.

#### A5. Logical Assignment (`&&=`, `||=`, `??=`) — IMPLEMENTED
- **Status**: Parser emits correctly. Runtime handles them.
- **Gaps**:
  - Short-circuit semantics may not skip the setter call when short-circuiting (spec: `a.b ??= c` should NOT call the setter if `a.b` is not nullish)
  - Effort: **S** | Impact: ~10 tests

#### A6. Async/Await — NOT IMPLEMENTED
- **Status**: Parser recognizes `async` and `await` keywords. `async function` parsed but body executes synchronously. `await` is not actually asynchronous.
- **What's needed**:
  - `async function f() {}` must return a Promise
  - `await expr` must suspend, schedule continuation as microtask
  - `for await (... of ...)` async iteration
  - Top-level `await` in modules
  - QuickJS ref: `OP_await` opcode, `JS_AsyncFunctionResume` (~500 lines)
  - Effort: **L** | Impact: ~200+ tests
  - Dependencies: Promise (implemented), Generator (implemented)

#### A7. Async Generators — NOT IMPLEMENTED
- **Status**: Not parsed or executed.
- **What's needed**:
  - `async function* gen() { yield await expr; }`
  - Returns an async iterator (with `next()` returning Promise)
  - QuickJS ref: `OP_async_yield_star`, `JS_AsyncGeneratorResolve`
  - Effort: **L** | Impact: ~50 tests
  - Dependencies: A6 (async/await), generators

#### A8. Regular Expressions (full) — PARTIAL
- **Status**: `rjs-regexp` crate compiles and executes basic patterns. Parser handles `/pattern/flags` literals. Interpreter creates regex match result objects.
- **Gaps**:
  - **No RegExp constructor**: `new RegExp(pattern, flags)` — skipped in test runner
  - RegExp instance properties (`source`, `flags`, `lastIndex`, `global`, etc.) not as object properties
  - `String.prototype.match()`, `matchAll()`, `search()`, `replaceAll()` — **not implemented**
  - `RegExp.prototype.exec()`, `test()` — **not implemented** as proper methods
  - Named capture groups exposed as `groups` on match result — partial
  - Lookbehind assertions — marked unsupported
  - Unicode property escapes (`\p{...}`) — marked unsupported
  - QuickJS ref: `js_regexp_exec`, `js_regexp_constructor`, `JS_RegExpExec` (~800 lines)
  - Effort: **L** | Impact: ~500+ tests (huge category)

#### A9. Modules (import/export) — SKELETON
- **Status**: `ModuleDef` type exists. Parser can parse `import`/`export` syntax. `FsModuleLoader` can resolve and read files. Module evaluation is NOT connected to the interpreter.
- **Gaps**:
  - Module linking, evaluation, and live bindings not implemented
  - `import.meta` returns undefined
  - Dynamic `import()` returns undefined
  - Module namespace objects not created
  - Circular dependency handling not implemented
  - QuickJS ref: `JS_EvalModule`, `js_inner_module_linking`, `js_inner_module_evaluation` (~1000 lines)
  - Effort: **XL** | Impact: ~1000+ tests (entire `built-ins/` module tests)

#### A10. `with` Statement — IMPLEMENTED
- **Status**: Works with basic scope chain lookup.
- **Gaps**: May not handle `Symbol.unscopables` correctly.

#### A11. Labels / Labeled break/continue — IMPLEMENTED
- **Status**: Parser handles labels, break/continue with labels works.
- **Gaps**: Labeled `break` from nested `switch` inside loops may have edge cases.

#### A12. Comma Operator — IMPLEMENTED
- No known gaps.

#### A13. eval / Function Constructor — PARTIAL
- **Status**: `eval(code)` re-parses and executes code in the current scope's globals. `Function` constructor skipped.
- **Gaps**:
  - Direct vs indirect eval distinction not implemented (indirect eval should use global scope)
  - `eval` does not create proper variable bindings in the caller's scope
  - `new Function("a", "b", "return a + b")` — **not implemented**
  - Strict mode `eval` should have its own scope
  - QuickJS ref: `JS_EvalThis`, `JS_EvalObject`, `js_function_constructor` (~400 lines)
  - Effort: **M** | Impact: ~100 tests

#### A14. Strict Mode — PARTIAL
- **Status**: Parser does not track strict mode. Engine does not enforce strict-mode restrictions.
- **Gaps**:
  - `"use strict"` directive not parsed/honored
  - Octal literals not rejected in strict mode
  - `arguments` and `eval` binding restrictions not enforced
  - `with` not rejected in strict mode
  - Implicit global creation not rejected
  - QuickJS ref: `JS_MODE_STRICT` flag, ~100 checks throughout
  - Effort: **M** | Impact: ~200 tests

### B. Built-in Objects

#### B1. Object — PARTIAL
- **Implemented**: `Object.keys`, `Object.values`, `Object.create`, `Object.defineProperty`, `Object.getPrototypeOf`, `Object.assign`
- **Missing**:
  - `Object.entries` — **not implemented**
  - `Object.freeze`, `Object.seal`, `Object.isFrozen`, `Object.isSealed` — **not implemented**
  - `Object.is` — **not implemented** (marked unsupported feature)
  - `Object.hasOwn` — **not implemented** (marked unsupported feature)
  - `Object.setPrototypeOf` — **not implemented**
  - `Object.fromEntries` — **not implemented** (marked unsupported feature)
  - `Object.getOwnPropertyDescriptor` — implemented but returns simplified descriptor (may lack accessor support)
  - `Object.getOwnPropertyDescriptors` — **not implemented**
  - `Object.getOwnPropertyNames`, `Object.getOwnPropertySymbols` — **not implemented**
  - `Object.preventExtensions`, `Object.isExtensible` — `preventExtensions` exists on `JsObject` but not wired as static method
  - `Object.defineProperties` — **not implemented**
  - `Object.groupBy` — **not implemented**
  - QuickJS ref: `js_object_funcs` table (~600 lines of method implementations)
  - Effort: **M** | Impact: ~300 tests

#### B2. Array — PARTIAL
- **Implemented**: `push`, `pop`, `join`, `indexOf`, `includes`, `map`, `filter`, `forEach`, `slice`, `Array.isArray`
- **Missing**:
  - `shift`, `unshift` — **not implemented**
  - `splice` — **not implemented**
  - `concat` — **not implemented**
  - `reverse`, `sort` — **not implemented**
  - `reduce`, `reduceRight` — **not implemented**
  - `find`, `findIndex`, `findLast`, `findLastIndex` — **not implemented**
  - `every`, `some` — **not implemented**
  - `flat`, `flatMap` — **not implemented** (marked unsupported)
  - `fill`, `copyWithin` — **not implemented**
  - `Array.from`, `Array.of` — **not implemented**
  - `at` — **not implemented** (marked unsupported)
  - `toSorted`, `toReversed`, `toSpliced`, `with` — **not implemented** (marked unsupported / change-array-by-copy)
  - `keys`, `values`, `entries` — **not implemented** (values marked unsupported)
  - `lastIndexOf` — **not implemented**
  - `toString`, `toLocaleString` — **not implemented**
  - QuickJS ref: `js_array_proto_funcs` (~1200 lines)
  - Effort: **L** | Impact: ~500+ tests

#### B3. String — PARTIAL
- **Implemented**: `charAt`, `charCodeAt`, `indexOf`, `slice`, `substring`, `toUpperCase`, `toLowerCase`, `trim`, `split`, `replace`, `includes`, `startsWith`, `endsWith`, `String.fromCharCode`, `length`
- **Missing**:
  - `lastIndexOf` — **not implemented**
  - `search`, `match`, `matchAll` — **not implemented** (depend on RegExp)
  - `replaceAll` — **not implemented**
  - `repeat` — implemented in builtins crate but **not wired** to interpreter
  - `padStart`, `padEnd` — implemented in builtins crate but **not wired**
  - `trimStart`, `trimEnd` — implemented in builtins crate but **not wired**
  - `at` — **not implemented**
  - `codePointAt` — **not implemented**
  - `normalize` — **not implemented**
  - `localeCompare` — **not implemented**
  - `String.fromCodePoint` — **not implemented**
  - `String.raw` — **not implemented**
  - `concat` (prototype method) — **not implemented**
  - `[Symbol.iterator]` — **not implemented** (iteration over string chars)
  - QuickJS ref: `js_string_proto_funcs` (~800 lines)
  - Effort: **M** | Impact: ~200 tests

#### B4. Number — PARTIAL
- **Implemented**: `Number.isNaN`, `Number.isFinite`, `Number.isInteger`, constants (MAX_SAFE_INTEGER, etc.)
- **Missing**:
  - `Number.isSafeInteger` — **not implemented**
  - `Number.parseInt`, `Number.parseFloat` — **not implemented** (global versions exist but not as Number static)
  - `Number.prototype.toFixed` — **not implemented**
  - `Number.prototype.toPrecision` — **not implemented**
  - `Number.prototype.toExponential` — **not implemented**
  - `Number.prototype.toString(radix)` — **not implemented** (radix argument)
  - `Number.prototype.toLocaleString` — **not implemented**
  - QuickJS ref: `js_number_proto_funcs` (~600 lines)
  - Effort: **M** | Impact: ~100 tests

#### B5. Math — MOSTLY COMPLETE
- **Implemented**: `abs`, `ceil`, `floor`, `round`, `max`, `min`, `pow`, `sqrt`, `log`, `random`, `trunc`, `sign`, all constants, plus `cbrt`, `log2`, `log10`, `log1p`, `exp`, `expm1`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `sinh`, `cosh`, `tanh`, `asinh`, `acosh`, `atanh`, `hypot`, `clz32`, `imul`, `fround`
- **Missing from resolve_math_static**:
  - `Math.cbrt`, `Math.log2`, `Math.log10`, `Math.log1p`, `Math.exp`, `Math.expm1`, `Math.sin`, `Math.cos`, `Math.tan`, `Math.asin`, `Math.acos`, `Math.atan`, `Math.atan2`, `Math.sinh`, `Math.cosh`, `Math.tanh`, `Math.asinh`, `Math.acosh`, `Math.atanh`, `Math.hypot`, `Math.clz32`, `Math.imul`, `Math.fround` — **implemented in builtins crate but NOT wired** in `resolve_math_static`!
  - Only `abs`, `floor`, `ceil`, `round`, `max`, `min`, `pow`, `sqrt`, `log`, `random`, `trunc`, `sign` are wired.
  - Effort: **S** | Impact: ~50 tests (easy win — just wire existing implementations)

#### B6. Function — MINIMAL
- **Implemented**: Functions are callable, closures work, `this` binding works.
- **Missing**:
  - `Function.prototype.bind` — **not implemented**
  - `Function.prototype.call` — skipped in test runner
  - `Function.prototype.apply` — skipped in test runner
  - `Function.prototype.toString` — **not implemented** (should return source)
  - `Function.prototype.length` — **not implemented** (formal param count)
  - `Function.prototype.name` — **not implemented** (function name)
  - `arguments` object — **partially implemented** (no `callee`, not array-like in all cases)
  - `new Function(...)` constructor — **not implemented**
  - QuickJS ref: `js_function_proto_funcs` + `JS_CallBound` (~300 lines)
  - Effort: **M** | Impact: ~200 tests (`.call`/`.apply` alone is huge — test runner skips all such tests)

#### B7. RegExp (as object) — NOT IMPLEMENTED
- See A8 above. The `rjs-regexp` crate handles compilation/execution but there is no `RegExp` constructor object, no `RegExp.prototype` methods.
- Effort: **L** | Impact: ~500 tests

#### B8. JSON — STUB
- **Status**: `json_parse` and `json_stringify` exist in builtins crate. `json_parse` returns `UNDEFINED` for arrays/objects (can't allocate without runtime). `JSON.` prefix in test source causes skip.
- **Gaps**:
  - `JSON.parse` with reviver — **not implemented**
  - `JSON.stringify` with replacer, space — **not implemented**
  - `JSON.parse`/`stringify` for objects and arrays — requires runtime integration
  - QuickJS ref: `js_json_parse`, `js_json_stringify` (~600 lines)
  - Effort: **M** | Impact: ~100 tests

#### B9. Error Types — PARTIAL
- **Implemented**: `Error`, `TypeError`, `ReferenceError`, `SyntaxError`, `RangeError`, `URIError`, `EvalError` constructors exist. Error objects have `message` property.
- **Missing**:
  - `AggregateError` — **not implemented** (marked unsupported)
  - `Error.prototype.stack` — **not implemented**
  - `Error.prototype.name` — may not be set correctly on all error types
  - `Error.cause` — **not implemented**
  - Proper `instanceof` checking (constructor identity not preserved through error chain)
  - QuickJS ref: `js_error_class_init`, `js_error_proto_funcs`
  - Effort: **S** | Impact: ~30 tests

#### B10. Proxy / Reflect — NOT IMPLEMENTED
- **Status**: Completely absent. Marked as unsupported feature.
- **What's needed**: 14 trap types (get, set, has, deleteProperty, ownKeys, getOwnPropertyDescriptor, defineProperty, getPrototypeOf, setPrototypeOf, isExtensible, preventExtensions, apply, construct)
- QuickJS ref: `js_proxy_exotic_methods`, `js_reflect_funcs` (~1100 lines)
- Effort: **XL** | Impact: ~300 tests
- Note: Proxy is a foundational spec feature. Many tests use it to verify internal method semantics.

#### B11. WeakMap / WeakSet — NOT IMPLEMENTED
- **Status**: Marked as unsupported feature.
- QuickJS ref: `js_weakmap_funcs`, `js_weakset_funcs` (~200 lines)
- Effort: **M** | Impact: ~50 tests
- Dependencies: GC weak reference support

#### B12. WeakRef / FinalizationRegistry — NOT IMPLEMENTED
- **Status**: Marked as unsupported feature.
- Effort: **M** | Impact: ~20 tests
- Dependencies: GC weak reference support

#### B13. SharedArrayBuffer / Atomics — NOT IMPLEMENTED
- **Status**: Marked as unsupported feature.
- Effort: **XL** | Impact: ~50 tests (low priority)

#### B14. Intl — NOT IMPLEMENTED
- **Status**: No internationalization support.
- Effort: **XL** | Impact: ~0 tests in current suite (not scanned)
- Note: QuickJS-ng doesn't include Intl either; it's typically a separate ICU binding.

#### B15. URI Functions — NOT IMPLEMENTED
- `encodeURI`, `decodeURI`, `encodeURIComponent`, `decodeURIComponent` — **not implemented**
- Effort: **S** | Impact: ~20 tests
- QuickJS ref: `js_global_encodeURI` etc. (~100 lines)

#### B16. globalThis — NOT IMPLEMENTED
- **Status**: Marked as unsupported feature.
- Effort: **S** | Impact: ~10 tests (wire the global object to a `globalThis` binding)

### C. Object Model & Property Descriptors

#### C1. Property Attributes — PARTIAL
- **Status**: `PropertyFlags` has configurable/enumerable/writable/getset bits. `Object.defineProperty` works for basic cases.
- **Gaps**:
  - **Writable enforcement**: Setting a non-writable property silently succeeds instead of throwing in strict mode
  - **Configurable enforcement**: Redefining a non-configurable property is not properly rejected
  - **Enumerable filtering**: `for-in` and `Object.keys` do not respect the enumerable flag
  - Property attributes are tracked in Shape but the simple_props HashMap (used for runtime property access) does not carry attributes
  - Effort: **L** | Impact: ~200 tests (systemic)

#### C2. Accessor Properties (get/set) — PARTIAL
- **Status**: `Property::GetSet` variant exists. Class getters/setters work.
- **Gaps**:
  - Object literal `get`/`set` syntax works but getter/setter invocation through the simple_props path may not trigger
  - `Object.defineProperty` with `get`/`set` descriptor — partially works
  - Accessor on prototype chain — **not properly invoked** during property access
  - Effort: **M** | Impact: ~100 tests

#### C3. Property Enumeration Order — NOT SPEC-COMPLIANT
- **Status**: Properties are stored in HashMap (simple_props), which does not guarantee insertion order.
- **Spec requirement**: Integer indices sorted numerically first, then string keys in insertion order, then symbol keys in insertion order.
- QuickJS ref: Uses ordered property arrays with shape-based indexing.
- Effort: **L** | Impact: ~50 tests (but affects correctness of many features)

#### C4. Non-extensible / Frozen / Sealed — PARTIAL
- **Status**: `Object.preventExtensions` exists on JsObject but not wired as static method. `Object.freeze`/`Object.seal` not implemented.
- **Gaps**: All three static methods missing; enforcement of frozen/sealed state on property writes missing.
- Effort: **M** | Impact: ~50 tests

### D. Error Handling

#### D1. try/catch/finally — IMPLEMENTED (well)
- **Status**: Full support including catch-with-binding, finally, nested try blocks.
- **Gaps**:
  - Optional catch binding (`catch { }` without parameter) — skipped in test runner (marked unsupported)
  - `finally` + `return` interaction: works for generators, may have edge cases for normal functions
  - Effort: **S** | Impact: ~20 tests

#### D2. Error Stack Traces — NOT IMPLEMENTED
- **Status**: No `.stack` property on errors.
- Effort: **S** | Impact: ~5 tests

#### D3. Error.cause — NOT IMPLEMENTED
- Effort: **S** | Impact: ~5 tests

### E. Scope & Closures

#### E1. Lexical Scoping — IMPLEMENTED (mostly)
- **Status**: Block scoping with `let`/`const` works. Closures capture correctly.
- **Gaps**:
  - **TDZ (Temporal Dead Zone)**: Accessing `let`/`const` before declaration does not throw `ReferenceError`
  - Block-scoped function declarations (Annex B) — not implemented
  - QuickJS ref: `OP_check_var`, TDZ check on `OP_get_loc`
  - Effort: **M** | Impact: ~80 tests

#### E2. Closure Capture (let vs var in loops) — IMPLEMENTED
- **Status**: `let` in `for` loops creates per-iteration bindings.

#### E3. Function Hoisting — IMPLEMENTED
- **Status**: `var` declarations and function declarations are hoisted.
- **Gaps**: Function declarations in blocks (Annex B semantics) not fully handled.

### F. Spec Compliance / Test262 Runner Gaps

#### F1. Test Runner Over-Skipping
The test runner explicitly skips tests containing:
- `new RegExp(` or `RegExp` — skips all regex tests
- `JSON.` — skips all JSON tests
- `__proto__` — skips prototype chain tests
- `.call(` or `.apply(` — skips vast number of tests
- Many feature flags still listed as unsupported that are now implemented

**Quick wins by removing skip rules**:
- Remove `"class"` from UNSUPPORTED_FEATURES (classes are implemented)
- Remove `"super"` from UNSUPPORTED_FEATURES (super is implemented)
- Remove `"template"` from UNSUPPORTED_FEATURES (tagged templates implemented)
- Remove `"optional-catch-binding"` — small fix to parser
- Remove `"new.target"` — implement as `undefined` for non-constructor calls
- Remove `.call(` / `.apply(` skip — implement `Function.prototype.call/apply`
- Remove `JSON.` skip — wire JSON to runtime
- Remove `RegExp` skip — wire RegExp constructor

Effort: **S** each | Impact: potentially ~1000+ tests unblocked

#### F2. Strict Mode Not Enforced
Almost no strict mode enforcement. This causes both false passes (tests that should fail in strict mode pass in sloppy) and false failures (strict-mode tests that expect certain errors).
- Effort: **L** | Impact: ~200 tests

#### F3. Correct Error Types
Many operations throw the wrong error type (e.g., `TypeError` where `ReferenceError` is expected, or generic `JsError::Internal` where a specific type is needed).
- Effort: **M** | Impact: ~50 tests

---

## 3. Priority-Ordered Implementation Roadmap

### Phase 1: Quick Wins (S effort, high ROI)

| # | Gap | Effort | Est. Test Impact | Description |
|---|-----|--------|-----------------|-------------|
| 1.1 | Wire remaining Math methods | S | +50 | Add cbrt, log2, sin, cos, etc. to `resolve_math_static` |
| 1.2 | Remove stale skip rules | S | +200 | Remove class, super, template, etc. from UNSUPPORTED_FEATURES |
| 1.3 | Wire string methods | S | +30 | Wire repeat, padStart, padEnd, trimStart, trimEnd already in builtins |
| 1.4 | globalThis | S | +10 | Wire global object as `globalThis` binding |
| 1.5 | URI functions | S | +20 | encodeURI/decodeURI/encodeURIComponent/decodeURIComponent |
| 1.6 | Object.entries | S | +20 | Complement to already-implemented keys/values |
| 1.7 | Object.is | S | +15 | SameValue comparison (NaN === NaN, +0 !== -0) |
| 1.8 | Object.hasOwn | S | +10 | Simple hasOwnProperty static |
| 1.9 | Error.cause + Error.name | S | +10 | Accept cause in Error constructor, set name on subtypes |
| 1.10 | Optional catch binding | S | +20 | Parser change: `catch { }` without parameter |
| **Total** | | **~2 days** | **+385** | |

### Phase 2: Function Infrastructure (M effort, very high ROI)

| # | Gap | Effort | Est. Test Impact | Description |
|---|-----|--------|-----------------|-------------|
| 2.1 | Function.prototype.call | M | +200 | Unblocks vast number of tests currently skipped |
| 2.2 | Function.prototype.apply | M | +100 | Same impact scope as call |
| 2.3 | Function.prototype.bind | M | +50 | Creates bound function wrapper |
| 2.4 | Function.length/name | S | +30 | Report formal param count and function name |
| 2.5 | arguments object | M | +40 | Proper arguments with length, callee (sloppy mode) |
| **Total** | | **~3 days** | **+420** | |

### Phase 3: Array Prototype Completion (M-L effort, high ROI)

| # | Gap | Effort | Est. Test Impact | Description |
|---|-----|--------|-----------------|-------------|
| 3.1 | shift, unshift, splice | M | +80 | Core mutating methods |
| 3.2 | concat, reverse, sort | M | +80 | Core methods |
| 3.3 | reduce, reduceRight | M | +40 | Functional methods |
| 3.4 | find, findIndex, findLast, findLastIndex | M | +40 | Search methods |
| 3.5 | every, some | S | +30 | Predicate methods |
| 3.6 | fill, copyWithin | S | +20 | ES6 methods |
| 3.7 | Array.from, Array.of | M | +40 | Static factory methods |
| 3.8 | keys, values, entries | M | +30 | Iterator methods |
| 3.9 | lastIndexOf | S | +10 | Simple search |
| 3.10 | at, flat, flatMap | M | +30 | Modern methods |
| **Total** | | **~5 days** | **+400** | |

### Phase 4: Property Model Correctness (L effort, medium ROI)

| # | Gap | Effort | Est. Test Impact | Description |
|---|-----|--------|-----------------|-------------|
| 4.1 | Property enumeration order | L | +50 | Replace HashMap with ordered map for simple_props |
| 4.2 | Writable/configurable enforcement | M | +80 | Enforce flags on property set/define |
| 4.3 | Object.freeze / seal / isFrozen / isSealed | M | +50 | Freeze/seal support |
| 4.4 | Object.preventExtensions / isExtensible | S | +20 | Wire existing prevent_extensions |
| 4.5 | Accessor invocation on prototype | M | +60 | Trigger get/set on proto chain lookup |
| 4.6 | Object.defineProperties | S | +10 | Batch defineProperty |
| 4.7 | Object.getOwnPropertyNames/Symbols | S | +15 | Enumeration utilities |
| 4.8 | Object.setPrototypeOf | S | +10 | Complement getPrototypeOf |
| 4.9 | Object.fromEntries | S | +15 | Inverse of Object.entries |
| **Total** | | **~5 days** | **+310** | |

### Phase 5: JSON and RegExp (L effort, high ROI)

| # | Gap | Effort | Est. Test Impact | Description |
|---|-----|--------|-----------------|-------------|
| 5.1 | JSON.parse with runtime | L | +80 | Produce real objects/arrays from JSON |
| 5.2 | JSON.stringify with runtime | L | +50 | Serialize objects/arrays |
| 5.3 | RegExp constructor | L | +100 | `new RegExp(pattern, flags)` |
| 5.4 | RegExp.prototype.exec/test | M | +80 | Core regex methods |
| 5.5 | String.prototype.match/search/matchAll | M | +60 | Regex-based string methods |
| 5.6 | String.prototype.replaceAll | S | +15 | Global replacement |
| **Total** | | **~7 days** | **+385** | |

### Phase 6: Async/Await (L effort, medium ROI)

| # | Gap | Effort | Est. Test Impact | Description |
|---|-----|--------|-----------------|-------------|
| 6.1 | async function → Promise | L | +100 | Wrap async body in Promise |
| 6.2 | await suspension | L | +80 | Suspend at await, schedule continuation |
| 6.3 | for-await-of | M | +20 | Async iteration |
| 6.4 | Async generators | L | +50 | async function* + yield + await |
| **Total** | | **~7 days** | **+250** | |

### Phase 7: Scope & Compliance (L effort, medium ROI)

| # | Gap | Effort | Est. Test Impact | Description |
|---|-----|--------|-----------------|-------------|
| 7.1 | TDZ enforcement | M | +80 | ReferenceError for let/const before declaration |
| 7.2 | Strict mode | L | +200 | Parse and enforce "use strict" |
| 7.3 | Correct error types | M | +50 | Audit and fix error type mismatches |
| 7.4 | for-in prototype walk + order | M | +30 | Spec-compliant for-in |
| 7.5 | Iterator close on break/return | M | +20 | Call iterator.return() |
| **Total** | | **~5 days** | **+380** | |

### Phase 8: Missing Built-ins (XL effort, lower ROI)

| # | Gap | Effort | Est. Test Impact | Description |
|---|-----|--------|-----------------|-------------|
| 8.1 | Proxy | XL | +200 | 14 trap types |
| 8.2 | Reflect | L | +50 | Mirror of Proxy traps |
| 8.3 | WeakMap / WeakSet | M | +50 | Weak reference collections |
| 8.4 | WeakRef / FinalizationRegistry | M | +20 | GC observability |
| 8.5 | Number.prototype methods | M | +50 | toFixed, toPrecision, etc. |
| 8.6 | eval improvements | M | +50 | Direct/indirect, strict scoping |
| 8.7 | Symbol.for / Symbol.keyFor | S | +10 | Global symbol registry |
| **Total** | | **~10 days** | **+430** | |

---

## 4. Quick Wins (Top 10 by ROI)

1. **Remove stale skip rules from test runner** — S effort, +200 tests. Many features like classes, super, templates are already implemented but tests are still skipped.

2. **Implement Function.prototype.call/apply** — M effort, +300 tests. The test runner skips ALL tests containing `.call(` or `.apply(`, which is a huge category.

3. **Wire remaining Math methods** — S effort, +50 tests. The builtins crate has 30+ Math functions; only 12 are wired to `resolve_math_static`.

4. **Wire string builtins (repeat, padStart, padEnd, trimStart, trimEnd)** — S effort, +30 tests. Already implemented in `string_ops.rs` but not dispatched.

5. **Object.entries + Object.is + Object.hasOwn** — S effort, +45 tests. Trivial additions to the Object static namespace.

6. **Array shift/unshift/splice** — M effort, +80 tests. Core array methods used everywhere.

7. **globalThis** — S effort, +10 tests. Single line to wire.

8. **URI encode/decode functions** — S effort, +20 tests. Standard library functions.

9. **Optional catch binding** — S effort, +20 tests. Tiny parser change.

10. **JSON.parse/stringify with runtime objects** — L effort, +130 tests. Currently all JSON tests are skipped.

---

## 5. Systemic Issues

### 5.1. Dual Property Systems
The biggest architectural issue is that `JsObject` has TWO property storage mechanisms:
- **Shape-based `properties: Vec<Property>`** — formal property descriptors with atoms, flags, hash table. Used by `define_property`/`get_property`.
- **`simple_props: HashMap<String, JsValue>`** — string-keyed flat map. Used by the interpreter for ALL runtime property access (`get_property_by_name`, `set_property_by_name`).

These two systems are not synchronized. Properties defined via `Object.defineProperty` go through the shape system but runtime reads go through `simple_props`. This means:
- Property attributes (writable, enumerable, configurable) set via `defineProperty` are not enforced during normal access
- `Object.keys()` reads from `simple_props` not from the shape
- Getters/setters defined via `defineProperty` are not triggered by normal access

**Fix**: Unify property access through the shape system, with `simple_props` as a fast path that delegates to shapes for attribute checks. This is a **systemic refactor** that blocks many compliance improvements.

### 5.2. No Proper Prototype Chain for Built-ins
Built-in methods are resolved via hardcoded `resolve_*_method` functions that check class_id or marker properties. There is no actual `Array.prototype` object, no `String.prototype` object, etc. This means:
- `[].constructor === Array` — false (no constructor property)
- `Object.getPrototypeOf([])` — does not return Array.prototype
- User code cannot add methods to built-in prototypes
- `instanceof` only works for user-defined constructors with `$$instances` tracking

**Fix**: Create actual prototype objects for each built-in type during runtime initialization. Wire method lookup through the prototype chain. This is another **systemic change**.

### 5.3. Test Runner Skip Heuristics
The test runner uses source-text pattern matching (e.g., `source.contains("JSON.")`) to skip tests. This is overly aggressive — many tests that mention "JSON" in comments or in unrelated code get skipped. The feature-flag-based skipping is more appropriate but the UNSUPPORTED_FEATURES list is stale.

**Fix**: Remove source-pattern-based skips; rely only on feature flags from YAML frontmatter.

### 5.4. No String-to-Object Auto-boxing
When a method is called on a string primitive (e.g., `"hello".charAt(0)`), JavaScript auto-boxes the primitive to a String object. rjs handles this via `resolve_string_method` which pattern-matches on method names. But it does not create a temporary wrapper object, which means:
- `String.prototype.customMethod` — won't work on string primitives
- `Object.getPrototypeOf("str")` — won't return String.prototype
Similar issues exist for Number and Boolean auto-boxing.

### 5.5. Closure Variable References
rjs closures capture by copying locals at the time the closure is created. QuickJS uses `JSVarRef` (closure variable references) that allow multiple closures to share the same mutable binding. This matters for:
- Closures that modify shared variables
- `let` in `for` loops (rjs handles this specially but the general mechanism is missing)
- Mutation visibility between nested closures

QuickJS ref: `add_closure_var`, `OP_get_var_ref`, `OP_put_var_ref` (~200 lines)
