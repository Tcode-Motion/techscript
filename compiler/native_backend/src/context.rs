//! Execution context for natively compiled TechScript code.
//!
//! The first four fields are a `#[repr(C)]` header read directly by JIT code:
//! `globals_ptr` (offset 0), `consts_ptr` (offset 8), `depth` (offset 16),
//! `jmp_buf` (offset 24). Do not reorder them.

use std::collections::HashMap;
use std::rc::Rc;

use techscript_ast::LiteralVal;
use techscript_ir::Module;
use techscript_runtime::context::RuntimeConfig;
use techscript_runtime::error::{RuntimeError, RuntimeErrorKind};
use techscript_runtime::{RuntimeContext, RuntimeValue};
use techscript_vm::heap::VMHeap;
use techscript_vm::value::VMValue;
use techscript_vm::NativeBridge;

use crate::runtime_fns::JmpBuf;
use crate::{NativeErrorKind, NativeRuntimeError};

/// Magic global ids used by the IR for built-in functions (mirrors the VM).
pub const GLOBAL_FSTRING_CONCAT: u32 = 996;
pub const GLOBAL_ASK: u32 = 997;
pub const GLOBAL_RANGE: u32 = 998;
pub const GLOBAL_SAY: u32 = 999;

/// Precomputed per-module tables shared by context setup and code generation.
pub struct ModulePlan {
    /// Distinct literal constants in first-appearance order.
    pub const_lits: Vec<LiteralVal>,
    /// Maps a literal's debug representation to its index in `const_lits`.
    pub const_index: HashMap<String, u32>,
    /// Distinct field names in first-appearance order.
    pub field_names: Vec<String>,
    /// Maps a field name to its index in `field_names`.
    pub field_index: HashMap<String, u32>,
}

fn lit_key(lit: &LiteralVal) -> String {
    format!("{:?}", lit)
}

/// Builds the constant and field-name tables for a module.
pub fn plan_module(module: &Module) -> ModulePlan {
    let mut plan = ModulePlan {
        const_lits: Vec::new(),
        const_index: HashMap::new(),
        field_names: Vec::new(),
        field_index: HashMap::new(),
    };
    let mut add_const = |plan: &mut ModulePlan, lit: &LiteralVal| {
        let key = lit_key(lit);
        if !plan.const_index.contains_key(&key) {
            plan.const_index.insert(key, plan.const_lits.len() as u32);
            plan.const_lits.push(lit.clone());
        }
    };
    let mut add_field = |plan: &mut ModulePlan, name: &str| {
        if !plan.field_index.contains_key(name) {
            plan.field_index
                .insert(name.to_string(), plan.field_names.len() as u32);
            plan.field_names.push(name.to_string());
        }
    };

    for (_, lit) in &module.constants {
        add_const(&mut plan, lit);
    }
    for func in &module.functions {
        for block in &func.blocks {
            for inst in &block.instructions {
                if let techscript_ir::instruction::Op::Constant(lit) = &inst.op {
                    add_const(&mut plan, lit);
                }
                let mut vals = Vec::new();
                crate::collect_values(&inst.op, &mut vals);
                for v in vals {
                    if let techscript_ir::Value::Const(lit) = v {
                        add_const(&mut plan, lit);
                    }
                }
                match &inst.op {
                    techscript_ir::instruction::Op::FieldLoad { field, .. }
                    | techscript_ir::instruction::Op::FieldStore { field, .. } => {
                        add_field(&mut plan, field);
                    }
                    _ => {}
                }
            }
            // Constants also appear in terminator operands (return values,
            // branch conditions, throws); plan those too.
            if let Some(term) = &block.terminator {
                use techscript_ir::instruction::TerminatorKind;
                let term_vals: Vec<&techscript_ir::Value> = match &term.kind {
                    TerminatorKind::Return(v) => v.iter().collect(),
                    TerminatorKind::Throw(v) => vec![v],
                    TerminatorKind::ConditionalJump { cond, .. } => vec![cond],
                    _ => Vec::new(),
                };
                for v in term_vals {
                    if let techscript_ir::Value::Const(lit) = v {
                        add_const(&mut plan, lit);
                    }
                }
            }
        }
    }
    plan
}

#[repr(C)]
pub struct NativeContext {
    // ---- JIT-visible header (fixed offsets, do not reorder) ----
    pub globals_ptr: *mut u64,
    pub consts_ptr: *const u64,
    pub depth: u64,
    pub jmp_buf: *mut JmpBuf,
    // ---- Rust-side state ----
    pub heap: VMHeap,
    pub rt: RuntimeContext,
    pub env: HashMap<String, RuntimeValue>,
    pub bridge: NativeBridge,
    pub globals_words: Vec<u64>,
    pub const_words: Vec<u64>,
    pub jmp_buf_storage: Box<JmpBuf>,
    /// Global id -> function index for globals whose VM resolution reaches
    /// the user-function branch (safe for direct native calls).
    pub direct_globals: HashMap<u32, u32>,
    pub field_names: Vec<String>,
    pub fn_names: Vec<String>,
    pub fn_index: HashMap<String, u32>,
    /// (min_arity, param_count, name) per function index.
    pub fn_arities: Vec<(u32, u32, String)>,
    /// Finalized JIT entry points per function index (0 until compiled).
    pub fn_ptrs: Vec<usize>,
    pub error: Option<NativeRuntimeError>,
}

