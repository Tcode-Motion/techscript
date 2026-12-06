//! # TechScript Cranelift Native Backend
//!
//! Lowers the compiler IR (`techscript_ir::Module`) to machine code with
//! Cranelift and executes it in-process (JIT). Values use the exact NaN-boxed
//! word representation of the bytecode VM (`techscript_vm::value::VMValue`),
//! and every dynamic operation that is not inlined delegates to Rust runtime
//! helpers that mirror the VM executor's semantics on `RuntimeValue`.
//!
//! Support rule: a module is either fully supported (every function lowers)
//! or the whole module is reported as [`NativeError::Unsupported`] and the
//! caller falls back to the VM. The native path never guesses at semantics
//! it does not implement.

mod codegen;
mod context;
mod jit;
mod runtime_fns;

pub use context::NativeContext;
pub use jit::execute_module;

use techscript_ir::instruction::{Op, TerminatorKind};
use techscript_ir::Module;
use techscript_syntax::TokenKind;

/// Errors produced by the native backend.
#[derive(Debug)]
pub enum NativeError {
    /// The module uses constructs this backend does not implement yet.
    /// Carries human-readable reasons. The caller should run the VM instead.
    Unsupported(Vec<String>),
    /// A runtime error with VM-compatible classification.
    Runtime(NativeRuntimeError),
    /// Cranelift compilation failed (internal error, not a user program fault).
    Compile(String),
}

/// Runtime error kinds, mirroring the VM error categories the CLI maps to
/// diagnostic codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeErrorKind {
    DivisionByZero,
    TypeError,
    StackOverflow,
    Runtime,
}

#[derive(Debug, Clone)]
pub struct NativeRuntimeError {
    pub kind: NativeErrorKind,
    pub message: String,
}

impl std::fmt::Display for NativeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NativeError::Unsupported(reasons) => {
                write!(f, "native backend: unsupported module: {}", reasons.join("; "))
            }
            NativeError::Runtime(e) => write!(f, "{}", e.message),
            NativeError::Compile(m) => write!(f, "native backend compile error: {}", m),
        }
    }
}

impl std::error::Error for NativeError {}

/// Maximum number of parameters a natively compiled function may take
/// (fixed calling convention: context pointer + 8 argument words).
pub const MAX_NATIVE_PARAMS: usize = 8;

/// Analyses a module and returns the list of reasons it cannot be compiled
/// natively. An empty list means the module is fully supported.
pub fn unsupported_reasons(module: &Module) -> Vec<String> {
    let mut reasons: Vec<String> = Vec::new();
    let mut push = |r: String| {
        if !reasons.contains(&r) {
            reasons.push(r);
        }
    };

    if !module.dsl_blocks.is_empty() {
        push("module contains DSL blocks".to_string());
    }
    for (_, name, _) in &module.globals {
        if name == "thread" || name == "spawn_async" {
            push(format!(
                "module global '{}' requires the VM (threads/async)",
                name
            ));
        }
    }

    for func in &module.functions {
        if func.params.len() > MAX_NATIVE_PARAMS {
            push(format!(
                "function '{}' has {} parameters (max {})",
                func.name,
                func.params.len(),
                MAX_NATIVE_PARAMS
            ));
        }
        for block in &func.blocks {
            for inst in &block.instructions {
                if let Op::FieldLoad { field, .. } | Op::FieldStore { field, .. } = &inst.op {
                    if field == "spawn" {
                        push("thread.spawn requires the VM".to_string());
                    }
                }
                match &inst.op {
                    Op::Try { .. } => push("try/catch (Op::Try)".to_string()),
                    Op::EndTry => push("try/catch (Op::EndTry)".to_string()),
                    Op::MakeDslBlock { .. } => push("DSL blocks (Op::MakeDslBlock)".to_string()),
                    Op::AllocCell(_) => push("closures (Op::AllocCell)".to_string()),
                    Op::LoadCell(_) => push("closures (Op::LoadCell)".to_string()),
                    Op::StoreCell { .. } => push("closures (Op::StoreCell)".to_string()),
                    Op::LoadUpvalue(_) => push("closures (Op::LoadUpvalue)".to_string()),
                    Op::StoreUpvalue { .. } => push("closures (Op::StoreUpvalue)".to_string()),
                    Op::LoadUpvalueCell(_) => push("closures (Op::LoadUpvalueCell)".to_string()),
                    Op::MakeClosure { .. } => push("closures (Op::MakeClosure)".to_string()),
                    Op::MakeStruct { .. } => push("struct construction (Op::MakeStruct)".to_string()),
                    Op::MakeModel { .. } => push("model construction (Op::MakeModel)".to_string()),
                    Op::MakeEnum { .. } => push("enum construction (Op::MakeEnum)".to_string()),
                    Op::Cast { .. } => push("casts (Op::Cast)".to_string()),
                    Op::UnaryOp { op, .. } if *op == TokenKind::Await => {
                        push("await expressions".to_string())
                    }
                    Op::Call { args, .. } if args.len() > MAX_NATIVE_PARAMS => {
                        push(format!(
                            "call with {} arguments (max {})",
                            args.len(),
                            MAX_NATIVE_PARAMS
                        ))
                    }
                    _ => {}
                }
                // DSL block operands anywhere in an instruction's values.
                let mut vals: Vec<&techscript_ir::Value> = Vec::new();
                collect_values(&inst.op, &mut vals);
                if vals
                    .iter()
                    .any(|v| matches!(v, techscript_ir::Value::DslBlock { .. }))
                {
                    push("DSL block operands".to_string());
                }
            }
            if let Some(term) = &block.terminator {
                if matches!(term.kind, TerminatorKind::Throw(_)) {
                    push("throw statements".to_string());
                }
            }
        }
    }
    reasons
}

