use crate::debugger::VMDebugger;
use crate::diagnostics::VMProfiler;
use crate::error::VMError;
use crate::frame::CallFrame;
use crate::heap::VMHeap;
use crate::native::NativeBridge;
use crate::stack::ValueStack;
use crate::value::VMValue;
use std::collections::HashMap;
use std::rc::Rc;
use techscript_bytecode::BytecodeModule;
use techscript_runtime::RuntimeValue;

/// TechScript virtual machine execution state.
pub struct VM {
    pub module: BytecodeModule,
    pub stack: ValueStack,
    pub frames: Vec<CallFrame>,
    pub globals: HashMap<String, RuntimeValue>,
    pub heap: VMHeap,
    pub native_bridge: NativeBridge,
    pub profiler: VMProfiler,
    pub debugger: VMDebugger,
    pub running: bool,
    pub ctx: techscript_runtime::RuntimeContext,
    pub last_error_span: Option<techscript_common::Span>,
    pub field_cache: HashMap<(u32, usize), (usize, RuntimeValue)>,
    pub global_slots: Vec<VMValue>,
    pub global_set: Vec<bool>,
    pub global_is_fn: Vec<Option<u32>>,
    pub fn_index_map: HashMap<String, u32>,
    pub fn_names: Vec<String>,
    pub call_cache: HashMap<(u32, usize), u32>,
    pub threads_spawned: bool,
}

impl VM {
    /// Creates a VM state around a bytecode module with default configuration.
    pub fn new(module: BytecodeModule) -> Self {
        Self::with_config(
            module,
            techscript_runtime::context::RuntimeConfig::default(),
        )
    }

