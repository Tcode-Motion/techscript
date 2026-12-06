//! Smoke tests for the Cranelift native backend: compile TechScript source
//! through the real front end (lexer -> parser -> semantic -> IR -> optimizer)
//! and execute it natively, capturing `say` output.

use std::sync::{Arc, Mutex};

use techscript_native_backend::execute_module;
use techscript_runtime::context::RuntimeConfig;

fn run_native(source: &str) -> Result<String, String> {
    let mut reporter = techscript_errors::DiagnosticReporter::new();
    let tokens = techscript_lexer::lex(source, &mut reporter).map_err(|e| format!("lex: {:?}", e))?;
    let program = techscript_parser::parse(&tokens, &mut reporter)
        .map_err(|e| format!("parse: {:?}", e))?;
    let checked = techscript_semantic::analyze(program, &mut reporter)
        .map_err(|e| format!("semantic: {:?}", e))?;
    let lowered = techscript_ir::lower(&checked.program, "main");
    let mut module = lowered.module;
    let mut opt_ctx = techscript_optimizer::OptimizationContext::new();
    opt_ctx.level = techscript_optimizer::OptimizationLevel::O2;
    techscript_optimizer::optimize(&mut module, &opt_ctx);

    let buffer = Arc::new(Mutex::new(String::new()));
    let mut config = RuntimeConfig::default();
    config.script_args = Some(vec!["test.txs".to_string()]);
    config.output_buffer = Some(buffer.clone());
    match execute_module(&module, config) {
        Ok(_) => Ok(buffer.lock().unwrap().clone()),
        Err(e) => Err(format!("{:?}", e)),
    }
}

#[test]
fn smoke_say_and_arithmetic() {
    let out = run_native("say 1 + 2\nsay \"hello\"\n").expect("run");
    assert_eq!(out, "3\nhello\n");
}

#[test]
fn smoke_appforge_workspace_example() {
    // Regression: string literals in return position once missed the
    // constant table and panicked codegen ("planned constant").
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/appforge/techscript-appforge/src/screens/workspace.txs"
    );
    let source = std::fs::read_to_string(path).expect("read workspace example");
    let out = run_native(&source).expect("run workspace example");
    assert!(out.contains("Workspace Screen"), "unexpected output: {}", out);
}

#[test]
fn smoke_loop_and_function() {
    let src = "to fib(n):\n    if n <= 1:\n        return n\n    return fib(n - 1) + fib(n - 2)\nsay fib(15)\ntotal is 0\ni is 0\nwhile i < 1000:\n    total becomes total + i\n    i becomes i + 1\nsay total\n";
    let out = run_native(src).expect("run");
    assert_eq!(out, "610\n499500\n");
}
