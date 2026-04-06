# rjs vs QuickJS-ng Gap Analysis

## Code Size Comparison

| Component | QuickJS (C) | rjs (Rust) | Completeness |
|-----------|-------------|------------|--------------|
| Core engine (quickjs.c) | 60,888 | ~8,000 | 25% |
| Regex (libregexp.c) | 2,610 | 1,741 | 60% |
| Unicode (libunicode.c) | 1,746 | 1,181 | 50% |
| Number formatting (dtoa.c) | 1,619 | 670 | 70% |
| Std library (quickjs-libc.c) | 5,017 | 0 | 0% |
| CLI (qjs.c + qjsc.c) | 1,237 | 135 | 30% |
| **Total** | **77,117** | **~22,400** | **~29%** |

## Why QuickJS is 60K lines in one file

QuickJS's `quickjs.c` contains ALL of the following in a single file:

1. **Value representation + GC** (~3,000 lines): Tagged union, ref counting, cycle detection, weak refs, finalizers, memory accounting
2. **Atom table** (~1,000 lines): String interning, symbol support, numeric property optimization
3. **String system** (~2,000 lines): Latin1/UTF16 dual encoding, rope concatenation, string buffer
4. **Object model** (~2,000 lines): Shapes (hidden classes), property descriptors, prototype chains, fast arrays, sparse properties
5. **Parser** (~8,000 lines): Full ES2024 tokenizer + recursive descent parser with all features
6. **Bytecode compiler** (~2,000 lines): Multi-pass compilation, scope analysis, closure detection, dead code elimination, constant folding
7. **Interpreter loop** (~12,000 lines): 246+ opcode handlers with fast paths, exception unwinding, generator resumption
8. **Built-in Object.prototype** (~600 lines): keys, values, entries, assign, freeze, seal, create, defineProperty, getPrototypeOf, etc.
9. **Built-in Array.prototype** (~1,200 lines): push, pop, shift, splice, slice, map, filter, reduce, find, sort, flat, etc.
10. **Built-in String.prototype** (~800 lines): charAt, indexOf, replace, split, trim, padStart, repeat, matchAll, etc.
11. **Built-in Number** (~600 lines): isNaN, isFinite, isInteger, toFixed, toPrecision, toString
12. **Built-in Boolean** (~100 lines)
13. **Built-in Math** (~400 lines): All 40+ static methods
14. **Built-in Date** (~1,000 lines): Full date/time with timezone handling
15. **Built-in RegExp** (~800 lines): RegExp object wrapping libregexp
16. **Built-in JSON** (~600 lines): parse/stringify with replacer/reviver
17. **Error types** (~400 lines): Error, TypeError, RangeError, ReferenceError, SyntaxError, URIError, EvalError, AggregateError
18. **Map/Set** (~800 lines): Map, Set, WeakMap, WeakSet with iteration
19. **Promise** (~800 lines): Constructor, resolve/reject/all/allSettled/race/any, then/catch/finally, microtask queue
20. **Symbol** (~400 lines): Creation, well-known symbols, Symbol.for/keyFor
21. **Proxy/Reflect** (~1,100 lines): 14 trap types, Reflect API
22. **ArrayBuffer/TypedArray** (~1,400 lines): ArrayBuffer, SharedArrayBuffer, 10 TypedArray types, DataView
23. **Generator** (~900 lines): Generator function state machine, yield, iterator protocol
24. **Async/Await** (~600 lines): Async function compilation, await, async generators
25. **Class system** (~1,000 lines): Constructor, methods, static, extends, super, private fields
26. **Destructuring** (~600 lines): Array/object patterns, defaults, rest elements
27. **Module system** (~1,000 lines): Import/export, linking, circular deps, dynamic import
28. **BigInt** (~300 lines): Literals, arithmetic, comparison
29. **Eval** (~400 lines): Direct eval, indirect eval, strict eval
30. **Iterator protocol** (~500 lines): Symbol.iterator, for-of, spread, iterator helpers

## What rjs is Missing (by impact on Test262)

### Critical (blocks 3000+ tests)

#### 1. Destructuring — 0% implemented, ~1068 tests blocked
QuickJS: ~600 lines in parser + ~200 in compiler for pattern matching.
- Array patterns: `var [a, b, ...rest] = arr`
- Object patterns: `var {x, y: alias, ...rest} = obj`
- Nested patterns: `var {a: [b, c]} = obj`
- Default values: `var {x = 1} = {}`
- In function parameters: `function f({x, y}) {}`
- In for-of: `for (var [k, v] of entries)`

**How QuickJS does it**: The parser recognizes destructuring patterns and emits a sequence of property/element accesses + variable stores. For `var {x, y} = obj`, it emits: evaluate RHS, GetField "x" → SetLocal x, GetField "y" → SetLocal y. Rest elements use iterator protocol.

#### 2. Generators & Iterators — 0% implemented, ~650 tests blocked
QuickJS: ~900 lines for generator state machine + ~500 for iterator protocol.
- `function*` generator functions with `yield`
- Generator objects with next()/return()/throw()
- Iterator protocol: `Symbol.iterator`, `{next(), done, value}`
- `for-of` loops consuming iterators
- Spread `[...iter]` and rest `[a, ...rest]`

**How QuickJS does it**: Generator functions compile to a state machine. Each `yield` becomes a save-point that records the PC, stack, and locals. `next()` resumes from the save-point. The interpreter has special opcodes: `OP_initial_yield`, `OP_yield`, `OP_yield_star`.

#### 3. Classes — 0% runtime, ~200+ tests blocked
QuickJS: ~1,000 lines spanning parser + compiler + interpreter.
- `class Foo { constructor() {} method() {} static bar() {} }`
- `class Derived extends Base { constructor() { super(); } }`
- Private fields: `#field`, `#method()`
- Static fields and methods
- Computed property names

