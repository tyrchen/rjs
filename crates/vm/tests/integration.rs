//! End-to-end integration tests: parse JavaScript source and execute it.
//!
//! These tests exercise the full pipeline from source text through the parser
//! and interpreter, validating that supported JavaScript constructs produce
//! the expected runtime values.

use rjs_core::{JsContext, JsRuntime, JsString, JsValue};
use rjs_parser::Parser;
use rjs_vm::Interpreter;

/// Parse and execute a JavaScript source string, returning the result.
fn eval(source: &str) -> JsValue {
    let mut runtime = JsRuntime::new();
    let mut ctx = JsContext::new(&mut runtime);
    let mut parser = Parser::new(source.as_bytes()).expect("parser init failed");
    let func = parser.parse_script().expect("parse failed");
    Interpreter::execute(&mut ctx, &mut runtime, &func).expect("execution failed")
}

/// Assert the evaluated expression produces the given integer value.
fn assert_val_int(source: &str, expected: i32) {
    let result = eval(source);
    assert_eq!(
        result.as_int(),
        Some(expected),
        "source: `{source}` -- expected Int({expected}), got {result:?}"
    );
}

/// Assert the evaluated expression produces the given boolean value.
fn assert_val_bool(source: &str, expected: bool) {
    let result = eval(source);
    let expected_val = if expected {
        JsValue::TRUE
    } else {
        JsValue::FALSE
    };
    assert_eq!(
        result, expected_val,
        "source: `{source}` -- expected Bool({expected}), got {result:?}"
    );
}

/// Assert the evaluated expression produces a string value matching the expected text.
fn assert_str(source: &str, expected: &str) {
    let result = eval(source);
    assert!(
        result.is_string(),
        "source: `{source}` -- expected string, got {result:?}"
    );
    let ptr = result.as_ptr().expect("string should have a pointer");
    let js_str: &JsString = unsafe { &*ptr.cast::<JsString>() };
    assert_eq!(
        js_str.to_rust_string(),
        expected,
        "source: `{source}` -- string mismatch"
    );
}

// ---------------------------------------------------------------------------
// QuickJS-style test_op1 arithmetic tests
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_quickjs_test_op1() {
    assert_val_int("1 + 2;", 3);
    assert_val_int("1 - 2;", -1);
    assert_val_int("2 * 3;", 6);
    assert_val_int("4 % 3;", 1);
    assert_val_int("4 << 2;", 16);
    assert_val_int("1 << 0;", 1);
    assert_val_int("-4 >> 1;", -2);
    assert_val_int("1 & 1;", 1);
    assert_val_int("0 | 1;", 1);
    assert_val_int("1 ^ 1;", 0);
    assert_val_int("~1;", -2);
    assert_val_bool("!1;", false);
}

#[test]
fn test_should_run_division_and_pow() {
    let result = eval("4 / 2;");
    assert_eq!(result.to_f64(), Some(2.0), "4 / 2 should be 2.0 (or Int 2)");

    let result = eval("2 ** 8;");
    assert_eq!(
        result.to_f64(),
        Some(256.0),
        "2 ** 8 should be 256.0 (or Int 256)"
    );
}

// ---------------------------------------------------------------------------
// Variable reassignment
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_variable_reassignment() {
    assert_val_int("var r; r = 1 + 2; r;", 3);
    assert_val_int("var a = 5; a = a + 1; a;", 6);
    assert_val_int("var x = 10; var y = x * 2; y;", 20);
}

// ---------------------------------------------------------------------------
// Function declarations and calls
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_function_calls() {
    assert_val_int("function add(a, b) { return a + b; } add(3, 4);", 7);
    assert_val_int("function square(x) { return x * x; } square(5);", 25);
}

#[test]
fn test_should_run_function_with_locals() {
    assert_val_int(
        "function f(a, b) { var c = a + b; return c * 2; } f(3, 4);",
        14,
    );
}

// ---------------------------------------------------------------------------
// typeof operator
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_typeof_operator() {
    assert_str("typeof 42;", "number");
    assert_str("typeof true;", "boolean");
    assert_str("typeof null;", "object");
    assert_str("typeof undefined;", "undefined");
}

// ---------------------------------------------------------------------------
// Equality checks
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_equality_checks() {
    assert_val_bool("null == undefined;", true);
    assert_val_bool("null === undefined;", false);
    assert_val_bool("null == null;", true);
    assert_val_bool("undefined === undefined;", true);
}

// ---------------------------------------------------------------------------
// Compound assignment
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_compound_assignment() {
    assert_val_int("var x = 10; x += 5; x;", 15);
    assert_val_int("var x = 10; x -= 3; x;", 7);
    assert_val_int("var x = 10; x *= 2; x;", 20);
}

// ---------------------------------------------------------------------------
// If/else
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_if_else() {
    assert_val_int("var r = 0; if (true) { r = 1; } else { r = 2; } r;", 1);
    assert_val_int("var r = 0; if (false) { r = 1; } else { r = 2; } r;", 2);
}

