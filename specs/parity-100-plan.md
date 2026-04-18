# 100% Test262 Parity Plan

Status: in progress, 2026-04-17.

## Current state

Starting baseline (reported by user, full suite):

| Metric | Count | Rate |
|---|---|---|
| Total | 37,566 | |
| Passed | 29,439 | 78.4% of total |
| Failed | 7,178 | |
| Skipped | 949 | |
| Active pass rate | | 80.4% |

After first round (2026-04-17):

| Metric | Count | Rate |
|---|---|---|
| Passed | 29,987 (+548) | 79.8% of total |
| Failed | 6,630 | |
| Skipped | 949 | |
| Active pass rate | | **81.9%** (up from 80.4%) |

After second round (2026-04-17, continued session):

| Metric | Count | Rate |
|---|---|---|
| Passed | 30,265 (+278) | 80.6% of total |
| Failed | 6,352 | |
| Skipped | 949 | |
| Active pass rate | | **82.65%** (up from 81.9%) |

### Third round (2026-04-17, this session)

After third round (2026-04-17):

| Metric | Count | Rate |
|---|---|---|
| Passed | 30,680 (+415) | 81.67% of total |
| Failed | 5,937 | |
| Skipped | 949 | |
| Active pass rate | | **83.79%** (up from 82.65%) |

### Round-3 part 5 fixes

- **`ArraySetLength`** per spec §10.4.2.4 — assigning to `arr.length`
  now deletes the truncated-range indices, validates the value via
  ToUint32 round-trip (throwing `RangeError` on non-round-trip), and
  honors non-configurable indices by aborting the shrink mid-range
  (length is set to `last_blocked + 1`, strict mode re-throws
  `TypeError`). This unblocks the spec-mandated behavior of iteration
  methods observing length changes during the iteration — e.g.
  `arr.reduce((p, c) => { arr.length = 2; return p + c; })` now
  returns `3` instead of `15`.
- **`Array.prototype.sort` default comparator uses `ToString`** —
  objects with user `toString` / `valueOf` now participate in the
  default lexicographic sort, matching spec §23.1.3.30.1.
- **`Array.prototype.{map,filter,slice,splice,flat,flatMap}` throw
  `RangeError` on huge `length`** — a new
  `array_species_length_checked` helper returns the length only if it
  round-trips through `ArrayCreate` (≤ 2^32 − 1); otherwise it throws
  `RangeError` eagerly, so `Array.prototype.map.call({length:
  "Infinity"}, cb)` fails fast instead of looping for 2 billion
  iterations.

### Additional round-3 fixes (part 4)

- **Date.prototype setters coerce via `ToNumber`** — `setHours`,
  `setMinutes`, `setSeconds`, `setMilliseconds`, `setFullYear`,
  `setMonth`, `setDate`, plus their UTC counterparts, now route each
  argument through `js_to_number` so user `valueOf` /
  `Symbol.toPrimitive` runs before the receiver is mutated. Abrupt
  completions propagate per spec. Unlocked ~68 tests in
  `built-ins/Date` (465 → 540 → 533 → 540).
- **`Date.prototype.toJSON`** rewritten to spec §21.4.4.37 —
  `ToObject(this)` + `ToPrimitive(O, number)` + `Invoke(O,
  "toISOString")`. Now works on any object exposing `toISOString`,
  not just Date instances.
- **`Date.prototype[@@toPrimitive]`** uses `OrdinaryToPrimitive`
  instead of hard-coding Date semantics, so the spec-mandated
  behavior of calling the receiver's own `toString` / `valueOf`
  (selected by hint) works on non-Date receivers.
- **`Number.prototype.toFixed` / `toExponential` / `toPrecision`** —
  the fractionDigits / precision argument now coerces through
  `js_to_number`, so user `valueOf` runs before the NaN/Inf
  short-circuit (per §21.1.3.{2,3,5} ToNumber-before-x-check order).
- **`Array.prototype.fill` / `copyWithin` / `at`** — start/end/index
  arguments route through `js_to_number` so accessor side effects
  fire and abrupt completions propagate before mutation.
- **`Reflect.apply` / `Reflect.construct`** now use the
  `CreateListFromArrayLike` abstract op (shared with
  `Function.prototype.apply`) so non-object `argumentsList` throws
  `TypeError` and accessor getters on `length` / indexed slots run.
- **Built-in `length` / `name` / `prototype` are non-configurable** —
  `delete Function.prototype`, `delete Array.prototype`, `delete
  Math.PI` all return `false` (strict mode throws `TypeError`). User
  overrides stored in the side-channel remain configurable.
- **Parser: `new X.Y` parses as `new (X.Y)`** — the member-access
  tail binds tighter than `new` without arguments per spec grammar
  `NewExpression: new NewExpression | MemberExpression`. Member
  access and computed access (`[expr]`) inside the new expression
  now compose correctly.
- **`new boundMethod()` throws `TypeError`** — `exec_call_new` and
  `exec_call_new_spread` now detect the bound-method marker range
  before falling through to the `state.functions` lookup, so
  non-constructor methods throw cleanly instead of surfacing an
  internal out-of-bounds error.
- **`new Function.prototype()` throws `TypeError`** — the
  `$$function_proto_proxy` marker is explicitly rejected as a
  constructor (Function.prototype has [[Call]] but not [[Construct]]
  per §20.2.3).

After third round (combined) — directory-level deltas vs the
second-round baseline:

| Dir | Before | After | Delta |
|---|---:|---:|---:|
| `built-ins/Function/prototype` | 185 | 236 | +51 |
| `built-ins/Object` | 2961 | 3007 | +46 |
| `built-ins/Date` | 461 | 540 | +79 |
| `built-ins/Number` | 287 | 297 | +10 |
| `built-ins/Map` | 186 | 192 | +6 |
| `built-ins/NativeErrors` | 78 | 84 | +6 |
| `built-ins/Reflect` | 130 | 131 | +1 |
| `built-ins/Array/prototype/copyWithin` | 21 | 27 | +6 |
| `built-ins/Array/prototype/fill` | 13 | 16 | +3 |
| `built-ins/Array/prototype/at` | 9 | ≥9 | — |
| `built-ins/RegExp/prototype` | 165 | 236 | +71 |
| `built-ins/Object/prototype/toString` | — | 23 | — |

Additional fixes landed after the first round-3 measurement:

- **RegExp.prototype accessor getters** — `flags`, `source`, `global`,
  `ignoreCase`, `multiline`, `dotAll`, `sticky`, `unicode`, `hasIndices`,
  `unicodeSets` installed as spec-compliant accessor descriptors
  (`{configurable:true, get: <method>}`). Individual getters throw
  `TypeError` on non-Object receivers and on objects lacking the regexp
  internal slots (returning `undefined` / `"(?:)"` only when the
  receiver is `%RegExp.prototype%` itself). `flags` composes the string
  via `Get(R, "global")`, `Get(R, "ignoreCase")`, etc., so user-defined
  overrides of a single flag getter still participate.