**How QuickJS does it**: Classes compile to a combination of `OP_define_class`, `OP_define_method`, and `OP_define_field` opcodes. The constructor is a regular function. Methods are defined on the prototype. Static members are defined on the constructor itself.

#### 4. Promise — 0% implemented, ~225+ tests blocked (async flag)
QuickJS: ~800 lines for Promise + microtask queue.
- `new Promise((resolve, reject) => {})`
- `Promise.resolve/reject/all/allSettled/race/any`
- `.then()/.catch()/.finally()` chaining
- Microtask queue for async execution
- Async functions return Promises

**How QuickJS does it**: Promise state is tracked in `JSPromiseData` with pending/fulfilled/rejected states. Reactions are stored as linked lists. The microtask queue runs after each script evaluation via `JS_ExecutePendingJob()`.

### High (blocks 500-1000 tests)

#### 5. Symbol — 0% implemented
- `Symbol()` creation with description
- Well-known: `Symbol.iterator`, `Symbol.toPrimitive`, `Symbol.hasInstance`, `Symbol.toStringTag`
- `Symbol.for()` / `Symbol.keyFor()` for global symbol registry
- Symbol as property key

**How QuickJS does it**: Symbols are atoms with a special `atom_type`. They're stored in the atom table but have unique identity. Well-known symbols are pre-defined atoms.

#### 6. Complete Object.prototype — ~15% implemented
Missing: `Object.keys()`, `Object.values()`, `Object.entries()`, `Object.assign()`, `Object.create()`, `Object.defineProperty()`, `Object.getOwnPropertyDescriptor()`, `Object.freeze()`, `Object.seal()`, `Object.getPrototypeOf()`, `Object.setPrototypeOf()`, `Object.is()`, `hasOwnProperty()`, `propertyIsEnumerable()`, `toString()`, `valueOf()`

#### 7. Complete Array.prototype — ~15% implemented
Missing: `push`, `pop`, `shift`, `unshift`, `splice`, `slice`, `concat`, `indexOf`, `lastIndexOf`, `find`, `findIndex`, `filter`, `map`, `reduce`, `reduceRight`, `every`, `some`, `forEach`, `sort`, `reverse`, `join`, `flat`, `flatMap`, `fill`, `copyWithin`, `includes`, `at`, `keys`, `values`, `entries`, `Array.isArray`, `Array.from`, `Array.of`

#### 8. Prototype Chains — ~10% implemented
- Every object needs `__proto__` link
- Property lookup traverses chain
- `Object.create(proto)` sets up chain
- `Object.getPrototypeOf()`/`Object.setPrototypeOf()`
- `instanceof` checks prototype chain

**How QuickJS does it**: Each JSObject has a shape that references the prototype. Property lookup walks: own properties → shape.proto.properties → shape.proto.shape.proto.properties → ... until null.

### Medium (blocks 100-500 tests)

#### 9. BigInt — 0% implemented, 144 tests
#### 10. Proxy/Reflect — 0% implemented, ~80 tests  
#### 11. TypedArray/ArrayBuffer — 0% implemented, ~100 tests
#### 12. Map/Set/WeakMap/WeakSet — 0% implemented, ~100 tests
#### 13. Default/Rest parameters — 0% implemented, 44+ tests
#### 14. Template literals with expressions — partial, ~50 tests
#### 15. Async/Await — 0% implemented, ~225 tests (with Promises)

### Low (polish)

#### 16. Date object
#### 17. Intl API
#### 18. globalThis
#### 19. RegExp full spec compliance
#### 20. Full module system (linking, circular deps)

## Implementation Roadmap to Full Parity

### Wave 1: Foundations (~5,000 lines, +1500 tests)
1. **Prototype chains**: Add `proto` to JsObject, walk chain on property lookup
2. **Object.prototype methods**: keys, values, entries, create, defineProperty, hasOwnProperty, toString, valueOf
3. **Array.prototype methods**: push, pop, shift, indexOf, includes, map, filter, forEach, join, sort, slice, splice, concat, isArray
4. **String.prototype wiring**: Connect existing string_ops.rs to property access on string values
5. **for-in/for-of**: for-in iterates own enumerable keys, for-of uses Symbol.iterator

### Wave 2: ES2015 Core (~8,000 lines, +2000 tests)
6. **Classes**: Parser + runtime for class declarations, methods, static, extends, super
7. **Destructuring**: Array/object patterns in var, let, const, function params, for-of
8. **Generators**: function*, yield, generator state machine, iterator protocol
9. **Symbol**: Symbol type, well-known symbols, Symbol.for/keyFor
10. **Default/rest parameters**: Default values, rest syntax in function params

### Wave 3: Async & Collections (~5,000 lines, +1000 tests)
11. **Promise**: Constructor, then/catch/finally, resolve/reject/all/race, microtask queue
12. **Async/Await**: async functions, await expression, async generators
13. **Map/Set**: Full implementation with iteration
14. **WeakMap/WeakSet**: Weak reference semantics
15. **Template literals**: Tagged templates, expression interpolation

### Wave 4: Advanced (~5,000 lines, +500 tests)
16. **Proxy/Reflect**: All 14 trap types, Reflect methods
17. **BigInt**: Literal parsing, arithmetic, comparison
18. **TypedArray/ArrayBuffer**: 10 array types, DataView
19. **Complete built-in methods**: Remaining Array/String/Object methods
20. **Module system**: Full linking, circular dependency resolution

### Estimated Final State
- **Total rjs code**: ~45,000-55,000 lines of Rust
- **Test262 pass rate**: 95%+ (matching QuickJS-ng)
- **Performance**: Within 1.5x of QuickJS-ng (interpreter overhead from safety)