impl NativeContext {
    /// Builds the runtime environment for a module. Mirrors the VM's
    /// environment construction (`VM::initialize_std` + `LoadGlobal`
    /// resolution order: environment map, then user functions, then the
    /// native bridge name table).
    pub fn new(module: &Module, plan: &ModulePlan, config: RuntimeConfig) -> Box<NativeContext> {
        let rt = RuntimeContext::new(config);
        let mut ctx = Box::new(NativeContext {
            globals_ptr: std::ptr::null_mut(),
            consts_ptr: std::ptr::null(),
            depth: 0,
            jmp_buf: std::ptr::null_mut(),
            heap: VMHeap::new(),
            env: HashMap::new(),
            bridge: NativeBridge::new(),
            globals_words: Vec::new(),
            const_words: Vec::new(),
            jmp_buf_storage: Box::new(JmpBuf::zeroed()),
            direct_globals: HashMap::new(),
            field_names: plan.field_names.clone(),
            fn_names: module.functions.iter().map(|f| f.name.clone()).collect(),
            fn_index: module
                .functions
                .iter()
                .enumerate()
                .map(|(i, f)| (f.name.clone(), i as u32))
                .collect(),
            fn_arities: module
                .functions
                .iter()
                .map(|f| (f.min_arity, f.params.len() as u32, f.name.clone()))
                .collect(),
            fn_ptrs: vec![0; module.functions.len()],
            error: None,
            rt,
        });
        ctx.jmp_buf = ctx.jmp_buf_storage.as_mut();
        ctx.initialize_env(module);
        // Constants table (heap allocations happen here, before execution).
        ctx.const_words = plan
            .const_lits
            .iter()
            .map(|lit| VMValue::from_literal(lit, &mut ctx.heap).0)
            .collect();
        // Globals word array.
        let mut size = 1000usize;
        for (gid, _, _) in &module.globals {
            size = size.max(gid.0 as usize + 1);
        }
        let mut words = vec![VMValue::NULL.0; size];
        for (gid, name, _) in &module.globals {
            if !ctx.env.contains_key(name) {
                if let Some(&fn_idx) = ctx.fn_index.get(name) {
                    ctx.direct_globals.insert(gid.0, fn_idx);
                }
            }
            words[gid.0 as usize] = ctx.resolve_global_name(name);
        }
        for (gid, name) in [
            (GLOBAL_FSTRING_CONCAT, "fstring_concat"),
            (GLOBAL_ASK, "ask"),
            (GLOBAL_RANGE, "range"),
            (GLOBAL_SAY, "say"),
        ] {
            words[gid as usize] = ctx.resolve_global_name(name);
        }
        ctx.globals_words = words;
        ctx.globals_ptr = ctx.globals_words.as_mut_ptr();
        ctx.consts_ptr = ctx.const_words.as_ptr();
        ctx
    }

    /// Mirrors `VM::initialize_std`.
    fn initialize_env(&mut self, module: &Module) {
        let stdlib = techscript_stdlib::StdlibRegistry::new();
        self.env
            .insert("std".to_string(), stdlib.construct_std_namespace());
        let mut module_names = std::collections::HashSet::new();
        for module_def in stdlib.modules.values() {
            let short_name = module_def
                .name
                .strip_prefix("std.")
                .unwrap_or(&module_def.name)
                .to_string();
            module_names.insert(short_name.clone());
            let mut entries = indexmap::IndexMap::new();
            for (func_name, func) in &module_def.exports {
                entries.insert(func_name.clone(), RuntimeValue::Function(Rc::clone(func)));
            }
            for (const_name, const_val) in &module_def.constants {
                entries.insert(const_name.clone(), const_val.clone());
            }
            if short_name == "env" {
                // Canonical `env.args`: the List of script arguments.
                let args_list: Vec<RuntimeValue> = self
                    .rt
                    .script_args
                    .iter()
                    .cloned()
                    .map(RuntimeValue::Str)
                    .collect();
                entries.insert(
                    "args".to_string(),
                    RuntimeValue::List {
                        items: Rc::new(std::cell::RefCell::new(args_list)),
                        is_const: false,
                    },
                );
            }
            self.env.insert(
                short_name.clone(),
                RuntimeValue::new_module_map(short_name, entries),
            );
        }
        // Individual function exports, skipping names that shadow module maps
        // or user functions.
        for module_def in stdlib.modules.values() {
            for (func_name, func) in &module_def.exports {
                if module_names.contains(func_name)
                    || module.functions.iter().any(|f| &f.name == func_name)
                {
                    continue;
                }
                self.env
                    .insert(func_name.clone(), RuntimeValue::Function(Rc::clone(func)));
            }
        }
        // Core runtime built-in functions (say, ask, length, range, ...).
        let registry_fns: Vec<(String, Rc<dyn techscript_runtime::Callable>)> = self
            .rt
            .registry
            .iter()
            .map(|(n, f)| (n.to_string(), Rc::clone(f)))
            .collect();
        for (name, func) in registry_fns {
            self.env.insert(name, RuntimeValue::Function(func));
        }
    }