    /// Creates a VM state around a bytecode module with explicit runtime configuration.
    pub fn with_config(
        module: BytecodeModule,
        config: techscript_runtime::context::RuntimeConfig,
    ) -> Self {
        let mut fn_index_map = HashMap::with_capacity(module.functions.len());
        let mut fn_names = Vec::with_capacity(module.functions.len());
        for (idx, f) in module.functions.iter().enumerate() {
            fn_index_map.insert(f.name.clone(), idx as u32);
            fn_names.push(f.name.clone());
        }
        let g_len = module.globals.len();
        let global_is_fn: Vec<Option<u32>> = module
            .globals
            .iter()
            .map(|(name, _)| fn_index_map.get(name).copied())
            .collect();
        let mut vm = Self {
            module,
            stack: ValueStack::new(65536),
            frames: Vec::with_capacity(1024),
            globals: HashMap::new(),
            heap: VMHeap::new(),
            native_bridge: NativeBridge::new(),
            profiler: VMProfiler::new(),
            debugger: VMDebugger::new(),
            running: false,
            ctx: techscript_runtime::RuntimeContext::new(config),
            last_error_span: None,
            field_cache: HashMap::new(),
            global_slots: vec![VMValue::NULL; g_len],
            global_set: vec![false; g_len],
            global_is_fn,
            fn_index_map,
            fn_names,
            call_cache: HashMap::new(),
            threads_spawned: false,
        };
        vm.initialize_std();
        let module_for_trampoline = vm.module.clone();
        vm.ctx.callable_invoker = Some(Rc::new(move |ctx, callee, args| {
            let (func_name, upvalues) = match callee {
                RuntimeValue::Str(name) => (name.clone(), Vec::new()),
                RuntimeValue::Closure {
                    func_name,
                    upvalues,
                } => (func_name.clone(), upvalues.clone()),
                other => {
                    return Err(techscript_runtime::error::RuntimeError::new(
                        techscript_runtime::error::RuntimeErrorKind::TypeMismatch {
                            expected: "Function or Closure".to_string(),
                            found: other.runtime_type().to_string(),
                        },
                        None,
                        None,
                    ))
                }
            };
            let target_idx = module_for_trampoline
                .functions
                .iter()
                .position(|f| f.name == func_name)
                .ok_or_else(|| {
                    techscript_runtime::error::RuntimeError::new(
                        techscript_runtime::error::RuntimeErrorKind::UndefinedVariable(
                            func_name.clone(),
                        ),
                        None,
                        None,
                    )
                })?;
            let mut sub_vm = VM::with_config(module_for_trampoline.clone(), ctx.config.clone());
            sub_vm.ctx.resources = std::sync::Arc::clone(&ctx.resources);
            sub_vm.ctx.script_args = ctx.script_args.clone();
            let local_count = sub_vm.module.functions[target_idx].local_count as usize;
            for arg in args {
                let v = VMValue::from_runtime(&arg, &mut sub_vm.heap);
                sub_vm.stack.push(v).map_err(|e| {
                    techscript_runtime::error::RuntimeError::new(
                        techscript_runtime::error::RuntimeErrorKind::InvalidOperation(
                            e.to_string(),
                        ),
                        None,
                        None,
                    )
                })?;
            }
            while sub_vm.stack.len() < local_count {
                sub_vm.stack.push(VMValue::NULL).map_err(|e| {
                    techscript_runtime::error::RuntimeError::new(
                        techscript_runtime::error::RuntimeErrorKind::InvalidOperation(
                            e.to_string(),
                        ),
                        None,
                        None,
                    )
                })?;
            }
            sub_vm.frames.push(CallFrame::with_upvalues(
                target_idx as u32,
                0,
                upvalues,
            ));
            sub_vm.running = true;
            sub_vm.execute_loop().map_err(|e| {
                techscript_runtime::error::RuntimeError::new(
                    techscript_runtime::error::RuntimeErrorKind::InvalidOperation(e.to_string()),
                    None,
                    None,
                )
            })
        }));

        let module_for_spawn = vm.module.clone();
        vm.ctx.thread_spawner = Some(Rc::new(move |ctx, callee, shared_args| {
            let (func_name, shared_upvalues) = match callee {
                RuntimeValue::Str(name) => (name.clone(), Vec::new()),
                RuntimeValue::Closure {
                    func_name,
                    upvalues,
                } => {
                    let mut svs = Vec::with_capacity(upvalues.len());
                    for u in upvalues {
                        svs.push(techscript_runtime::value::SharedValue::from_runtime(
                            &u.borrow(),
                        )?);
                    }
                    (func_name.clone(), svs)
                }
                other => {
                    return Err(techscript_runtime::error::RuntimeError::new(
                        techscript_runtime::error::RuntimeErrorKind::TypeMismatch {
                            expected: "Function or Closure".to_string(),
                            found: other.runtime_type().to_string(),
                        },
                        None,
                        None,
                    ))
                }
            };
            let target_idx = module_for_spawn
                .functions
                .iter()
                .position(|f| f.name == func_name)
                .ok_or_else(|| {
                    techscript_runtime::error::RuntimeError::new(
                        techscript_runtime::error::RuntimeErrorKind::UndefinedVariable(
                            func_name.clone(),
                        ),
                        None,
                        None,
                    )
                })?;

            let module_clone = module_for_spawn.clone();
            let config_clone = ctx.config.clone();
            let resources_clone = std::sync::Arc::clone(&ctx.resources);
            let shared_globals_arc = std::sync::Arc::clone(&ctx.shared_user_globals);
            let globals_snapshot = shared_globals_arc.lock().unwrap().clone();
            let script_args_clone = ctx.script_args.clone();

            Ok(std::thread::spawn(move || {
                let mut config_with_args = config_clone;
                config_with_args.script_args = Some(script_args_clone);
                let mut sub_vm = VM::with_config(module_clone, config_with_args);
                sub_vm.ctx.resources = resources_clone;
                sub_vm.ctx.shared_user_globals = shared_globals_arc;
                for (name, sv) in globals_snapshot {
                    let val = sv.into_runtime();
                    let vm_val = VMValue::from_runtime(&val, &mut sub_vm.heap);
                    for (idx, (g_name, _)) in sub_vm.module.globals.iter().enumerate() {
                        if g_name == &name {
                            sub_vm.global_slots[idx] = vm_val;
                            sub_vm.global_set[idx] = true;
                        }
                    }
                    sub_vm.globals.insert(name, val);
                }
                sub_vm.threads_spawned = true;
                let local_count = sub_vm.module.functions[target_idx].local_count as usize;
                for arg in shared_args {
                    let v = VMValue::from_runtime(&arg.into_runtime(), &mut sub_vm.heap);
                    if let Err(e) = sub_vm.stack.push(v) {
                        return Err(e.to_string());
                    }
                }
                while sub_vm.stack.len() < local_count {
                    if let Err(e) = sub_vm.stack.push(VMValue::NULL) {
                        return Err(e.to_string());
                    }
                }
                let upvalues = shared_upvalues
                    .into_iter()
                    .map(|sv| Rc::new(std::cell::RefCell::new(sv.into_runtime())))
                    .collect();
                sub_vm.frames.push(CallFrame::with_upvalues(
                    target_idx as u32,
                    0,
                    upvalues,
                ));
                sub_vm.running = true;
                sub_vm.execute_loop().map(|_| ()).map_err(|e| e.to_string())
            }))
        }));
        vm
    }

