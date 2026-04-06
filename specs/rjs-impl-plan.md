# rjs - Implementation Plan

## Phase 0: Foundation (Weeks 1-2)

### 0.1 Workspace & Toolchain Setup
- Create workspace with crate structure: `rjs-core`, `rjs-parser`, `rjs-vm`, `rjs-regexp`, `rjs-unicode`, `rjs-builtins`, `rjs-cli`
- Set up `rust-toolchain.toml` (latest stable, 2024 edition)
- Configure `cargo-deny`, clippy, rustfmt, pre-commit hooks
- Set up CI with Test262 runner scaffold

### 0.2 `rjs-core`: Value Representation
- Implement `JsValue` with NaN boxing (the most performance-critical type)
- Tag encoding/decoding for all primitive types
- `JsValue` arithmetic fast paths (i32+i32, f64+f64)
- Unit tests for all value operations, edge cases (NaN, -0, overflow)

### 0.3 `rjs-core`: GC Infrastructure
- `GcHeader` with ref count, mark bits, intrusive list
- `GcPtr<T>` smart pointer with explicit dup/free
- GC object registry (intrusive linked list on `JsRuntime`)
- Cycle collection algorithm (3-phase: decrement, scan, sweep)
- `WeakRef<T>` support
- Memory limit enforcement

### 0.4 `rjs-core`: Atom Table
- `Atom` type (u32 index)
- `AtomTable` with hash table, free list recycling
- Pre-defined atoms for keywords and well-known strings
- Atom ref counting (atoms are freed when last reference drops)

## Phase 1: Strings & Objects (Weeks 3-4)

### 1.1 `rjs-core`: String Implementation
- `JsString` with Latin1/UTF16 dual representation
- String operations: concat, slice, indexOf, comparison
- Rope structure for efficient concatenation
- String-to-number and number-to-string conversion (dtoa equivalent)
- String interning integration with atom table

### 1.2 `rjs-core`: Object Model
- `Shape` with property hash table
- `JsObject` with shape + property array
- Property lookup, definition, deletion
- Shape transitions (add property -> new shape)
- Prototype chain traversal
- `ClassId` registry and class definitions
- Property descriptor flags (configurable, enumerable, writable)
- Getter/setter properties

### 1.3 `rjs-core`: Runtime & Context
- `JsRuntime` with atom table, GC state, class registry
- `JsContext` with global object, builtins cache
- `StackFrame` for function call management
- Exception handling (current_exception on context)

## Phase 2: Bytecode & Compiler (Weeks 5-8)

### 2.1 `rjs-vm`: Opcode Definition
- Define all opcodes in an enum with metadata (size, stack effect)
- Bytecode reader/writer utilities
- `FunctionBytecode` structure with constant pool, var defs, closure vars

### 2.2 `rjs-parser`: Lexer
- Token types for all ES2024 tokens
- `next_token()` with full spec compliance
- Number parsing (hex, octal, binary, BigInt literals, underscores)
- String parsing (escapes, template literals)
- Identifier parsing (Unicode escapes, keywords)
- Line/column tracking for source maps

### 2.3 `rjs-parser`: Expression Parser
- Pratt parser for operator precedence (8 levels)
- Primary expressions: literals, identifiers, `this`, parenthesized
- Postfix: member access, computed access, optional chaining, function calls
- Unary: `!`, `~`, `+`, `-`, `typeof`, `void`, `delete`, `++`, `--`, `await`
- Binary: arithmetic, bitwise, comparison, logical, nullish coalescing
- Ternary: conditional `? :`
- Assignment: `=`, `+=`, `-=`, etc.
- Arrow functions
- Template literals

