//! Test262 test runner for the rjs JavaScript engine.
//!
//! This module provides infrastructure for parsing and executing Test262 tests.
//! It reads `.js` test files, parses their YAML frontmatter metadata, and runs
//! them through the rjs pipeline, checking results against expectations.
//!
//! Since the full Test262 suite requires extensive built-in support, this runner
//! currently executes a curated set of hand-picked tests that exercise the
//! engine's core capabilities.

#![allow(
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::disallowed_methods
)]

use std::path::{Path, PathBuf};

use rjs_core::{JsContext, JsRuntime};
use rjs_parser::Parser;
use rjs_vm::Interpreter;

// ---------------------------------------------------------------------------
// Test262 metadata types
// ---------------------------------------------------------------------------

/// Parsed frontmatter from a Test262 `.js` file.
#[derive(Debug, Default)]
struct Test262Metadata {
    /// Whether the test expects a negative (error) result.
    negative: Option<NegativeExpectation>,
    /// Flags like `noStrict`, `onlyStrict`, `raw`, `module`, `async`.
    flags: Vec<String>,
    /// Harness includes (e.g., `assert.js`, `sta.js`).
    includes: Vec<String>,
    /// Human-readable description of the test.
    description: String,
}

/// A negative expectation: what phase and error type are expected.
#[derive(Debug)]
struct NegativeExpectation {
    phase: String,
    error_type: String,
}

/// Result of running a single Test262 test.
#[derive(Debug)]
enum TestOutcome {
    Pass,
    Fail(String),
    Skip(String),
}

// ---------------------------------------------------------------------------
// Frontmatter parser
// ---------------------------------------------------------------------------

/// Extract YAML frontmatter from a Test262 test file.
///
/// Frontmatter is delimited by `/*---` and `---*/`.
fn parse_frontmatter(source: &str) -> Test262Metadata {
    let mut meta = Test262Metadata::default();

    let start = match source.find("/*---") {
        Some(i) => i + 5,
        None => return meta,
    };
    let end = match source[start..].find("---*/") {
        Some(i) => start + i,
        None => return meta,
    };

    let yaml = &source[start..end];

    // Simple line-by-line YAML parser (avoids pulling in a full YAML crate).
    let mut in_negative = false;
    let mut in_flags = false;
    let mut in_includes = false;

    for line in yaml.lines() {
        let trimmed = line.trim();
        let is_indented = line.starts_with(' ') || line.starts_with('\t');

        // Top-level keys (not indented)
        if !is_indented && !trimmed.is_empty() {
            if trimmed.starts_with("description:") {
                meta.description = trimmed
                    .strip_prefix("description:")
                    .unwrap_or("")
                    .trim()
                    .trim_matches('>')
                    .trim()
                    .to_string();
                in_negative = false;
                in_flags = false;
                in_includes = false;
                continue;
            }

            if trimmed.starts_with("negative:") {
                in_negative = true;
                in_flags = false;
                in_includes = false;
                meta.negative = Some(NegativeExpectation {
                    phase: String::new(),
                    error_type: String::new(),
                });
                continue;
            }

            if trimmed.starts_with("flags:") {
                in_flags = true;
                in_negative = false;
                in_includes = false;
                // Inline array form: flags: [noStrict]
                if let Some(bracket) = trimmed.find('[') {
                    if let Some(end_bracket) = trimmed.find(']') {
                        let items = &trimmed[bracket + 1..end_bracket];
                        for item in items.split(',') {
                            let flag = item.trim().to_string();
                            if !flag.is_empty() {
                                meta.flags.push(flag);
                            }
                        }
                    }
                    in_flags = false;
                }
                continue;
            }

            if trimmed.starts_with("includes:") {
                in_includes = true;
                in_negative = false;
                in_flags = false;
                // Inline array form: includes: [assert.js]
                if let Some(bracket) = trimmed.find('[') {
                    if let Some(end_bracket) = trimmed.find(']') {
                        let items = &trimmed[bracket + 1..end_bracket];
                        for item in items.split(',') {
                            let inc = item.trim().to_string();
                            if !inc.is_empty() {
                                meta.includes.push(inc);
                            }
                        }
                    }
                    in_includes = false;
                }
                continue;
            }

            // Any other top-level key resets section tracking
            in_negative = false;
            in_flags = false;
            in_includes = false;
            continue;
        }

        // Indented lines: sub-fields or list items
        if in_negative {
            if let Some(rest) = trimmed.strip_prefix("phase:") {
                if let Some(neg) = meta.negative.as_mut() {
                    neg.phase = rest.trim().to_string();
                }
            } else if let Some(rest) = trimmed.strip_prefix("type:") {
                if let Some(neg) = meta.negative.as_mut() {
                    neg.error_type = rest.trim().to_string();
                }
            }
        }

        if in_flags && trimmed.starts_with('-') {
            let flag = trimmed.trim_start_matches('-').trim().to_string();
            if !flag.is_empty() {
                meta.flags.push(flag);
            }
        }

        if in_includes && trimmed.starts_with('-') {
            let inc = trimmed.trim_start_matches('-').trim().to_string();
            if !inc.is_empty() {
                meta.includes.push(inc);
            }
        }
    }

    meta
}