- **`EscapeRegExpPattern` at construction** — `new RegExp(src, flags)`
  now stores the *escaped* source on the instance, so empty pattern
  round-trips as `"(?:)"` and `/`, `\n`, `\r`, `\u2028`, `\u2029`
  outside character classes are escaped per §22.2.6.10.1.
- **`Map.prototype.size` / `Set.prototype.size`** installed as accessor
  descriptors; instances retain the own-data property so reads stay
  fast, but `Object.getOwnPropertyDescriptor(Map.prototype, "size").get`
  now resolves to a real function and throws `TypeError` on
  incompatible receivers.
- **`Symbol.prototype[@@toPrimitive]`** — implemented as a
  non-writable, non-enumerable, configurable method that returns
  `thisSymbolValue(this)` per §20.4.3.5.
- **`Date.prototype[@@toPrimitive]`** — the existing MethodId is now
  installed on `Date.prototype` as a data property; the test262
  descriptor tests flip to pass.
- **Primitive `[[Prototype]]` resolution for Symbol / BigInt** —
  `Object.getPrototypeOf(Symbol("x"))` / `Object.getPrototypeOf(1n)`
  return the corresponding prototype proxies instead of `null`.
- **`Symbol(aSymbol)` throws `TypeError`** — the constructor's argument
  coercion goes through `ToString`, which the spec requires to throw
  on Symbol values.
- **`Number.prototype.toFixed/toExponential/toPrecision`** normalize
  `-0` → `+0` before the Rust-level format call, matching
  §21.1.3.{3,2,5}'s sign derivation from `x < 0` (which is `false`
  for `-0`).

Directory-level deltas vs the second-round baseline:

| Dir | Before | After | Delta |
|---|---:|---:|---:|
| `built-ins/Function/prototype` | 185 | 235 | +50 |
| `built-ins/Object` | 2961 | 3007 | +46 |
| `built-ins/Function` | ~280 | 326 | +46 |
| `built-ins/NativeErrors` | 78 | 84 | +6 |

Key structural fixes landed in this round:

- **`%Function.prototype%` is now itself a callable built-in**
  (`typeof Function.prototype === "function"`, call returns `undefined`,
  `.length === 0`, `.name === ""`). `is_callable`, `typeof`, `exec_call`,
  `dispatch_any_callable`, and `invoke_callable` all recognize the
  `$$function_proto_proxy` marker.
- **`Function.prototype[Symbol.hasInstance]`** installed as a proper
  non-writable, non-enumerable, non-configurable accessor-like data
  property pointing to a new `MethodId::FunctionHasInstance` that runs
  `OrdinaryHasInstance(this, V)` via the existing `instanceof_check`.
- **`Function.prototype.call` / `apply`** now throw `TypeError` on
  non-callable receivers. `apply` routes through a new
  `create_list_from_array_like` that mirrors the ECMAScript
  `CreateListFromArrayLike` abstract op: rejects non-object
  `argArray`, propagates abrupt completions from `length`/indexed
  getters, and invokes accessor-aware `Get`.
- **Bound functions install restricted properties** — accessing
  `caller` or `arguments` on a bound function (or writing them) throws
  `TypeError` per spec §10.2.4 AddRestrictedFunctionProperties.
- **Strict user functions throw on `.caller` / `.arguments`** when the
  enclosing frame is strict, covering the common case where the
  receiver is a closure stored in the state.functions list with a low
  func_idx.
- **Materialized function objects carry spec-correct descriptor
  flags**: `length` / `name` are `{writable:false, enumerable:false,
  configurable:true}`, `prototype` on ordinary functions is
  `{writable:true, enumerable:false, configurable:false}`, on builtin
  constructors is `{writable:false, enumerable:false,
  configurable:false}`.
- **Inherited Object.prototype methods visible through FunctionBytecode
  receivers** — `Fn.propertyIsEnumerable("x")`, `Fn.isPrototypeOf(...)`,
  `Fn.valueOf()`, `Fn.toLocaleString()` now resolve instead of throwing
  "not a function".
- **`Function.prototype.toString` source preservation** extended:
  - Arrow functions (`x => 1`, `(a,b) => body`, `async x => ...`, etc.)
    now capture the full source text for `toString`.
  - Class methods preserve `async`, `*`, `get`, `set`, and the method
    name, but exclude the `static` modifier per
    `MethodDefinition` spec rules.
  - Object-literal methods preserve full source including modifiers.
  - `format_native_function` trims trailing whitespace in the
    IdentifierName so `fn.bind({})` produces a syntactically valid
    `NativeFunction` form.
- **Annex B legacy accessor helpers** — `Object.prototype.__defineGetter__`,
  `__defineSetter__`, `__lookupGetter__`, `__lookupSetter__` implemented
  as `MethodId::ObjectDefine{Getter,Setter}` / `Lookup{Getter,Setter}`.
  Routes through `apply_property_descriptor` so proxy traps, arrays,
  and freeze semantics are respected.
- **`Object.prototype.toString` alignment with §20.1.3.6** — only
  `[[ErrorData]]`, `[[BooleanData]]`, `[[NumberData]]`, `[[StringData]]`,
  `[[DateValue]]`, `[[RegExpMatcher]]`, array/argument/function status
  contribute to `builtinTag`. Map/Set/WeakMap/WeakSet/Promise/ArrayBuffer/
  DataView/TypedArray now rely on an installed `Symbol.toStringTag` data
  property on their prototype (with `{configurable:true}` so deleting it
  falls back to `"[object Object]"` per the test262
  `symbol-tag-*-builtin.js` fixtures).
- **`Number.prototype.toPrecision(precision)`** — NaN / ±Infinity
  short-circuit the precision-range check and return the appropriate
  string before any `RangeError` can be thrown (spec §21.1.3.5 steps
  4–7).
- **Lexer `prev_token_start`** — the lexer now tracks the byte offset
  where the previously-consumed token began, so arrow-function entry
  points can recover the source start for shorthand arrows
  (`name => expr`) without a bespoke save/restore dance.

Additional work this session (partial A11):

- **Function.prototype.toString source preservation** — lexer now tracks
  per-token start/end byte offsets (preserved across save_pos /
  restore_pos); `ParsedFunction.source_text` is populated for every
  `function`/`async function` declaration, function expression, and
  method body. `dispatch_function_to_string` and `to_primitive_hint`
  (the `"" + fn` path) now prefer the preserved source over the
  synthetic `function <name>() { [native code] }` fallback. Also throws
  `TypeError` when invoked on a non-callable.
- **`Array.prototype.push` RangeError** — when `ToLength(length)` is
  `+Infinity` and arguments are non-empty, `push` now throws TypeError
  per spec §23.1.3.23 step 5 rather than silently truncating.
