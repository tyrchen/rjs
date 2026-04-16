# Skip Elimination and Failure Resolution Plan

## Current State (2026-04-15)

| Metric | Count |
|---|---|
| Total tests | 37,255 |
| Passed | 27,999 (75.1%) |
| Failed | 6,645 (17.8%) |
| Skipped | 2,611 (7.0%) |
| Pass rate (non-skipped) | 80.8% |

## Summary Table

| # | Item | Type | Tests Affected | Effort | Section |
|---|---|---|---|---|---|
| 1 | Remove `FinalizationRegistry` skip | Stale skip | 48 | S | A |
| 2 | Remove `WeakRef` skip | Stale skip | 34 | S | A |
| 3 | Remove `iterator-helpers` skip | Stale skip | 392 | S | A |
| 4 | Add `joint-iteration` to skip or implement zip/zipKeyed/concat | Missing skip/impl | 78 fail + 32 skip | S-M | A/B |
| 5 | Remove `new.target` skip + implement properly | Partial impl | 55 | M | B |
| 6 | Remove `symbols-as-weakmap-keys` skip + implement | Small impl | 24 | S | B |
| 7 | Remove `iterator-sequencing` skip (if covered by existing impl) | Check | 32 | S | A/B |
| 8 | Remove unused skips (`dynamic-import`, `import.meta`, etc.) | Dead skip | 0 | S | A |
| 9 | Array method generic object coercion | Failure fix | ~500 | L | F |
| 10 | Object.defineProperty/defineProperties/create | Failure fix | ~277 | M | F |
| 11 | RegExp prototype methods | Failure fix | ~291 | L | F |
| 12 | Class element edge cases | Failure fix | ~345 | L | F |
| 13 | Function strict mode / caller/arguments | Failure fix | ~256 | M | F |
| 14 | Promise combinator methods | Failure fix | ~303 | L | F |
| 15 | String method edge cases | Failure fix | ~413 | L | F |
| 16 | TypedArray/DataView completeness | Failure fix | ~666 | XL | F |
| 17 | Early error detection | Failure fix | ~104 | L | F |
| 18 | RegExp modifiers + named groups + escape | Failure fix | ~111 | L | F |
| 19 | `with` statement compound assignment | Failure fix | ~101 | M | F |
| 20 | `for-of` destructuring/control flow | Failure fix | ~99 | M | F |
| 21 | Proxy/Reflect | Large impl | 154 skip + 63 fail | XL | D |
| 22 | `regexp-unicode-property-escapes` | Large impl | 679 | XL | D |
| 23 | `resizable-arraybuffer` | Large impl | 407 | L | C |
| 24 | `detachArrayBuffer` ($262) | Infra + impl | 265 | M | C |
| 25 | `cross-realm` | Arch change | 136 | XL | E |
| 26 | `SharedArrayBuffer` / Atomics | Threading | 111 | XL | E |
| 27 | `regexp-v-flag` (unicodeSets) | Large impl | 93 | L | D |
| 28 | `tail-call-optimization` | Spec feature | 35 | L | E |
| 29 | `decorators` | Stage 3 proposal | 24 | L | D |
| 30 | `explicit-resource-management` | Stage 3 proposal | 16 | M | C |
| 31 | `module` flag tests | Module system | 26 | XL | E |
| 32 | `Temporal` | Proposal | 8 | XL | E |
| 33 | `regexp-lookbehind` | RegExp impl | 18 | M | C |

---

## Section A: Immediate Wins (Remove Stale Skips)

These features are already implemented in rjs but still appear in `UNSUPPORTED_FEATURES`. Removing them from the skip list will immediately convert skipped tests to pass/fail.

### A1. Remove `FinalizationRegistry` from skip list

**Tests skipped**: 48
**Implementation status**: Constructor exists (`BuiltinFn::FinalizationRegistry`), `register` (`MethodId::FinRegRegister`) and `unregister` (`MethodId::FinRegUnregister`) are implemented. Construction works, the `$$finreg_callback` marker property is set on instances.

**Verification**: Remove `"FinalizationRegistry"` from `UNSUPPORTED_FEATURES` in `apps/test262-runner/src/main.rs`. Run tests. Some may fail due to edge cases (cleanup callback timing, `cleanupSome`), but the core functionality is present.

**Expected gain**: ~30-40 pass (some edge cases will still fail)
**Effort**: S (just remove from list, fix edge cases)

### A2. Remove `WeakRef` from skip list

**Tests skipped**: 34
**Implementation status**: `WeakRef` constructor exists (dispatched via `BuiltinFn`), `deref()` method exists (`MethodId::WeakRefDeref`).

**Verification**: Remove `"WeakRef"` from `UNSUPPORTED_FEATURES`. Run tests.

**Expected gain**: ~20-25 pass
**Effort**: S

### A3. Remove `iterator-helpers` from skip list

**Tests skipped**: 392
**Implementation status**: Extensively implemented. `Iterator` constructor exists. Prototype methods implemented: `map`, `filter`, `take`, `drop`, `flatMap`, `reduce`, `toArray`, `forEach`, `some`, `every`, `find`, `from`. The `Iterator.prototype[Symbol.iterator]` is the main gap for the 5 failing non-helpers tests.

**Verification**: Remove `"iterator-helpers"` from `UNSUPPORTED_FEATURES`. Run `built-ins/Iterator/` tests.

**Expected gain**: ~300-350 pass (some edge cases with lazy evaluation, IteratorHelper brand checks may fail)
**Effort**: S

### A4. Add `joint-iteration` to skip list or implement `Iterator.zip`/`Iterator.zipKeyed`/`Iterator.concat`