### 2.4 `rjs-parser`: Statement Parser
- Variable declarations (`var`, `let`, `const`)
- Control flow (`if`, `while`, `do-while`, `for`, `for-in`, `for-of`, `switch`)
- Exception handling (`try`, `catch`, `finally`, `throw`)
- Functions (declarations, expressions, arrow, generator, async)
- Classes (constructor, methods, static, private fields, computed keys)
- Modules (`import`, `export`)
- Destructuring (arrays, objects, nested, defaults)
- Labeled statements, `break`, `continue`

### 2.5 `rjs-parser`: Compilation Passes
- Pass 1: Direct bytecode emission during parsing (scope-relative opcodes)
- Pass 2: Variable resolution (scope opcodes -> specific opcodes, closure analysis)
- Pass 3: Label resolution (jump targets to absolute offsets)
- Pass 4: Stack size computation (BFS over control flow)
- Pass 5: Short opcode optimization

## Phase 3: Interpreter Core (Weeks 9-11)

### 3.1 `rjs-vm`: Main Interpreter Loop
- `match`-based dispatch over all opcodes
- Stack manipulation operations
- Local/argument/closure variable access
- Fast paths for i32 arithmetic
- Type coercion helpers (ToPrimitive, ToNumber, ToString, ToBoolean)

### 3.2 `rjs-vm`: Function Calls
- Regular calls with argument setup
- Method calls (receiver passing)
- Constructor calls (`new`)
- Tail calls (frame reuse)
- `Function.prototype.apply/call/bind`
- Spread arguments

### 3.3 `rjs-vm`: Control Flow
- Conditional jumps
- Exception handling (`try/catch/finally` with `gosub/ret` pattern)
- Exception propagation through call stack
- Stack unwinding

### 3.4 `rjs-vm`: Closures
- `VarRef` creation and detachment
- Closure variable capture during function instantiation
- Proper scoping for `let`/`const` in loops

## Phase 4: Built-in Objects (Weeks 12-16)

### 4.1 `rjs-builtins`: Core Globals
- `Object` (create, keys, values, entries, assign, freeze, seal, defineProperty, getPrototypeOf)
- `Function` (call, apply, bind, prototype)
- `Array` (push, pop, shift, unshift, splice, slice, map, filter, reduce, find, includes, flat, at, from, of, sort)
- `String` (charAt, charCodeAt, codePointAt, indexOf, includes, startsWith, endsWith, slice, substring, replace, replaceAll, split, trim, padStart, padEnd, repeat, at)
- `Number` (parseInt, parseFloat, isNaN, isFinite, isInteger, isSafeInteger, toFixed, toPrecision)
- `Boolean`
- `Math` (all static methods)
- `Date` (full implementation with timezone)
- `JSON` (parse, stringify)
- `Error` (Error, TypeError, RangeError, ReferenceError, SyntaxError, URIError, EvalError, AggregateError)

### 4.2 `rjs-builtins`: Collections
- `Map` and `WeakMap`
- `Set` and `WeakSet`
- `ArrayBuffer`, `SharedArrayBuffer`
- `DataView`
- Typed arrays (Int8Array through Float64Array, BigInt64Array, BigUint64Array)

### 4.3 `rjs-builtins`: Async & Iteration
- `Promise` (resolve, reject, all, allSettled, any, race, withResolvers)
- `Symbol` (well-known symbols, Symbol.for, Symbol.keyFor)
- Iterators and generators (Symbol.iterator, Symbol.asyncIterator)
- `async`/`await` state machine
- `for-of` and `for-await-of`
- Async generators

### 4.4 `rjs-builtins`: Metaprogramming
- `Proxy` (all traps)
- `Reflect` (all methods)
- `WeakRef` and `FinalizationRegistry`

## Phase 5: RegExp & Unicode (Weeks 13-15, parallel with Phase 4)

### 5.1 `rjs-regexp`: Compiler
- RegExp pattern parser
- Compile to regexp bytecode
- Character class compilation (bitmap for BMP, ranges for supplementary)
- Quantifier handling (greedy, lazy, possessive)
- Named capture groups
- Unicode mode and Unicode Sets mode