- **Namespace non-callability** — `Math`, `JSON`, and `Reflect` are
  stored as `FunctionBytecode`-tagged values for dispatch efficiency,
  but are not themselves callable. `is_callable()` now excludes them,
  so `JSON.bind()` / `Math.apply()` / `Reflect.call()` correctly throw
  `TypeError` per spec.

Directory-level deltas (this round):

| Dir | Before | After | Delta |
|---|---:|---:|---:|
| `built-ins/Array/prototype` | 2230 | 2385 | +155 |
| `built-ins/Object` | 2912 | 2956 | +44 |
| `built-ins/String/prototype` | 786 | 825 | +39 |
| `built-ins/Object/defineProperties` | 522 | 539 | +17 |
| `language/statements/for-of` | 636 | 637 | +1 |
| `built-ins/Array/prototype/reduce` | — | 242 | — |
| `built-ins/Array/prototype/reduceRight` | — | 240 | — |
| `built-ins/Function` | — | 250 | — |
| `built-ins/Number` | 285 | 287 | +2 |

Key structural fixes landed in this round:

- **`ArraySpeciesCreate`** — spec §23.1.3.2.3 implemented with a
  constructor/`@@species` fast-path and `Construct(C, [length])` fallback.
  `Array.prototype.{concat, slice, map, filter, splice, flat, flatMap}`
  now all route through it, respecting user-defined species constructors
  and throwing `TypeError` for non-constructor `constructor` values.
- **Accessor-aware `[[Get]]` on every Array prototype method** — throwing
  `length` getters, throwing indexed-element getters, and `Symbol.
  isConcatSpreadable` getters propagate abrupt completions (previously
  silently returned 0 / undefined).
- **Spec-order iteration** — `reduce`, `reduceRight`, `every`, `some`,
  `forEach`, `map`, `filter`, `concat`, `flat`, `flatMap` iterate by
  index calling `Get` each step, so mid-iteration mutations are observed
  per the spec ("reduce doesn't consider new elements" tests now pass).
- **Array length descriptor** — `[]`, `build_array_from_vec`,
  `array_create_of_length`, and `construct_array` all now set `length`
  with `{writable: true, enumerable: false, configurable: false}` so
  `Object.keys([])` and `defineProperties` iterations exclude it.
- **`pop` / `shift`** — delete the vacated index rather than leaving a
  stale slot, matching spec §23.1.3.22 / §23.1.3.25.
- **`dispatch_array_concat` rewrite** — uses
  `Symbol.isConcatSpreadable` via accessor-aware Get, tracks abrupt
  completions from length-getter and element-getter invocations,
  preserves sparseness via `HasProperty`, and uses
  `CreateDataPropertyOrThrow`-style numeric sets on the result.
- **`dispatch_array_splice`** — now uses `ArraySpeciesCreate`, throwing
  length getter, and deletes trailing entries on shrink-left.
- **Math / JSON / Reflect `@@toStringTag` after materialization** —
  `Object.prototype.toString.call(Math)` returns `"[object Math]"` even
  when called through generic array/TypedArray methods that first
  materialize the namespace.
- **Arguments object `[[Prototype]]`** — sloppy-mode `arguments` objects
  now inherit from `Object.prototype` so Object.prototype augmentations
  and descriptor inheritance work (fixes a cluster of
  `Object.defineProperty` / `Object.defineProperties` tests).
- **`Object.defineProperties` descriptor `[[Get]]`** — uses
  accessor-aware Get on the Properties object's own enumerable keys so
  accessor descriptors on the Properties object are honored.
- **`ToString` / `ToNumber` with `Symbol.toPrimitive`** —
  `coerce_object_to_string` and `coerce_object_to_primitive_number`
  route through `to_primitive_hint`, so `"".trim.call(objWithSymToPrim)`
  and `[].indexOf("", {toString:...,valueOf:...})` honor the
  `@@toPrimitive` / `valueOf` priority and reject Symbol-returning
  conversions.
- **Array iterator accessor-awareness** — `builtin_iter_next` now
  invokes getters on indexed properties during `for..of`/`.values()`
  traversal (fixes `for-of/array-key-get-error.js`).
- **`Function.prototype.isPrototypeOf(fn)`** — treats `FunctionBytecode`
  values as objects whose `[[Prototype]]` is `%Function.prototype%`.
- **Length flag cleanup** — `Array.prototype.shift` preserves hole
  sparseness; `reduceRight.call(Math, ...)` now sees the materialized
  Math object with proper `@@toStringTag`.

Top remaining failure clusters (per-dir, high → low):

| Dir | Fails | Dominant root cause |
|---|---:|---|
| `built-ins/Array/prototype/*` | 570 | `ArraySpeciesCreate`, resizable-buffer, createDataPropertyOrThrow |
| `built-ins/TypedArray/prototype/*` | 519 | species + resizable buffer + detached-buffer checks (A6/A13) |
| `language/statements/class/elements` | 257 (of 505 in `class`) | private brand, eval-in-class, async-gen-private (A16) |
| `language/statements/class/subclass` | 83 | subclassing built-ins |
| `language/expressions/class` | 286 | mirrors `statements/class` |
| `built-ins/String/prototype/*` | 281 | RegExp-delegating methods (A14), locale methods |
| `built-ins/RegExp/prototype/*` | 277 | accessors on prototype (flags/source/global/…) |
| `built-ins/DataView/prototype/*` | 210 | resizable-buffer, BigInt-typed (A13) |
| `built-ins/Iterator/prototype/*` | 181 | helper edge cases (return forwarding, throwing mapper) |
| `built-ins/RegExp/property-escapes/*` | 162 | parser early-error for invalid property names (A9-adjacent) |
| `built-ins/Function/prototype/*` | 136 | `Function.prototype.toString` source preservation (A11) |
| `built-ins/Object/prototype/*` | 124 | built-in @@toStringTag, proxy toString |
| `built-ins/Object/defineProperty` | 115 | descriptor edge cases + accessor-from-proto |
| `built-ins/Object/defineProperties` | 110 | accessor-from-proto iteration |
| `built-ins/TypedArrayConstructors/internals` | 111 | typed-array [[Set]]/[[DefineOwnProperty]] exotic methods |
| `language/statements/for-of` | 105 | iterator close on break/continue (A7) |
| `language/expressions/compound-assignment` | 101 | `with` + compound assignment (A8) |
| `built-ins/Date/prototype/*` | 97 | setter ranges, format methods (A18) |
| `language/expressions/object` | 96 | duplicate `__proto__` early error, eval-order edge cases |
| `built-ins/Set/prototype` | 83 | Set methods proposal (union/intersection/difference/…) |

## Implementation status

### Completed (Phase A)

