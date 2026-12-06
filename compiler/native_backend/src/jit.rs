//! JIT module construction and the execution driver.

use cranelift_jit::{JITBuilder, JITModule};
use techscript_ir::Module as IrModule;
use techscript_runtime::context::RuntimeConfig;
use techscript_runtime::value::RuntimeValue;
use techscript_vm::value::VMValue;

use crate::codegen::{compile_module, declare_helpers, make_isa};
use crate::context::{plan_module, NativeContext};
use crate::runtime_fns::*;
use crate::{unsupported_reasons, NativeError, NativeErrorKind, NativeRuntimeError};

type UserFn = unsafe extern "C" fn(
    *mut NativeContext,
    u64,
    u64,
    u64,
    u64,
    u64,
    u64,
    u64,
    u64,
) -> u64;

/// Compiles the module with Cranelift and runs its entry function.
pub fn execute_module(
    ir: &IrModule,
    config: RuntimeConfig,
) -> Result<RuntimeValue, NativeError> {
    let reasons = unsupported_reasons(ir);
    if !reasons.is_empty() {
        return Err(NativeError::Unsupported(reasons));
    }
    let plan = plan_module(ir);
    let mut ctx = NativeContext::new(ir, &plan, config);
    ctx.install_callable_invoker();

    let mut builder = JITBuilder::with_isa(make_isa(), cranelift_module::default_libcall_names());
    builder.symbol("tsn_add", tsn_add as *const u8);
    builder.symbol("tsn_sub", tsn_sub as *const u8);
    builder.symbol("tsn_mul", tsn_mul as *const u8);
    builder.symbol("tsn_div", tsn_div as *const u8);
    builder.symbol("tsn_mod", tsn_mod as *const u8);
    builder.symbol("tsn_intdiv", tsn_intdiv as *const u8);
    builder.symbol("tsn_pow", tsn_pow as *const u8);
    builder.symbol("tsn_neg", tsn_neg as *const u8);
    builder.symbol("tsn_cmp", tsn_cmp as *const u8);
    builder.symbol("tsn_index_load", tsn_index_load as *const u8);
    builder.symbol("tsn_index_store", tsn_index_store as *const u8);
    builder.symbol("tsn_field_load", tsn_field_load as *const u8);
    builder.symbol("tsn_field_store", tsn_field_store as *const u8);
    builder.symbol("tsn_make_list", tsn_make_list as *const u8);
    builder.symbol("tsn_make_map", tsn_make_map as *const u8);
    builder.symbol("tsn_call", tsn_call as *const u8);
    builder.symbol("tsn_from_i64", tsn_from_i64 as *const u8);
    builder.symbol("tsn_fail_depth", tsn_fail_depth as *const u8);

    let mut module = JITModule::new(builder);
    let helpers = declare_helpers(&mut module)?;
    compile_module(&mut module, ir, &plan, &helpers, &mut ctx)?;

    let entry_idx = ir
        .functions
        .iter()
        .position(|f| f.name == "__entry__")
        .ok_or_else(|| {
            NativeError::Compile("module has no __entry__ function".to_string())
        })?;
    let entry_ptr = ctx.fn_ptrs[entry_idx];
    if entry_ptr == 0 {
        return Err(NativeError::Compile(
            "entry function not compiled".to_string(),
        ));
    }
    let entry_fn: UserFn = unsafe { std::mem::transmute(entry_ptr) };
    let ctx_addr = (&mut *ctx) as *mut NativeContext as usize;

    // Run on a worker thread with a large stack (deep recursion must hit the
    // language-level 1000-frame limit, not the OS stack), under a setjmp
    // guard so runtime errors longjmp back here.
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || unsafe {
            let ctx_ptr = ctx_addr as *mut NativeContext;
            let jb = (*ctx_ptr).jmp_buf;
            if jb.is_null() {
                return None;
            }
            if setjmp(&mut *jb) == 0 {
                Some(entry_fn(ctx_ptr, 0, 0, 0, 0, 0, 0, 0, 0))
            } else {
                None
            }
        })
        .map_err(|e| {
            NativeError::Runtime(NativeRuntimeError {
                kind: NativeErrorKind::Runtime,
                message: format!("failed to spawn native thread: {}", e),
            })
        })?;
    let outcome = handle.join().map_err(|_| {
        NativeError::Runtime(NativeRuntimeError {
            kind: NativeErrorKind::Runtime,
            message: "native execution panicked".to_string(),
        })
    })?;

    match outcome {
        Some(word) => Ok(ctx.to_rt(word)),
        None => {
            let err = ctx.take_error().unwrap_or_else(|| NativeRuntimeError {
                kind: NativeErrorKind::Runtime,
                message: "native execution failed".to_string(),
            });
            Err(NativeError::Runtime(err))
        }
    }
}
