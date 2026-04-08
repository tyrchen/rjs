# rjs — Missing Features Implementation Plan

Status: Draft v1
Scope: Closes seven remaining gaps blocking ~1,000+ test262 tests after Waves 1–2 of `rjs-impl-plan.md` land. Companion to `gap-analysis.md` and `test262-compliance.md`.
Conventions: follows `specs/README.md` (PRD → Design → Plan → Compliance).

## 0. Current rjs Architecture (relevant facts)

Sources surveyed:
- `crates/core/src/value.rs` (NaN-boxed `JsValue`, 690 LoC)
- `crates/core/src/object.rs` (Shape + JsObject, 961 LoC)
- `crates/core/src/gc.rs` (3-color cycle collector exists at lines 49–428, but VM never registers objects)
- `crates/core/src/runtime.rs` (no `job_queue` field)
- `crates/vm/src/interpreter.rs` (5,782 LoC, single `VmState` struct, recursive native call model, synchronous Promise via `make_promise_object`/`dispatch_promise_then` lines 4352–4570, TypedArray construct/read/write only at 3533–3760)
- `crates/parser/src/parser.rs` (4,560 LoC; `class` rejected at lines 552 + 3075; generator `*` parsed but ignored at 1892/1940; templates with expressions stubbed at 3013–3025)
- `crates/vm/src/opcode.rs` (1,108 LoC; no `Yield`, `YieldStar`, `Await`, `DefineClass`, `GetSuper`, `CheckBrand` opcodes)

Key implications driving the design below:

1. **VM is recursive over Rust stack.** Each JS call grows the host stack frame inside `exec_call`. Generators/async cannot suspend host frames, so we must extract the per-call state into a heap-allocated `CallFrame` and refactor the dispatch loop to a frame stack before any of (1)(3) become possible.
2. **GC infrastructure exists but is bypassed.** `Box::into_raw(Box::new(obj))` is used for objects (interpreter.rs:224 and elsewhere) — these are never registered with the cycle collector and never freed. Wiring them up unblocks gap (7) without rewriting `gc.rs`.
3. **Object data model already has an `ObjectData` enum slot** in design (`rjs-design.md` §2) — the implementation of `JsObject` does not yet carry it. We must add `ObjectData::{Generator, Promise, Date, TypedArray, ClassBrand}` cells before features (1)(3)(4)(5).
4. **Promises are currently fully synchronous** — `dispatch_promise_then` immediately invokes callbacks. Async tests fail because of ordering, not API surface.
5. **Parser already lexes templates and `*`** — bytecode emission and runtime are the missing pieces.

## 1. Cross-Cutting Prerequisites (Phase P)

These two refactors are dependencies for multiple gaps. Doing them once up front is dramatically cheaper than retrofitting per feature.

### P1. Reified `CallFrame` + frame-stack interpreter

**Why**: required by Generators (1), Promise microtasks done correctly (3), async/await follow-up, and proper exception unwinding for `super` (2).

**QuickJS reference**: `JS_CallInternal` in `quickjs.c` ~line 17800 onward — single function, all locals captured in `JSCallFrame`/`StackFrame`-like locals. Generators reuse the same dispatch loop by saving these into `JSGeneratorData` (lines 20392–20566) and re-entering with `js_generator_next` (line 20444). The crucial trick is that `JS_CallInternal` is structured so a generator's saved state (`pc`, value stack, local variables, exception stack) can be swapped in and out.

**rjs design**:
- Move every field of `VmState` into a new `pub struct CallFrame` in `crates/vm/src/frame.rs`.
- `Interpreter::execute` keeps a `Vec<CallFrame>` (the call stack). `run_vm_loop` becomes `loop { dispatch_one(top_frame) }` and `Call*` opcodes push a new frame instead of recursing into `exec_call`.
- Add `enum FrameKind { Script, Function, Generator, Async }` and a `suspended: bool` flag.
- Keep recursive `exec_call` available behind `#[cfg(test)]` during migration.

**Files to add/modify**:
- new: `crates/vm/src/frame.rs`
- modify: `crates/vm/src/interpreter.rs` (extract `VmState` → `CallFrame`, rewrite call/return opcodes to push/pop frames, ~800 LoC delta)
- modify: `crates/vm/src/lib.rs` (re-export)