- **A4 ToPropertyKey audit** — computed object-key sites in
  `Op::DefineProperty`, `Op::DefineGetter`, `Op::DefineSetter`,
  `Op::DefineClassMethod`, `Op::In`, `Op::DeleteProp`, `Reflect.*` now
  route through `to_property_key` so user `toString`/`valueOf` runs.
- **A3 partial** — `instanceof` now checks `Symbol.hasInstance` (both
  data-property and getter forms) before falling back to
  `OrdinaryHasInstance`.
- **ArraySetLength bridge** — `apply_property_descriptor` now bumps an
  Array's `length` when `defineProperty` is used with an array-index key.
- **Map/Set constructor iterator close** — both constructors now properly
  call `iterator.return()` on abrupt completion (non-object entries, key
  getter throws, adder throws) and use `Get(target, "set"/"add")` so user
  overrides on `Set.prototype.add` are observed.
- **Object.fromEntries** — rewrote to consume any iterable with spec-
  compliant iterator close on failure; uses `to_property_key` on the key.
- **Directive prologue retroactive strict** — lexer tracks legacy-octal
  / `\8` / `\9` escapes in the most recent string; parser consumes the
  full directive prologue and rejects when `"use strict"` follows a
  string containing such an escape.
- **NativeError [[Prototype]]** — `Object.getPrototypeOf(TypeError) ===
  Error`; concrete typed-array constructors inherit from `%TypedArray%`.
- **Built-in function material identity** — `materialize_func_as_object`
  now exposes `length`/`name` for bound methods and sets the materialized
  object's `[[Prototype]]` to `Function.prototype`, so
  `Object.defineProperty(obj, "p", funObj)` walks the prototype chain
  correctly.
- **`callable_name_and_length`** reads user-defined overrides from the
  `$$func_prop:*` side-channel so `fn.bind()` inherits user-set `.name`.
- **`prototype` on arrow / bound / built-in methods** returns `undefined`
  per spec.
- **Object.getOwnPropertyDescriptor synth for proto-proxy methods** —
  `Array.prototype.map`, `String.prototype.toLocaleUpperCase`, etc. now
  return a proper data descriptor (`writable:true, enumerable:false,
  configurable:true`).
- **Symbol.hasInstance fallback + ToObject for FunctionBytecode
  receivers** of array-prototype methods (already in place; sharpened).
- **RegExp instance [[Prototype]]** — `new RegExp()` now has its proto
  set to `RegExp.prototype` so user-set props on the prototype are
  reflected.
- **`Object.prototype.toString` for BigInt** → `"[object BigInt]"`.
- **globalThis population** — added `encodeURI` / `encodeURIComponent` /
  `decodeURI` / `decodeURIComponent` and the full typed-array / Iterator /
  FinalizationRegistry constructor set as proper `globalThis` properties.
- **String methods on Symbol receiver** throw TypeError (`ToString`
  rejects symbols).
- **Iterator helpers `this` check** — `Iterator.prototype.{map,filter,
  take,drop,flatMap,reduce,toArray,forEach,some,every,find}` now throw
  TypeError when `this` is not an object.
- **Spec-order `LengthOfArrayLike` then callback** for Array methods
  `map`/`filter`/`forEach`/`every`/`some`/`reduce`/`reduceRight`/`find`/
  `findIndex`/`findLast`/`findLastIndex`/`flatMap`.
- **Op::ToPropertyKey** — new opcode emitted after a computed property
  name `[expr]` so the spec's "key-before-value" evaluation order is
  preserved.
- **`get_own_or_inherited_prop` method-marker fallback** — lets
  `Get(setInstance, "add")` resolve through the built-in prototype proxy
  to the correct bound method value.

Current `UNSUPPORTED_FEATURES` (`apps/test262-runner/src/main.rs:282`):
`dynamic-import`, `import.meta`, `regexp-v-flag`, `tail-call-optimization`,
`SharedArrayBuffer`, `top-level-await`, `decorators`,
`explicit-resource-management`, `Temporal`, `cross-realm`, `joint-iteration`.

Current `UNSUPPORTED_FLAGS`: `module`, `CanBlockIsFalse`, `CanBlockIsTrue`.

The runner also skips any test whose source references `$262` (harness API) or
includes `detachArrayBuffer.js` / `atomicsHelper.js` — those tests remain
skipped for the purposes of this plan.

## Goal

Two layered targets:

1. **Engine goal**: 100% pass rate on *runnable* test262 in our curated dirs —
   i.e. every test we don't intentionally skip must pass.
2. **Feature-parity goal**: match QuickJS coverage — which means the only tests
   intentionally skipped are those QuickJS itself doesn't run: `Temporal`,
   `decorators`, `cross-realm`, `SharedArrayBuffer`+`Atomics`,
   `tail-call-optimization`, `regexp-modifiers`, `explicit-resource-management`
   (QuickJS ships a partial but skips the test262 feature tag),
   `dynamic-import`/`top-level-await`/`import.meta` (module mode), and the
   `$262` harness-specific tests.

Practical target: pass rate ≥ 99.5% on the curated, non-skipped set. Remaining
gaps are deep spec compliance rough edges that evolve over time.

## Approach: why this plan is different from prior rounds

Prior plans (`final-parity-impl-plan.md`, `skip-elimination-plan.md`,
`remaining-gaps-impl-plan.md`) correctly identified ~20 themes of failure, but
they estimated tests-per-theme from static directory counts and listed themes
in isolation. We now have the engine at a much higher baseline (~78%), so the
work that remains is dominated by:

1. **A few cross-cutting root causes** that each fix 100s of tests because they
   cascade. E.g. proper built-in property descriptors fix `name`/`length`/
   `prop-desc` tests across every builtin. A correct `ToObject`-coerce path in
   Array generics fixes `reduce`/`map`/`filter`/`every`/`some`/... in one
   change.
2. **Long-tail mop-up** that must be done directory by directory.

So this plan is organized in three phases:

- **Phase A — Cascading root-cause fixes** (high leverage, each unlocks 100s of
  tests across many directories). These are done first, in order, so the
  failure signal cleans up enough to guide Phase B.
- **Phase B — Directory-targeted cleanup** where we run subdirectories, look
  at the residue, and fix what's left.
- **Phase C — Skip-elimination** (remove the last unsupported-features that
  QuickJS *does* implement: `regexp-v-flag`, `joint-iteration` iterator zip,
  and the dead skip entries currently redundant with engine state).

Every phase ends with a full `test262-runner` invocation whose summary is
compared to the prior run; regressions are blockers.

---

## Phase A — Cascading root-cause fixes

Tests affected are cumulative, roughly additive, and deliberately ordered from
cheapest to most structural. Each numbered item below is one self-contained
engineering chunk.

### A1. Built-in property-descriptor model (`length`, `name`, `prototype`, method descriptors)

