use crate::control_flow::{CallFrame, FlowSignal};
use crate::visitor::AstVisitor;
use indexmap::IndexMap;
use std::cell::RefCell;
use std::rc::Rc;
use techscript_ast::Program;
use techscript_runtime::{Environment, RuntimeConfig, RuntimeContext, RuntimeError, RuntimeValue};

/// Evaluates immutable AST nodes using the runtime crate.
pub struct Interpreter {
    pub ctx: RuntimeContext,
    pub env: Rc<RefCell<Environment>>,
    pub call_stack: Vec<CallFrame>,
    pub main_invoked: bool,
}

impl Default for Interpreter {
    fn default() -> Self {
        Self::new()
    }
}

impl Interpreter {
    /// Creates a new tree-walking interpreter using default configurations.
    pub fn new() -> Self {
        let config = RuntimeConfig::default();
        let ctx = RuntimeContext::new(config);
        let env = Rc::clone(&ctx.global_env);
        let mut interpreter = Self {
            ctx,
            env,
            call_stack: Vec::new(),
            main_invoked: false,
        };
        interpreter.initialize_stdlib();
        interpreter
    }

    /// Creates a new interpreter using custom configurations.
    pub fn with_config(config: RuntimeConfig) -> Self {
        let ctx = RuntimeContext::new(config);
        let env = Rc::clone(&ctx.global_env);
        let mut interpreter = Self {
            ctx,
            env,
            call_stack: Vec::new(),
            main_invoked: false,
        };
        interpreter.initialize_stdlib();
        interpreter
    }

    fn initialize_stdlib(&mut self) {
        let stdlib = techscript_stdlib::StdlibRegistry::new();
        // Define "std" namespace (std.math.sqrt(), etc.)
        self.env
            .borrow_mut()
            .define("std".to_string(), stdlib.construct_std_namespace(), true);
        // Define individual exported functions globally (sqrt(), randint(), etc.)
        for module in stdlib.modules.values() {
            for (func_name, func) in &module.exports {
                self.env.borrow_mut().define(
                    func_name.clone(),
                    RuntimeValue::Function(Rc::clone(func)),
                    false,
                );
            }
        }
        // v1.0.8: also bind each module as a top-level namespace so that
        // `math.sqrt(x)` and `random.randint(1,10)` work without `import`.
        for (mod_key, module) in &stdlib.modules {
            let short_name = mod_key.strip_prefix("std.").unwrap_or(mod_key.as_str());
            let mut module_map = IndexMap::new();
            for (func_name, func) in &module.exports {
                module_map.insert(func_name.clone(), RuntimeValue::Function(Rc::clone(func)));
            }
            for (const_name, const_val) in &module.constants {
                module_map.insert(const_name.clone(), const_val.clone());
            }
            if short_name == "env" {
                // Canonical `env.args`: the List of script arguments. This
                // engine-side insert is the ONLY registration of the name;
                // the stdlib deliberately does not export an `args` function.
                let args_list: Vec<RuntimeValue> = self
                    .ctx
                    .script_args
                    .iter()
                    .cloned()
                    .map(RuntimeValue::Str)
                    .collect();
                module_map.insert(
                    "args".to_string(),
                    RuntimeValue::List {
                        items: Rc::new(RefCell::new(args_list)),
                        is_const: false,
                    },
                );
            }
            self.env.borrow_mut().define(
                short_name.to_string(),
                RuntimeValue::new_module_map(short_name, module_map),
                true,
            );
        }
        // Bridge native-registry built-ins (type_of, len, range, to_int,
        // to_str, to_bool, to_float, assert, exit) into the global env so
        // they are callable as plain identifiers in TechScript code.
        // We collect into a Vec first to avoid holding an immutable borrow
        // on `self.ctx` while mutably borrowing `self.env`.
        let natives: Vec<(String, Rc<dyn techscript_runtime::Callable>)> = self
            .ctx
            .registry
            .iter()
            .map(|(name, func)| (name.to_string(), Rc::clone(func)))
            .collect();
        for (name, func) in natives {
            self.env
                .borrow_mut()
                .define(name, RuntimeValue::Function(func), true);
        }
    }