**Tests currently failing**: 78 (all in `built-ins/Iterator/zip/`, `built-ins/Iterator/zipKeyed/`, `built-ins/Iterator/concat`)
**Feature tag**: `joint-iteration` (not in `UNSUPPORTED_FEATURES`, so these tests run and fail)

Two options:
1. **Quick**: Add `"joint-iteration"` to `UNSUPPORTED_FEATURES` (converts 78 fails to skips)
2. **Better**: Implement `Iterator.zip`, `Iterator.zipKeyed`, `Iterator.concat` following the joint-iteration proposal

**Effort**: S (skip) or M (implement)

### A5. Remove `iterator-sequencing` from skip list or verify

**Tests skipped**: 32
**Implementation status**: Need to check if `Iterator.concat` (part of iterator-sequencing proposal) overlaps with joint-iteration. If `Iterator.concat` exists, this may be partially implemented.

**Expected gain**: ~20-25 pass
**Effort**: S

### A6. Remove dead skip entries

The following entries in `UNSUPPORTED_FEATURES` skip **zero tests** because no tests with those features exist in the curated test directories:

| Feature | Why zero skips |
|---|---|
| `dynamic-import` | No dynamic-import tests in curated dirs |
| `import.meta` | No import.meta tests in curated dirs |
| `top-level-await` | No top-level-await tests in curated dirs |
| `import-assertions` | No tests exist at all |
| `json-modules` | No json-module tests in curated dirs |
| `IsHTMLDDA` | No IsHTMLDDA tests in curated dirs |
| `ShadowRealm` | No ShadowRealm tests in curated dirs |
| `Atomics` | No Atomics tests in curated dirs |
| `legacy-regexp` | No legacy-regexp tests in curated dirs |

**Action**: Remove these from `UNSUPPORTED_FEATURES` to clean up the list. They have no effect on test counts.

**Note**: `dynamic-import` and `top-level-await` should stay if we plan to add those test directories later. `import-assertions`, `json-modules`, `IsHTMLDDA`, `ShadowRealm`, `legacy-regexp` can be safely removed.

**Effort**: S (cleanup only, no test impact)

---

## Section B: Quick Implementations (S-M effort, unlock many tests)

### B1. Implement `new.target` properly

**Tests skipped**: 55
**Current state**: Parser recognizes `new.target` syntax but always emits `Op::LoadUndefined`. The VM has `new_target` in `Reflect.construct` dispatch but does not thread it through to user functions.

**What's needed**:
1. Thread `new_target` through function call frames (already passed as argument in `CallNew` for constructors)
2. Store `new_target` in the call frame state
3. Emit a new opcode `Op::LoadNewTarget` instead of `Op::LoadUndefined` when parsing `new.target`
4. In the interpreter, `LoadNewTarget` reads from the current frame's stored `new_target`

**QuickJS reference**: `quickjs.c:17697` - `*sp++ = js_dup(new_target)` pushes new_target onto stack in response to an opcode. new_target is passed through `JS_CallInternal` at line 17348-17367.

**Expected gain**: ~40-45 pass
**Effort**: M (opcode + frame threading)

### B2. Implement `symbols-as-weakmap-keys`

**Tests skipped**: 24
**Current state**: WeakMap/WeakSet only accept objects as keys, rejecting symbols.

**What's needed**:
1. In WeakMap `set` and `has` operations, accept registered symbols (symbols created with `Symbol()`, not `Symbol.for()`) as valid keys
2. Store symbol keys alongside object keys

**QuickJS reference**: QuickJS supports this since it treats symbols as valid WeakMap keys.

**Expected gain**: ~20 pass
**Effort**: S

### B3. Implement `RegExp.escape`

**Tests failing**: 19 (in `built-ins/RegExp/escape/`)
**Current state**: `RegExp.escape` is not implemented.

**What's needed**: Static method `RegExp.escape(string)` that escapes special regexp characters. Simple string transformation.

**Expected gain**: ~15 pass
**Effort**: S

### B4. Fix `Iterator.prototype[Symbol.iterator]`

**Tests failing**: 5 (in `built-ins/Iterator/prototype/Symbol.iterator/`)
**Current state**: `IteratorPrototype[Symbol.iterator]` is not set up.

**What's needed**: `Iterator.prototype[Symbol.iterator]` should be an identity function that returns `this`.

**Expected gain**: 5 pass
**Effort**: S

---

## Section C: Medium Implementations (M effort)

### C1. Implement `resizable-arraybuffer`

**Tests skipped**: 407
**Current state**: ArrayBuffer does not support `maxByteLength` option or `resize()` method.

**What's needed**:
1. Add `maxByteLength` option to ArrayBuffer constructor
2. Implement `ArrayBuffer.prototype.resize(newByteLength)`
3. Implement `ArrayBuffer.prototype.resizable` getter
4. Implement `ArrayBuffer.prototype.maxByteLength` getter
5. Update TypedArray/DataView to check bounds against current buffer size (not initial) on each access

**QuickJS reference**: QuickJS supports resizable ArrayBuffers. The `maxByteLength` is stored on `JSArrayBuffer` and checked in `js_array_buffer_resize`.

**Expected gain**: ~300 pass (some will still fail due to TypedArray integration)
**Effort**: L

### C2. Implement `detachArrayBuffer` via `$262` alternative

**Tests skipped**: 265 (include `detachArrayBuffer.js` requires `$262`)
**Current state**: Tests are skipped because they include `detachArrayBuffer.js` which uses the `$262.detachArrayBuffer()` harness API.

