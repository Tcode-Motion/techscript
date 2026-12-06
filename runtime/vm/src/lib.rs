//! # TechScript VM Crate
//!
//! Stack-based bytecode execution machine for TechScript 2.0.

pub mod bytecode_loader;
pub mod debugger;
pub mod diagnostics;
pub mod error;
pub mod executor;
pub mod frame;
pub mod gc;
pub mod heap;
pub mod native;
pub mod stack;
pub mod value;
pub mod vm;

pub use bytecode_loader::BytecodeLoader;
pub use debugger::VMDebugger;
pub use diagnostics::VMProfiler;
pub use error::VMError;
pub use frame::{CallFrame, ExceptionHandler};
pub use gc::{GarbageCollector, HeapObject};
pub use heap::VMHeap;
pub use native::NativeBridge;
pub use stack::ValueStack;
pub use vm::VM;

/// Direct execution helper evaluating compiled bytecode module to final result.
pub fn run(
    module: techscript_bytecode::BytecodeModule,
) -> Result<techscript_runtime::RuntimeValue, VMError> {
    let mut vm = VM::new(module);
    vm.run()
}

/// Executes compiled bytecode module and returns any error paired with its source span.
pub fn run_with_span(
    module: techscript_bytecode::BytecodeModule,
) -> Result<techscript_runtime::RuntimeValue, (VMError, Option<techscript_common::Span>)> {
    run_with_config_and_span(
        module,
        techscript_runtime::context::RuntimeConfig::default(),
    )
}

/// Executes compiled bytecode module with explicit runtime config and returns any error paired with its source span.
pub fn run_with_config_and_span(
    module: techscript_bytecode::BytecodeModule,
    config: techscript_runtime::context::RuntimeConfig,
) -> Result<techscript_runtime::RuntimeValue, (VMError, Option<techscript_common::Span>)> {
    let mut vm = VM::with_config(module, config);
    match vm.run() {
        Ok(val) => Ok(val),
        Err(err) => Err((err, vm.last_error_span)),
    }
}