    fn install_thread_spawner(&mut self, program_arc: std::sync::Arc<Program>) {
        let env_ref = Rc::clone(&self.env);
        self.ctx.thread_spawner = Some(Rc::new(move |ctx, callee, shared_args| {
            let func_name = match callee {
                RuntimeValue::Function(f) => f.name().to_string(),
                RuntimeValue::Str(s) => s.clone(),
                other => {
                    return Err(RuntimeError::new(
                        techscript_runtime::RuntimeErrorKind::TypeMismatch {
                            expected: "Function".to_string(),
                            found: other.runtime_type().to_string(),
                        },
                        None,
                        None,
                    ))
                }
            };
            let prog = std::sync::Arc::clone(&program_arc);
            let config_clone = ctx.config.clone();
            let resources_clone = std::sync::Arc::clone(&ctx.resources);
            let script_args_clone = ctx.script_args.clone();
            let env_snapshot = env_ref.borrow().snapshot_sendable();
            Ok(std::thread::spawn(move || {
                let mut config_with_args = config_clone;
                config_with_args.script_args = Some(script_args_clone);
                let mut child = Interpreter::with_config(config_with_args);
                child.ctx.resources = resources_clone;
                child.install_thread_spawner(std::sync::Arc::clone(&prog));
                for (name, sv, is_const) in env_snapshot {
                    child
                        .env
                        .borrow_mut()
                        .define(name, sv.into_runtime(), is_const);
                }
                for stmt in &prog.statements {
                    if matches!(
                        stmt,
                        techscript_ast::Statement::FuncDecl(_)
                            | techscript_ast::Statement::StructDecl(_)
                            | techscript_ast::Statement::EnumDecl(_)
                            | techscript_ast::Statement::ModelDecl(_)
                            | techscript_ast::Statement::Import(_)
                    ) {
                        let _ = child.visit_statement(stmt);
                    }
                }
                let func_val = child
                    .env
                    .borrow()
                    .lookup(&func_name)
                    .map_err(|e| e.to_string())?;
                if let RuntimeValue::Function(f) = func_val {
                    let args: Vec<RuntimeValue> =
                        shared_args.into_iter().map(|s| s.into_runtime()).collect();
                    f.call(&mut child.ctx, args)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                } else {
                    Err(format!("'{}' is not a callable function", func_name))
                }
            }))
        }));
    }

    /// Evaluates the complete AST Program, returning the final output or RuntimeError.
    pub fn interpret(&mut self, program: &Program) -> Result<RuntimeValue, RuntimeError> {
        let program_arc = std::sync::Arc::new(program.clone());
        self.install_thread_spawner(program_arc);
        // Hoist top-level function declarations before executing statements (parity with VM)
        for stmt in &program.statements {
            if matches!(stmt, techscript_ast::Statement::FuncDecl(_)) {
                let _ = self.visit_statement(stmt)?;
            }
        }
        for stmt in &program.statements {
            if matches!(stmt, techscript_ast::Statement::FuncDecl(_)) {
                continue;
            }
            let signal = self.visit_statement(stmt)?;
            match signal {
                FlowSignal::Normal => {}
                FlowSignal::Return(val) => return Ok(val),
                FlowSignal::Break => {
                    return Err(RuntimeError::new(
                        techscript_runtime::RuntimeErrorKind::InvalidOperation(
                            "Break statement outside loop context".to_string(),
                        ),
                        Some(stmt.span()),
                        None,
                    ))
                }
                FlowSignal::Continue => {
                    return Err(RuntimeError::new(
                        techscript_runtime::RuntimeErrorKind::InvalidOperation(
                            "Continue statement outside loop context".to_string(),
                        ),
                        Some(stmt.span()),
                        None,
                    ))
                }
                FlowSignal::Throw(err) => return Err(err),
            }
        }

        // Auto-execute main function if defined in environment and hasn't been invoked yet
        if !self.main_invoked {
            let main_val = self.env.borrow().lookup("main");
            if let Ok(RuntimeValue::Function(main_func)) = main_val {
                self.main_invoked = true;
                self.call_stack.push(crate::control_flow::CallFrame::new(
                    "main".to_string(),
                    None,
                ));
                let res = main_func.call(&mut self.ctx, vec![]);
                self.call_stack.pop();
                return res;
            }
        }

        Ok(RuntimeValue::Null)
    }

    /// Executes closure actions within a temporary child environment frame.
    pub fn with_scope<F, T>(&mut self, child_env: Rc<RefCell<Environment>>, f: F) -> T
    where
        F: FnOnce(&mut Self) -> T,
    {
        let prev_env = Rc::clone(&self.env);
        self.env = child_env;
        let result = f(self);
        self.env = prev_env;
        result
    }
}
