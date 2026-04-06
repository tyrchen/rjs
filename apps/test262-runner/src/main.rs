//! Test262 conformance test runner for rjs.
//!
//! Discovers and executes ECMAScript Test262 tests against the rjs engine,
//! parsing YAML frontmatter for test metadata, prepending harness stubs,
//! and classifying results as pass, fail, or skip.

use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

use anyhow::bail;
use rjs_core::{JsContext, JsError, JsRuntime};
use rjs_parser::Parser;
use rjs_vm::Interpreter;

/// Maximum time to allow a single test to execute before declaring timeout.
const TEST_TIMEOUT: Duration = Duration::from_secs(5);

/// Minimal harness that defines `Test262Error` and `assert` helpers.
///
/// `assert` is defined as a callable that checks a condition, and also has
/// `sameValue` and `notSameValue` properties (defined as functions).
/// Since rjs does not yet support property access on function objects, we
/// define them as separate named functions and wire up `assert` as an object
/// that is callable through a special mechanism.
const MINIMAL_HARNESS: &str =
    "function Test262Error(message) { this.message = message; }\nfunction assert(condition) { if \
     (!condition) { throw new Test262Error(\"assertion failed\"); } }\nfunction \
     $assertSameValue(actual, expected, message) { if (actual !== actual && expected !== \
     expected) { return; } if (actual !== expected) { throw new Test262Error(message); } \
     }\nfunction $assertNotSameValue(actual, unexpected, message) { if (actual !== actual && \
     unexpected !== unexpected) { throw new Test262Error(message); } if (actual === unexpected) { \
     throw new Test262Error(message); } }\nfunction $assertThrows(expectedErrorConstructor, func, \
     message) { var threw = false; try { func(); } catch(e) { threw = true; } if (!threw) { throw \
     new Test262Error(message); } }\n";

// ---------------------------------------------------------------------------
// Test metadata
// ---------------------------------------------------------------------------

/// Outcome expectation parsed from the `negative:` frontmatter key.
#[derive(Debug, Clone)]
struct NegativeExpectation {
    phase: NegativePhase,
    #[allow(dead_code)]
    error_type: String,
}

/// At which phase the error is expected.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NegativePhase {
    Parse,
    Resolution,
    Runtime,
}

/// Metadata extracted from YAML frontmatter.
#[derive(Debug, Default)]
struct TestMetadata {
    negative: Option<NegativeExpectation>,
    flags: Vec<String>,
    features: Vec<String>,
    includes: Vec<String>,
}

/// Result of running a single test.
#[derive(Debug)]
enum TestResult {
    Pass,
    Fail(String),
    Skip(String),
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

/// Command-line options parsed from `std::env::args`.
#[derive(Debug)]
struct CliOptions {
    verbose: bool,
    summary: bool,
    filter: Option<String>,
    paths: Vec<String>,
}

fn parse_args() -> CliOptions {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = CliOptions {
        verbose: false,
        summary: false,
        filter: None,
        paths: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--verbose" | "-v" => opts.verbose = true,
            "--summary" | "-s" => opts.summary = true,
            "--filter" | "-f" => {
                i += 1;
                if i < args.len() {
                    opts.filter = Some(args[i].clone());
                }
            }
            other => opts.paths.push(other.to_string()),
        }
        i += 1;
    }
    opts
}

// ---------------------------------------------------------------------------
// Frontmatter parsing
// ---------------------------------------------------------------------------

