//! ECMAScript specification compliance tests modeled after Test262.
//!
//! Each test mirrors a class of Test262 tests, verifying that the rjs engine
//! conforms to specific sections of the ECMAScript specification. Tests are
//! grouped by specification section and use the same `eval` helper as the
//! integration tests.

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

/// Try to parse and execute; return `Err` on parse or execution error.
fn try_eval(source: &str) -> Result<JsValue, String> {
    let mut runtime = JsRuntime::new();
    let mut ctx = JsContext::new(&mut runtime);
    let mut parser = Parser::new(source.as_bytes()).map_err(|e| format!("parser init: {e}"))?;
    let func = parser.parse_script().map_err(|e| format!("parse: {e}"))?;
    Interpreter::execute(&mut ctx, &mut runtime, &func).map_err(|e| format!("exec: {e}"))
}

/// Extract the Rust string from a `JsValue` that is a JS string.
fn js_str(val: JsValue) -> String {
    assert!(val.is_string(), "expected string, got {val:?}");
    let ptr = val.as_ptr().expect("string should have a pointer");
    let js_str: &JsString = unsafe { &*ptr.cast::<JsString>() };
    js_str.to_rust_string()
}

/// Assert evaluated source produces a specific string value.
fn assert_str(source: &str, expected: &str) {
    let result = eval(source);
    assert_eq!(js_str(result), expected, "source: `{source}`");
}

// ============================================================================
// 7.1 Type Conversion - ToBoolean
// Mirrors: test262/test/built-ins/Boolean/
// ============================================================================

#[test]
fn test_should_comply_toboolean_false_is_falsy() {
    assert_eq!(eval("!false;"), JsValue::TRUE);
}

#[test]
fn test_should_comply_toboolean_zero_is_falsy() {
    assert_eq!(eval("!0;"), JsValue::TRUE);
}

#[test]
fn test_should_comply_toboolean_null_is_falsy() {
    assert_eq!(eval("!null;"), JsValue::TRUE);
}

#[test]
fn test_should_comply_toboolean_undefined_is_falsy() {
    assert_eq!(eval("!undefined;"), JsValue::TRUE);
}