**What's needed**:
1. Implement `ArrayBuffer.prototype.transfer()` and `ArrayBuffer.prototype.transferToFixedLength()`
2. Provide a built-in `$262.detachArrayBuffer` equivalent or implement `detachArrayBuffer.js` harness natively
3. Add `detached` flag to ArrayBuffer internal state
4. Add detached-buffer checks to all TypedArray/DataView operations

**Alternative**: Implement `$262.detachArrayBuffer` as a test-runner-level global, not in the engine. Add it to the minimal harness when the test includes `detachArrayBuffer.js`.

**Expected gain**: ~150-200 pass
**Effort**: M (if using test harness approach) or L (if implementing transfer)

### C3. Implement `arraybuffer-transfer`

**Tests skipped**: 39
**Current state**: `ArrayBuffer.prototype.transfer` not implemented.

**What's needed**: `transfer()` and `transferToFixedLength()` methods. Creates a new ArrayBuffer and detaches the old one.

**Expected gain**: ~30 pass
**Effort**: M (closely related to C2)

### C4. Implement `regexp-lookbehind`

**Tests skipped**: 18
**Current state**: Parser recognizes `(?<=...)` and `(?<!...)` syntax but returns an error ("Lookbehind - not yet supported") in `crates/regexp/src/compiler.rs:697`.

**What's needed**:
1. Implement backward matching in the regexp engine
2. When inside a lookbehind group, match characters in reverse
3. Handle back-references in lookbehind context

**QuickJS reference**: `libregexp.c` uses `is_backward_dir` flag throughout `re_parse_term` (line 1185). The `REOP_backward_back_reference` opcode handles back-references in lookbehind. Lookbehind parsing at line 1264 sets `is_backward_lookahead = true`.

**Expected gain**: ~15 pass
**Effort**: M

### C5. Implement `explicit-resource-management`

**Tests skipped**: 16
**Current state**: Not implemented. `using` keyword, `Symbol.dispose`, `Symbol.asyncDispose` not recognized.

**What's needed**:
1. Parse `using` and `await using` declarations
2. Implement `Symbol.dispose` and `Symbol.asyncDispose`
3. Implement `DisposableStack` and `AsyncDisposableStack`
4. Call `[Symbol.dispose]()` at block exit

**QuickJS reference**: QuickJS has partial support (16 references to `dispose`/`using`). Not fully implemented (QuickJS also skips this feature).

**Expected gain**: ~12 pass
**Effort**: M

---

## Section D: Large Implementations (L-XL effort)

### D1. Implement `Proxy` and `Reflect` completion

**Tests skipped**: 154 (Proxy feature)
**Tests failing**: 63 (Reflect methods incomplete)
**Total impact**: 217

**Current state**: No Proxy implementation at all. Reflect exists partially but many methods have edge cases.

**What's needed**:
1. `JSProxyData` struct holding handler and target
2. `JS_CLASS_PROXY` with exotic methods for all 13 internal method traps:
   - `getPrototypeOf`, `setPrototypeOf`, `isExtensible`, `preventExtensions`
   - `getOwnPropertyDescriptor`, `defineOwnProperty`, `has`, `get`, `set`
   - `deleteProperty`, `ownKeys`, `apply`, `construct`
3. `Proxy` constructor, `Proxy.revocable`
4. Integration with the object model (prototype chain, property access, etc.)
5. Fix remaining Reflect method edge cases

**QuickJS reference**: 961 lines of proxy implementation (`quickjs.c:49991-50951`). 14 trap handler functions plus exotic method dispatch table. Deeply integrated with the object system.

**Expected gain**: ~170 pass (154 skipped + some Reflect fixes)
**Effort**: XL (fundamental object model integration)

### D2. Implement `regexp-unicode-property-escapes`

**Tests skipped**: 679
**Current state**: `\p{...}` and `\P{...}` property escape syntax not recognized in the regexp engine.

**What's needed**:
1. Unicode property tables (General_Category, Script, Script_Extensions, Binary properties)
2. Parser support for `\p{PropertyName=PropertyValue}` and `\p{PropertyName}` syntax
3. Matcher support to check codepoints against property tables
4. Unicode 15.0+ data tables

**QuickJS reference**: `unicode_gen.c` generates property tables. `libunicode.c` provides `lre_is_unicode_prop()` using compressed tables. Total unicode data is ~100KB compressed.

**Expected gain**: ~550 pass
**Effort**: XL (large unicode data tables + parser + matcher integration)

### D3. Implement `regexp-v-flag` (unicodeSets)

**Tests skipped**: 93
**Current state**: The `v` flag for RegExp is not recognized.

**What's needed**:
1. Parse the `v` flag (which implies unicode mode)
2. Set notation in character classes: `[A--B]` (subtraction), `[A&&B]` (intersection)
3. String literal in character classes: `[\q{...}]`
4. Properties of strings: `\p{RGI_Emoji}`
5. Full unicode property escapes (depends on D2)

**QuickJS reference**: QuickJS skips `regexp-modifiers` but supports `regexp-v-flag`. Implementation in `libregexp.c`.

**Expected gain**: ~70 pass
**Effort**: L (depends on D2 for property escapes)

### D4. Implement `regexp-modifiers`

**Tests failing**: 70 (in `built-ins/RegExp/regexp-modifiers/`)
**Current state**: Inline flag groups `(?i:...)`, `(?m:...)`, `(?s:...)` not implemented.

**What's needed**:
1. Parse `(?flags:pattern)` and `(?flags-flags:pattern)` syntax in regexp
2. Temporarily change matching flags within the group

