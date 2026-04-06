# rjs - Product Requirements Document

## Overview

rjs is a lightweight, embeddable JavaScript engine written in Rust, inspired by QuickJS-ng. It targets ES2024+ compliance with a focus on correctness, safety, and competitive performance with the original C implementation.

## Goals

1. **Full ES2024+ Compliance**: Pass the Test262 test suite at parity with QuickJS-ng
2. **Memory Safety**: Zero `unsafe` in production code paths; leverage Rust's ownership model
3. **Embeddability**: Clean Rust API for embedding in host applications
4. **Performance Parity**: Bytecode interpretation speed within 1.2x of QuickJS-ng
5. **Small Binary**: Minimal dependencies; target < 2MB release binary
6. **No JIT**: Interpreter-only, suitable for environments that prohibit JIT (iOS, WASM)

## Non-Goals

1. JIT compilation (may be added later as a separate crate)
2. Web API compatibility (DOM, fetch, etc.) - these belong in host applications
3. Node.js API compatibility

## Target Users

- Rust applications needing an embedded scripting engine
- Plugin/extension systems in Rust applications
- Server-side JS execution in sandboxed environments
- CLI tools that need JS evaluation
- WebAssembly-based JS engines

## Key Requirements

### Functional

| ID | Requirement | Priority |
|----|-------------|----------|
| F1 | ES2024 language features (modules, async/await, generators, classes, private fields) | P0 |
| F2 | Full RegExp support including Unicode property escapes, named groups, lookbehind | P0 |
| F3 | BigInt support | P0 |
| F4 | JSON parsing and serialization | P0 |
| F5 | Bytecode serialization/deserialization for precompiled scripts | P1 |
| F6 | C FFI for embedding from C/C++ applications | P1 |
| F7 | Source maps support for debugging | P2 |
| F8 | REPL with line editing | P2 |

### Non-Functional

| ID | Requirement | Target |
|----|-------------|--------|
| NF1 | Startup time | < 5ms cold start |
| NF2 | Memory overhead per context | < 256KB baseline |
| NF3 | Bytecode interpretation throughput | Within 1.2x of QuickJS-ng |
| NF4 | GC pause time | < 1ms for typical workloads |
| NF5 | Binary size (release, stripped) | < 2MB |
| NF6 | Compilation time | < 60s clean build |

## Crate Structure

```
rjs/                          # Workspace root
  crates/
    rjs-core/                 # Core engine: values, objects, GC, runtime, context
    rjs-parser/               # Lexer, parser, direct bytecode compilation
    rjs-vm/                   # Bytecode interpreter loop
    rjs-regexp/               # RegExp engine
    rjs-unicode/              # Unicode tables and algorithms
    rjs-builtins/             # Built-in objects (Array, Map, Promise, etc.)
    rjs-cli/                  # CLI interpreter (qjs equivalent)
  apps/
    rjs/                      # Binary crate for the CLI
```
