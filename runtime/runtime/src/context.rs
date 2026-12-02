use crate::environment::Environment;
use crate::native_function::NativeRegistry;
use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Security capabilities for sandboxing standard library system APIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Capability {
    FileSystem,
    Environment,
    Process,
    Network,
}

/// Runtime configurations.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub strict_mode: bool,
    pub max_recursion_depth: usize,
    pub enable_assertions: bool,
    pub capabilities: HashSet<Capability>,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        let mut capabilities = HashSet::new();
        capabilities.insert(Capability::FileSystem);
        capabilities.insert(Capability::Environment);
        capabilities.insert(Capability::Process);
        capabilities.insert(Capability::Network);
        Self {
            strict_mode: false,
            max_recursion_depth: 1000,
            enable_assertions: true,
            capabilities,
        }
    }
}

/// Safe registry table mapping integer handles to OS and platform objects.
pub struct ResourceTable {
    next_id: u32,
    resources: HashMap<u32, Box<dyn Any>>,
}

impl Default for ResourceTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourceTable {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            resources: HashMap::new(),
        }
    }

    pub fn insert<T: Any>(&mut self, resource: T) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.resources.insert(id, Box::new(resource));
        id
    }

    pub fn get<T: Any>(&self, id: u32) -> Option<&T> {
        self.resources
            .get(&id)
            .and_then(|any| any.downcast_ref::<T>())
    }

    pub fn get_mut<T: Any>(&mut self, id: u32) -> Option<&mut T> {
        self.resources
            .get_mut(&id)
            .and_then(|any| any.downcast_mut::<T>())
    }

    pub fn remove<T: Any>(&mut self, id: u32) -> Option<T> {
        let any = self.resources.remove(&id)?;
        match any.downcast::<T>() {
            Ok(boxed) => Some(*boxed),
            Err(any) => {
                // Restore if type mismatch
                self.resources.insert(id, any);
                None
            }
        }
    }
}

/// Callback type allowing stdlib functions to invoke VM/interpreter closures and user functions.
pub type CallableInvoker = dyn Fn(
    &mut RuntimeContext,
    &crate::value::RuntimeValue,
    Vec<crate::value::RuntimeValue>,
) -> Result<crate::value::RuntimeValue, crate::error::RuntimeError>;

/// The state execution context passed through compiler interpreters.
pub struct RuntimeContext {
    pub config: RuntimeConfig,
    pub global_env: Rc<RefCell<Environment>>,
    pub registry: NativeRegistry,
    pub resources: Rc<RefCell<ResourceTable>>,
    pub script_args: Vec<String>,
    pub callable_invoker: Option<Rc<CallableInvoker>>,
    pub recursion_depth: usize,
}

impl RuntimeContext {
    /// Creates a RuntimeContext using the config.
    pub fn new(config: RuntimeConfig) -> Self {
        let global_env = Rc::new(RefCell::new(Environment::new(None)));
        Self {
            config,
            global_env,
            registry: NativeRegistry::new(),
            resources: Rc::new(RefCell::new(ResourceTable::new())),
            script_args: std::env::args().skip(1).collect(),
            callable_invoker: None,
            recursion_depth: 0,
        }
    }

    /// Creates a lightweight sub-context sharing resources, args, and callable invoker.
    pub fn clone_for_subcall(&self) -> Self {
        Self {
            config: self.config.clone(),
            global_env: Rc::clone(&self.global_env),
            registry: NativeRegistry::new(),
            resources: Rc::clone(&self.resources),
            script_args: self.script_args.clone(),
            callable_invoker: self.callable_invoker.clone(),
            recursion_depth: self.recursion_depth + 1,
        }
    }

    /// Invokes any callable `RuntimeValue` (native function, VM closure/function name, or AST function).
    pub fn call_value(
        &mut self,
        callee: &crate::value::RuntimeValue,
        args: Vec<crate::value::RuntimeValue>,
    ) -> Result<crate::value::RuntimeValue, crate::error::RuntimeError> {
        if let crate::value::RuntimeValue::Function(func) = callee {
            return func.call(self, args);
        }
        if let Some(invoker) = self.callable_invoker.clone() {
            return invoker(self, callee, args);
        }
        Err(crate::error::RuntimeError::new(
            crate::error::RuntimeErrorKind::TypeMismatch {
                expected: "Function or Callable".to_string(),
                found: callee.runtime_type().to_string(),
            },
            None,
            None,
        ))
    }
}
