use crate::environment::Environment;
use crate::error::{RuntimeError, RuntimeErrorKind};
use crate::native_function::NativeRegistry;
use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Security capabilities for sandboxing standard library system APIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Capability {
    FileSystem,
    Environment,
    Process,
    Network,
}

/// Granular per-run capability policy enforcing read/write root confinement.
#[derive(Debug, Clone)]
pub struct CapabilityPolicy {
    pub read_roots: Vec<PathBuf>,
    pub allow_all_read: bool,
    pub write_roots: Vec<PathBuf>,
    pub allow_all_write: bool,
    pub allow_net: bool,
    pub allow_env: bool,
    pub allow_process: bool,
}

impl CapabilityPolicy {
    /// Standalone script default (Option B): read-only FileSystem confined to `script_dir`.
    pub fn standalone_default(script_dir: PathBuf) -> Self {
        let canon_dir = canonicalize_with_nonexistent(&script_dir);
        Self {
            read_roots: vec![canon_dir],
            allow_all_read: false,
            write_roots: Vec::new(),
            allow_all_write: false,
            allow_net: false,
            allow_env: false,
            allow_process: false,
        }
    }

    /// Project manifest policy: grants declared capabilities, confining FileSystem to `project_root`.
    pub fn from_manifest(project_root: PathBuf, caps: &HashSet<Capability>) -> Self {
        let canon_root = canonicalize_with_nonexistent(&project_root);
        let has_fs = caps.contains(&Capability::FileSystem);
        Self {
            read_roots: if has_fs {
                vec![canon_root.clone()]
            } else {
                Vec::new()
            },
            allow_all_read: false,
            write_roots: if has_fs { vec![canon_root] } else { Vec::new() },
            allow_all_write: false,
            allow_net: caps.contains(&Capability::Network),
            allow_env: caps.contains(&Capability::Environment),
            allow_process: caps.contains(&Capability::Process),
        }
    }
}

/// Canonicalizes `path`, resolving symlinks and `..` even if the leaf file/dir does not exist yet.
pub fn canonicalize_with_nonexistent(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };

    // Normalize `.` and `..` lexically first so `..` cannot sneak past nonexistent segments.
    let mut normalized = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::ParentDir => {
                normalized.pop();
            }
            Component::CurDir => {}
            other => normalized.push(other),
        }
    }

    // Walk up until an existing ancestor is found, canonicalize it, then append remaining tail.
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur: &Path = normalized.as_path();
    while !cur.exists() {
        if let Some(name) = cur.file_name() {
            tail.push(name.to_os_string());
        }
        match cur.parent() {
            Some(p) if !p.as_os_str().is_empty() => cur = p,
            _ => break,
        }
    }
    let mut base = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    for seg in tail.into_iter().rev() {
        base.push(seg);
    }
    base
}

/// Runtime configurations.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub strict_mode: bool,
    pub max_recursion_depth: usize,
    pub enable_assertions: bool,
    pub capabilities: HashSet<Capability>,
    pub policy: Option<CapabilityPolicy>,
    pub script_args: Option<Vec<String>>,
    pub max_steps: Option<usize>,
    pub output_buffer: Option<Arc<Mutex<String>>>,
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
            policy: None,
            script_args: None,
            max_steps: None,
            output_buffer: None,
        }
    }
}

