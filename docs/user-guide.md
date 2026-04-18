# rjs User Guide

`rjs` is a lightweight, embeddable JavaScript engine written in Rust, inspired
by QuickJS-ng. It targets ES2024+ with a focus on correctness, memory safety,
and small binary size. This guide covers using the `rjs` command-line
interpreter.

For embedding `rjs` as a library in a Rust application, read this guide first,
then the [dev guide](dev-guide.md) for the workspace layout.

## Install

`rjs` is currently distributed as source. You need a recent stable Rust
toolchain (edition 2024). The workspace pins the toolchain in
[`rust-toolchain.toml`](../rust-toolchain.toml) and `rustup` will honor it
automatically.

```bash
git clone https://github.com/tyrchen/rjs
cd rjs
git submodule update --init --recursive   # pulls the Test262 suite
cargo build --release
```

The CLI binary is produced at `target/release/rjs`.

## Running scripts

Pass a path to a `.js` file to evaluate it:

```bash
cargo run --package rjs -- path/to/script.js
# or, after a release build:
./target/release/rjs path/to/script.js
```

If the script's top-level expression evaluates to a non-`undefined` value, it
is printed. Uncaught exceptions are printed to stderr and `rjs` exits with
status `1`.

Example:

```bash
$ echo 'Math.max(1, 2, 3)' > demo.js
$ cargo run --package rjs -- demo.js
3
```

The `Makefile` wraps the common invocation:

```bash
make run ARGS=demo.js
```

## Using the REPL

Running `rjs` with no arguments starts an interactive REPL:

```bash
cargo run --package rjs
# or:
make repl
```

```
rjs v0.1.0 - JavaScript interpreter
Type .exit to quit

> 1 + 2
3
> const greet = name => `hello, ${name}`
> greet("world")
hello, world
> .exit
```

The REPL evaluates one line at a time. Multi-line input is not yet supported;
paste complete expressions or load a file for larger snippets.

## Supported language surface

`rjs` aims at ES2024+ parity with QuickJS-ng. The live conformance number is
tracked in the commit history and in the `specs/` plans — the most recent
published baseline is **~83.8%** of the curated Test262 subset passing. In
practice the following features work today:

- Core language: control flow, destructuring, spread/rest, template literals,
  tagged templates, optional chaining, nullish coalescing, logical assignment
- Functions: arrow, generator, async, async generator, classes with private
  fields, `super`, `new.target`
- Data types: `BigInt`, `Symbol`, full `Number`/`Math`, strings with Latin1
  and UTF-16 representation
- Built-ins: `Array`, `Object`, `Map`, `Set`, `WeakMap`, `WeakSet`, `Date`,
  `JSON`, `Promise`, `Proxy`, `Reflect`, typed arrays, `ArrayBuffer`,
  `DataView`, `RegExp` (including Unicode property escapes, named groups,
  lookbehind), `Error` hierarchy

### Current limitations

The `test262-runner` encodes the features `rjs` does not yet handle. Highlights:

- ES modules (`import` / `export` at script level)
- Top-level `await`
- Dynamic `import()` and `import.meta`
- `SharedArrayBuffer`, `Atomics`
- RegExp v-flag, tail-call optimization
- Temporal, decorators, explicit resource management

Tests requiring these are skipped by the conformance runner; the CLI will
surface a parse or runtime error if you try them.

## Troubleshooting

- **"Error: <message>" on startup** — the script failed to parse or execute;
  the error message is the exception thrown to JS land.
- **Tracing output** — `rjs` uses the `tracing` crate. Set `RUST_LOG=debug`
  (or finer) to see internal engine events when debugging.

## Related docs

- [dev-guide.md](dev-guide.md) — building, testing, contributing
- [`../specs/rjs-prd.md`](../specs/rjs-prd.md) — goals and non-goals
- [`../specs/rjs-design.md`](../specs/rjs-design.md) — architecture