**Risks**: This is the highest-risk refactor. Mitigation: do it as a no-op transform first (single-frame stack still works), land it, then layer features.

### P2. `ObjectData` enum on `JsObject` + GC registration

**Why**: required by Generators, Promises, Date, TypedArray, classes-with-brands, and the leak fix.

**QuickJS reference**: `JSObject.u` union in `quickjs.h` (lines ~700–780) holds per-class data; allocation goes through `js_new_object` which links the new object into `JSRuntime.gc_obj_list`.

**rjs design**:
- Add `pub data: ObjectData` to `JsObject` (object.rs) with variants `None`, `Array`, `Function`, `Generator(Box<GeneratorState>)`, `Promise(Box<PromiseState>)`, `Date(f64)`, `TypedArray(TypedArrayState)`, `ClassBrand(BrandSet)`.
- New helper `JsRuntime::alloc_object(shape, class_id) -> *mut JsObject` that does the `Box::into_raw` and **also** links the resulting `GcHeader` into the cycle-collector list (already implemented in `gc.rs:375–428`).
- Replace every `Box::into_raw(Box::new(JsObject::new(..)))` site in `interpreter.rs` with `runtime.alloc_object(..)`.
- Add `JsRuntime::trace_children` callback per `ObjectData` variant for the cycle collector mark phase.

**Files to add/modify**:
- modify: `crates/core/src/object.rs` (add `ObjectData`)
- modify: `crates/core/src/runtime.rs` (alloc/free helpers, hook to gc.rs)
- modify: `crates/core/src/gc.rs` (extend `trace_children` for new variants)
- modify: `crates/vm/src/interpreter.rs` (replace ~30 `Box::into_raw` sites)

**Risks**: enum size growth → memory overhead. Mitigate by `Box`ing the larger variants.

---

## 2. Phase Ordering by ROI

| # | Phase | Depends on | Effort (LoC est.) | test262 wins |
|---|---|---|---|---|
| P | P1 + P2 prereqs | — | ~1,500 | 0 (enabler) |
| A | Real Promise microtask queue | P1 | ~800 | ~200 (async-flagged tests start passing) |
| B | Generators | P1, P2 | ~2,500 | ~452 |
| C | Classes / extends / super / private | P2 | ~3,000 | ~270 |
| D | TypedArray prototype methods | P2 | ~1,500 | ~80 |
| E | Tagged template literals | — | ~400 | ~50 |
| F | Date object | P2 | ~1,500 | ~150 |
| G | Real GC integration (full leak fix) | P2 | ~400 | 0 directly; unblocks long test262 runs |

Order rationale: Promise queue first because it is small, unlocks the async harness, and validates the P1 frame refactor. Generators next since they exercise P1 hardest. Classes are big but parallelizable with D/E/F. GC integration finalizes once all object kinds are registered.

---

## 3. Phase A — Real Promise Microtask Queue

### Current state
- `make_promise_object` (interpreter.rs:4352) packs `(state_tag, value)` into a 2-property object.
- `dispatch_promise_then/catch/finally/all/race/all_settled/any` (4407–4570) call user callbacks **synchronously**.
- No `JsRuntime.job_queue`.

### QuickJS reference
- `JS_EnqueueJob` — `quickjs.c:2115`
- `JS_ExecutePendingJob` — `quickjs.c` (search same name, ~2150)
- `js_promise_resolve_thenable_job` — `quickjs.c:1395, 21000-ish`
- `js_promise_then` and reaction list — `quickjs.c:38900–39400`
- Microtask drain on script completion via `JS_ExecutePendingJob` loop in `qjs.c`.

### Design for rjs

1. Add `pub struct Job { func: JobFunc, args: SmallVec<[JsValue; 4]> }` and `job_queue: VecDeque<Job>` to `JsRuntime` (matches `rjs-design.md` §13).
2. Add `PromiseState { state: PromiseStateKind, value: JsValue, fulfill_reactions: Vec<Reaction>, reject_reactions: Vec<Reaction> }` as a new `ObjectData::Promise` variant.
3. Replace `dispatch_promise_then` with: create a new pending promise, push a `Reaction { handler, capability }` onto the source promise. If source already settled, `enqueue_job(react_job, [reaction, value])`.
4. Implement `Runtime::run_pending_jobs()` and call it from `Interpreter::execute` after the top-level frame returns and after every script in the test262 harness.
5. Resolve-thenable handling: when resolving a promise with an object that has a `.then`, schedule `js_promise_resolve_thenable_job`.

