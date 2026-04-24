//! Test262 conformance test runner for rjs.
//!
//! Discovers and executes ECMAScript Test262 tests against the rjs engine,
//! parsing YAML frontmatter for test metadata, prepending harness stubs,
//! and classifying results as pass, fail, or skip.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::bail;
use rjs_core::{JsContext, JsError, JsRuntime};
use rjs_parser::Parser;
use rjs_vm::Interpreter;

/// Maximum time to allow a single test to execute before declaring timeout.
///
/// Property-escape tests in particular build ~2 million-character strings
/// before exercising the regex multiple times, so the cap needs to allow
/// several seconds of legitimate work while still catching infinite loops.
const TEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Minimal Test262 harness defining `Test262Error`, `assert`, and helpers.
///
/// This provides a lightweight harness used as the base for every test.
/// Additional harness files from `includes:` metadata are appended on top.
const MINIMAL_HARNESS: &str = concat!(
    "function Test262Error(message) { this.message = message; }\n",
    "function $DONOTEVALUATE() { throw new Test262Error('$DONOTEVALUATE was reached'); }\n",
    "function assert(condition, message) { if (condition === true) { return; } if (message === \
     undefined) { message = 'Expected true but got ' + assert._toString(condition); } throw new \
     Test262Error(message); }\n",
    "assert._isSameValue = function(a, b) { if (a === b) { return a !== 0 || 1 / a === 1 / b; } \
     return a !== a && b !== b; };\n",
    "assert._toString = function(value) { try { return String(value); } catch(e) { return \
     Object.prototype.toString.call(value); } };\n",
    "assert.sameValue = function(actual, expected, message) { try { if \
     (assert._isSameValue(actual, expected)) { return; } } catch(error) { throw new \
     Test262Error((message || '') + ' (_isSameValue operation threw) ' + error); } if (message \
     === undefined) { message = ''; } else { message += ' '; } message += 'Expected SameValue(' + \
     assert._toString(actual) + ', ' + assert._toString(expected) + ') to be true'; throw new \
     Test262Error(message); };\n",
    "assert.notSameValue = function(actual, unexpected, message) { if \
     (!assert._isSameValue(actual, unexpected)) { return; } if (message === undefined) { message \
     = ''; } else { message += ' '; } message += 'Expected SameValue(' + assert._toString(actual) \
     + ', ' + assert._toString(unexpected) + ') to be false'; throw new Test262Error(message); \
     };\n",
    "assert.throws = function(expectedErrorConstructor, func, message) { if (typeof func !== \
     'function') { throw new Test262Error('assert.throws requires two arguments: the error \
     constructor and a function to run'); } if (message === undefined) { message = ''; } else { \
     message += ' '; } try { func(); } catch(thrown) { if (typeof thrown !== 'object' || thrown \
     === null) { message += 'Thrown value was not an object!'; throw new Test262Error(message); } \
     else if (thrown.constructor !== expectedErrorConstructor) { var expectedName = \
     expectedErrorConstructor.name; var actualName = thrown.constructor.name; if (expectedName \
     === actualName) { message += 'Expected a ' + expectedName + ' but got a different error \
     constructor with the same name'; } else { message += 'Expected a ' + expectedName + ' but \
     got a ' + actualName; } throw new Test262Error(message); } return; } message += 'Expected a \
     ' + expectedErrorConstructor.name + ' to be thrown but no exception was thrown at all'; \
     throw new Test262Error(message); };\n",
    "function $ERROR(message) { throw new Test262Error(message); }\n",
    "var $$test262_failed = undefined;\n",
    "function $DONE(err) { if (err !== undefined) { $$test262_failed = err; } }\n",
    "function asyncTest(f) { try { var p = f(); if (p && typeof p.then === 'function') { \
     p.then(function() { $DONE(); }, function(e) { $DONE(e || new Test262Error('async test \
     rejected')); }); } else { $DONE(); } } catch(e) { $DONE(e); } }\n",
    "function $assertSameValue(actual, expected, message) { if (actual !== actual && expected !== \
     expected) { return; } if (actual !== expected) { throw new Test262Error(message || \
     \"Expected SameValue\"); } }\n",
    "function $assertNotSameValue(actual, unexpected, message) { if (actual !== actual && \
     unexpected !== unexpected) { throw new Test262Error(message || \"Expected NotSameValue\"); } \
     if (actual === unexpected) { throw new Test262Error(message || \"Expected NotSameValue\"); } \
     }\n",
    "function $assertThrows(expectedErrorConstructor, func, message) { var threw = false; try { \
     func(); } catch(e) { threw = true; } if (!threw) { throw new Test262Error(message || \
     \"Expected a throw\"); } }\n",
    "function $assertCompareArray(actual, expected, message) { if (actual.length !== \
     expected.length) { throw new Test262Error(message || \"array lengths differ\"); } for (var i \
     = 0; i < actual.length; i++) { if (actual[i] !== expected[i]) { if (!(actual[i] !== \
     actual[i] && expected[i] !== expected[i])) { throw new Test262Error(message || \"array \
     element \" + i + \" differs\"); } } } }\n",
    "function $assertIsSameValue(a, b) { if (a === b) { return a !== 0 || 1 / a === 1 / b; } \
     return a !== a && b !== b; }\n",
    "assert.compareArray = function(actual, expected, message) { if (!actual || actual.length !== \
     expected.length) { throw new Test262Error((message ? message + ' ' : '') + 'array lengths \
     differ'); } for (var i = 0; i < actual.length; i++) { if (!assert._isSameValue(actual[i], \
     expected[i])) { throw new Test262Error((message ? message + ' ' : '') + 'array element ' + i \
     + ' differs'); } } };\n",
    "function verifyProperty(obj, name, desc, options) {\n",
    "  var nameStr = (typeof name === 'symbol') ? 'Symbol(' + (name.description || '') + ')' : \
     String(name);\n",
    "  var actual = Object.getOwnPropertyDescriptor(obj, name);\n",
    "  if (desc === undefined) {\n",
    "    if (actual !== undefined) { throw new Test262Error(\"property \" + nameStr + \" \
     should not exist\"); }\n",
    "    return true;\n",
    "  }\n",
    "  if (actual === undefined) { throw new Test262Error(\"property \" + nameStr + \" not \
     found\"); }\n",
    "  if ('value' in desc) { if (actual.value !== desc.value) { if (!(actual.value !== \
     actual.value && desc.value !== desc.value)) { throw new Test262Error(\"value mismatch for \" \
     + nameStr); } } }\n",
    "  if ('writable' in desc && actual.writable !== desc.writable) { throw new \
     Test262Error(\"writable mismatch for \" + nameStr); }\n",
    "  if ('enumerable' in desc && actual.enumerable !== desc.enumerable) { throw new \
     Test262Error(\"enumerable mismatch for \" + nameStr); }\n",
    "  if ('configurable' in desc && actual.configurable !== desc.configurable) { throw new \
     Test262Error(\"configurable mismatch for \" + nameStr); }\n",
    "  if ('get' in desc && actual.get !== desc.get) { throw new Test262Error(\"get mismatch for \
     \" + nameStr); }\n",
    "  if ('set' in desc && actual.set !== desc.set) { throw new Test262Error(\"set mismatch for \
     \" + nameStr); }\n",
    "  return true;\n",
    "}\n",
    "function verifyEqualTo(obj, name, value) { if (obj[name] !== value) { throw new \
     Test262Error(\"value mismatch for \" + String(name)); } }\n",
    "function verifyWritable(obj, name, verifyProp, value) { var d = \
     Object.getOwnPropertyDescriptor(obj, name); if (!verifyProp) { if (!d || !d.writable) { \
     throw new Test262Error(name + \" not writable\"); } } else { var old = obj[name]; var newVal \
     = value !== undefined ? value : (typeof old === 'number' ? old + 1 : 'x'); obj[name] = \
     newVal; if (obj[verifyProp || name] !== newVal) { throw new Test262Error(name + \" not \
     writable (setter)\"); } } }\n",
    "function verifyNotWritable(obj, name, verifyProp, value) { var d = \
     Object.getOwnPropertyDescriptor(obj, name); if (!verifyProp) { if (!d || d.writable) { throw \
     new Test262Error(name + \" is writable\"); } } else { var old = obj[name]; var newVal = \
     value !== undefined ? value : (typeof old === 'number' ? old + 1 : 'x'); obj[name] = newVal; \
     if (obj[verifyProp || name] === newVal) { throw new Test262Error(name + \" is writable \
     (setter)\"); } } }\n",
    "function verifyEnumerable(obj, name) { var d = Object.getOwnPropertyDescriptor(obj, name); \
     if (!d || !d.enumerable) { throw new Test262Error(name + \" not enumerable\"); } }\n",
    "function verifyNotEnumerable(obj, name) { var d = Object.getOwnPropertyDescriptor(obj, \
     name); if (!d || d.enumerable) { throw new Test262Error(name + \" is enumerable\"); } }\n",
    "function verifyConfigurable(obj, name) { var d = Object.getOwnPropertyDescriptor(obj, name); \
     if (!d || !d.configurable) { throw new Test262Error(name + \" not configurable\"); } }\n",
    "function verifyNotConfigurable(obj, name) { var d = Object.getOwnPropertyDescriptor(obj, \
     name); if (!d || d.configurable) { throw new Test262Error(name + \" is configurable\"); } }\n",
    "var verifyPrimordialProperty = verifyProperty;\n",
    "var typedArrayConstructors = [Float64Array, Float32Array, Int32Array, Int16Array, Int8Array, \
     Uint32Array, Uint16Array, Uint8Array, Uint8ClampedArray];\n",
    "var bigIntArrayConstructors = [BigInt64Array, BigUint64Array];\n",
    "var floatArrayConstructors = [Float64Array, Float32Array];\n",
    "var intArrayConstructors = [Int32Array, Int16Array, Int8Array, Uint32Array, Uint16Array, \
     Uint8Array, Uint8ClampedArray];\n",
    "var nonClampedIntArrayConstructors = [Int32Array, Int16Array, Int8Array, Uint32Array, \
     Uint16Array, Uint8Array];\n",
    "var allTypedArrayConstructors = [Float64Array, Float32Array, Int32Array, Int16Array, \
     Int8Array, Uint32Array, Uint16Array, Uint8Array, Uint8ClampedArray, BigInt64Array, \
     BigUint64Array];\n",
    "function testWithTypedArrayConstructors(f, ctors) {\nvar arr = ctors || \
     typedArrayConstructors;\nfor (var i = 0; i < arr.length; i++) {\nvar TA = arr[i];\nvar \
     factory = function(x) { return x; };\ntry { f(TA, factory); } catch(e) {\ne.message += ' \
     (Testing with ' + TA.name + '.)';\nthrow e;\n}\n}\n}\n",
    "function testWithBigIntTypedArrayConstructors(f, ctors) {\nvar arr = ctors || \
     bigIntArrayConstructors;\nfor (var i = 0; i < arr.length; i++) {\nvar TA = arr[i];\nvar \
     factory = function(x) { return x; };\ntry { f(TA, factory); } catch(e) {\ne.message += ' \
     (Testing with ' + TA.name + '.)';\nthrow e;\n}\n}\n}\n",
    "function testWithAllTypedArrayConstructors(f, ctors) {\nvar arr = ctors || \
     allTypedArrayConstructors;\nfor (var i = 0; i < arr.length; i++) {\nvar TA = arr[i];\nvar \
     factory = function(x) { return x; };\ntry { f(TA, factory); } catch(e) {\ne.message += ' \
     (Testing with ' + TA.name + '.)';\nthrow e;\n}\n}\n}\n",
    "function isFloatTypedArrayConstructor(arg) {\nreturn arg === Float64Array || arg === \
     Float32Array;\n}\n",
    "function floatTypedArrayConstructorPrecision(FA) {\nif (FA === Float32Array) return \
     'single';\nif (FA === Float64Array) return 'double';\nthrow new Error('not a float typed \
     array');\n}\n",
    "function compareArray(a, b) {\nif (a.length !== b.length) return false;\nfor (var i = 0; i < \
     a.length; i++) {\nif (a[i] !== b[i]) {\nif (!(a[i] !== a[i] && b[i] !== b[i])) return \
     false;\n}\n}\nreturn true;\n}\n",
    "function testTypedArrayConversions(byteConversionValues, fn2) \
     {\ntestWithTypedArrayConstructors(function(TA) {\nvar name = TA.name;\nif (name.length > 5) \
     name = name.substring(0, name.length - 5);\nvar values = byteConversionValues.values;\nvar \
     expected = byteConversionValues.expected;\nfor (var j = 0; j < values.length; j++) {\nvar \
     exp = expected[name] ? expected[name][j] : 0;\nvar initial = (exp === 0) ? 1 : 0;\nfn2(TA, \
     values[j], exp, initial);\n}\n});\n}\n",
);