### 5.2 `rjs-regexp`: Interpreter
- Backtracking NFA executor
- Capture group tracking
- Lookahead and lookbehind assertions
- Backreferences
- Step limit for ReDoS protection

### 5.3 `rjs-unicode`: Tables & Algorithms
- Unicode property tables (compressed, binary-search indexed)
- Case conversion (simple and full, including special cases like German sharp-s)
- Normalization (NFC, NFD, NFKC, NFKD)
- Character classification (ID_Start, ID_Continue, White_Space, etc.)
- Unicode property escapes for RegExp (`\p{...}`)

## Phase 6: Modules & ES2024 Features (Weeks 17-18)

### 6.1 Module System
- Module parsing (import/export)
- Module resolution and loading (configurable resolver)
- Module linking (dependency graph, cycle detection with Tarjan's)
- Module evaluation (top-level await support)
- Dynamic `import()`
- `import.meta`

### 6.2 Remaining ES2024 Features
- Private class fields and methods (`#name`)
- Class static blocks
- Logical assignment operators (`&&=`, `||=`, `??=`)
- `structuredClone` support via bytecode serialization
- `Array.prototype.group` / `Map.groupBy`
- Well-formed Unicode strings

## Phase 7: CLI & Polish (Weeks 19-20)

### 7.1 `rjs-cli`: Interpreter Binary
- Command-line argument parsing
- Script execution mode
- Module execution mode
- REPL with line editing (rustyline)
- Memory limit and stack size configuration
- Bytecode compilation mode (equivalent to qjsc)

### 7.2 Bytecode Serialization
- `JS_WriteObject` equivalent: serialize function bytecode to binary
- `JS_ReadObject` equivalent: deserialize and execute
- Standalone executable support (bytecode appended to binary)

### 7.3 Performance Tuning
- Profile with `cargo flamegraph`
- Optimize hot paths in interpreter loop
- Tune GC thresholds
- Benchmark against QuickJS-ng using Test262 and custom benchmarks

## Phase 8: Compliance & Hardening (Weeks 21-24)

### 8.1 Test262 Compliance
- Integrate Test262 test runner
- Run full test suite, track pass/fail
- Fix failing tests iteratively
- Target: 95%+ pass rate

### 8.2 Fuzzing & Security
- Fuzz parser with `cargo-fuzz`
- Fuzz interpreter with crafted bytecode
- Fuzz regexp engine
- Memory safety audit
- Resource limit enforcement (memory, CPU, stack depth)

### 8.3 Documentation
- API documentation with examples for all public types
- Embedding guide
- Architecture guide
- Performance comparison with QuickJS-ng

## Dependency Choices

| Need | Crate | Rationale |
|------|-------|-----------|
| Error handling | `thiserror` + `anyhow` | Per CLAUDE.md guidelines |
| CLI parsing | `clap` | Standard, well-maintained |
| REPL | `rustyline` | Pure Rust line editing |
| Logging | `tracing` | Per CLAUDE.md guidelines |
| Config | `config` | Per CLAUDE.md guidelines |
| Number formatting | Custom (port dtoa.c logic) | Performance-critical, avoid dependency |
| Unicode tables | Generated code | Compile-time tables from Unicode data |
| BigInt | `num-bigint` or custom | Evaluate performance |
| Benchmarks | `criterion` | Per CLAUDE.md guidelines |
| Fuzzing | `cargo-fuzz` | Standard Rust fuzzing |

## Risk Mitigation

| Risk | Mitigation |
|------|------------|
| Parser complexity for full ES2024 | Follow QuickJS structure closely; same recursive descent approach |
| Performance gap vs C | Profile early; NaN boxing + shape-based objects match QuickJS design |
| GC correctness | Extensive property-based testing with proptest; fuzzing |
| Spec compliance gaps | Run Test262 from Phase 1; fix continuously |
| Scope creep | Strict phase boundaries; defer non-essential features |