/// Returns true when the module can be compiled natively in full.
pub fn is_supported(module: &Module) -> bool {
    unsupported_reasons(module).is_empty()
}

pub(crate) fn collect_values<'a>(op: &'a Op, out: &mut Vec<&'a techscript_ir::Value>) {
    use techscript_ir::Value;
    match op {
        Op::Load(v) => out.push(v),
        Op::Store { target, value } => {
            out.push(target);
            out.push(value);
        }
        Op::Move { value, .. } => out.push(value),
        Op::BinaryOp { left, right, .. } | Op::Compare { left, right, .. } => {
            out.push(left);
            out.push(right);
        }
        Op::UnaryOp { right, .. } => out.push(right),
        Op::Phi(entries) => {
            for (_, v) in entries {
                out.push(v);
            }
        }
        Op::Call { callee, args } => {
            out.push(callee);
            for a in args {
                out.push(a);
            }
        }
        Op::FieldLoad { base, .. } => out.push(base),
        Op::FieldStore { base, value, .. } => {
            out.push(base);
            out.push(value);
        }
        Op::IndexLoad { base, index } => {
            out.push(base);
            out.push(index);
        }
        Op::IndexStore { base, index, value } => {
            out.push(base);
            out.push(index);
            out.push(value);
        }
        Op::MakeStruct { fields, .. } | Op::MakeModel { fields, .. } => {
            for (_, v) in fields {
                out.push(v);
            }
        }
        Op::MakeEnum { value, .. } => {
            if let Some(v) = value {
                out.push(v);
            }
        }
        Op::MakeList(elems) => {
            for v in elems {
                out.push(v);
            }
        }
        Op::MakeMap(entries) => {
            for (k, v) in entries {
                out.push(k);
                out.push(v);
            }
        }
        Op::Cast { value, .. } => out.push(value),
        Op::MakeDslBlock {
            args,
            properties,
            children,
            ..
        } => {
            for v in args {
                out.push(v);
            }
            for (_, v) in properties {
                if let Some(v) = v {
                    out.push(v);
                }
            }
            for v in children {
                out.push(v);
            }
        }
        Op::AllocCell(v) | Op::LoadCell(v) => out.push(v),
        Op::StoreCell { cell, value } => {
            out.push(cell);
            out.push(value);
        }
        Op::StoreUpvalue { value, .. } => out.push(value),
        Op::MakeClosure { captures, .. } => {
            for v in captures {
                out.push(v);
            }
        }
        Op::Constant(_) | Op::Allocate(_) | Op::Try { .. } | Op::EndTry | Op::LoadUpvalue(_)
        | Op::LoadUpvalueCell(_) | Op::NoOp => {}
        _ => {
            let _ = Value::Null;
        }
    }
}