**QuickJS reference**: QuickJS also skips this (listed in `test262.conf`).

**Expected gain**: ~55 pass
**Effort**: M

### D5. Implement `decorators`

**Tests skipped**: 24
**Current state**: Not implemented. Parser does not recognize `@decorator` syntax.

**What's needed**:
1. Parse `@expression` decorator syntax before class declarations, methods, fields
2. Implement decorator application semantics (class decorators, method decorators, field decorators, accessor decorators)
3. Decorator metadata

**QuickJS reference**: QuickJS does not implement decorators (skipped in test262.conf).

**Expected gain**: ~15 pass
**Effort**: L

---

## Section E: Truly Out of Scope

These features require fundamental architecture changes or are impractical for rjs.

### E1. `SharedArrayBuffer` / `Atomics`

**Tests skipped**: 111
**Reason**: Requires multi-threaded shared memory model. rjs is single-threaded.
**QuickJS**: QuickJS supports SharedArrayBuffer but not `Atomics.waitAsync`.
**Recommendation**: Keep skipped.

### E2. `cross-realm`

**Tests skipped**: 136
**Reason**: Requires multiple realm (global object) support. Tests use `$262.createRealm()`.
**Recommendation**: Keep skipped. Cross-realm support is a fundamental architecture addition.

### E3. `tail-call-optimization`

**Tests skipped**: 35
**Reason**: Proper tail calls (PTC) require transforming recursive calls into loops at the VM level. Only Safari implements this among major engines.
**QuickJS**: QuickJS also skips tail-call-optimization.
**Recommendation**: Keep skipped.

### E4. `module` flag tests

**Tests skipped**: 26
**Reason**: Module system (import/export, top-level await) not implemented. Requires module resolution, loading, linking, evaluation phases.
**QuickJS reference**: ~104 references to `JSModuleDef`, ~433 module-related lines. Full module system with static and dynamic import.
**Recommendation**: Keep skipped until module system is implemented (XL effort).

### E5. `Temporal`

**Tests skipped**: 8 (in curated dirs)
**Total in test262**: 6,661
**Reason**: Temporal is a massive API (PlainDate, PlainTime, PlainDateTime, ZonedDateTime, Duration, Instant, Calendar, TimeZone). Would require thousands of lines.
**QuickJS**: QuickJS also skips Temporal.
**Recommendation**: Keep skipped.

### E6. `$262` harness API tests

**Tests skipped**: 15 (uses `$262` directly)
**Reason**: These tests use `$262.createRealm()`, `$262.gc()`, or other test harness APIs not available in rjs.
**Recommendation**: Keep skipped.

---

## Section F: Remaining Failure Root Causes

Total failures: 6,645. Categorized by root cause below.

### F1. Array Method Generic Object Coercion (~500 tests)

**Directories**: `built-ins/Array/prototype/*` (653 failures total)
**Root cause**: Array prototype methods (`filter`, `map`, `reduce`, `reduceRight`, `some`, `every`, `forEach`, `indexOf`, `lastIndexOf`, `concat`, `sort`, `slice`, `splice`, `fill`, `copyWithin`, `push`, `pop`, `shift`, `unshift`, etc.) fail when called on non-Array objects via `.call()`. Tests call `Array.prototype.filter.call(Math, fn)` or `Array.prototype.map.call({length: 3, 0: 'a'}, fn)`.

**Subcategory breakdown**:

| Method | Failures |
|---|---|
| reduceRight | 59 |
| filter | 55 |
| concat | 45 |
| map | 44 |
| reduce | 42 |
| lastIndexOf | 37 |
| some | 34 |
| every | 34 |
| sort | 28 |
| indexOf | 28 |
| forEach | 28 |
| splice | 25 |
| slice | 17 |
| pop | 16 |
| copyWithin | 16 |
| push | 14 |
| flatMap | 13 |
| shift | 11 |
| unshift | 11 |
| toSpliced | 10 |
| Other | ~66 |

**Fix**: Ensure all Array methods:
1. Call `ToObject(this)` on the receiver
2. Call `ToLength(Get(obj, "length"))` to get length (not direct `.length`)
3. Use `HasProperty` / `Get` abstract operations, not direct array indexing
4. Handle non-integer, string, or coercible length values

**Also includes**: `Array.fromAsync` (78 failures) - not implemented at all.

**Effort**: L

### F2. Object.defineProperty / defineProperties / create (~277 tests)

**Directories**: `built-ins/Object/defineProperty/` (140), `built-ins/Object/defineProperties/` (108), `built-ins/Object/create/` (29)

**Root cause**: Multiple issues:
1. `ToPropertyKey` not called on property name argument (objects with `toString()` not coerced)
2. Descriptor validation edge cases (coercing descriptor values via `ToBoolean`, checking `enumerable`/`configurable`/`writable`/`get`/`set` as accessor vs data descriptors)
3. `Object.defineProperties` doesn't iterate own enumerable string-keyed properties of the descriptor object properly
4. `Object.create(proto, properties)` second argument not fully handled

**Fix**:
1. Call `js_value_to_property_key` on property name
2. Fix descriptor processing: `ToPropertyDescriptor` must call `Get` for each descriptor property
3. Fix `Object.defineProperties` to use `OwnPropertyKeys` + enumerable check

**Effort**: M

### F3. Class Element Edge Cases (~345 tests)

**Directories**: `language/statements/class/elements/` (206), `language/expressions/class/elements/` (139)

