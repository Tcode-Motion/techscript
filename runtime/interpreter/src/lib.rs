//! # TechScript Interpreter Crate
//!
//! Tree-walking interpreter backend for AST evaluation.
//! Maintains local environment states and manages execution control signals.

#![allow(warnings, clippy::all)]

pub mod control_flow;
pub mod debugger;
pub mod expressions;
pub mod functions;
pub mod interpreter;
pub mod operations;
pub mod statements;
pub mod visitor;

pub use control_flow::{CallFrame, EvalResult, ExecResult, FlowSignal};
pub use debugger::DebugConfig;
pub use interpreter::Interpreter;
pub use visitor::AstVisitor;
pub type Value = techscript_runtime::RuntimeValue;
pub type RuntimeError = techscript_runtime::RuntimeError;
pub use techscript_runtime::RuntimeErrorKind;

use techscript_semantic::CheckedProgram;

/// Helper function to evaluate checked programs.
pub fn interpret(checked: CheckedProgram) -> Result<Value, RuntimeError> {
    interpret_with_config(checked, techscript_runtime::RuntimeConfig::default())
}

/// Helper function to evaluate checked programs with explicit runtime configuration.
pub fn interpret_with_config(
    checked: CheckedProgram,
    config: techscript_runtime::RuntimeConfig,
) -> Result<Value, RuntimeError> {
    let mut interpreter = Interpreter::with_config(config);
    interpreter.interpret(&checked.program)
}

/// Evaluates a checked program with an optional interpreter debug session
/// (trace + breakpoints + REPL, see [`debugger`]). The session is installed
/// on the calling thread for the duration of the run, so it must be called
/// on the thread that executes the program (the CLI pipeline does this).
/// With `None`, this is exactly [`interpret_with_config`].
pub fn interpret_with_debug(
    checked: CheckedProgram,
    config: techscript_runtime::RuntimeConfig,
    debug: Option<DebugConfig>,
) -> Result<Value, RuntimeError> {
    match debug {
        Some(cfg) => {
            debugger::install(cfg);
            let result = interpret_with_config(checked, config);
            debugger::uninstall();
            result
        }
        None => interpret_with_config(checked, config),
    }
}