impl RuntimeConfig {
    pub fn check_read(&self, path: &Path) -> Result<(), RuntimeError> {
        if let Some(ref policy) = self.policy {
            if policy.allow_all_read {
                return Ok(());
            }
            let canon = canonicalize_with_nonexistent(path);
            if policy.read_roots.iter().any(|root| {
                let croot = canonicalize_with_nonexistent(root);
                canon.starts_with(&croot)
            }) {
                return Ok(());
            }
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidOperation(format!(
                    "Permission denied: FileSystem read access to '{}' is not permitted. Re-run with `--allow-read` (or `--allow-all`) or add `\"FileSystem\"` to `capabilities` in `techscript.toml`.",
                    path.display()
                )),
                None,
                None,
            ));
        }
        if self.capabilities.contains(&Capability::FileSystem) {
            Ok(())
        } else {
            Err(RuntimeError::new(
                RuntimeErrorKind::InvalidOperation(
                    "Security policy violation: FileSystem capability is denied. Re-run with `--allow-read` or add `\"FileSystem\"` to `capabilities` in `techscript.toml`.".to_string(),
                ),
                None,
                None,
            ))
        }
    }

    pub fn check_write(&self, path: &Path) -> Result<(), RuntimeError> {
        if let Some(ref policy) = self.policy {
            if policy.allow_all_write {
                return Ok(());
            }
            let canon = canonicalize_with_nonexistent(path);
            if policy.write_roots.iter().any(|root| {
                let croot = canonicalize_with_nonexistent(root);
                canon.starts_with(&croot)
            }) {
                return Ok(());
            }
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidOperation(format!(
                    "Permission denied: FileSystem write access to '{}' is not permitted. Re-run with `--allow-write` (or `--allow-all`) or add `\"FileSystem\"` to `capabilities` in `techscript.toml`.",
                    path.display()
                )),
                None,
                None,
            ));
        }
        if self.capabilities.contains(&Capability::FileSystem) {
            Ok(())
        } else {
            Err(RuntimeError::new(
                RuntimeErrorKind::InvalidOperation(
                    "Security policy violation: FileSystem capability is denied. Re-run with `--allow-write` or add `\"FileSystem\"` to `capabilities` in `techscript.toml`.".to_string(),
                ),
                None,
                None,
            ))
        }
    }

    pub fn check_net(&self) -> Result<(), RuntimeError> {
        let allowed = match self.policy {
            Some(ref p) => p.allow_net,
            None => self.capabilities.contains(&Capability::Network),
        };
        if allowed {
            Ok(())
        } else {
            Err(RuntimeError::new(
                RuntimeErrorKind::InvalidOperation(
                    "Security policy violation: Network capability is denied. Re-run with `--allow-net` (or `--allow-all`) or add `\"Network\"` to `capabilities` in `techscript.toml`.".to_string(),
                ),
                None,
                None,
            ))
        }
    }

    pub fn check_env(&self) -> Result<(), RuntimeError> {
        let allowed = match self.policy {
            Some(ref p) => p.allow_env,
            None => self.capabilities.contains(&Capability::Environment),
        };
        if allowed {
            Ok(())
        } else {
            Err(RuntimeError::new(
                RuntimeErrorKind::InvalidOperation(
                    "Security policy violation: Environment capability is denied. Re-run with `--allow-env` (or `--allow-all`) or add `\"Environment\"` to `capabilities` in `techscript.toml`.".to_string(),
                ),
                None,
                None,
            ))
        }
    }

    pub fn check_process(&self) -> Result<(), RuntimeError> {
        let allowed = match self.policy {
            Some(ref p) => p.allow_process,
            None => self.capabilities.contains(&Capability::Process),
        };
        if allowed {
            Ok(())
        } else {
            Err(RuntimeError::new(
                RuntimeErrorKind::InvalidOperation(
                    "Security policy violation: Process capability is denied. Re-run with `--allow-run` (or `--allow-all`) or add `\"Process\"` to `capabilities` in `techscript.toml`.".to_string(),
                ),
                None,
                None,
            ))
        }
    }
}

/// Safe registry table mapping integer handles to OS and platform objects.
pub struct ResourceTable {
    next_id: u32,
    resources: HashMap<u32, Box<dyn Any + Send>>,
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

    pub fn insert<T: Any + Send>(&mut self, resource: T) -> u32 {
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
)
    -> Result<crate::value::RuntimeValue, crate::error::RuntimeError>;

/// Callback type allowing `thread.spawn` to launch a function on a fresh engine thread.
pub type ThreadSpawner =
    dyn Fn(
        &mut RuntimeContext,
        &crate::value::RuntimeValue,
        Vec<crate::value::SharedValue>,
    ) -> Result<std::thread::JoinHandle<Result<(), String>>, crate::error::RuntimeError>;

/// The state execution context passed through compiler interpreters.
pub struct RuntimeContext {
    pub config: RuntimeConfig,
    pub global_env: Rc<RefCell<Environment>>,
    pub registry: NativeRegistry,
    pub resources: Arc<Mutex<ResourceTable>>,
    pub shared_user_globals: Arc<Mutex<HashMap<String, crate::value::SharedValue>>>,
    pub script_args: Vec<String>,
    pub callable_invoker: Option<Rc<CallableInvoker>>,
    pub thread_spawner: Option<Rc<ThreadSpawner>>,
    pub recursion_depth: usize,
    pub step_count: usize,
}

impl RuntimeContext {
    /// Creates a RuntimeContext using the config.
    pub fn new(config: RuntimeConfig) -> Self {
        let global_env = Rc::new(RefCell::new(Environment::new(None)));
        let script_args = config
            .script_args
            .clone()
            .unwrap_or_else(|| std::env::args().skip(1).collect());
        Self {
            config,
            global_env,
            registry: NativeRegistry::new(),
            resources: Arc::new(Mutex::new(ResourceTable::new())),
            shared_user_globals: Arc::new(Mutex::new(HashMap::new())),
            script_args,
            callable_invoker: None,
            thread_spawner: None,
            recursion_depth: 0,
            step_count: 0,
        }
    }

    /// Creates a lightweight sub-context sharing resources, args, and callable invoker.
    pub fn clone_for_subcall(&self) -> Self {
        Self {
            config: self.config.clone(),
            global_env: Rc::clone(&self.global_env),
            registry: NativeRegistry::new(),
            resources: Arc::clone(&self.resources),
            shared_user_globals: Arc::clone(&self.shared_user_globals),
            script_args: self.script_args.clone(),
            callable_invoker: self.callable_invoker.clone(),
            thread_spawner: self.thread_spawner.clone(),
            recursion_depth: self.recursion_depth + 1,
            step_count: self.step_count,
        }
    }

    /// Increments the execution step counter and enforces `config.max_steps` if set.
    #[inline]
    pub fn tick_step(&mut self) -> Result<(), RuntimeError> {
        if let Some(limit) = self.config.max_steps {
            self.step_count += 1;
            if self.step_count > limit {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidOperation(format!(
                        "Execution step limit exceeded ({} steps)",
                        limit
                    )),
                    None,
                    None,
                ));
            }
        }
        Ok(())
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