**Root cause subcategories**:
1. **Private field brand check** (15 tests): `privatefieldset-typeerror` - setting private field on wrong class instance should throw TypeError
2. **Eval in class context** (~120 tests): `eval` containing `super()` calls, `super.property`, `arguments` references within class fields/methods. These crash (33 "child killed by signal" are mostly private field + eval combinations)
3. **Private field evaluation order** (3 tests): Order of operations when setting private fields
4. **Abrupt completion on field initializer** (1 test): Field initializer throwing should propagate

**Fix**:
1. Fix private field brand checking - verify the receiver has the correct class brand before set/get
2. Fix eval in class contexts - propagate class scope (private names, super binding) into eval
3. Fix signal crashes (likely stack overflow in eval + private field resolution)

**Effort**: L

### F4. Function Strict Mode / caller / arguments (~256 tests)

**Directory**: `built-ins/Function/` (256 total)

**Root cause subcategories**:
1. **Function.prototype.toString** (67 tests): Returns `"function () { [native code] }"` instead of original source text
2. **Strict mode `.caller` / `.arguments` poison** (~97 tests): Accessing `.caller` or `.arguments` on strict mode functions should throw TypeError. Currently not enforced.
3. **Function.prototype.bind** (32 tests): Bound function `.length`, `.name` not correctly computed. Bound function identity in `instanceof` checks.
4. **Other** (~60 tests): Constructor behavior, property order, internals

**Fix**:
1. Store source text range in compiled function bytecode for `toString()`
2. Install "thrower" getter/setter for `caller` and `arguments` on strict functions
3. Fix `bind()` to create proper bound function with correct `.length` (original.length - bound args) and `.name` ("bound " + original.name)

**Effort**: M

### F5. RegExp Prototype Methods (~291 tests)

**Directory**: `built-ins/RegExp/prototype/` (291)

**Root cause subcategories**:

| Subcategory | Failures | Root cause |
|---|---|---|
| Symbol.replace | 52 | Replacement function not called correctly, `$` substitution patterns |
| Symbol.match | 35 | Global match iteration, `lastIndex` handling |
| Symbol.split | 33 | Split limit, edge cases with empty matches |
| exec | 33 | Named capture groups, `lastIndex`, `indices` property |
| Symbol.matchAll | 23 | Not implemented or incomplete |
| Symbol.search | 16 | `lastIndex` save/restore |
| flags | 15 | Property descriptor model (not own property) |
| test | 12 | Edge cases with `lastIndex`, coercion |
| source/global/ignoreCase/multiline/etc. | ~72 | Property descriptor model |