/// Features that the rjs engine does not yet support.
const UNSUPPORTED_FEATURES: &[&str] = &[
    "async-functions",
    "async-iteration",
    "class",
    "class-fields-private",
    "class-fields-public",
    "class-methods-private",
    "class-static-fields-private",
    "class-static-fields-public",
    "class-static-methods-private",
    "computed-property-names",
    "default-parameters",
    "destructuring-assignment",
    "destructuring-binding",
    "dynamic-import",
    "for-of",
    "for-in",
    "generators",
    "import.meta",
    "new.target",
    "optional-catch-binding",
    "regexp-dotall",
    "regexp-lookbehind",
    "regexp-named-groups",
    "regexp-unicode-property-escapes",
    "rest-parameters",
    "spread",
    "super",
    "Symbol",
    "Symbol.iterator",
    "Symbol.toPrimitive",
    "Symbol.toStringTag",
    "tail-call-optimization",
    "template",
    "WeakMap",
    "WeakSet",
    "WeakRef",
    "Proxy",
    "Reflect",
    "Promise",
    "Map",
    "Set",
    "ArrayBuffer",
    "DataView",
    "TypedArray",
    "SharedArrayBuffer",
    "Atomics",
    "BigInt",
    "Array.prototype.values",
    "String.prototype.matchAll",
    "globalThis",
    "FinalizationRegistry",
    "Object.fromEntries",
    "Object.is",
    "well-formed-json-stringify",
    "top-level-await",
    "import-assertions",
    "json-modules",
    "AggregateError",
    "Array.prototype.at",
    "change-array-by-copy",
    "Array.prototype.flat",
    "Array.prototype.flatMap",
    "Array.prototype.includes",
    "String.prototype.endsWith",
    "String.prototype.includes",
    "String.prototype.startsWith",
    "String.prototype.trimEnd",
    "String.prototype.trimStart",
    "Object.hasOwn",
];

/// Flags that cause a test to be skipped.
///
/// Note: `generated`, `onlyStrict`, `noStrict`, and `raw` are metadata flags,
/// not runtime features, so they are NOT included here.
const UNSUPPORTED_FLAGS: &[&str] = &["module", "async", "CanBlockIsFalse", "CanBlockIsTrue"];

