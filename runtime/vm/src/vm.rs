use crate::debugger::VMDebugger;
use crate::diagnostics::VMProfiler;
use crate::error::VMError;
use crate::frame::CallFrame;
use crate::heap::VMHeap;
use crate::native::NativeBridge;
use crate::stack::ValueStack;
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
                sub_vm.stack.push(arg).map_err(|e| {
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
                sub_vm.stack.push(RuntimeValue::Null).map_err(|e| {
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
            let script_args_clone = ctx.script_args.clone();

            Ok(std::thread::spawn(move || {
                let mut sub_vm = VM::with_config(module_clone, config_clone);
                sub_vm.ctx.resources = resources_clone;
                sub_vm.ctx.script_args = script_args_clone;
                sub_vm.initialize_std();
                let local_count = sub_vm.module.functions[target_idx].local_count as usize;
                for arg in shared_args {
                    if sub_vm.stack.push(arg.into_runtime()).is_err() {
                        return;
                    }
                }
                while sub_vm.stack.len() < local_count {
                    if sub_vm.stack.push(RuntimeValue::Null).is_err() {
                        return;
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
                sub_vm.execute_loop().ok();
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