**Impact**: ~1,400 tests (`/length.js` ~410, `/name.js` ~456, `prop-desc.js`
~325, plus `verifyProperty` cascades).

**Root cause**: Built-in constructors (`Array`, `Map`, `Set`, `Promise`,
`RegExp`, `ArrayBuffer`, TypedArrays, `Function`, `Error` and subclasses,
`Symbol`, `BigInt`, `WeakMap`, `WeakSet`, `WeakRef`, `FinalizationRegistry`,
`Proxy`, `Iterator`, `Date`, `Math`, `JSON`, `Reflect`) are stored as tagged
`BuiltinFn` / `MethodId` values via pointer-in-FunctionBytecode indirection,
not as real `JsObject` instances. `Object.getOwnPropertyDescriptor(Set,
"name")` therefore returns `undefined`. Same for every built-in method on every
built-in prototype (`Array.prototype.map`, `String.prototype.trim`, …).

**Fix direction** — two-layer approach so we don't rewrite the object model:

1. Keep the tagged-value call path for the hot dispatch (no regression).
2. Add a "descriptor shadow" lookup:
   - Teach `GetOwnProperty` / `GetOwnPropertyDescriptor` / `defineProperty`
     check paths that when the receiver is the global-object binding for a
     built-in constructor or namespace, synthesize the correct descriptor on
     the fly from a static table (one entry per built-in: `length`, `name`,
     `prototype`, `Symbol.species` if applicable, `Symbol.toStringTag`).
   - Similarly for prototype methods: `Array.prototype.map`'s descriptor is
     synthesized with `writable:true, enumerable:false, configurable:true`,
     `length:1`, `name:"map"` on first access and then cached on the
     prototype's accessor map.
3. Where tests actually override these properties (e.g. a test replaces
   `Array.prototype.map`), the override lives in the `simple_props` table and
   wins over the synthesized descriptor. This matches QuickJS's behavior since
   QuickJS installs real properties but allows replacement.

**Files**: `crates/vm/src/interpreter.rs` (descriptor paths around
`exec_get_prop`, `GetOwnPropertyDescriptor` helper, `defineProperty` path);
`crates/vm/src/methods.rs` (add a `builtin_descriptor_table` keyed by
`MethodId` / `BuiltinFn`).

**Verification**: `test262-runner built-ins/Array/prototype`,
`built-ins/Set`, `built-ins/Math`, `built-ins/JSON`; expect every `length.js`,
`name.js`, and `prop-desc.js` in those directories to flip to pass.

---

### A2. `Symbol.toStringTag` + `Object.prototype.toString`

**Impact**: ~116 tests (`Object.prototype.toString.call(...)` rightly returning
`"[object Math]"`, `"[object JSON]"`, `"[object RegExp]"`, `"[object
ArrayBuffer]"`, …).

**Root cause**: `object_to_string` in `methods.rs` uses the `CLASS_*` tag but
never consults a `Symbol.toStringTag` property.

**Fix**: extend `object_to_string` to:

1. First try `obj[Symbol.toStringTag]` — if a string, return `"[object
   " + tag + "]"`.
2. Otherwise fall back to the `CLASS_*` switch.
3. Wire the descriptor table from A1 to synthesize the `Symbol.toStringTag`
   property on Math, JSON, Reflect, all `%Foo.prototype%` for typed arrays,
   generator prototypes, iterator prototypes, async function prototype, etc.

**Verification**: `built-ins/Math/Symbol.toStringTag.js`,
`built-ins/JSON/Symbol.toStringTag.js`, and similar across every prototype.

---

### A3. Prototype-chain `instanceof` + `Symbol.hasInstance`

**Impact**: ~17 direct + many cascading (anything that does `x instanceof
Foo`).

**Root cause**: `exec_instanceof` (interpreter.rs:4461) checks only for a few
callable markers and uses a bespoke builtin-lookup (`instanceof_check`). It
does not walk the prototype chain of `lhs`, nor consult `Symbol.hasInstance`.

**Fix**: implement `OrdinaryHasInstance`:

1. If rhs has `Symbol.hasInstance` property, call it with lhs.
2. Otherwise if rhs is callable, look up `rhs.prototype`. If rhs.prototype is
   an object, walk `lhs`'s `[[Prototype]]` chain and return true iff any
   prototype `===` rhs.prototype.
3. For tagged `BuiltinFn` rhs values, synthesize `rhs.prototype` from the same
   descriptor table used in A1.

**Files**: `crates/vm/src/interpreter.rs` (`exec_instanceof`,
`instanceof_check`).

---

### A4. ToPropertyKey coerce for every object-key entry point

**Impact**: ~405 tests
(`Object.defineProperty` 235, `defineProperties` 121, `Object.create` 49).

**Root cause**: some entry points already call `to_property_key`
(interpreter.rs:5067) but a handful still use `js_value_to_property_key` which
skips `ToPrimitive`. Specifically, the code paths that process second-argument
*descriptor-objects* for `Object.defineProperties` / `Object.create` iterate
with `js_value_to_property_key` on each own-key, bypassing coercion.

**Fix**: audit every `js_value_to_property_key` call site (the 36 occurrences
under `crates/vm/src/interpreter.rs`); switch to `to_property_key` wherever the
key can be object-typed. Only the symbol-fast-path call sites may keep the
raw version.

---

### A5. Generic-object Array prototype methods (ToObject + ToLength + HasProperty)

**Impact**: ~500 tests (`Array/prototype/*` with ~650 in the dir; after A1/A3
~500 remain).

**Root cause**: Array prototype methods are implemented on the assumption that
`this` is an Array, then called with `this` being a plain object with a
`length` property and numeric keys. Many methods dispatch on `ObjectData::
Array`. When `this` is `{length: 3, 0: 'a'}`, our dispatch either throws or
silently does nothing.

**Fix**: Factor every Array prototype method through a small abstract surface:

```rust
struct ArrayLike<'a> {
    obj: &'a mut JsObject,
    len: f64, // ToLength(Get(obj,"length")) at method entry
}
```

1. At method entry: `ToObject(this)`, then `len = ToLength(Get(obj, "length"))`.
2. Access via `Get(obj, i)` / `Set(obj, i, v)` — handles accessors, missing
   slots (sparse), and prototype-chain inheritance.
3. Return path: for species-creating methods (`filter`, `map`, `slice`,
   `concat`, `splice`, `flat`, `flatMap`, `toSpliced`, `toReversed`,
   `toSorted`, `with`): use `ArraySpeciesCreate(originalArray, length)`.
4. For in-place methods (`sort`, `reverse`, `fill`, `copyWithin`): mutate via
   the generic Get/Set path.
