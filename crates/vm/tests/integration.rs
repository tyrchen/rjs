//! End-to-end integration tests: parse JavaScript source and execute it.
//!
//! These tests exercise the full pipeline from source text through the parser
//! and interpreter, validating that supported JavaScript constructs produce
//! the expected runtime values.

use rjs_core::{JsContext, JsRuntime, JsValue};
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
    assert!(!eval("typeof 42;").is_undefined());
    assert!(!eval("typeof true;").is_undefined());
}

#[test]
fn test_should_eval_conditional_expression() {
    assert_eq!(eval("true ? 1 : 2;").as_int(), Some(1));
    assert_eq!(eval("false ? 1 : 2;").as_int(), Some(2));
}

#[test]
fn test_should_eval_while_false_is_noop() {
    // While-loop with false condition should not crash
    let _ = eval("while (false) { 1; }");
}

#[test]
fn test_should_eval_if_true_branch() {
    // The if-statement runs; verify it does not crash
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
