# rjs Developer Guide

This guide covers the workflow for developing `rjs` itself. Read the
[user guide](user-guide.md) first if you only want to run JavaScript with the
CLI.

## Prerequisites

- Rust toolchain: stable (edition 2024). The version is pinned in
  [`rust-toolchain.toml`](../rust-toolchain.toml); `rustup` installs it
  automatically.
- Nightly Rust for formatting (`cargo +nightly fmt`).
- `cargo-nextest` for the default test runner: `cargo install cargo-nextest`.
- The Test262 submodule under `vendors/test262/`: `git submodule update --init --recursive`.

## Workspace layout

```
rjs/
  apps/
    rjs/              CLI entry point (file runner + REPL)
    test262-runner/   Test262 conformance driver
  crates/
    core/             Values, objects, GC, runtime, context, atoms, strings
    parser/           Lexer + single-pass parser that emits bytecode directly
    vm/               Bytecode interpreter loop
    builtins/         Built-in objects (Array, Map, Promise, TypedArray, …)
    regexp/           RegExp compiler + backtracking NFA engine
    unicode/          Unicode tables (case mapping, property escapes, normalization)
  specs/              Design docs, impl plans, parity analyses
  docs/               User and dev guides (this file)
  vendors/test262/    Submodule: the official ECMAScript conformance suite
  Makefile            Canonical automation targets
```

Workspace dependencies are declared once in the root
[`Cargo.toml`](../Cargo.toml) and referenced from each crate with
`foo.workspace = true`.

## Everyday commands

All common tasks are exposed through the `Makefile`:

| Target                | What it runs                                                                |
| --------------------- | --------------------------------------------------------------------------- |
| `make build`          | `cargo build`                                                               |
| `make test`           | `cargo nextest run --all-features`                                          |
| `make fmt`            | `cargo +nightly fmt`                                                        |
| `make lint`           | `cargo clippy -- -D warnings`                                               |
| `make check`          | `fmt` + `lint` + `test` — the pre-commit gate                               |
| `make run ARGS=foo.js`| `cargo run --package rjs -- foo.js`                                         |
| `make repl`           | Launch the interactive REPL                                                 |
| `make test262`        | Run the Rust-side Test262 integration tests via `nextest`                   |
| `make test262-runner` | Run the standalone conformance driver (see below)                           |
| `make update-submodule` | Refresh `vendors/test262` to the upstream tip                             |

Always run `make check` before finishing a task. The project's policy
(`CLAUDE.md`) requires `cargo build`, `cargo test`, `cargo +nightly fmt`, and
`cargo clippy -- -D warnings` to all pass.

## Running the Test262 conformance suite

`apps/test262-runner` drives a curated subset of Test262. It forks a child
process per test so that infinite-loop tests are killed with `SIGKILL` and do
not leak resources into the driver.

```bash
# Scan the entire curated list, printing only failures.
make test262-runner

# Verbose pass/skip logging plus failures.
cargo run --package test262-runner -- --verbose

# Only print the summary line (no per-failure output).
cargo run --package test262-runner -- --summary

# Filter by substring of the relative test path.
cargo run --package test262-runner -- --filter Array.prototype.map

# Target a specific directory under vendors/test262/test/ instead of the curated list.
cargo run --package test262-runner -- language/expressions/optional-chaining
```

To debug an individual child failure, set `RJS_DEBUG_FAIL=1` — the child
process will print the failure reason to stderr before exiting.

## Adding a feature

Follow the repo's `CLAUDE.md` rules. In short:

1. **Specs first.** Drop design notes under `specs/` as
   `{feature-name}-{type}.md` (types: `prd`, `design`, `impl-plan`,
   `verification-plan`, `review`). Update [`specs/README.md`](../specs/README.md).
2. **Research if needed.** Deep dives go under `docs/research/`. Check that
   directory for prior art before starting.
3. **Implement in the right crate.** Parser changes go in `crates/parser`,
   new opcodes in both `parser` (emission) and `vm` (dispatch), new built-ins
   in `crates/builtins`, value/object model changes in `crates/core`.
4. **Test262 coverage.** If the feature corresponds to a Test262 directory,
   make sure it appears in the curated list in
   `apps/test262-runner/src/main.rs` (`curated_test_dirs()`).
5. **Gate with `make check`.** Fix warnings — clippy runs with `-D warnings`.
6. **Document.** Update the user guide's supported-features list when a
   user-visible capability ships.

### Code style — highlights

Pulled from `CLAUDE.md`; read the full file for the whole policy.

- Rust 2024 edition. No `unsafe` in production code paths.
- No `unwrap()` / `expect()` in production. Errors use `thiserror` for
  libraries and `anyhow` for apps.
- No `todo!()`, no `TODO` comments, no half-finished code. Stop, redesign,
  and land the complete solution.
- Prefer specific imports at the top of the file (`std`, deps, local) and
  reference symbols directly by name.
- Functions stay under ~150 LOC; embrace KISS.
- Comments explain *why*, not *what*. Well-named identifiers handle the what.

### Error handling inside the engine

- The interpreter returns `Result<JsValue, JsError>`. `JsError::Exception`
  means a JS-level exception is sitting in the context — retrieve it with
  `JsContext::get_exception()` / `take_exception()`.
- Parser errors convert into `JsError::Exception` with a `SyntaxError`
  value when thrown back into JS.
- Reference counting + cycle collector live in `crates/core/src/gc.rs`. New
  GC-managed types must implement `GcThing` and be traced correctly.

## Releasing

```bash
make release
```

This runs `cargo release tag --execute`, regenerates `CHANGELOG.md` with
`git cliff`, commits, pushes, and publishes with `cargo release push --execute`.
Run the full `make check` and the Test262 runner first.

## Reference

- [`../specs/rjs-prd.md`](../specs/rjs-prd.md) — product requirements
- [`../specs/rjs-design.md`](../specs/rjs-design.md) — architecture
- [`../specs/rjs-impl-plan.md`](../specs/rjs-impl-plan.md) — phased roadmap
- [`../specs/parity-100-plan.md`](../specs/parity-100-plan.md) — current path to 100% Test262 parity
- [`../CLAUDE.md`](../CLAUDE.md) — project policies (authoritative)