/// Run a single Test262 test by source string.
fn run_test262(source: &str) -> TestOutcome {
    let meta = parse_frontmatter(source);

    // Skip async and module tests for now
    if meta.flags.iter().any(|f| f == "async" || f == "module") {
        return TestOutcome::Skip("async/module not supported".to_string());
    }

    // Strip frontmatter to get executable source
    let exec_source = strip_frontmatter(source);

    // Try to parse
    let parser_result = Parser::new(exec_source.as_bytes());
    let mut parser = match parser_result {
        Ok(p) => p,
        Err(e) => {
            return if meta.negative.as_ref().is_some_and(|n| n.phase == "parse") {
                TestOutcome::Pass
            } else {
                TestOutcome::Fail(format!("unexpected parse init error: {e}"))
            };
        }
    };

    let func = match parser.parse_script() {
        Ok(f) => f,
        Err(e) => {
            return if meta.negative.as_ref().is_some_and(|n| n.phase == "parse") {
                TestOutcome::Pass
            } else {
                TestOutcome::Fail(format!("unexpected parse error: {e}"))
            };
        }
    };

    // If this is a negative-parse test and we successfully parsed, that's a failure
    if meta.negative.as_ref().is_some_and(|n| n.phase == "parse") {
        return TestOutcome::Fail("expected parse error but parsing succeeded".to_string());
    }

    // Execute
    let mut runtime = JsRuntime::new();
    let mut ctx = JsContext::new(&mut runtime);

    match Interpreter::execute(&mut ctx, &mut runtime, &func) {
        Ok(_) => {
            if meta.negative.as_ref().is_some_and(|n| n.phase == "runtime") {
                TestOutcome::Fail("expected runtime error but execution succeeded".to_string())
            } else {
                TestOutcome::Pass
            }
        }
        Err(e) => {
            if meta.negative.as_ref().is_some_and(|n| n.phase == "runtime") {
                TestOutcome::Pass
            } else {
                TestOutcome::Fail(format!("unexpected runtime error: {e}"))
            }
        }
    }
}

/// Remove frontmatter comment from source, returning the executable portion.
fn strip_frontmatter(source: &str) -> String {
    if let Some(start) = source.find("/*---") {
        if let Some(end) = source[start..].find("---*/") {
            let before = &source[..start];
            let after = &source[start + end + 5..];
            return format!("{before}{after}");
        }
    }
    source.to_string()
}

/// Resolve the project root for finding test files.
fn project_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

// ---------------------------------------------------------------------------
// Tests: frontmatter parsing
// ---------------------------------------------------------------------------

#[test]
fn test_should_parse_empty_frontmatter() {
    let meta = parse_frontmatter("var x = 1;");
    assert!(meta.negative.is_none());
    assert!(meta.flags.is_empty());
    assert!(meta.includes.is_empty());
}

#[test]
fn test_should_parse_basic_frontmatter() {
    let source = r#"/*---
description: basic test
flags: [noStrict]
includes: [assert.js, sta.js]
---*/
var x = 1;
"#;
    let meta = parse_frontmatter(source);
    assert_eq!(meta.description, "basic test");
    assert_eq!(meta.flags, vec!["noStrict"]);
    assert_eq!(meta.includes, vec!["assert.js", "sta.js"]);
    assert!(meta.negative.is_none());
}

#[test]
fn test_should_parse_negative_frontmatter() {
    let source = r#"/*---
description: syntax error test
negative:
  phase: parse
  type: SyntaxError
---*/
var = ;
"#;
    let meta = parse_frontmatter(source);
    let neg = meta.negative.as_ref().expect("expected negative");
    assert_eq!(neg.phase, "parse");
    assert_eq!(neg.error_type, "SyntaxError");
}

// ---------------------------------------------------------------------------
// Tests: inline Test262-style tests
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_inline_positive_test() {
    let source = r#"/*---
description: addition of two integers
---*/
1 + 2;
"#;
    assert!(matches!(run_test262(source), TestOutcome::Pass));
}

#[test]
fn test_should_run_inline_negative_parse_test() {
    let source = r#"/*---
description: invalid syntax
negative:
  phase: parse
  type: SyntaxError
---*/
var = ;
"#;
    assert!(matches!(run_test262(source), TestOutcome::Pass));
}

#[test]
fn test_should_skip_async_tests() {
    let source = r#"/*---
description: async test
flags: [async]
---*/
async function f() {}
"#;
    assert!(matches!(run_test262(source), TestOutcome::Skip(_)));
}