    pub(crate) fn initialize_std(&mut self) {
        let stdlib = techscript_stdlib::StdlibRegistry::new();
        // Register standard namespace map
        self.globals
            .insert("std".to_string(), stdlib.construct_std_namespace());
        // Collect all module short names so we can avoid name collisions
        let mut module_names = std::collections::HashSet::new();
        for module in stdlib.modules.values() {
            let short_name = module
                .name
                .strip_prefix("std.")
                .unwrap_or(&module.name)
                .to_string();
            module_names.insert(short_name.clone());
            let mut entries = indexmap::IndexMap::new();
            for (func_name, func) in &module.exports {
                entries.insert(func_name.clone(), RuntimeValue::Function(Rc::clone(func)));
            }
            for (const_name, const_val) in &module.constants {
                entries.insert(const_name.clone(), const_val.clone());
            }
            if short_name == "env" {
                let args_list: Vec<RuntimeValue> = self
                    .ctx
                    .script_args
                    .iter()
                    .cloned()
                    .map(RuntimeValue::Str)
                    .collect();
                entries.insert(
                    "args".to_string(),
                    RuntimeValue::List {
                        items: std::rc::Rc::new(std::cell::RefCell::new(args_list)),
                        is_const: false,
                    },
                );
            }
            self.globals.insert(
                short_name.clone(),
                RuntimeValue::new_module_map(short_name, entries),
            );
        }
        // Register individual function exports globally, skipping names that shadow module maps or user functions
        for module in stdlib.modules.values() {
            for (func_name, func) in &module.exports {
                if module_names.contains(func_name)
                    || self.module.functions.iter().any(|f| f.name == *func_name)
                {
                    continue;
                }
                self.globals
                    .insert(func_name.clone(), RuntimeValue::Function(Rc::clone(func)));
            }
        }
        // Register core runtime built-in functions (to_str, to_int, len, range, print, etc.)
        for (name, func) in self.ctx.registry.iter() {
            self.globals
                .insert(name.to_string(), RuntimeValue::Function(Rc::clone(func)));
        }
    }

    /// Evaluates bytecode from the entry module's entry function block.
    pub fn run(&mut self) -> Result<RuntimeValue, VMError> {
        self.running = true;

        // Push entry frame representing entry function (e.g. main)
        let mut main_idx = self.module.entry_idx;

        // Override entrypoint to user-defined main function if declared
        for (i, func) in self.module.functions.iter().enumerate() {
            if i > 0 && func.name == "main" {
                main_idx = i as u32;
                break;
            }
        }

        if (main_idx as usize) >= self.module.functions.len() {
            return Err(VMError::InvalidFunction(main_idx));
        }

        let main_frame = CallFrame::new(main_idx, 0);
        self.frames.push(main_frame);

        // Run dispatch cycle
        self.execute_loop()
    }
}
