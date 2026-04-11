//! rjs CLI - A JavaScript interpreter.
//!
//! Supports two modes:
//! - **File execution**: `rjs script.js` parses and executes a JavaScript file.
//! - **REPL**: `rjs` starts an interactive read-eval-print loop.

use std::io::{self, BufRead, Write};

use anyhow::Context;
use rjs_builtins::number::number_to_string;
use rjs_core::{JsContext, JsObject, JsRuntime, JsString, JsValue};
use rjs_parser::Parser;
use rjs_vm::Interpreter;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let args: Vec<String> = std::env::args().collect();

    if args.len() > 1 {
        run_file(&args[1])?;
    } else {
        run_repl()?;
    }

    Ok(())
}

/// Execute a JavaScript source file and print the result.
#[allow(clippy::disallowed_methods)] // Sync file I/O is intentional; the CLI is not async.
fn run_file(path: &str) -> anyhow::Result<()> {
    let source = std::fs::read(path).with_context(|| format!("failed to read file: {path}"))?;
    let mut runtime = JsRuntime::new();
    let mut ctx = JsContext::new(&mut runtime);

    let mut parser = Parser::new(&source).context("failed to initialize parser")?;
    let func = parser.parse_script().context("failed to parse script")?;

    match Interpreter::execute(&mut ctx, &mut runtime, &func) {
        Ok(val) => {
            if !val.is_undefined() {
                println!("{}", format_value(&val));
            }
        }
        Err(e) => {
            let exc = ctx.clear_exception().unwrap_or(JsValue::UNDEFINED);
            if exc.is_undefined() {
                eprintln!("Error: {e}");
            } else {
                eprintln!("Error: {e}: {}", format_value(&exc));
            }
            std::process::exit(1);
        }
    }

    Ok(())
}

/// Run an interactive REPL that evaluates one line at a time.
fn run_repl() -> anyhow::Result<()> {
    println!(
        "rjs v{} - JavaScript interpreter",
        env!("CARGO_PKG_VERSION")
    );
    println!("Type .exit to quit\n");

    let mut runtime = JsRuntime::new();
    let stdin = io::stdin();

    loop {
        print!("> ");
        io::stdout().flush()?;

        let mut line = String::new();
        if stdin.lock().read_line(&mut line)? == 0 {
            break;
        }

        let trimmed = line.trim();
        if trimmed == ".exit" || trimmed == "exit" {
            break;
        }
        if trimmed.is_empty() {
            continue;
        }

        let mut ctx = JsContext::new(&mut runtime);

        match eval_source(&mut ctx, &mut runtime, trimmed.as_bytes()) {
            Ok(val) => {
                if !val.is_undefined() {
                    println!("{}", format_value(&val));
                }
            }
            Err(e) => {
                eprintln!("Error: {e}");
            }
        }
    }

    Ok(())
}

/// Parse and execute a source snippet, returning the result value.
fn eval_source(
    ctx: &mut JsContext,
    runtime: &mut JsRuntime,
    source: &[u8],
) -> anyhow::Result<JsValue> {
    let mut parser = Parser::new(source)?;
    let func = parser.parse_script()?;
    let result = Interpreter::execute(ctx, runtime, &func)?;
    Ok(result)
}

/// Format a [`JsValue`] for display in the REPL or file output.
fn format_value(val: &JsValue) -> String {
    if let Some(i) = val.as_int() {
        return i.to_string();
    }
    if let Some(f) = val.as_float64() {
        return number_to_string(f);
    }
    if let Some(b) = val.as_bool() {
        return if b { "true" } else { "false" }.to_string();
    }
    if val.is_null() {
        return "null".to_string();
    }
    if val.is_undefined() {
        return "undefined".to_string();
    }
    if val.is_string() {
        if let Some(ptr) = val.as_ptr() {
            let s = unsafe { &*ptr.cast::<JsString>() };
            return s.to_string();
        }
        return "[string]".to_string();
    }
    if val.is_object() {
        if let Some(ptr) = val.as_ptr() {
            let obj = unsafe { &*ptr.cast::<JsObject>() };
            // Try Error-like objects: show "Name: message".
            if let Some(msg) = obj
                .get_property_by_name("message")
                .and_then(|v| v.as_ptr().map(|p| unsafe { &*p.cast::<JsString>() }))
            {
                let name = obj
                    .get_property_by_name("name")
                    .and_then(|v| v.as_ptr().map(|p| unsafe { &*p.cast::<JsString>() }))
                    .map_or_else(|| "Error".to_string(), ToString::to_string);
                return format!("{name}: {msg}");
            }
        }
        return "[object Object]".to_string();
    }
    format!("{val:?}")
}