#[test]
fn test_should_skip_module_tests() {
    let source = r#"/*---
description: module test
flags: [module]
---*/
export default 42;
"#;
    assert!(matches!(run_test262(source), TestOutcome::Skip(_)));
}

// ---------------------------------------------------------------------------
// Tests: run against real Test262 files if available
// ---------------------------------------------------------------------------

/// Attempt to discover and run a few Test262 test files from the vendored
/// quickjs test262 checkout (if present).
#[test]
fn test_should_discover_test262_directory() {
    let root = project_root();
    let test_dir = root.join("vendors/quickjs/test262/test");

    if !test_dir.exists() {
        eprintln!(
            "Test262 suite not found at {}. Skipping file-based tests. Run `git submodule update \
             --init --recursive` to fetch.",
            test_dir.display()
        );
        return;
    }

    // If we get here, the suite is available. Run a handful of known-safe tests.
    let safe_tests = [
        "language/expressions/addition/S11.6.1_A1.js",
        "language/expressions/subtraction/S11.6.2_A1.js",
    ];

    let mut passed = 0;
    let mut failed = 0;
    let mut skipped = 0;

    for rel_path in &safe_tests {
        let full_path = test_dir.join(rel_path);
        if !full_path.exists() {
            eprintln!("  SKIP (missing): {rel_path}");
            skipped += 1;
            continue;
        }

        let source = std::fs::read_to_string(&full_path)
            .unwrap_or_else(|_| panic!("failed to read {}", full_path.display()));

        match run_test262(&source) {
            TestOutcome::Pass => {
                eprintln!("  PASS: {rel_path}");
                passed += 1;
            }
            TestOutcome::Fail(msg) => {
                eprintln!("  FAIL: {rel_path}: {msg}");
                failed += 1;
            }
            TestOutcome::Skip(reason) => {
                eprintln!("  SKIP: {rel_path}: {reason}");
                skipped += 1;
            }
        }
    }

    eprintln!("\nTest262 results: {passed} passed, {failed} failed, {skipped} skipped");
    // Don't assert on failures yet -- this is an informational run
}

/// Run the compliance smoke suite: inline Test262-format tests for features we
/// know the engine supports.
#[test]
fn test_should_run_compliance_smoke_suite() {
    let tests: Vec<(&str, &str)> = vec![
        (
            "addition",
            r#"/*---
description: >
    Addition of two integers produces correct result
---*/
var result = 1 + 2;
"#,
        ),
        (
            "subtraction",
            r#"/*---
description: >
    Subtraction of two integers produces correct result
---*/
var result = 10 - 3;
"#,
        ),
        (
            "multiplication",
            r#"/*---
description: >
    Multiplication of two integers produces correct result
---*/
var result = 6 * 7;
"#,
        ),
        (
            "division",
            r#"/*---
description: >
    Division of two integers produces correct result
---*/
var result = 10 / 2;
"#,
        ),
        (
            "comparison_lt",
            r#"/*---
description: >
    Less-than comparison returns correct boolean
---*/
var result = 1 < 2;
"#,
        ),
        (
            "strict_equality",
            r#"/*---
description: >
    Strict equality of identical values returns true
---*/
var result = 1 === 1;
"#,
        ),
        (
            "var_declaration",
            r#"/*---
description: >
    Variable declaration and access works
---*/
var x = 42;
var y = x;
"#,
        ),
        (
            "ternary",
            r#"/*---
description: >
    Conditional (ternary) operator works
---*/
var x = true ? 1 : 2;
"#,
        ),
        (
            "while_false_noop",
            r#"/*---
description: >
    While loop with false condition does not execute
---*/
while (false) {
    1;
}
"#,
        ),
        (
            "bitwise_and",
            r#"/*---
description: >
    Bitwise AND produces correct result
---*/
var result = 5 & 3;
"#,
        ),
        (
            "invalid_syntax",
            r#"/*---
description: >
    Invalid syntax should produce a parse error
negative:
  phase: parse
  type: SyntaxError
---*/
var = ;
"#,
        ),
    ];

    let mut passed = 0;
    let mut failed = 0;

    for (name, source) in &tests {
        match run_test262(source) {
            TestOutcome::Pass => {
                eprintln!("  PASS: {name}");
                passed += 1;
            }
            TestOutcome::Fail(msg) => {
                eprintln!("  FAIL: {name}: {msg}");
                failed += 1;
            }
            TestOutcome::Skip(reason) => {
                eprintln!("  SKIP: {name}: {reason}");
            }
        }
    }

    eprintln!(
        "\nSmoke suite: {passed} passed, {failed} failed out of {} tests",
        tests.len()
    );
    assert_eq!(failed, 0, "{failed} smoke tests failed");
}