5. For methods that need to iterate and read all elements (`reduce`,
   `reduceRight`, `every`, `some`, `forEach`, `map`, `filter`, `find`,
   `findLast`, `findIndex`, `findLastIndex`, `includes`, `indexOf`,
   `lastIndexOf`, `flat`, `flatMap`): iterate by index, using `HasProperty`
   where spec requires sparseness-awareness (e.g. `filter` skips holes,
   `forEach` skips holes, `map` preserves holes, `every`/`some`/`reduce`
   respect the "holes vs undefined" distinction per spec).

**Files**: `crates/vm/src/interpreter.rs` (dispatch_array_* functions),
`crates/vm/src/methods.rs` (helpers `get_array_length`, add
`array_species_create`).

**Sub-items** (test262 cross-checked):

- `create-ctor-poisoned.js`, `create-species-abrupt.js`,
  `create-species-non-ctor.js`, `create-species.js` → need
  `ArraySpeciesCreate`.
- `callbackfn-resize-arraybuffer.js`, `resizable-buffer-*.js` → blocked until
  A13.
- `target-array-non-extensible.js`,
  `target-array-with-non-configurable-property.js` → depend on proper
  `[[DefineOwnProperty]]` error propagation.

---

### A6. Array species + TypedArray species

**Impact**: ~350 tests (TypedArray mirror of A5; DataView follows from A13).

**Root cause**: `%TypedArray%.prototype.filter/map/slice/…` similarly assume
concrete constructors. Need a `TypedArraySpeciesCreate` helper + bridging
through the same generic `ArrayLike` framework where the element type comes
from the instance (not the prototype).

Many TypedArray failures actually *depend* on resizable-ArrayBuffer work (A13)
because tests like `callbackfn-detachbuffer.js` or `resizable-buffer-*.js` mix
those concerns. Do A5 first, then apply the same pattern here, then do A13.

---

### A7. For-of control flow (break/continue/return) + IteratorClose

**Impact**: ~118 tests in `language/statements/for-of/`.

**Root cause**: breaks and returns inside `for-of` corrupt the stack because
the bytecode emitter does not insert the right `IteratorClose` calls before
the branch. Existing `stack underflow` failures are this bug.

**Fix**: bytecode emitter (`crates/vm/src/bytecode.rs`) tracks a stack of
"cleanup scopes" where each scope knows (iterator-slot, done-flag-slot). At
`break`, `continue`, and implicit fall-through we emit an `IteratorCloseIfNotDone`
op sequence that pops the iterator, checks `done`, and calls `return()` if
present. Mirror QuickJS's `OP_iterator_close`.

Also affects `for-await-of`, which must call `async` `return()`.

---

### A8. `with` scope propagation into closures + compound assignment

**Impact**: ~124 tests.

**Root cause**: `with_stack` lives on the frame and does not flow into child
frames. Compound assignment (`x *= y`) inside `with` re-resolves the reference
and can call the getter twice.

**Fix**:

1. Thread `with_stack` through closure capture so inner functions inherit the
   active with-object chain.
2. In compound-assignment op, compute lhs reference once, read, compute rhs,
   and store through the *original* reference.
3. `set_with_stack_property` must create a new property on the innermost with
   object if no existing scope has the name (per spec 12.5.4.2).

**Files**: `crates/vm/src/frame.rs`, `crates/vm/src/interpreter.rs`.

---

### A9. Early-error detection pass

**Impact**: ~735 tests (`expected parse error but parsing succeeded`).

**Root cause**: the parser currently accepts many strict-mode or context-rule
violations. Categories and approximate counts:

- Class elements (124): `arguments` in class-field initializer, `#constructor`
  as private name, duplicate private names, `...` in field initializer, async
  arrow in class static init.
- Destructuring targets (95): `[arguments]=...`, `[eval]=...` in strict,
  `yield`/`await` as pattern target in the wrong context.
- Arrow param errors (65): duplicate param names in strict arrows, await/yield
  as param names.
- Object-method-definition errors (41): duplicate params in strict, escaped
  keywords (`\u0061sync` where only `async` is legal), `get`/`set` with wrong
  arity.
- Function declarations in statement position (46).
- Generator/async context errors (28): `yield`/`await` in inappropriate spots.
- For-in/for-of invalid LHS (21).
- Strict reserved words (20).
- Block-scope redeclarations (15): `let x;let x;`, `const x; let x;`.
- Legacy string escapes in strict (10): `\1` in strict string.
- Labeled statement errors (8).
- Numeric separator errors (7).
- Optional-chaining + template (6): `a?.b\`t\``.
- Misc (~250).

**Fix direction**: add a post-parse "early error" walker in
`crates/parser/src/parser.rs` that:

1. Carries a `StrictMode` flag (triggered by prologue directive or sloppy
   default-strict cases: class bodies, modules, arrow functions whose outer
   is strict).