/// Build a harness preamble for a test by loading real test262 harness files
/// specified in the test's `includes:` metadata.
///
/// Starts with `MINIMAL_HARNESS` as the base, then loads additional harness
/// files the test requests. Files whose functionality is already covered by
/// the minimal harness are skipped to avoid redefinition conflicts.
fn build_harness(includes: &[String], cache: &HashMap<String, String>) -> String {
    /// Harness files whose functionality is already provided by `MINIMAL_HARNESS`.
    const COVERED_BY_MINIMAL: &[&str] = &[
        "sta.js",
        "assert.js",
        "propertyHelper.js",
        "compareArray.js",
        "testTypedArray.js",
    ];

    let mut harness = String::with_capacity(8192);
    harness.push_str(MINIMAL_HARNESS);

    for include in includes {
        if COVERED_BY_MINIMAL.contains(&include.as_str()) {
            continue;
        }
        if let Some(content) = cache.get(include.as_str()) {
            harness.push_str(content);
            harness.push('\n');
        }
    }

    harness
}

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
    "dynamic-import",
    "import.meta",
    "regexp-v-flag",
    "regexp-modifiers",
    "tail-call-optimization",
    "SharedArrayBuffer",
    "top-level-await",
    "decorators",
    "explicit-resource-management",
    "Temporal",
    "cross-realm",
    "joint-iteration",
];