// ---------------------------------------------------------------------------
// While loop
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_while_loop() {
    assert_val_int(
        "var i = 0; var sum = 0; while (i < 10) { sum = sum + i; i = i + 1; } sum;",
        45,
    );
}

// ---------------------------------------------------------------------------
// For loop
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_for_loop() {
    assert_val_int(
        "var sum = 0; for (var i = 0; i < 5; i = i + 1) { sum = sum + i; } sum;",
        10,
    );
}

// ---------------------------------------------------------------------------
// Existing tests (preserved and updated)
// ---------------------------------------------------------------------------

#[test]
fn test_should_eval_integer_arithmetic() {
    assert_eq!(eval("1 + 2;").as_int(), Some(3));
    assert_eq!(eval("10 - 3;").as_int(), Some(7));
    assert_eq!(eval("6 * 7;").as_int(), Some(42));
}

#[test]
fn test_should_eval_comparison_operators() {
    assert_eq!(eval("1 < 2;"), JsValue::TRUE);
    assert_eq!(eval("2 > 3;"), JsValue::FALSE);
    assert_eq!(eval("5 >= 5;"), JsValue::TRUE);
    assert_eq!(eval("3 <= 2;"), JsValue::FALSE);
}

#[test]
fn test_should_eval_strict_equality() {
    assert_eq!(eval("1 === 1;"), JsValue::TRUE);
    assert_eq!(eval("1 === 2;"), JsValue::FALSE);
}

#[test]
fn test_should_eval_abstract_equality() {
    assert_eq!(eval("null == undefined;"), JsValue::TRUE);
    assert_eq!(eval("null == null;"), JsValue::TRUE);
}

#[test]
fn test_should_eval_var_declaration_and_access() {
    assert_eq!(eval("var x = 10; x * 2;").as_int(), Some(20));
}

#[test]
fn test_should_eval_multiple_var_declarations() {
    let result = eval("var a = 3; var b = 4; a + b;");
    assert_eq!(result.as_int(), Some(7));
}

#[test]
fn test_should_eval_boolean_logic() {
    assert_eq!(eval("true && false;"), JsValue::FALSE);
    assert_eq!(eval("true || false;"), JsValue::TRUE);
    assert_eq!(eval("!true;"), JsValue::FALSE);
    assert_eq!(eval("!false;"), JsValue::TRUE);
}

#[test]
fn test_should_eval_null_undefined() {
    assert_eq!(eval("null;"), JsValue::NULL);
    assert_eq!(eval("undefined;"), JsValue::UNDEFINED);
}

#[test]
fn test_should_eval_boolean_literals() {
    assert_eq!(eval("true;"), JsValue::TRUE);
    assert_eq!(eval("false;"), JsValue::FALSE);
}

#[test]
fn test_should_eval_unary_negation() {
    assert_eq!(eval("-5;").as_int(), Some(-5));
}

#[test]
fn test_should_eval_nested_arithmetic() {
    assert_eq!(eval("(2 + 3) * 4;").as_int(), Some(20));
}

#[test]
fn test_should_eval_typeof_operator() {
    assert!(eval("typeof 42;").is_string());
    assert!(eval("typeof true;").is_string());
}

#[test]
fn test_should_eval_conditional_expression() {
    assert_eq!(eval("true ? 1 : 2;").as_int(), Some(1));
    assert_eq!(eval("false ? 1 : 2;").as_int(), Some(2));
}

#[test]
fn test_should_eval_while_false_is_noop() {
    let _ = eval("while (false) { 1; }");
}

#[test]
fn test_should_eval_if_true_branch() {
    let _ = eval("if (true) { 1; }");
}

#[test]
fn test_should_eval_if_false_with_else() {
    let _ = eval("if (false) { 1; } else { 2; }");
}

#[test]
fn test_should_eval_modulo() {
    assert_eq!(eval("10 % 3;").as_int(), Some(1));
}

#[test]
fn test_should_eval_bitwise_operations() {
    assert_eq!(eval("5 & 3;").as_int(), Some(1));
    assert_eq!(eval("5 | 3;").as_int(), Some(7));
    assert_eq!(eval("5 ^ 3;").as_int(), Some(6));
}

#[test]
fn test_should_eval_shift_operations() {
    assert_eq!(eval("1 << 3;").as_int(), Some(8));
    assert_eq!(eval("8 >> 2;").as_int(), Some(2));
}

// ---------------------------------------------------------------------------
// Object literals and property access
// ---------------------------------------------------------------------------

#[test]
fn test_should_run_object_literal() {
    assert_val_int("var a = {}; a.x = 1; a.x;", 1);
    assert_val_int("var a = {}; a.x = 10; a.x + 5;", 15);
}

#[test]
fn test_should_run_object_property_access() {
    assert_str("var a = {}; typeof a;", "object");
}

#[test]
fn test_should_run_object_literal_with_properties() {
    assert_val_int("var a = {x: 1, y: 2}; a.x + a.y;", 3);
}

#[test]
fn test_should_run_object_property_reassignment() {
    assert_val_int("var a = {}; a.x = 5; a.x = 10; a.x;", 10);
}