2. Walks the AST and validates each construct against the
   [Annex 16.1](https://tc39.es/ecma262/#sec-errors-and-infinite-loops)
   early-error list.
3. Rejects as `ParseError`.

Sub-task split keyed to test262 dirs so progress is measurable:

- A9.1: class field/method early errors — `language/statements/class/elements/`
- A9.2: destructuring early errors —
  `language/expressions/assignment/destructuring/`
- A9.3: arrow/function param early errors —
  `language/expressions/arrow-function/`, `language/expressions/function/`
- A9.4: block-scope redeclarations + labels —
  `language/statements/block/`, `language/statements/labeled/`
- A9.5: strict legacy-escape + numeric-separator —
  `language/literals/string/legacy-*`, `language/literals/numeric/numeric-separators/`

---

### A10. Function name inference (`SetFunctionName`)

**Impact**: ~87 tests containing `fn-name` in path.

**Root cause**: anonymous functions assigned to a binding should have their
`.name` set to the binding/property name. Not implemented for the common
shapes (`var f = () => {}`, `{method(){}}`, destructuring default,
`class { method() {} }`).

**Fix**: emit a `SetFunctionName` op after creating anonymous functions in:

1. `VariableDeclaration` single-name initializer.
2. `AssignmentExpression` where LHS is a simple identifier and RHS is an
   anonymous function/arrow/class.
3. `ObjectLiteralProperty` (both shorthand method and computed name — computed
   names also get name inference, with the key coerced to string).
4. `ClassElement` methods and fields.
5. Destructuring defaults: `[x = () => 1] = []` → `x.name === "x"`.

Store `.name` as a proper descriptor-table entry from A1.

**Files**: `crates/vm/src/bytecode.rs`, `crates/vm/src/interpreter.rs`
(`SetFunctionName` op).

---

### A11. Function.prototype.toString source preservation

**Impact**: 62 tests in `built-ins/Function/prototype/toString/`.

**Root cause**: `Function.prototype.toString` currently returns a synthetic
`"function () { [native code] }"` for every user function.

**Fix**: store `(source_start, source_end)` byte offsets on each compiled
function bytecode + a `Rc<[u8]>` reference to the original source. At
`toString()` time, slice the source and return it unchanged. For built-ins,
return `"function <Name>() { [native code] }"`. For bound functions, return
the synthetic string with the bound function's name. Match QuickJS formatting
exactly; test262 tolerates whitespace variation inside the body.

**Files**: `crates/parser/src/parser.rs` (pass through source range),
`crates/vm/src/bytecode.rs` (`ParsedFunction.source_range`),
`crates/vm/src/interpreter.rs` (`MethodId::FunctionToString`).

---

### A12. Sloppy-mode mapped arguments object

**Impact**: ~22 tests in `language/arguments-object/` and scattered.

**Root cause**: sloppy functions currently create a plain copy for
`arguments`. The spec requires a *mapped* object where `arguments[i]` aliases
the named parameter `pi`.

**Fix**: when a sloppy function has non-destructuring simple params, create
a mapped arguments object whose indexed property accessor getter/setter reads/
writes the corresponding local slot. QuickJS does this via `JS_CLASS_
MAPPED_ARGUMENTS`.

---

### A13. Resizable ArrayBuffer + DataView/TypedArray bounds re-check

**Impact**: ~350 tests (blocked TypedArray/DataView/`Array.prototype/*resizable*`).

**Root cause**: `ArrayBuffer` currently has a fixed byte buffer. `resize()`,
`resizable`, `maxByteLength` are not implemented. TypedArray/DataView ops read
the length once at construction and never re-check.

**Fix**:

1. Extend ArrayBuffer's internal state with `max_byte_length:
   Option<u32>` (None means non-resizable).
2. Implement `ArrayBuffer.prototype.resize(newByteLength)`:
   - Throw TypeError if non-resizable or detached.
   - Throw RangeError if `newByteLength > maxByteLength`.
   - Grow/shrink the backing `Vec<u8>`, zero-filling on grow.
3. Implement `ArrayBuffer.prototype.resizable` and `maxByteLength` getters.
4. Update every TypedArray / DataView read/write to first resolve the current
   effective length:
   - Auto-length TypedArrays (no `length` arg at construction time) track
     `byteOffset` and compute length dynamically from `buffer.byteLength`.
   - Bounds check uses current byte length, not the snapshot.
5. Add `[[AutoLength]]` / `[[ByteLengthTracking]]` internal slots modeled as
   boolean flags on the view object.

**Files**: `crates/core/src/object.rs` (`ObjectData::TypedArray` extended
fields), `crates/vm/src/interpreter.rs` (construction + every view op).

---

### A14. RegExp named groups, indices, and exec cleanup

**Impact**: ~200 tests (RegExp prototype methods, `match`, `replace`,
`matchAll`, `exec`).

**Root cause subcategories**:

- Named groups (`(?<name>...)`) missing in `MatchResult.groups` and
  `$<name>` replacement.
- Match-indices feature (`d` flag): `exec()` result should have `indices`
  array when `d` is set.
- `lastIndex` handling in global mode: `exec` should advance correctly and
  `match`/`matchAll` should iterate without infinite loops on zero-width
  matches (need `advanceStringIndex`).
- `[Symbol.replace]` substitution patterns: `$$`, `$&`, `` $` ``, `$'`, `$n`,
  `$<name>`.
- `[Symbol.split]` empty-match + limit edge cases.

**Files**: `crates/regexp/src/exec.rs` (indices), `crates/vm/src/
interpreter.rs` (`MethodId::RegExpExec`, `RegExpTest`, `SymbolReplace`,
`SymbolMatch`, `SymbolMatchAll`, `SymbolSplit`, `SymbolSearch`).

---

### A15. Promise: Symbol.species, combinators, `try`, `withResolvers` edge cases

**Impact**: ~303 tests.

**Root cause**: species-constructor protocol, executor property model on
`resolve`/`reject`, abrupt-completion in iterator consumption, missing `Promise.try`.

**Fix**:

1. Add `Symbol.species` accessor to Promise (via A1 descriptor table).
2. Implement `Promise.try(fn, ...args)` per the TC39 proposal already in ES2026.
3. Fix `Promise.all`, `Promise.allSettled`, `Promise.any`, `Promise.race` to:
   - Call the executor protocol with a `PromiseCapability` (we already mostly
     do this — verify `resolve.length`, `reject.length`, `.name`).
   - Properly close the iterator on abrupt resolve/reject.
   - Use species constructor (`this.constructor[Symbol.species] ?? this`).
4. `Promise.withResolvers`: fix return object descriptor model.

---

### A16. Class element edge cases + private brand check

**Impact**: ~345 tests (class elements) + the ~16 eval-private-field crashes
(timeouts / child-killed).

**Root cause**:

- Private field brand check: setting `obj.#x = v` on a `obj` that has no brand
  should throw TypeError. Not currently enforced.
- Private field initializer running in the instance's class lexical scope must
  see enclosing `super`, outer `this`, and private names.
- `arguments` inside class field initializer → early error (A9).
- `eval()` inside a class that references private fields currently crashes
  (stack overflow). The lexical environment for `eval()` in class context
  must include the class's private-name scope.

**Fix**:

1. Add `PrivateFieldAccessCheck` at every private get/set site. Requires the
   object to have the correct brand (installed at class-construction time).
2. When parsing class body, collect private names into the class's lexical
   environment and make them visible to nested `eval()` via the
   `EvalEnvironment` parameter.
3. Install brand on the instance at the end of `initializeInstanceElements`.

---

### A17. Super property access completeness

**Impact**: ~52 tests.

Covers: `super.x = v` on frozen prototype → TypeError; `super(...args)` spread
edge cases; `super` reference inside eval; delete on super target → SyntaxError
(early error).

---

### A18. Date method completeness

**Impact**: ~207 tests (Date prototype/constructor edge cases).

Root cause is mostly formatting + `Symbol.toPrimitive` handling + setter
range handling. Not blocking other work; can run in parallel with B-phase
dir-cleanup.

---

### A19. Iterator helpers cleanup + joint-iteration (zip/zipKeyed/concat)

**Impact**: ~354 currently in Iterator directory, 78 currently failing under
`joint-iteration` tag (which is skipped for now).

Fix: finish edge cases in the existing iterator-helper dispatch
(`MethodId::IteratorMap`, …), then:

1. Implement `Iterator.zip(iters)`,
2. `Iterator.zipKeyed({a, b})`,
3. `Iterator.concat(iters)`,
4. remove `joint-iteration` from `UNSUPPORTED_FEATURES`.

---

### A20. String method edge cases

**Impact**: ~413 tests.

Most remaining failures after A14 (RegExp) and A1 (property model) are:

- Unicode whitespace in `trim`/`trimStart`/`trimEnd` (the spec set is broader
  than ASCII whitespace).
- `replaceAll(str, str)` global-semantic fast path + proper throw on non-global
  RegExp.
- `String.raw` template-object handling.
- `toLocaleLowerCase` / `toLocaleUpperCase` — delegate to Unicode lower/upper
  with Turkish/Lithuanian/Azerbaijani locales; match QuickJS's simple locale
  support.
- `String.prototype.normalize` — already a stub; implement NFC/NFD/NFKC/NFKD
  from `crates/unicode`.

---

## Phase B — Directory-targeted cleanup

After Phase A lands, remaining failures thin out into per-directory fixes.

### B-order (biggest-net-positive first)

1. `built-ins/Array/` — residue after A5.
2. `built-ins/TypedArray/` + `built-ins/TypedArrayConstructors/` — residue
   after A6 + A13.
3. `built-ins/Object/` — residue after A4.
4. `built-ins/String/` + `language/expressions/template-literal/` — residue
   after A14 + A20.
5. `built-ins/RegExp/` — residue after A14.
6. `built-ins/Promise/` — residue after A15.
7. `language/statements/class/elements/` + `language/expressions/class/` —
   residue after A16.
8. `built-ins/Function/` — residue after A10 + A11.
9. `built-ins/Date/` — A18.
10. `built-ins/Reflect/`, `built-ins/Proxy/` — finish handler traps; many
    remaining Reflect tests will pass once A3 and A1 land.
11. `language/statements/for-of/` — residue after A7.
12. `language/statements/with/` — residue after A8.
13. `built-ins/Iterator/` — A19.
14. `built-ins/Map/`, `built-ins/Set/`, `built-ins/WeakMap/`,
    `built-ins/WeakSet/`, `built-ins/WeakRef/`,
    `built-ins/FinalizationRegistry/`.
15. Everything else (`BigInt`, `Symbol`, `NativeErrors`, `JSON`, `Math`, …).

For each directory, process is:

```bash
test262-runner <dir> 2>&1 | grep FAIL | awk -F': ' '{print $NF}' | sort | uniq -c | sort -rn
```

Group by error category, pick the 1–3 failure shapes responsible for >70% of
the list, and fix them. Re-run the dir. Repeat until 100%.

---

## Phase C — Final skip elimination

Once the directories are green, revisit `UNSUPPORTED_FEATURES` and
`UNSUPPORTED_FLAGS`:

### C1. Remove
`joint-iteration` once A19.2 lands.

### C2. Remove dead skip entries
`dynamic-import`, `import.meta`, `top-level-await`, `import-assertions`,
`json-modules`, `IsHTMLDDA`, `ShadowRealm`, `Atomics`, `legacy-regexp` —
either no tests exist in our curated dirs, or the relevant path is already
skipped via `flags: module` / `$262`.

### C3. Keep
`cross-realm`, `SharedArrayBuffer`, `Temporal`, `tail-call-optimization`,
`regexp-modifiers`, `regexp-v-flag` (we can also implement v-flag — see C4),
`decorators`, `explicit-resource-management`, `module` flag.

### C4. Optional: implement `regexp-v-flag`
QuickJS supports it. Implementation is ~300 lines (character-class set
operations + `\q{…}` + `\p{RGI_Emoji}`). Unlocks 93 tests. Defer unless the
100%-on-runnable target is met and we want further coverage.

### C5. `$262` harness support
Provide a minimal `$262` global (just `detachArrayBuffer`, `createRealm` as
a stub that throws, `gc()` as a no-op, `evalScript` as a wrapper around the
interpreter) so the currently $262-gated tests that only need
`detachArrayBuffer` can run. Adds ~265 tests (detached-buffer checks in
TypedArray already land in A13).

---

## Implementation order (concrete)

With the above grouping, one pass of work looks like:

```
Step 1  A4   ToPropertyKey audit                     +~405
Step 2  A1   Built-in descriptor shadow              +~1400
Step 3  A2   Symbol.toStringTag                      +~116
Step 4  A3   instanceof + Symbol.hasInstance         +~17 (cascading)
Step 5  A10  SetFunctionName                         +~87
Step 6  A11  Function.prototype.toString source      +~62
Step 7  A5   Array generic methods                   +~500
Step 8  A7   for-of break/continue/IteratorClose     +~118
Step 9  A8   with scope + compound-assign            +~124
Step 10 A9   Early errors (split A9.1 … A9.5)        +~735
Step 11 A14  RegExp prototype                        +~200
Step 12 A20  String edge cases                       +~300
Step 13 A15  Promise combinators + species + try     +~303
Step 14 A12  Mapped arguments                        +~22
Step 15 A16  Class private brand + eval              +~345
Step 16 A17  Super edge cases                        +~52
Step 17 A13  Resizable ArrayBuffer + view bounds     +~350
Step 18 A6   TypedArray species + generic methods    +~350
Step 19 A19  Iterator helpers finish + joint-iter    +~354+78
Step 20 A18  Date                                    +~207
Step 21 Phase B directory cleanup                    +~500
Step 22 Phase C skip elimination                     +~200
```

Projected final pass count (additive, with overlaps):

```
29,439
+ ~1400 (A1)
+ ~405  (A4)
+ ~500  (A5)
+ ~200  (A14)
+ ~303  (A15)
+ ~350  (A13)
+ ~350  (A6)
+ ~735  (A9)
+ ~354  (A19)
… minus overlaps (estimate ~15% double-counting)
≈ 36,400–36,900 passing out of 37,566 total.
```

Remaining ~700 would be the genuinely skipped set (Temporal, SAB, Atomics,
cross-realm, decorators, tail-call, module, `$262` when C5 declined) plus
~200 deep spec-compliance edge cases we'll mop up in Phase B.

Practical 100% on runnable: pass rate 99.5%+ after Steps 1–22.

---

## Guardrails

1. **Run test262 after every step.** If the post-step pass count regresses
   even by 5, stop and investigate.
2. **No skipping tests that pass against QuickJS.** If a new failure appears,
   fix it or revert.
3. **Keep the fork-per-test runner.** It's the only reason we survive
   infinite loops.
4. **CLAUDE.md style:** never `unwrap`/`expect` in production code; only
   `?` propagate, `Result<T, JsError>`. No `TODO` — every step here is
   a complete fix.
5. **Performance:** avoid regressions >10% in rjs-runner wall time. Descriptor
   shadow (A1) should be O(1) lookup (HashMap by MethodId/BuiltinFn).

---

## Out of scope for this plan

- Modules (`import`/`export`/`import.meta`/top-level-await).
- `ShadowRealm`, `cross-realm`.
- `SharedArrayBuffer`, `Atomics`.
- `Temporal`.
- Decorators (stage 3).
- `tail-call-optimization`.
- Cross-engine regressions that require rewriting the object model — we
  keep the tagged-value hot path.

These are deliberately set aside; they don't affect the pass-rate target
because their tests are either skipped or currently not in curated dirs.