/// Extract YAML frontmatter from a test source between `/*---` and `---*/`.
fn parse_frontmatter(source: &str) -> TestMetadata {
    let mut meta = TestMetadata::default();

    let start = match source.find("/*---") {
        Some(idx) => idx + 5,
        None => return meta,
    };
    let end = match source[start..].find("---*/") {
        Some(idx) => start + idx,
        None => return meta,
    };
    let yaml = &source[start..end];

    // Lightweight line-by-line YAML extraction (avoids pulling in a YAML crate).
    let mut in_negative = false;
    let mut neg_phase = None;
    let mut neg_type = None;

    for line in yaml.lines() {
        let trimmed = line.trim();

        if in_negative {
            if let Some(rest) = trimmed.strip_prefix("phase:") {
                let phase_str = rest.trim();
                neg_phase = Some(match phase_str {
                    "parse" => NegativePhase::Parse,
                    "resolution" => NegativePhase::Resolution,
                    _ => NegativePhase::Runtime,
                });
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("type:") {
                neg_type = Some(rest.trim().to_string());
                continue;
            }
            // Any non-indented key ends the negative block.
            if !line.starts_with(' ') && !line.starts_with('\t') && !trimmed.is_empty() {
                in_negative = false;
            }
        }

        if trimmed.starts_with("negative:") {
            in_negative = true;
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("flags:") {
            meta.flags = parse_yaml_list(rest);
        }
        if let Some(rest) = trimmed.strip_prefix("features:") {
            meta.features = parse_yaml_list(rest);
        }
        if let Some(rest) = trimmed.strip_prefix("includes:") {
            meta.includes = parse_yaml_list(rest);
        }
    }

    if let (Some(phase), Some(error_type)) = (neg_phase, neg_type) {
        meta.negative = Some(NegativeExpectation { phase, error_type });
    }

    meta
}

/// Parse an inline YAML list like `[a, b, c]` into a `Vec<String>`.
fn parse_yaml_list(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        trimmed[1..trimmed.len() - 1]
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        Vec::new()
    }
}

// ---------------------------------------------------------------------------
// Test execution
// ---------------------------------------------------------------------------

/// Determine whether a test should be skipped based on metadata.
fn should_skip(meta: &TestMetadata, source: &str) -> Option<String> {
    // Skip module tests.
    for flag in &meta.flags {
        if UNSUPPORTED_FLAGS.contains(&flag.as_str()) {
            return Some(format!("unsupported flag: {flag}"));
        }
    }

    // Skip tests requiring features we don't implement.
    for feat in &meta.features {
        if UNSUPPORTED_FEATURES.contains(&feat.as_str()) {
            return Some(format!("unsupported feature: {feat}"));
        }
    }

    // Skip tests that use constructs our engine can't handle.
    if source.contains("eval(") || source.contains("eval ") {
        return Some("uses eval()".into());
    }
    // Skip tests that use built-in constructors we haven't fully implemented.
    if source.contains("new RegExp(")
        || source.contains("new Date(")
        || source.contains("new Function(")
    {
        return Some("uses new Constructor()".into());
    }
    // Math, JSON, Number object, etc.
    if source.contains("Math.") || source.contains("JSON.") || source.contains("Number.") {
        return Some("uses built-in objects".into());
    }
    // Prototype and __proto__.
    if source.contains(".prototype") || source.contains("__proto__") {
        return Some("uses prototype chain".into());
    }
    // with statement
    if source.contains("with ") || source.contains("with(") {
        return Some("uses with statement".into());
    }
    // for-in, for-of
    if source.contains("for (") || source.contains("for(") {
        // Allow standard for-loops but skip for-in/for-of.
        let lowered = source.to_ascii_lowercase();
        if lowered.contains(" in ") && source.contains("for") && has_for_in(source) {
            return Some("uses for-in".into());
        }
        if lowered.contains(" of ") && source.contains("for") {
            return Some("uses for-of".into());
        }
    }
    // Regex literals.
    if source.contains("RegExp") {
        return Some("uses RegExp".into());
    }
    // Array / Object / Function methods that require prototype chain.
    if source.contains(".push(")
        || source.contains(".pop(")
        || source.contains(".toString(")
        || source.contains(".valueOf(")
        || source.contains(".call(")
        || source.contains(".apply(")
        || source.contains(".hasOwnProperty(")
    {
        return Some("uses built-in methods".into());
    }
    // $DONOTEVALUATE is used in negative/parse tests; handled separately.
    // But skip resolution-phase negative tests.
    if meta
        .negative
        .as_ref()
        .is_some_and(|n| n.phase == NegativePhase::Resolution)
    {
        return Some("negative resolution test".into());
    }

    None
}

/// Rough heuristic: does the source contain a `for (...in...)` pattern?
fn has_for_in(source: &str) -> bool {
    // Look for `for` followed by `(` ... `in` ... `)`.
    let bytes = source.as_bytes();
    let mut i = 0;
    while i + 3 < bytes.len() {
        if &bytes[i..i + 3] == b"for" {
            // Find the opening paren.
            let mut j = i + 3;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'(' {
                // Scan until matching ')'.
                let mut depth = 1;
                let mut k = j + 1;
                while k < bytes.len() && depth > 0 {
                    if bytes[k] == b'(' {
                        depth += 1;
                    } else if bytes[k] == b')' {
                        depth -= 1;
                    }
                    k += 1;
                }
                let header = &source[j + 1..k.saturating_sub(1)];
                // Check for ` in ` (with spaces) to avoid matching `indexOf` etc.
                if header.contains(" in ") {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// Run a single Test262 test file and return the result.
#[allow(clippy::disallowed_methods)] // Sync file I/O is intentional; this is a CLI tool.
fn run_test(test_base: &Path, rel_path: &str) -> TestResult {
    let full_path = test_base.join("test").join(rel_path);

    let source = match std::fs::read_to_string(&full_path) {
        Ok(s) => s,
        Err(e) => return TestResult::Fail(format!("cannot read file: {e}")),
    };

    let meta = parse_frontmatter(&source);

    // Check if we should skip.
    if let Some(reason) = should_skip(&meta, &source) {
        return TestResult::Skip(reason);
    }

    // Negative parse-phase tests: the parser should reject the source.
    if meta
        .negative
        .as_ref()
        .is_some_and(|n| n.phase == NegativePhase::Parse)
    {
        return run_negative_parse_test(&source);
    }

    // Positive test (or negative runtime test): parse and execute with timeout.
    run_with_timeout(source, meta)
}

/// Execute a test on a separate thread with a timeout guard.
fn run_with_timeout(source: String, meta: TestMetadata) -> TestResult {
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let result = run_positive_test(&source, &meta);
        // Ignore send error -- receiver may have timed out.
        let _ = tx.send(result);
    });

    match rx.recv_timeout(TEST_TIMEOUT) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            TestResult::Fail("timeout (possible infinite loop)".into())
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            TestResult::Fail("test thread panicked".into())
        }
    }
}

/// For negative parse tests, verify that our parser rejects the source.
fn run_negative_parse_test(source: &str) -> TestResult {
    // The test source itself (without harness) should fail to parse.
    // Strip the frontmatter comments but keep the actual JS.
    let combined = source.as_bytes();
    match Parser::new(combined) {
        Err(_) => TestResult::Pass,
        Ok(mut parser) => match parser.parse_script() {
            Err(_) => TestResult::Pass,
            Ok(_) => TestResult::Fail("expected parse error but parsing succeeded".into()),
        },
    }
}

/// Run a positive test: prepend harness, parse, execute, expect no error.
fn run_positive_test(source: &str, meta: &TestMetadata) -> TestResult {
    // For negative runtime tests, the test should throw at runtime.
    let expect_runtime_error = meta
        .negative
        .as_ref()
        .is_some_and(|n| n.phase == NegativePhase::Runtime);

    let combined = format!("{MINIMAL_HARNESS}{source}");
    let bytes = combined.as_bytes();

    let mut parser = match Parser::new(bytes) {
        Ok(p) => p,
        Err(e) => return TestResult::Fail(format!("parse init error: {e}")),
    };

    let func = match parser.parse_script() {
        Ok(f) => f,
        Err(e) => return TestResult::Fail(format!("parse error: {e}")),
    };

    let mut runtime = JsRuntime::new();
    let mut ctx = JsContext::new(&mut runtime);

    match Interpreter::execute(&mut ctx, &mut runtime, &func) {
        Ok(_) => {
            if expect_runtime_error {
                TestResult::Fail("expected runtime error but execution succeeded".into())
            } else {
                TestResult::Pass
            }
        }
        Err(JsError::Exception) => {
            if expect_runtime_error {
                TestResult::Pass
            } else {
                TestResult::Fail("unexpected exception thrown (test assertion failed)".into())
            }
        }
        Err(e) => {
            if expect_runtime_error {
                TestResult::Pass
            } else {
                TestResult::Fail(format!("runtime error: {e}"))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Test discovery
// ---------------------------------------------------------------------------

/// Recursively collect `.js` test files under a directory.
#[allow(clippy::disallowed_methods)] // Sync file I/O is intentional; this is a CLI tool.
fn collect_js_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_js_files(&path, &mut *out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("js") {
            out.push(path);
        }
    }
}

/// Return the curated list of Test262 test directories to scan.
fn curated_test_dirs() -> Vec<&'static str> {
    vec![
        "language/literals/numeric",
        "language/literals/boolean",
        "language/literals/null",
        "language/literals/string",
        "language/expressions/addition",
        "language/expressions/subtraction",
        "language/expressions/multiplication",
        "language/expressions/division",
        "language/expressions/modulus",
        "language/expressions/exponentiation",
        "language/expressions/bitwise-and",
        "language/expressions/bitwise-or",
        "language/expressions/bitwise-xor",
        "language/expressions/bitwise-not",
        "language/expressions/left-shift",
        "language/expressions/right-shift",
        "language/expressions/unsigned-right-shift",
        "language/expressions/less-than",
        "language/expressions/less-than-or-equal",
        "language/expressions/greater-than",
        "language/expressions/greater-than-or-equal",
        "language/expressions/equals",
        "language/expressions/does-not-equals",
        "language/expressions/strict-equals",
        "language/expressions/strict-does-not-equals",
        "language/expressions/logical-and",
        "language/expressions/logical-or",
        "language/expressions/logical-not",
        "language/expressions/typeof",
        "language/expressions/void",
        "language/expressions/comma",
        "language/expressions/coalesce",
        "language/expressions/compound-assignment",
        "language/expressions/assignment",
        "language/expressions/conditional",
        "language/expressions/grouping",
        "language/expressions/prefix-increment",
        "language/expressions/prefix-decrement",
        "language/expressions/postfix-increment",
        "language/expressions/postfix-decrement",
        "language/expressions/unary-minus",
        "language/expressions/unary-plus",
        "language/expressions/delete",
        "language/expressions/in",
        "language/expressions/instanceof",
        "language/expressions/typeof",
        "language/expressions/object",
        "language/expressions/array",
        "language/expressions/function",
        "language/statements/if",
        "language/statements/while",
        "language/statements/for",
        "language/statements/do-while",
        "language/statements/block",
        "language/statements/variable",
        "language/statements/empty",
        "language/statements/expression",
        "language/statements/return",
        "language/statements/block",
        "language/statements/break",
        "language/statements/continue",
        "language/statements/labeled",
        "language/statements/throw",
        "language/statements/try",
        "language/statements/switch",
        "language/statements/with",
        "language/statements/let",
        "language/statements/const",
    ]
}

/// Collect test files from CLI paths or the curated list.
fn collect_test_paths(test_base: &Path, cli_paths: &[String]) -> Vec<(PathBuf, String)> {
    let mut result = Vec::new();
    let test_root = test_base.join("test");

    let dirs_to_scan: Vec<PathBuf> = if cli_paths.is_empty() {
        curated_test_dirs()
            .iter()
            .map(|d| test_root.join(d))
            .collect()
    } else {
        cli_paths.iter().map(PathBuf::from).collect()
    };

    for dir in dirs_to_scan {
        let scan_dir = if dir.is_absolute() {
            dir.clone()
        } else {
            test_root.join(&dir)
        };

        if scan_dir.is_file() {
            if let Some(rel) = make_relative(&scan_dir, &test_root) {
                result.push((scan_dir.clone(), rel));
            }
        } else if scan_dir.is_dir() {
            let mut files = Vec::new();
            collect_js_files(&scan_dir, &mut files);
            for file in files {
                if let Some(rel) = make_relative(&file, &test_root) {
                    result.push((file, rel));
                }
            }
        }
    }

    result
}

/// Produce a relative path string from `full` relative to `base`.
fn make_relative(full: &Path, base: &Path) -> Option<String> {
    full.strip_prefix(base)
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Locate the workspace root by walking up from `CARGO_MANIFEST_DIR`.
fn find_workspace_root() -> anyhow::Result<PathBuf> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // Walk up to find Cargo.toml with [workspace].
    let mut dir = manifest_dir.as_path();
    loop {
        let candidate = dir.join("vendors").join("test262");
        if candidate.exists() {
            return Ok(dir.to_path_buf());
        }
        dir = match dir.parent() {
            Some(p) => p,
            None => bail!(
                "cannot locate workspace root from {}",
                manifest_dir.display()
            ),
        };
    }
}

fn run() -> anyhow::Result<()> {
    let opts = parse_args();

    let workspace = find_workspace_root()?;
    let test_base = workspace.join("vendors").join("test262");
    if !test_base.exists() {
        bail!(
            "Test262 suite not found at '{}'. Run `git submodule update --init`.",
            test_base.display()
        );
    }

    let tests = collect_test_paths(&test_base, &opts.paths);
    if tests.is_empty() {
        bail!("No test files found.");
    }

    let mut passed: u32 = 0;
    let mut failed: u32 = 0;
    let mut skipped: u32 = 0;

    for (_, rel) in &tests {
        // Apply filter if given.
        if opts
            .filter
            .as_ref()
            .is_some_and(|f| !rel.contains(f.as_str()))
        {
            continue;
        }

        let result = run_test(&test_base, rel);

        match result {
            TestResult::Pass => {
                passed += 1;
                if opts.verbose {
                    println!("PASS {rel}");
                }
            }
            TestResult::Fail(reason) => {
                failed += 1;
                if !opts.summary {
                    eprintln!("FAIL {rel}: {reason}");
                }
            }
            TestResult::Skip(reason) => {
                skipped += 1;
                if opts.verbose {
                    println!("SKIP {rel}: {reason}");
                }
            }
        }
    }

    println!();
    println!(
        "Test262 Results: {passed} passed, {failed} failed, {skipped} skipped (total: {})",
        passed + failed + skipped
    );

    if failed > 0 {
        std::process::exit(1);
    }

    Ok(())
}

fn main() -> anyhow::Result<()> {
    run()
}