    /// Resolves a global name to its initial word, in the VM's order:
    /// environment map, then user function, then native bridge marker.
    fn resolve_global_name(&mut self, name: &str) -> u64 {
        if let Some(val) = self.env.get(name).cloned() {
            return VMValue::from_runtime(&val, &mut self.heap).0;
        }
        if let Some(&idx) = self.fn_index.get(name) {
            return VMValue::fn_ref(idx).0;
        }
        if self.bridge.has_function(name) {
            let val = RuntimeValue::Str(name.to_string());
            return VMValue::from_runtime(&val, &mut self.heap).0;
        }
        VMValue::NULL.0
    }

    /// Converts a word to a `RuntimeValue` (VM semantics).
    #[inline]
    pub fn to_rt(&self, word: u64) -> RuntimeValue {
        VMValue(word).to_runtime(&self.heap, &self.fn_names)
    }

    /// Converts a `RuntimeValue` to a word (VM semantics).
    #[inline]
    pub fn from_rt(&mut self, val: &RuntimeValue) -> u64 {
        VMValue::from_runtime(val, &mut self.heap).0
    }

    /// Records a runtime error (first one wins).
    pub fn set_error(&mut self, kind: NativeErrorKind, message: String) {
        if self.error.is_none() {
            self.error = Some(NativeRuntimeError { kind, message });
        }
    }

    /// Removes and returns the recorded runtime error, if any.
    pub fn take_error(&mut self) -> Option<NativeRuntimeError> {
        self.error.take()
    }

    /// Installs the callback stdlib functions use to invoke user functions.
    ///
    /// Divergence from the VM: the VM's invoker creates a fresh sub-VM with
    /// fresh globals; this invoker calls the natively compiled function on
    /// this same context, so callbacks observe and mutate the caller's
    /// globals and heap. Closures with captured variables are rejected here
    /// (modules constructing them are classified unsupported before codegen).
    pub fn install_callable_invoker(&mut self) {
        let ctx_addr = self as *mut NativeContext as usize;
        self.rt.callable_invoker = Some(Rc::new(move |_ctx, callee, args| {
            let (func_name, upvalues) = match callee {
                RuntimeValue::Str(name) => (name.clone(), Vec::new()),
                RuntimeValue::Closure {
                    func_name,
                    upvalues,
                } => (func_name.clone(), upvalues.clone()),
                RuntimeValue::Function(func) => return func.call(_ctx, args),
                other => {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "Function or Closure".to_string(),
                            found: other.runtime_type().to_string(),
                        },
                        None,
                        None,
                    ))
                }
            };
            if !upvalues.is_empty() {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidOperation(
                        "closures with captured variables are not supported by the native backend"
                            .to_string(),
                    ),
                    None,
                    None,
                ));
            }
            unsafe {
                let ctx_ptr = ctx_addr as *mut NativeContext;
                let ctx = &mut *ctx_ptr;
                let idx = ctx.fn_index.get(&func_name).copied().ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::UndefinedVariable(func_name.clone()),
                        None,
                        None,
                    )
                })?;
                let words: Vec<u64> = args.iter().map(|arg| ctx.from_rt(arg)).collect();
                let result = crate::runtime_fns::call_user(ctx_ptr, idx, &words);
                if let Some(err) = ctx.take_error() {
                    let kind = match err.kind {
                        NativeErrorKind::DivisionByZero => RuntimeErrorKind::DivisionByZero,
                        NativeErrorKind::StackOverflow => RuntimeErrorKind::StackOverflow,
                        NativeErrorKind::TypeError => RuntimeErrorKind::TypeMismatch {
                            expected: "compatible value".to_string(),
                            found: err.message.clone(),
                        },
                        NativeErrorKind::Runtime => {
                            RuntimeErrorKind::InvalidOperation(err.message.clone())
                        }
                    };
                    return Err(RuntimeError::new(kind, None, None));
                }
                Ok(ctx.to_rt(result))
            }
        }));
    }
}