/// Flags that cause a test to be skipped.
///
/// Note: `generated`, `onlyStrict`, `noStrict`, and `raw` are metadata flags,
/// not runtime features, so they are NOT included here.
const UNSUPPORTED_FLAGS: &[&str] = &["module", "CanBlockIsFalse", "CanBlockIsTrue"];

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

    // $DONOTEVALUATE is used in negative/parse tests; handled separately.
    // But skip resolution-phase negative tests.
    if meta
        .negative
        .as_ref()
        .is_some_and(|n| n.phase == NegativePhase::Resolution)
    {
        return Some("negative resolution test".into());
    }

    // Skip tests that use the $262 test harness API (createRealm,
    // detachArrayBuffer, etc.) which we do not implement.
    if source.contains("$262") {
        return Some("uses $262 harness API".into());
    }

    // Skip tests whose harness includes use $262 (e.g. detachArrayBuffer.js).
    for inc in &meta.includes {
        if inc == "detachArrayBuffer.js" || inc == "atomicsHelper.js" {
            return Some(format!("include {inc} requires $262"));
        }
    }

    None
}

/// Run a single Test262 test file and return the result.
#[allow(clippy::disallowed_methods)] // Sync file I/O is intentional; this is a CLI tool.
fn run_test(
    test_base: &Path,
    rel_path: &str,
    harness_cache: &HashMap<String, String>,
) -> TestResult {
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
        return run_negative_parse_test(&source, &meta);
    }

    // Build harness preamble from real test262 harness files.
    let harness = build_harness(&meta.includes, harness_cache);

    // Positive test (or negative runtime test): parse and execute with timeout.
    run_with_timeout(source, meta, harness)
}