**Fix**:
1. Fix `RegExp.prototype.exec` named capture groups and `indices` (match-indices feature, 13 tests)
2. Fix `Symbol.replace` substitution patterns (`$$`, `$&`, `` $` ``, `$'`, `$n`, `$<name>`)
3. Fix `Symbol.split` edge cases (empty string split, limit handling)
4. Fix `Symbol.match` global iteration (reset lastIndex, accumulate results)
5. Fix property descriptors on RegExp flag getters (getter functions, not data properties)

**Effort**: L

### F6. Promise Combinator Methods (~303 tests)

**Directory**: `built-ins/Promise/` (303)

**Root cause subcategories**:
1. **allSettled** (65): Not fully implemented or edge cases with `resolve`/`reject` function properties
2. **all** (58): Species constructor, PerformPromiseAll edge cases
3. **prototype/then** (28): Subclassing, species, chaining edge cases
4. **any** (25): AggregateError construction, empty iterable
5. **race** (24): Iterator close on resolve
6. **resolve/reject** (misc): Function property model (name, length, prototype)
7. **try** (9): `Promise.try` not implemented
8. **allSettledKeyed/allKeyed** (12): Not implemented (new proposals)
9. **Symbol.species** (5): Not implemented on Promise
10. **withResolvers** (4): Edge cases

**Fix**:
1. Implement `Promise.try`
2. Implement `Promise.allSettledKeyed`, `Promise.allKeyed`
3. Fix `Promise.allSettled`, `all`, `any`, `race` executor protocol
4. Add `Symbol.species` to Promise constructor
5. Fix resolve/reject function property model

**Effort**: L

### F7. String Method Edge Cases (~413 tests)

**Directory**: `built-ins/String/prototype/` (367), `built-ins/String/` (46)

**Root cause subcategories**:

| Method | Failures | Primary cause |
|---|---|---|
| replaceAll | 28 | String/RegExp path, replacement function |
| split | 27 | RegExp split, limit, empty match |
| matchAll | 22 | RegExp matchAll iteration |
| replace | 21 | RegExp replace, substitution patterns |
| match | 19 | RegExp match delegation |
| search | 18 | RegExp search delegation |
| indexOf | 15 | Coercion edge cases |
| toLowerCase | 14 | Unicode case mapping |
| substring | 14 | Coercion, NaN handling |
| trimStart/trimEnd/trim | 37 | Unicode whitespace characters |
| toLocaleLower/UpperCase | 25 | Locale-dependent (likely unfixable without ICU) |
| Other | ~140 | Various coercion, property model |

**Fix**:
1. Fix String RegExp method delegation (match, replace, split, search call `[Symbol.match]` etc.)
2. Fix `replaceAll` to handle RegExp without `g` flag (should throw TypeError)
3. Fix Unicode trim (recognize all Unicode whitespace characters)
4. Fix `String.raw` (11 failures) - template object handling

**Effort**: L

### F8. TypedArray / DataView (~666 tests)

**Directories**: `built-ins/TypedArray/` (362), `built-ins/TypedArrayConstructors/` (304), `built-ins/DataView/` (201)

**Root cause subcategories**:
1. **TypedArray.prototype methods** (350): Same generic coercion issues as Array methods, plus:
   - `set` with BigInt typed arrays (27 failures)
   - `sort` edge cases
   - `slice`, `subarray`, `fill`, `copyWithin` with detached buffers
   - Species constructor not supported
2. **TypedArrayConstructors** (304):
   - Constructor from iterable edge cases
   - BigInt constructor variants (47 failures)
   - Internal methods (`DefineOwnProperty`, `Set`, `GetOwnProperty`) (110 failures)
3. **DataView** (201):
   - Prototype method edge cases (185)
   - Constructor edge cases (16)
   - Resizable buffer handling
   - Byte order, offset validation

**Fix**:
1. Fix TypedArray prototype methods for generic operation
2. Implement BigInt TypedArray edge cases
3. Fix TypedArray internal methods (property model)
4. Fix DataView byte offset/length validation

**Effort**: XL

### F9. Early Error Detection (~104 tests)

**Error type**: "expected parse error but parsing succeeded"

**Root cause subcategories** (estimated from test paths):
1. **Strict mode legacy octal** (~12 tests): `\1`, `\7` in strict mode strings
2. **Numeric separator** (~5 tests): Invalid separator positions
3. **Class field / method errors** (~20 tests): `arguments` in class field initializers
4. **Destructuring in strict mode** (~15 tests): `eval`/`arguments` as targets
5. **Generator/async errors** (~10 tests): `yield`/`await` in wrong context
6. **For-in/for-of invalid LHS** (~10 tests): Invalid left-hand side
7. **Other** (~32 tests): Duplicate labels, function in statement position, etc.

**Fix**: Add early error validation passes in `crates/parser/src/parser.rs`:
1. Strict mode detection and enforcement
2. Private name validation
3. Reserved word context checking
4. Destructuring target validation

**Effort**: L

### F10. `with` Statement + Compound Assignment (~101 tests)

**Directory**: `language/expressions/compound-assignment/` (101)

**Root cause**: Compound assignment operators (`*=`, `/=`, `+=`, etc.) inside `with` statements fail because:
1. The getter on the with-scope object may delete the property
2. The compound assignment should use the originally resolved reference
3. `with_stack` is not properly propagated to closures

**Fix**: Fix reference resolution in compound assignments to preserve the original reference even if side effects modify the scope chain.

**Effort**: M

### F11. `for-of` Destructuring and Control Flow (~99 tests)

**Directory**: `language/statements/for-of/` (99 total: 63 `dstr` + 36 other)

**Root cause**:
1. **Destructuring binding** (63 tests): `for (let {a, b} of arr)` patterns fail
2. **Iterator close on break/continue** (~20 tests): Stack corruption when breaking from for-of
3. **Generator/async interaction** (~16 tests): `for-of` with async generators

**Fix**:
1. Fix destructuring pattern compilation in for-of head
2. Fix bytecode emitter stack balancing for break/continue
3. Ensure `IteratorClose` is called on abrupt completion

**Effort**: M

### F12. Object Prototype / Misc Object (~113 + other tests)

**Directory**: `built-ins/Object/prototype/` (113)

**Root cause**:
1. `Object.prototype.toString` (45 tests): Built-in objects don't have `Symbol.toStringTag` or correct `[[Class]]`
2. `Object.prototype.hasOwnProperty` (12 tests): Coercion edge cases
3. `Object.prototype.valueOf` (10 tests): Coercion
4. `Object.prototype.propertyIsEnumerable` (8 tests): Property model
5. Other Object methods: `Object.getOwnPropertyDescriptor` (27), `Object.getPrototypeOf` (18), `Object.fromEntries` (16), `Object.assign` (12), `Object.keys/values/entries` (19)

**Fix**: Many of these are "property model" issues (Theme B from final-parity plan) - built-in functions/methods need to be real objects with correct property descriptors.

**Effort**: M (depends on property model overhaul)

### F13. Timeout / Infinite Loop Tests (~67 tests)

**Error type**: "timeout (possible infinite loop)"

**Root cause subcategories**:
1. **Map/Set iterator close** (8 tests): Map/Set constructor with iterator that throws - likely infinite loop in iterator consumption
2. **TypedArray sort** (1 test): Sort comparison function edge case
3. **TypedArray from** (2 tests): Iterator value error handling
4. **Unicode identifier** (12+ tests): Very large test files with many Unicode identifiers - parser takes too long
5. **Async/Promise resolution** (~10 tests): Microtask queue infinite loop
6. **eval completion values** (~5 tests): Completion value semantics causing loops
7. **Other** (~29 tests): Various control flow bugs

**Fix**: Profile and fix each timeout individually. Many are real bugs (infinite loops in iterator consumption, microtask cycles).

**Effort**: M

### F14. Crash Tests (child killed by signal) (~33 tests)

**Error type**: "child killed by signal"

**Root cause subcategories**:
1. **Private field + eval** (~16 tests): `eval()` inside class that references private fields causes stack overflow or assertion failure
2. **String.prototype.replaceAll** (2 tests): Likely stack overflow in replacement
3. **String.prototype.at** (1 test): Integer coercion crash
4. **eval-block-arrow** (1 test): eval containing block with arrow function
5. **Object literal** (1 test): Complex object literal causing crash
6. **Other** (~12 tests): Various

**Fix**: Debug each crash. Most are likely stack overflows in recursive evaluation. Add recursion depth limits.

**Effort**: M

### F15. Super Property Access (~52 tests)

**Directory**: `language/expressions/super/` (52)

**Root cause**:
1. `super.x = 8` on frozen prototype should throw TypeError
2. Super spread: `super(...args)` edge cases
3. Super in eval contexts
4. Super property delete

**Fix**: Fix super reference to properly handle strict mode, frozen prototypes, spread, and eval.

**Effort**: M

### F16. Generator / Yield Edge Cases (~53 + 21 tests)

**Directories**: `language/expressions/generators/` (32), `language/statements/generators/` (21), `language/expressions/yield/` (32)

**Root cause**:
1. Generator function name inference
2. `yield` delegation (`yield*`) edge cases
3. Generator return/throw method edge cases
4. Generator prototype chain

**Fix**: Fix generator edge cases - return value propagation, throw handling, prototype setup.

**Effort**: M

### F17. Arrow Function / Async Edge Cases (~27 + 5 + 13 + 7 + 49 + 21 tests)

**Directories**: arrow-function (27), async-arrow-function (5), async-function (13), statements/async-function (7), async-generator (49), statements/async-generator (21) = ~122 total

**Root cause**:
1. Arrow function name inference
2. Async function `prototype` property (should not exist on arrow, should exist on async function expression)
3. Async generator `yield*` delegation to async iterable
4. `for-await-of` inside async generators

**Fix**: Various async/generator/arrow edge cases.

**Effort**: L

### F18. JSON Edge Cases (~58 tests)

**Directory**: `built-ins/JSON/` (58)

**Root cause**:
1. **stringify** (25): Replacer function, space argument, toJSON protocol, circular reference detection, BigInt serialization
2. **parse** (16): Reviver function edge cases, `__proto__` handling, source access
3. **rawJSON** (10): `JSON.rawJSON` not implemented
4. **isRawJSON** (6): `JSON.isRawJSON` not implemented
5. **Symbol.toStringTag** (1): Not set on JSON object

**Fix**:
1. Implement `JSON.rawJSON` and `JSON.isRawJSON`
2. Fix stringify replacer and reviver edge cases
3. Set `Symbol.toStringTag` on JSON

**Effort**: M

### F19. Set/Map Edge Cases (~163 tests)

**Directories**: `built-ins/Set/` (126), `built-ins/Map/` (37)

**Root cause**:
1. **Set**: Iterator close on add failure, `Set.prototype.union/intersection/difference/symmetricDifference` (Set methods proposal), property model
2. **Map**: Iterator consumption edge cases, property model

**Fix**: Fix iterator close in constructors, implement Set methods proposal (if applicable).

**Effort**: M

### F20. Date Edge Cases (~124 tests)

**Directory**: `built-ins/Date/` (124)

**Root cause**: Date prototype methods (98), constructor/parse (26). Formatting, locale methods, setter edge cases, `Symbol.toPrimitive`.

**Fix**: Various Date method fixes.

**Effort**: M

### F21. Other Built-ins

| Built-in | Failures | Key issues |
|---|---|---|
| Number | 57 | Property model, `toFixed`/`toPrecision` edge cases |
| BigInt | 46 | Large number arithmetic, `asIntN`/`asUintN` edge cases |
| Symbol | 34 | `Symbol.for`/`keyFor` edge cases, property model |
| Reflect | 63 | Method implementations incomplete (see D1) |
| Error | 29 | `cause` property, `stack` non-standard, property model |
| NativeErrors | 22 | Property model, prototype chain |
| Boolean | 11 | Property model |
| AggregateError | 13 | `errors` property, constructor edge cases |
| WeakMap | 17 | Iterable constructor, property model |
| WeakSet | 9 | Iterable constructor, property model |
| Math | 25 | Property model (not real object), method precision |

### F22. Language Feature Edge Cases

| Category | Failures | Key issues |
|---|---|---|
| arguments-object | 22 | Mapped arguments aliasing, `callee` in strict |
| block-scope | 18 | `let`/`const` in `for` loop, TDZ edge cases |
| for-in | 29 | Enumeration order, prototype chain, string coercion |
| function-code | 13 | Strict mode, parameter defaults, rest parameters |
| expressions/object | 90 | Method definition name inference, computed keys, `__proto__` |
| expressions/function | 20 | Name property, strict mode |
| expressions/delete | 16 | Delete in strict mode, delete unqualified |
| expressions/in | 11 | `#field in obj` (private in), coercion |
| expressions/instanceof | 14 | Prototype chain walking, `Symbol.hasInstance` |
| expressions/call | 17 | Spread, eval, indirect eval |
| expressions/new | 11 | `new` on non-constructor, argument evaluation order |
| identifiers | 21 | Unicode 10.0+/13.0+/15.0+/16.0+ characters (timeouts) |
| statements/try | 29 | Catch parameter binding, finally edge cases |
| statements/labeled | 5 | Label scoping |
| types | 9 | Type coercion edge cases |
| rest-parameters | 9 | Rest with destructuring |
| statements/for | 12 | Loop variable scoping |

---

## Implementation Priority (Ordered by tests-per-effort)

### Tier 1: Immediate (1-2 days, ~800+ tests)

| Action | Tests gained | Effort |
|---|---|---|
| Remove `iterator-helpers` skip | ~300-350 | S |
| Remove `FinalizationRegistry` skip | ~30-40 | S |
| Remove `WeakRef` skip | ~20-25 | S |
| Add `joint-iteration` to skip list | +78 (fail->skip) | S |
| Remove dead skip entries | 0 (cleanup) | S |
| Remove `iterator-sequencing` skip | ~20-25 | S |
| **Subtotal** | **~450-520** | **S** |

### Tier 2: Quick fixes (1-2 weeks, ~400+ tests)

| Action | Tests gained | Effort |
|---|---|---|
| Implement `new.target` properly | ~40-45 | M |
| Implement `symbols-as-weakmap-keys` | ~20 | S |
| Implement `RegExp.escape` | ~15 | S |
| Fix `Iterator.prototype[Symbol.iterator]` | ~5 | S |
| Fix Object.defineProperty `ToPropertyKey` | ~100 | S |
| Fix Array method generic coercion (partial) | ~200 | M |
| **Subtotal** | **~380-385** | **M** |

### Tier 3: Medium fixes (2-4 weeks, ~600+ tests)

| Action | Tests gained | Effort |
|---|---|---|
| Fix `with` + compound assignment | ~80 | M |
| Fix for-of destructuring/control flow | ~80 | M |
| Fix Function.prototype.toString | ~60 | M |
| Fix Function strict caller/arguments | ~90 | M |
| Fix Promise combinator methods | ~150 | L |
| Fix early error detection | ~80 | L |
| **Subtotal** | **~540** | **M-L** |

### Tier 4: Large features (1-2 months, ~1500+ tests)

| Action | Tests gained | Effort |
|---|---|---|
| Fix RegExp prototype methods | ~200 | L |
| Fix TypedArray/DataView | ~400 | XL |
| Fix String method edge cases | ~300 | L |
| Fix class element edge cases | ~250 | L |
| Implement Proxy | ~170 | XL |
| Implement `regexp-unicode-property-escapes` | ~550 | XL |
| Implement `resizable-arraybuffer` | ~300 | L |
| Implement `detachArrayBuffer` support | ~150 | M |
| **Subtotal** | **~2,320** | **L-XL** |

### Tier 5: Remaining edge cases (ongoing)

| Action | Tests gained | Effort |
|---|---|---|
| Fix timeout/crash tests | ~80 | M |
| Fix super property access | ~40 | M |
| Fix generator/yield edge cases | ~50 | M |
| Fix async/generator edge cases | ~100 | L |
| Fix Date methods | ~100 | M |
| Fix JSON edge cases | ~45 | M |
| Fix Set/Map edge cases | ~130 | M |
| Fix remaining built-in property model | ~200 | L |
| Implement `regexp-lookbehind` | ~15 | M |
| Implement `regexp-v-flag` | ~70 | L |
| Implement `regexp-modifiers` | ~55 | M |
| **Subtotal** | **~885** | **L** |

---

## Projected Outcomes

| Tier | Cumulative Pass | Pass Rate | Notes |
|---|---|---|---|
| Current | 27,999 | 75.1% | |
| After Tier 1 | ~28,500 | 76.5% | Remove stale skips |
| After Tier 2 | ~28,900 | 77.6% | Quick fixes |
| After Tier 3 | ~29,450 | 79.1% | Medium fixes |
| After Tier 4 | ~31,750 | 85.2% | Large features |
| After Tier 5 | ~32,650 | 87.7% | Edge cases |

**Remaining ~4,600 tests** would be:
- ~1,000 still skipped (SharedArrayBuffer, cross-realm, tail-call, module, Temporal)
- ~500 Proxy-dependent tests across various directories
- ~500 regexp-unicode-property edge cases
- ~2,600 deep spec compliance edge cases

---

## Appendix: Complete Skip List Analysis

| Feature | Skip Count | Implemented? | Recommendation |
|---|---|---|---|
| `regexp-unicode-property-escapes` | 679 | No | Implement (XL) or keep skip |
| `resizable-arraybuffer` | 407 | No | Implement (L) |
| `iterator-helpers` | 392 | **Yes** | **Remove skip** |
| `detachArrayBuffer.js` (include) | 265 | No ($262 API) | Implement harness support (M) |
| `Proxy` | 154 | No | Implement (XL) |
| `cross-realm` | 136 | No | Keep skip |
| `SharedArrayBuffer` | 111 | No | Keep skip |
| `regexp-v-flag` | 93 | No | Implement (L) |
| `new.target` | 55 | Partial | **Implement + remove skip** (M) |
| `FinalizationRegistry` | 48 | **Yes** | **Remove skip** |
| `arraybuffer-transfer` | 39 | No | Implement (M) |
| `tail-call-optimization` | 35 | No | Keep skip |
| `WeakRef` | 34 | **Yes** | **Remove skip** |
| `iterator-sequencing` | 32 | Partial? | **Check + remove skip** |
| `module` (flag) | 26 | No | Keep skip |
| `symbols-as-weakmap-keys` | 24 | No | Implement (S) |
| `decorators` | 24 | No | Keep skip or implement (L) |
| `regexp-lookbehind` | 18 | No | Implement (M) |
| `explicit-resource-management` | 16 | No | Implement (M) |
| `$262` (harness API) | 15 | No | Keep skip |
| `Temporal` | 8 | No | Keep skip |
| `dynamic-import` | 0 | N/A | Remove (dead entry) |
| `import.meta` | 0 | N/A | Remove (dead entry) |
| `top-level-await` | 0 | N/A | Keep (future) |
| `import-assertions` | 0 | N/A | Remove (dead entry) |
| `json-modules` | 0 | N/A | Remove (dead entry) |
| `IsHTMLDDA` | 0 | N/A | Remove (dead entry) |
| `ShadowRealm` | 0 | N/A | Remove (dead entry) |
| `Atomics` | 0 | N/A | Keep (paired with SharedArrayBuffer) |
| `legacy-regexp` | 0 | N/A | Remove (dead entry) |

## Appendix: Missing Feature from Skip List

| Feature | Tests Affected | Status |
|---|---|---|
| `joint-iteration` | 78 (failing) | **Should be added to skip or implemented** |