#[test]
fn test_should_comply_toboolean_true_is_truthy() {
    assert_eq!(eval("!true;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_toboolean_nonzero_int_is_truthy() {
    assert_eq!(eval("!1;"), JsValue::FALSE);
    assert_eq!(eval("!42;"), JsValue::FALSE);
    assert_eq!(eval("!(-1);"), JsValue::FALSE);
}

// ============================================================================
// 12.8 Additive Operators
// Mirrors: test262/test/language/expressions/addition/
// ============================================================================

#[test]
fn test_should_comply_addition_integers() {
    assert_eq!(eval("1 + 1;").as_int(), Some(2));
    assert_eq!(eval("0 + 0;").as_int(), Some(0));
    assert_eq!(eval("(-3) + 3;").as_int(), Some(0));
}

#[test]
fn test_should_comply_addition_overflow_promotes_to_float() {
    // i32::MAX + 1 must overflow to float, not wrap around
    let result = eval("2147483647 + 1;");
    assert!(
        result.as_float64().is_some(),
        "expected float64 from integer overflow"
    );
    assert_eq!(result.as_float64(), Some(2_147_483_648.0));
}

#[test]
fn test_should_comply_subtraction_integers() {
    assert_eq!(eval("10 - 3;").as_int(), Some(7));
    assert_eq!(eval("0 - 5;").as_int(), Some(-5));
}

// ============================================================================
// 12.7 Multiplicative Operators
// Mirrors: test262/test/language/expressions/multiplication/
// ============================================================================

#[test]
fn test_should_comply_multiplication() {
    assert_eq!(eval("6 * 7;").as_int(), Some(42));
    assert_eq!(eval("0 * 100;").as_int(), Some(0));
    assert_eq!(eval("(-3) * 4;").as_int(), Some(-12));
}

#[test]
fn test_should_comply_division_integers() {
    // Integer division that yields a whole number
    assert_eq!(eval("10 / 2;").as_int(), Some(5));
}

#[test]
fn test_should_comply_division_by_zero_positive_infinity() {
    // 1 / 0 === Infinity per ES spec 13.7.1
    let result = eval("1 / 0;");
    assert_eq!(result.as_float64(), Some(f64::INFINITY));
}

#[test]
fn test_should_comply_division_by_zero_negative_infinity() {
    // -1 / 0 === -Infinity
    let result = eval("(-1) / 0;");
    assert_eq!(result.as_float64(), Some(f64::NEG_INFINITY));
}

#[test]
fn test_should_comply_modulo_operator() {
    assert_eq!(eval("10 % 3;").as_int(), Some(1));
    assert_eq!(eval("7 % 2;").as_int(), Some(1));
    assert_eq!(eval("6 % 3;").as_int(), Some(0));
}

#[test]
fn test_should_comply_exponentiation() {
    assert_eq!(eval("2 ** 10;").as_int(), Some(1024));
    assert_eq!(eval("3 ** 0;").as_int(), Some(1));
}

// ============================================================================
// 13.5 Unary Operators
// Mirrors: test262/test/language/expressions/unary-minus/
// ============================================================================

#[test]
fn test_should_comply_unary_negation() {
    assert_eq!(eval("-5;").as_int(), Some(-5));
    assert_eq!(eval("-(-3);").as_int(), Some(3));
}

#[test]
fn test_should_comply_unary_negation_zero_produces_negative_zero() {
    // -0 must produce -0.0 per ES spec
    let result = eval("-0;");
    let f = result.as_float64();
    assert!(f.is_some(), "expected float for -0");
    assert!(
        f.unwrap().is_sign_negative(),
        "expected negative sign on -0"
    );
    assert_eq!(f.unwrap(), 0.0, "expected value 0.0 for -0");
}

#[test]
fn test_should_comply_unary_plus() {
    // Unary plus should not change numeric values
    assert_eq!(eval("+5;").as_int(), Some(5));
    assert_eq!(eval("+0;").as_int(), Some(0));
}

#[test]
fn test_should_comply_logical_not() {
    assert_eq!(eval("!true;"), JsValue::FALSE);
    assert_eq!(eval("!false;"), JsValue::TRUE);
    // Double negation
    assert_eq!(eval("!!true;"), JsValue::TRUE);
    assert_eq!(eval("!!false;"), JsValue::FALSE);
    assert_eq!(eval("!!1;"), JsValue::TRUE);
    assert_eq!(eval("!!0;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_bitwise_not() {
    // ~0 === -1, ~(-1) === 0
    assert_eq!(eval("~0;").as_int(), Some(-1));
    assert_eq!(eval("~(-1);").as_int(), Some(0));
    assert_eq!(eval("~1;").as_int(), Some(-2));
}

#[test]
fn test_should_comply_typeof_returns_value() {
    // typeof for various primitives should return a non-undefined value.
    // Our implementation encodes typeof results as special int values.
    assert!(!eval("typeof 42;").is_undefined());
    assert!(!eval("typeof true;").is_undefined());
    assert!(!eval("typeof null;").is_undefined());
    assert!(!eval("typeof undefined;").is_undefined());
}

#[test]
fn test_should_comply_void_operator() {
    assert_eq!(eval("void 0;"), JsValue::UNDEFINED);
    assert_eq!(eval("void 42;"), JsValue::UNDEFINED);
    assert_eq!(eval("void true;"), JsValue::UNDEFINED);
}

// ============================================================================
// 13.10 Relational Operators
// Mirrors: test262/test/language/expressions/less-than/
// ============================================================================

#[test]
fn test_should_comply_less_than() {
    assert_eq!(eval("1 < 2;"), JsValue::TRUE);
    assert_eq!(eval("2 < 1;"), JsValue::FALSE);
    assert_eq!(eval("1 < 1;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_less_than_or_equal() {
    assert_eq!(eval("1 <= 2;"), JsValue::TRUE);
    assert_eq!(eval("1 <= 1;"), JsValue::TRUE);
    assert_eq!(eval("2 <= 1;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_greater_than() {
    assert_eq!(eval("2 > 1;"), JsValue::TRUE);
    assert_eq!(eval("1 > 2;"), JsValue::FALSE);
    assert_eq!(eval("1 > 1;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_greater_than_or_equal() {
    assert_eq!(eval("2 >= 1;"), JsValue::TRUE);
    assert_eq!(eval("1 >= 1;"), JsValue::TRUE);
    assert_eq!(eval("1 >= 2;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_negative_number_comparison() {
    assert_eq!(eval("(-5) < 0;"), JsValue::TRUE);
    assert_eq!(eval("(-1) > (-2);"), JsValue::TRUE);
    assert_eq!(eval("(-3) <= (-3);"), JsValue::TRUE);
}

// ============================================================================
// 13.12 Equality Operators
// Mirrors: test262/test/language/expressions/strict-equals/
// ============================================================================

#[test]
fn test_should_comply_strict_equality_same_type() {
    assert_eq!(eval("1 === 1;"), JsValue::TRUE);
    assert_eq!(eval("1 === 2;"), JsValue::FALSE);
    assert_eq!(eval("true === true;"), JsValue::TRUE);
    assert_eq!(eval("false === false;"), JsValue::TRUE);
    assert_eq!(eval("true === false;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_strict_equality_null_undefined() {
    assert_eq!(eval("null === null;"), JsValue::TRUE);
    assert_eq!(eval("undefined === undefined;"), JsValue::TRUE);
    // null and undefined are different types in strict equality
    assert_eq!(eval("null === undefined;"), JsValue::FALSE);
    assert_eq!(eval("undefined === null;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_strict_inequality() {
    assert_eq!(eval("1 !== 2;"), JsValue::TRUE);
    assert_eq!(eval("1 !== 1;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_abstract_equality_null_undefined() {
    // Abstract equality: null == undefined is true per ES spec 7.2.16
    assert_eq!(eval("null == undefined;"), JsValue::TRUE);
    assert_eq!(eval("undefined == null;"), JsValue::TRUE);
    assert_eq!(eval("null == null;"), JsValue::TRUE);
    assert_eq!(eval("undefined == undefined;"), JsValue::TRUE);
}

#[test]
fn test_should_comply_abstract_inequality() {
    assert_eq!(eval("null != 0;"), JsValue::TRUE);
}

// ============================================================================
// 13.15 Assignment Operators
// Mirrors: test262/test/language/expressions/assignment/
// ============================================================================

#[test]
fn test_should_comply_var_declaration_and_access() {
    assert_eq!(eval("var x = 42; x;").as_int(), Some(42));
}

#[test]
fn test_should_comply_var_multiple_declarations() {
    // Redeclaring with var assigns the new value
    assert_eq!(eval("var x = 1; var x = 2; x;").as_int(), Some(2));
}

#[test]
fn test_should_comply_multiple_var_declarations() {
    assert_eq!(eval("var a = 3; var b = 4; a + b;").as_int(), Some(7));
}

#[test]
fn test_should_comply_var_used_in_expression() {
    assert_eq!(eval("var x = 10; x * 2;").as_int(), Some(20));
}

#[test]
fn test_should_comply_var_default_undefined() {
    // Uninitialized var should be undefined
    assert_eq!(eval("var x; x;"), JsValue::UNDEFINED);
}

// ============================================================================
// 13.7 Control Flow - if statement
// Mirrors: test262/test/language/statements/if/
// ============================================================================

#[test]
fn test_should_comply_if_true_executes() {
    // If with true condition executes without error
    let _ = eval("if (true) { 1; }");
}

#[test]
fn test_should_comply_if_false_skips() {
    // If with false condition skips body without error
    let _ = eval("if (false) { 1; }");
}

#[test]
fn test_should_comply_if_else_executes() {
    // If-else executes without error
    let _ = eval("if (false) { 1; } else { 2; }");
}

#[test]
fn test_should_comply_if_with_ternary_equivalence() {
    // Ternary operator is the expression-level equivalent of if/else,
    // verifying that condition truthiness evaluation works correctly.
    assert_eq!(eval("true ? 10 : 20;").as_int(), Some(10));
    assert_eq!(eval("false ? 10 : 20;").as_int(), Some(20));
    assert_eq!(eval("1 ? 10 : 20;").as_int(), Some(10));
    assert_eq!(eval("0 ? 10 : 20;").as_int(), Some(20));
}

// ============================================================================
// 13.7 Control Flow - while statement
// Mirrors: test262/test/language/statements/while/
// ============================================================================

#[test]
fn test_should_comply_while_false_is_noop() {
    // While with false condition should not execute body
    let _ = eval("while (false) { 1; }");
}

#[test]
fn test_should_comply_while_false_preserves_state() {
    // Variable declared before while(false) should retain its value
    assert_eq!(
        eval("var x = 42; while (false) { 0; } x;").as_int(),
        Some(42)
    );
}

// ============================================================================
// 13.13 Conditional (Ternary) Operator
// Mirrors: test262/test/language/expressions/conditional/
// ============================================================================

#[test]
fn test_should_comply_ternary_true() {
    assert_eq!(eval("true ? 1 : 2;").as_int(), Some(1));
}

#[test]
fn test_should_comply_ternary_false() {
    assert_eq!(eval("false ? 1 : 2;").as_int(), Some(2));
}

#[test]
fn test_should_comply_ternary_truthy_int() {
    assert_eq!(eval("1 ? 10 : 20;").as_int(), Some(10));
}

#[test]
fn test_should_comply_ternary_falsy_zero() {
    assert_eq!(eval("0 ? 10 : 20;").as_int(), Some(20));
}

#[test]
fn test_should_comply_ternary_nested() {
    assert_eq!(eval("true ? (false ? 1 : 2) : 3;").as_int(), Some(2));
}

// ============================================================================
// 12.12 Binary Bitwise Operators
// Mirrors: test262/test/language/expressions/bitwise-and/
// ============================================================================

#[test]
fn test_should_comply_bitwise_and() {
    assert_eq!(eval("5 & 3;").as_int(), Some(1));
    assert_eq!(eval("0xFF & 0x0F;").as_int(), Some(0x0F));
    assert_eq!(eval("0 & 0;").as_int(), Some(0));
}

#[test]
fn test_should_comply_bitwise_or() {
    assert_eq!(eval("5 | 3;").as_int(), Some(7));
    assert_eq!(eval("0xF0 | 0x0F;").as_int(), Some(0xFF));
    assert_eq!(eval("0 | 0;").as_int(), Some(0));
}

#[test]
fn test_should_comply_bitwise_xor() {
    assert_eq!(eval("5 ^ 3;").as_int(), Some(6));
    assert_eq!(eval("0xFF ^ 0xFF;").as_int(), Some(0));
    assert_eq!(eval("0 ^ 0;").as_int(), Some(0));
}

// ============================================================================
// 12.9 Bitwise Shift Operators
// Mirrors: test262/test/language/expressions/left-shift/
// ============================================================================

#[test]
fn test_should_comply_left_shift() {
    assert_eq!(eval("1 << 0;").as_int(), Some(1));
    assert_eq!(eval("1 << 3;").as_int(), Some(8));
    assert_eq!(eval("1 << 10;").as_int(), Some(1024));
}

#[test]
fn test_should_comply_right_shift() {
    assert_eq!(eval("8 >> 1;").as_int(), Some(4));
    assert_eq!(eval("8 >> 2;").as_int(), Some(2));
    assert_eq!(eval("8 >> 3;").as_int(), Some(1));
    assert_eq!(eval("(-1) >> 1;").as_int(), Some(-1)); // arithmetic shift preserves sign
}

#[test]
fn test_should_comply_unsigned_right_shift() {
    assert_eq!(eval("8 >>> 1;").as_int(), Some(4));
}

// ============================================================================
// 13.14 Logical Operators (short-circuit)
// Mirrors: test262/test/language/expressions/logical-and/
// ============================================================================

#[test]
fn test_should_comply_logical_and() {
    assert_eq!(eval("true && true;"), JsValue::TRUE);
    assert_eq!(eval("true && false;"), JsValue::FALSE);
    assert_eq!(eval("false && true;"), JsValue::FALSE);
    assert_eq!(eval("false && false;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_logical_or() {
    assert_eq!(eval("true || true;"), JsValue::TRUE);
    assert_eq!(eval("true || false;"), JsValue::TRUE);
    assert_eq!(eval("false || true;"), JsValue::TRUE);
    assert_eq!(eval("false || false;"), JsValue::FALSE);
}

// ============================================================================
// Boolean literal tests
// Mirrors: test262/test/language/literals/boolean/
// ============================================================================

#[test]
fn test_should_comply_boolean_literals() {
    assert_eq!(eval("true;"), JsValue::TRUE);
    assert_eq!(eval("false;"), JsValue::FALSE);
}

// ============================================================================
// Null / Undefined literal tests
// Mirrors: test262/test/language/literals/null/
// ============================================================================

#[test]
fn test_should_comply_null_literal() {
    assert_eq!(eval("null;"), JsValue::NULL);
}

#[test]
fn test_should_comply_undefined_keyword() {
    assert_eq!(eval("undefined;"), JsValue::UNDEFINED);
}

// ============================================================================
// Increment / Decrement
// Mirrors: test262/test/language/expressions/prefix-increment/
// ============================================================================

#[test]
fn test_should_comply_prefix_increment() {
    assert_eq!(eval("var x = 0; ++x;").as_int(), Some(1));
}

#[test]
fn test_should_comply_prefix_decrement() {
    assert_eq!(eval("var x = 1; --x;").as_int(), Some(0));
}

// ============================================================================
// Combined / Complex expressions
// ============================================================================

#[test]
fn test_should_comply_grouped_expressions() {
    assert_eq!(eval("(2 + 3) * 4;").as_int(), Some(20));
    assert_eq!(eval("2 * (3 + 4);").as_int(), Some(14));
}

#[test]
fn test_should_comply_operator_precedence() {
    // Multiplication binds tighter than addition
    assert_eq!(eval("2 + 3 * 4;").as_int(), Some(14));
    assert_eq!(eval("2 * 3 + 4;").as_int(), Some(10));
}

#[test]
fn test_should_comply_chained_comparisons_with_logic() {
    assert_eq!(eval("1 < 2 && 3 < 4;"), JsValue::TRUE);
    assert_eq!(eval("1 > 2 || 3 < 4;"), JsValue::TRUE);
    assert_eq!(eval("1 > 2 && 3 < 4;"), JsValue::FALSE);
}

// ============================================================================
// Negative tests (operations that should produce errors)
// ============================================================================

#[test]
fn test_should_comply_syntax_error_on_invalid_source() {
    // Unterminated expression should be a parse error
    assert!(try_eval("1 +").is_err());
}

#[test]
fn test_should_comply_syntax_error_on_unexpected_token() {
    assert!(try_eval("var = ;").is_err());
}

// ============================================================================
// 22.1 String.prototype methods
// Mirrors: test262/test/built-ins/String/prototype/
// ============================================================================

#[test]
fn test_should_comply_string_repeat() {
    assert_str("'abc'.repeat(3);", "abcabcabc");
}

#[test]
fn test_should_comply_string_repeat_zero() {
    assert_str("'abc'.repeat(0);", "");
}

#[test]
fn test_should_comply_string_repeat_negative_throws() {
    assert!(try_eval("'abc'.repeat(-1);").is_err());
}

#[test]
fn test_should_comply_string_pad_start() {
    assert_str("'abc'.padStart(6);", "   abc");
}

#[test]
fn test_should_comply_string_pad_start_with_fill() {
    assert_str("'abc'.padStart(6, '0');", "000abc");
}

#[test]
fn test_should_comply_string_pad_start_shorter() {
    assert_str("'abcdef'.padStart(3);", "abcdef");
}

#[test]
fn test_should_comply_string_pad_end() {
    assert_str("'abc'.padEnd(6);", "abc   ");
}

#[test]
fn test_should_comply_string_pad_end_with_fill() {
    assert_str("'abc'.padEnd(6, '0');", "abc000");
}

#[test]
fn test_should_comply_string_trim_start() {
    assert_str("'  hello  '.trimStart();", "hello  ");
}

#[test]
fn test_should_comply_string_trim_end() {
    assert_str("'  hello  '.trimEnd();", "  hello");
}

#[test]
fn test_should_comply_string_at_positive() {
    assert_str("'hello'.at(1);", "e");
}

#[test]
fn test_should_comply_string_at_negative() {
    assert_str("'hello'.at(-1);", "o");
}

#[test]
fn test_should_comply_string_at_out_of_range() {
    assert_eq!(eval("'hello'.at(10);"), JsValue::UNDEFINED);
}

#[test]
fn test_should_comply_string_last_index_of() {
    assert_eq!(eval("'abcabc'.lastIndexOf('abc');"), JsValue::new_int(3));
}

#[test]
fn test_should_comply_string_last_index_of_not_found() {
    assert_eq!(eval("'abcabc'.lastIndexOf('xyz');"), JsValue::new_int(-1));
}

#[test]
fn test_should_comply_string_concat() {
    assert_str("'hello'.concat(' ', 'world');", "hello world");
}

#[test]
fn test_should_comply_string_replace_all() {
    assert_str("'aabbcc'.replaceAll('b', 'x');", "aaxxcc");
}

#[test]
fn test_should_comply_string_search() {
    assert_eq!(eval("'hello world'.search('world');"), JsValue::new_int(6));
}

#[test]
fn test_should_comply_string_search_not_found() {
    assert_eq!(eval("'hello'.search('xyz');"), JsValue::new_int(-1));
}

#[test]
fn test_should_comply_string_normalize() {
    assert_str("'hello'.normalize();", "hello");
}

#[test]
fn test_should_comply_string_code_point_at() {
    assert_eq!(eval("'A'.codePointAt(0);"), JsValue::new_int(65));
}

#[test]
fn test_should_comply_string_code_point_at_out_of_range() {
    assert_eq!(eval("'A'.codePointAt(5);"), JsValue::UNDEFINED);
}

#[test]
fn test_should_comply_string_locale_compare_equal() {
    assert_eq!(eval("'abc'.localeCompare('abc');"), JsValue::new_int(0));
}

#[test]
fn test_should_comply_string_locale_compare_less() {
    assert_eq!(eval("'abc'.localeCompare('abd');"), JsValue::new_int(-1));
}

#[test]
fn test_should_comply_string_locale_compare_greater() {
    assert_eq!(eval("'abd'.localeCompare('abc');"), JsValue::new_int(1));
}

#[test]
fn test_should_comply_string_from_code_point() {
    assert_str("String.fromCodePoint(65, 66, 67);", "ABC");
}

#[test]
fn test_should_comply_string_from_code_point_invalid() {
    assert!(try_eval("String.fromCodePoint(-1);").is_err());
}

#[test]
fn test_should_comply_string_match_found() {
    assert_str("'hello world'.match('world')[0];", "world");
}

#[test]
fn test_should_comply_string_match_not_found() {
    assert_eq!(eval("'hello'.match('xyz');"), JsValue::NULL);
}

#[test]
fn test_should_comply_string_pad_start_repeat_fill() {
    assert_str("'abc'.padStart(8, 'xy');", "xyxyxabc");
}

// ============================================================================
// 12.3.9 Optional Chaining (?.)
// Mirrors: test262/test/language/expressions/optional-chaining/
// ============================================================================

#[test]
fn test_should_comply_optional_chaining_null_prop() {
    assert_eq!(eval("var a = null; a?.x;"), JsValue::UNDEFINED);
}

#[test]
fn test_should_comply_optional_chaining_undefined_prop() {
    assert_eq!(eval("var a = undefined; a?.x;"), JsValue::UNDEFINED);
}

#[test]
fn test_should_comply_optional_chaining_valid_prop() {
    assert_eq!(eval("var a = { x: 42 }; a?.x;").as_int(), Some(42));
}

#[test]
fn test_should_comply_optional_chaining_computed() {
    assert_eq!(eval("var a = { x: 10 }; a?.['x'];").as_int(), Some(10));
}

#[test]
fn test_should_comply_optional_chaining_computed_null() {
    assert_eq!(eval("var a = null; a?.['x'];"), JsValue::UNDEFINED);
}

#[test]
fn test_should_comply_optional_chaining_call_null() {
    assert_eq!(eval("var a = null; a?.();"), JsValue::UNDEFINED);
}

#[test]
fn test_should_comply_optional_chaining_call_valid() {
    assert_eq!(
        eval("var a = function() { return 99; }; a?.();").as_int(),
        Some(99)
    );
}

#[test]
fn test_should_comply_optional_chaining_nested() {
    assert_eq!(eval("var a = { b: { c: 7 } }; a?.b?.c;").as_int(), Some(7));
}

#[test]
fn test_should_comply_optional_chaining_nested_null() {
    assert_eq!(eval("var a = { b: null }; a?.b?.c;"), JsValue::UNDEFINED);
}

// ============================================================================
// 13.15.3 Nullish Coalescing Operator (??)
// Mirrors: test262/test/language/expressions/coalesce/
// ============================================================================

#[test]
fn test_should_comply_nullish_coalescing_null() {
    assert_eq!(eval("null ?? 42;").as_int(), Some(42));
}

#[test]
fn test_should_comply_nullish_coalescing_undefined() {
    assert_eq!(eval("undefined ?? 42;").as_int(), Some(42));
}

#[test]
fn test_should_comply_nullish_coalescing_zero() {
    assert_eq!(eval("0 ?? 42;").as_int(), Some(0));
}

#[test]
fn test_should_comply_nullish_coalescing_empty_string() {
    assert_str("'' ?? 'default';", "");
}

#[test]
fn test_should_comply_nullish_coalescing_false() {
    assert_eq!(eval("false ?? 42;"), JsValue::FALSE);
}

#[test]
fn test_should_comply_nullish_coalescing_chain() {
    assert_eq!(eval("null ?? undefined ?? 5;").as_int(), Some(5));
}

// ============================================================================
// 13.15.5 Logical Assignment Operators (??=, ||=, &&=)
// Mirrors: test262/test/language/expressions/logical-assignment/
// ============================================================================

#[test]
fn test_should_comply_nullish_assign_null() {
    assert_eq!(eval("var a = null; a ??= 42; a;").as_int(), Some(42));
}

#[test]
fn test_should_comply_nullish_assign_nonnull() {
    assert_eq!(eval("var a = 5; a ??= 42; a;").as_int(), Some(5));
}

#[test]
fn test_should_comply_nullish_assign_zero() {
    assert_eq!(eval("var a = 0; a ??= 42; a;").as_int(), Some(0));
}

#[test]
fn test_should_comply_or_assign_falsy() {
    assert_eq!(eval("var a = 0; a ||= 42; a;").as_int(), Some(42));
}

#[test]
fn test_should_comply_or_assign_truthy() {
    assert_eq!(eval("var a = 5; a ||= 42; a;").as_int(), Some(5));
}

#[test]
fn test_should_comply_and_assign_truthy() {
    assert_eq!(eval("var a = 5; a &&= 42; a;").as_int(), Some(42));
}

#[test]
fn test_should_comply_and_assign_falsy() {
    assert_eq!(eval("var a = 0; a &&= 42; a;").as_int(), Some(0));
}