### Files
- modify: `crates/core/src/runtime.rs` (+job queue, +`enqueue_job`, +`run_pending_jobs`)
- modify: `crates/vm/src/interpreter.rs` (rewrite Promise dispatch helpers; ~600 LoC delta)
- modify: `crates/vm/tests/test262.rs` (drain microtasks before reading test outcome)

### Risks
- Recursive promise chains can starve if jobs enqueue jobs forever — copy QuickJS's "process one at a time" loop.
- Unhandled rejection tracking — punt to a TODO; test262 mostly checks via `print` output.

### Validation
- `test262/built-ins/Promise/**` (≈200 tests). Target: 0 → 150+ passing post-Phase A.

---

## 4. Phase B — Generators

### QuickJS reference
- Opcode emission: `OP_initial_yield`, `OP_yield`, `OP_yield_star` defined in `quickjs-opcode.h`.
- Compiler: `js_parse_function_decl2` sets `func_kind = JS_FUNC_GENERATOR`; emits `OP_initial_yield` at function entry (see `emit_op(s, OP_initial_yield)` at `quickjs.c:36168`).
- Runtime: `JSGeneratorData`/`JSGeneratorStateEnum` at `quickjs.c:20392`; `js_generator_next` at `20444`; uses `JS_CallInternal` re-entry by stashing the partial stack frame.
- `for await ... of` and async generators: `js_async_generator_next` at `21130`.

### Design for rjs

Once P1 lands, a `CallFrame` is heap-allocated and resumable by construction. A generator object becomes `ObjectData::Generator(GeneratorState { frame: Option<Box<CallFrame>>, status: GenStatus })`.