/// Execute a test in a forked child process with a timeout guard.
///
/// Uses `fork()` + `waitpid()` so that timed-out tests (infinite loops)
/// are killed with SIGKILL — the OS reclaims all memory and CPU immediately.
/// No zombie threads, no memory leaks, no CPU accumulation.
fn run_with_timeout(source: String, meta: TestMetadata, harness: String) -> TestResult {
    // SAFETY: fork() is safe here because we are single-threaded at this point
    // (no other threads running). The child process runs the test and exits.
    let pid = unsafe { libc::fork() };

    if pid < 0 {
        return TestResult::Fail("fork() failed".into());
    }

    if pid == 0 {
        // === Child process ===
        // Run the test and exit with a status code encoding the result.
        // Exit code 0 = pass, 1 = fail, 2 = skip
        let result = run_positive_test(&source, &meta, &harness);
        let code = match &result {
            TestResult::Pass => 0,
            TestResult::Fail(msg) => {
                if std::env::var("RJS_DEBUG_FAIL").is_ok() {
                    eprintln!("CHILD_FAIL: {msg}");
                }
                1
            }
            TestResult::Skip(_) => 2,
        };
        unsafe { libc::_exit(code) };
    }

    // === Parent process ===
    // Poll waitpid with WNOHANG in a loop, checking timeout.
    let start = Instant::now();
    loop {
        let mut status: libc::c_int = 0;
        let ret = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };

        if ret > 0 {
            // Child exited.
            if libc::WIFEXITED(status) {
                let code = libc::WEXITSTATUS(status);
                return match code {
                    0 => TestResult::Pass,
                    2 => TestResult::Skip("child skipped".into()),
                    _ => TestResult::Fail(
                        "unexpected exception thrown (test assertion failed)".into(),
                    ),
                };
            }
            // Child killed by signal.
            return TestResult::Fail("child killed by signal".into());
        }

        if start.elapsed() > TEST_TIMEOUT {
            // Timeout — kill the child process. SIGKILL cannot be caught.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
            // Reap the zombie.
            unsafe {
                libc::waitpid(pid, std::ptr::null_mut(), 0);
            }
            return TestResult::Fail("timeout (possible infinite loop)".into());
        }

        // Sleep briefly before polling again (1ms).
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// For negative parse tests, verify that our parser rejects the source.
fn run_negative_parse_test(source: &str, meta: &TestMetadata) -> TestResult {
    // For onlyStrict tests, prepend "use strict"; so the parser is in strict mode.
    let is_strict = meta.flags.iter().any(|f| f == "onlyStrict");
    let combined = if is_strict {
        format!("\"use strict\";\n{source}")
    } else {
        source.to_owned()
    };
    let bytes = combined.as_bytes();
    match Parser::new(bytes) {
        Err(_) => TestResult::Pass,
        Ok(mut parser) => match parser.parse_script() {
            Err(_) => TestResult::Pass,
            Ok(_) => TestResult::Fail("expected parse error but parsing succeeded".into()),
        },
    }
}

/// Run a positive test: prepend harness, parse, execute, expect no error.
///
/// If the test has the `onlyStrict` flag, `"use strict";` is prepended
/// before the test source (but after the harness).
fn run_positive_test(source: &str, meta: &TestMetadata, harness: &str) -> TestResult {
    // For negative runtime tests, the test should throw at runtime.
    let expect_runtime_error = meta
        .negative
        .as_ref()
        .is_some_and(|n| n.phase == NegativePhase::Runtime);

    let is_strict = meta.flags.iter().any(|f| f == "onlyStrict");
    let combined = if is_strict {
        format!("\"use strict\";\n{harness}{source}")
    } else {
        format!("{harness}{source}")
    };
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
                let exc_info = ctx.get_exception().map_or_else(
                    || "no exception value".to_string(),
                    extract_exception_message,
                );
                TestResult::Fail(format!("unexpected exception thrown [{exc_info}]"))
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

/// Extract a human-readable message from a JS exception value.
fn extract_exception_message(v: rjs_core::JsValue) -> String {
    if v.is_object()
        && let Some(ptr) = v.as_ptr()
    {
        let obj: &rjs_core::JsObject = unsafe { &*ptr.cast::<rjs_core::JsObject>() };
        if let Some(msg) = obj.get_property_by_name("message")
            && msg.is_string()
            && let Some(s) = msg.as_ptr()
        {
            let js_str: &rjs_core::JsString = unsafe { &*s.cast::<rjs_core::JsString>() };
            return js_str.to_rust_string();
        }
    }
    format!("{v:?}")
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
        "language/statements/for-of",
        "language/statements/for-in",
        "language/expressions/generators",
        "language/statements/generators",
        "built-ins/GeneratorFunction",
        "built-ins/GeneratorPrototype",
        "built-ins/Promise",
        "built-ins/Map",
        "built-ins/Set",
        "built-ins/ArrayBuffer",
        "built-ins/DataView",
        "built-ins/TypedArray",
        "built-ins/TypedArrayConstructors",
        "language/statements/class",
        "language/expressions/class",
        "built-ins/Date",
        "built-ins/JSON",
        "language/destructuring",
        "language/expressions/assignment/destructuring",
        // Additional language categories
        "language/arguments-object",
        "language/asi",
        "language/block-scope",
        "language/comments",
        "language/computed-property-names",
        "language/directive-prologue",
        "language/function-code",
        "language/future-reserved-words",
        "language/global-code",
        "language/identifier-resolution",
        "language/identifiers",
        "language/keywords",
        "language/line-terminators",
        "language/punctuators",
        "language/reserved-words",
        "language/rest-parameters",
        "language/source-text",
        "language/statementList",
        "language/types",
        "language/white-space",
        "language/expressions/arrow-function",
        "language/expressions/async-arrow-function",
        "language/expressions/async-function",
        "language/expressions/async-generator",
        "language/expressions/await",
        "language/statements/async-function",
        "language/statements/async-generator",
        "language/statements/class/async-method",
        "language/statements/class/async-method-static",
        "language/statements/class/async-gen-method",
        "language/statements/class/async-gen-method-static",
        "built-ins/AsyncFunction",
        "built-ins/AsyncGeneratorFunction",
        "built-ins/AsyncGeneratorPrototype",
        "language/expressions/call",
        "language/expressions/concatenation",
        "language/expressions/member-expression",
        "language/expressions/new",
        "language/expressions/new.target",
        "language/expressions/optional-chaining",
        "language/expressions/property-accessors",
        "language/expressions/relational",
        "language/expressions/spread",
        "language/expressions/super",
        "language/expressions/tagged-template",
        "language/expressions/template-literal",
        "language/expressions/this",
        "language/expressions/yield",
        "language/expressions/logical-assignment",
        "language/expressions/assignmenttargettype",
        // Additional built-in categories
        "built-ins/AggregateError",
        "built-ins/Array",
        "built-ins/Boolean",
        "built-ins/Error",
        "built-ins/Function",
        "built-ins/global",
        "built-ins/Infinity",
        "built-ins/isFinite",
        "built-ins/isNaN",
        "built-ins/Math",
        "built-ins/NaN",
        "built-ins/NativeErrors",
        "built-ins/Number",
        "built-ins/Object",
        "built-ins/parseFloat",
        "built-ins/parseInt",
        "built-ins/String",
        "built-ins/Symbol",
        "built-ins/BigInt",
        "built-ins/MapIteratorPrototype",
        "built-ins/SetIteratorPrototype",
        "built-ins/ArrayIteratorPrototype",
        "built-ins/StringIteratorPrototype",
        "built-ins/Iterator",
        "built-ins/ThrowTypeError",
        "built-ins/undefined",
        "built-ins/RegExp",
        "built-ins/WeakMap",
        "built-ins/WeakSet",
        "built-ins/WeakRef",
        "built-ins/FinalizationRegistry",
        "built-ins/Reflect",
        "built-ins/Proxy",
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
// Harness file cache
// ---------------------------------------------------------------------------

/// Load all `.js` files from the test262 harness directory into a map keyed
/// by filename. This avoids re-reading harness files for every test.
#[allow(clippy::disallowed_methods)] // Sync file I/O is intentional; this is a CLI tool.
fn load_harness_cache(test_base: &Path) -> anyhow::Result<HashMap<String, String>> {
    let harness_dir = test_base.join("harness");
    let mut cache = HashMap::new();

    let entries = std::fs::read_dir(&harness_dir)?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("js")
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
            && let Ok(content) = std::fs::read_to_string(&path)
        {
            cache.insert(name.to_string(), content);
        }
    }

    Ok(cache)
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

    // Pre-load all harness files from vendors/test262/harness/ into a cache.
    let harness_cache = load_harness_cache(&test_base)?;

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

        let result = run_test(&test_base, rel, &harness_cache);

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