Compilation (parser + bytecode emitter):
1. In `parse_function_decl`, capture the existing `is_generator` flag and propagate it into `ParsedFunction::func_kind`.
2. Emit `OpCode::InitialYield` as the very first instruction of a generator's bytecode.
3. Add `parse_yield_expression` invoked from primary-expression when inside a generator. Emits `OpCode::Yield` (yields `expr`, resumes with `next`'s argument on top of stack) or `OpCode::YieldStar` (delegating).

Runtime:
4. New opcodes in `crates/vm/src/opcode.rs`: `InitialYield`, `Yield`, `YieldStar`, `GeneratorReturn`.
5. Calling a generator function constructs a generator object pre-loaded with a fresh suspended `CallFrame` whose pc points just past `InitialYield`.
6. `Generator.prototype.next/return/throw` (resolved in `methods.rs`) push the generator's frame back onto the call stack, store the argument as the `Yield` result, and resume `run_vm_loop`.
7. `for ... of` lowering already exists; just plug into the iterator protocol exposed by the generator prototype (`Symbol.iterator` returns `this`).

### Files
- new: `crates/vm/src/generator.rs` (GeneratorState, next/return/throw helpers)
- modify: `crates/vm/src/opcode.rs` (+4 opcodes)
- modify: `crates/vm/src/bytecode.rs` (encoding for new opcodes)
- modify: `crates/parser/src/parser.rs` (yield expression, generator function compilation; touch lines around 1891–1940 and primary-expression switch)
- modify: `crates/vm/src/interpreter.rs` (opcode handlers, suspend/resume)
- modify: `crates/vm/src/methods.rs` (Generator.prototype dispatch)

### Risks
- `yield*` semantics with iterator throw/return forwarding — replicate QuickJS's algorithm exactly (~150 lines of bytecode emission in `js_parse_postfix_expr` for yield-star).
- Try/finally interaction with `return()` — must run pending finalizers; reuse `catch_stack` unwinding from current interpreter.
- Async generators are out of scope for this phase but design `GenStatus` to reserve room for them.

### Validation
- `test262/language/expressions/generators/**`, `test262/built-ins/Generator/**`. Target ≥ 380 of ~452 passing.

---

## 5. Phase C — Classes (extends / super / private fields)

### QuickJS reference
- `js_parse_class` — `quickjs.c:24634`
- `js_parse_class_default_ctor` — `24577`
- `add_private_class_field` / `find_private_class_field` — `23785`, `24460`
- `emit_class_field_init` — `24478`
- `js_parse_function_class_fields_init` — `35764`
- Opcodes: `OP_define_class`, `OP_define_method`, `OP_define_field`, `OP_get_super`, `OP_check_brand`, `OP_define_private_field` in `quickjs-opcode.h`.
- Brand check for private methods at runtime: `JS_CheckBrand` in `quickjs.c`.

### Design for rjs

Subdivide into four sub-phases that are individually testable:

**C1. Class declaration + methods + static** (no extends, no private)
- Parser: replace the rejection at parser.rs:552 with `parse_class_declaration` that emits a synthetic constructor function and defines methods on its `prototype`.
- New opcode: `DefineClass(name_atom, has_heritage)`. Lowering for a method becomes `DefineMethod(atom, kind=Method|Getter|Setter|Static)`.
- Runtime: build a function object whose `prototype` is a fresh object; static methods go directly on the constructor.
- Wins: ~110 test262 tests.

**C2. Extends + super**
- Parser tracks `home_object` and `class_heritage` per function frame.
- New opcodes: `GetSuper` (loads `[[HomeObject]].__proto__`), `GetSuperValue(atom)`, `CallSuper`.
- Derived constructors: emit a `ThrowIfUninitializedThis` check before any `this` use; `super(args)` constructs via parent and binds the result as `this`.
- Reference: `quickjs.c` `js_op_get_super`, `JS_CallConstructorInternal`.
- Wins: ~90 tests.

**C3. Private fields `#x`**
- Parser: maintain a stack of `PrivateNameScope` mirroring `add_private_class_field` (quickjs.c:23785). Resolve `#name` → unique atom (PrivateName atom_type).
- Runtime: store private fields as ordinary properties keyed by private atoms; throw `TypeError` on missing brand.
- Brand check: each instance carries a `BrandSet` (small inline `Vec<Atom>`); private method calls emit `CheckBrand` first. Mirror `find_private_class_field`/`find_private_class_field_all` (quickjs.c:24460, 32794).
- Wins: ~74 tests.

**C4. Class fields & static blocks**
- Reuse the `class_fields_init` synthetic function pattern from QuickJS (`emit_class_field_init`, quickjs.c:24478). The synthetic function runs after `super()` (or at construction start for base classes).
- Wins: ~30 tests.

### Files
- modify: `crates/parser/src/parser.rs` (large: `parse_class`, `parse_class_body`, `parse_class_member`, private name scopes; ~1,500 LoC delta)
- modify: `crates/parser/src/lexer.rs` (already lexes `#`, verify private identifier mode)
- modify: `crates/vm/src/opcode.rs` (+8 opcodes)
- modify: `crates/vm/src/interpreter.rs` (opcode handlers, brand check, super call lowering; ~600 LoC delta)
- modify: `crates/core/src/atom.rs` (add `AtomType::PrivateName` if not present)
- modify: `crates/core/src/object.rs` (`BrandSet`)
- new: `crates/vm/src/class.rs` (helpers for class building)

### Risks
- Parser disambiguation between class expression and object literal.
- `super` inside arrow functions must capture the enclosing method's home object (lexical, not dynamic) — store on the `CallFrame`.
- Private field name collisions across classes are resolved via unique atoms per class scope.

### Validation
- `test262/language/statements/class/**`, `language/expressions/class/**`, `language/statements/class/elements/**`. Target ≥ 220 of ~270.

---

## 6. Phase D — TypedArray Prototype Methods

### Current state
- `construct_typed_array` (interpreter.rs:3533), `make_typed_array_view` (3629), element read/write (3667, 3736). No prototype methods.

### QuickJS reference
- `js_typed_array_set` — search `js_typed_array_set` in quickjs.c (~52000–53000 range)
- `js_typed_array_subarray`, `js_typed_array_slice`, `js_typed_array_fill`, `js_typed_array_copyWithin`, `js_typed_array_indexOf`, `js_typed_array_join`, `js_typed_array_map/filter/reduce/sort`
- `js_typed_array_proto_funcs[]` table — registers all prototype methods.

### Design for rjs
- Add a `TypedArrayState` to `ObjectData` capturing `(buffer_ptr, byte_offset, length, kind)` so methods can be implemented uniformly without per-kind branches except for read/write.
- Implement methods in a new `crates/builtins/src/typed_array.rs` module, using closures over the existing read/write helpers in interpreter.rs (move them to `core` to break the dependency cycle).
- Wire prototype lookup via `methods.rs::resolve_typed_array_instance_method`.

### Methods to implement (priority order)
1. `set`, `subarray`, `slice`, `fill`, `copyWithin`, `length`, `byteOffset`, `byteLength`, `buffer` accessors
2. `indexOf`, `lastIndexOf`, `includes`, `join`, `reverse`, `forEach`
3. `map`, `filter`, `reduce`, `reduceRight`, `every`, `some`, `find`, `findIndex`, `findLast`, `findLastIndex`
4. `sort`, `toSorted`, `toReversed`, `with`, `at`
5. Static: `TypedArray.from`, `TypedArray.of`

### Files
- new: `crates/builtins/src/typed_array.rs`
- modify: `crates/builtins/src/lib.rs`
- modify: `crates/vm/src/interpreter.rs` (move read/write helpers to core, add prototype dispatch)
- modify: `crates/core/src/object.rs` (`ObjectData::TypedArray`)

### Risks
- Float vs int kinds differ in NaN canonicalization; copy QuickJS's per-kind store macros.
- `species` constructor lookup: stub to the same kind for now; full `@@species` later.

### Validation
- `test262/built-ins/TypedArray/prototype/**`, `built-ins/TypedArrayConstructors/**`. Target +80 tests.

---

## 7. Phase E — Tagged Template Literals

### QuickJS reference
- `js_parse_template` — `quickjs.c:23847` (handles both raw and cooked strings, builds the call args including the template-strings object)
- `js_parse_template_part` — `21761`
- Template object caching keyed by source position.

### Design for rjs
- Parser already lexes `Token::Template { parts, has_expr }` (parser.rs:3013–3025). Extend to:
  1. Detect tagged form (`expr` followed immediately by template token).
  2. Build a `TemplateStringsObject` constant: a frozen array of cooked strings with a `raw` property pointing to a frozen array of raw strings.
  3. Emit a normal `Call` with `[strings, ...exprs]`.
- Untagged templates with expressions: lower to a chain of `Add` ops with proper `ToString`.
- Cache the template object per call site (lexical position) — store an index in the bytecode constant pool.

### Files
- modify: `crates/parser/src/parser.rs` (template parsing in primary expression and call form)
- modify: `crates/parser/src/lexer.rs` (ensure both raw and cooked strings are returned)
- modify: `crates/vm/src/bytecode.rs` (template object constant kind)
- modify: `crates/vm/src/interpreter.rs` (instantiate cached template strings object lazily)

### Risks
- Raw-vs-cooked escape handling (`\u`, `\x`, `\0`) — copy QuickJS's table.
- Cache identity: per spec, the same call site must return the **same** array object across invocations.

### Validation
- `test262/language/expressions/tagged-template/**`, `language/literals/string/**`. Target +50.

---

## 8. Phase F — Date Object

### QuickJS reference
- Constructor: `js_date_constructor` — `quickjs.c:54821`
- Static: `js_Date_parse` (54452, 55325), `js_Date_UTC` (54889), `js_Date_now` (55375)
- Prototype: `js_date_funcs[]` (55512), `js_date_proto_funcs[]` (55518)
- ISO parsing: `js_date_parse_isostring` (55074), `js_date_parse_otherstring` (55172)
- Timezone: `getTimezoneOffset` (47093)
- toJSON: `js_date_toJSON` (55474)

### Design for rjs
- `ObjectData::Date(f64)` storing the time-value (ms since epoch, or NaN).
- New `crates/builtins/src/date.rs`:
  - Constructor with all four ABI overloads (no args → now; one number → time-value; one string → parse; ≥2 numbers → fields).
  - Use `chrono` crate **only behind a feature flag**; default implementation does year/month/day arithmetic via the algorithms in `quickjs.c` (`days_from_year`, `time_clip`) to avoid a heavy dependency.
  - Prototype: ~45 methods (`get*`, `set*`, `to*String`, `valueOf`, `getTime`, `getTimezoneOffset`, `toJSON`, `Symbol.toPrimitive`).
- For `Symbol.toPrimitive` we need Symbol support — already in core (`symbol.rs`).

### Files
- new: `crates/builtins/src/date.rs` (~1,300 LoC)
- modify: `crates/builtins/src/lib.rs`
- modify: `crates/core/src/object.rs` (`ObjectData::Date`)
- modify: `crates/vm/src/methods.rs` (Date dispatch)

### Risks
- Local timezone offset: rely on `libc::localtime_r`; document non-determinism for tests.
- ISO 8601 parsing edge cases — port QuickJS verbatim.

### Validation
- `test262/built-ins/Date/**`. Target +130 of ~200.

---

## 9. Phase G — Real GC Integration

### Current state
- `crates/core/src/gc.rs` already implements 3-color cycle collection (lines 49–428: `GcMark`, `mark()`, sweep at 422). It is **never invoked** because objects are allocated via raw `Box::into_raw` without registering in any list.

### Design
1. Add `gc_obj_list: GcList` to `JsRuntime` (intrusive doubly-linked list using the existing `gc_prev`/`gc_next` cells in `GcHeader`).
2. Funnel **all** GC-managed allocations through `JsRuntime::alloc_gc<T>` which links the new header into the list.
3. Implement `Drop` semantics: when ref-count hits zero (already tracked), unlink and free immediately.
4. Periodic cycle collection: trigger after every N allocations (default 1024) and at the end of test262 each test.
5. Implement `trace_children` for every `ObjectData` variant; without this, generators/promises/closures form leaks even with refcounts.
6. Replace ~30 `Box::into_raw` sites in `interpreter.rs` with the runtime allocator (already a P2 deliverable; this phase adds the actual list linking and finalizers).

### Files
- modify: `crates/core/src/runtime.rs` (own the gc list)
- modify: `crates/core/src/gc.rs` (expose `register/unregister`)
- modify: `crates/core/src/object.rs` (per-variant tracing)
- modify: `crates/vm/src/interpreter.rs` (audit any remaining raw allocs)

### Risks
- Pointer aliasing with `&mut` borrows — keep raw pointer style at allocation sites; only mutate via `Cell`/`UnsafeCell` as the existing code already does.
- Test262 timing regression from frequent collections — make threshold configurable, default high.

### Validation
- Run `cargo test --release -p rjs-vm test262_basic` under `valgrind --tool=memcheck` (or `MIRIFLAGS=-Zmiri-tree-borrows`) and verify no growth across 1,000 sequential evaluations.
- No direct test262 wins, but enables long runs without OOM.

---

## 10. Risks & Sequencing Caveats

| Risk | Mitigation |
|---|---|
| P1 frame refactor regresses existing 1,400 passing tests | Land as no-op first; gate behind `--features new-frames` until parity confirmed |
| Generator/async semantics drift from spec | Cross-test against QuickJS binary on the same `.js` snippets |
| Class private fields collide with regular property atoms | Distinct `AtomType::PrivateName`, never interned globally |
| Microtask queue starvation | Bound jobs per drain at 10,000; abort with internal error |
| GC cycles through closures + promises | Ensure `PromiseState` and `VarRef` both implement `trace_children` |
| Date timezone non-determinism breaks reproducibility | Allow `RJS_TZ_OFFSET=0` env override in test harness |

## 11. Test262 Validation Strategy

1. Establish a baseline: run `cargo test -p rjs-vm test262 -- --nocapture` and snapshot `pass/fail.json` per top-level path.
2. Per phase, run only the affected subtree(s) listed in §3–§9.
3. Track wins in `specs/test262-compliance.md` after each phase merges.
4. Regression gate in CI: `pass_count` must be monotonically non-decreasing.
5. Add a `--microtasks` mode flag to the test runner that drains the job queue before reading the test outcome (Phase A onward).

## 12. Critical Files for Implementation

- `crates/vm/src/interpreter.rs` (frame refactor, all opcode handlers, Promise/Generator/Class/TypedArray dispatch)
- `crates/parser/src/parser.rs` (classes, generators, tagged templates, yield)
- `crates/core/src/object.rs` (`ObjectData`, BrandSet, per-variant tracing)
- `crates/core/src/runtime.rs` (job queue, gc list, alloc helpers)
- `crates/vm/src/opcode.rs` (new opcodes for yield/class/super/brand)
