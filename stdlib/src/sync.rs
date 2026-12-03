use crate::{StdFunction, StdlibModule, StdlibRegistry};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use techscript_runtime::{
    error::{RuntimeError, RuntimeErrorKind},
    value::{RuntimeValue, SharedValue},
};

pub struct ScriptMutex {
    locked: Mutex<bool>,
    condvar: Condvar,
}

impl ScriptMutex {
    pub fn new() -> Self {
        Self {
            locked: Mutex::new(false),
            condvar: Condvar::new(),
        }
    }

    pub fn lock(&self) {
        let mut guard = self.locked.lock().unwrap();
        while *guard {
            guard = self.condvar.wait(guard).unwrap();
        }
        *guard = true;
    }

    pub fn unlock(&self) {
        let mut guard = self.locked.lock().unwrap();
        *guard = false;
        self.condvar.notify_one();
    }
}

fn make_mutex_fn() -> Rc<dyn techscript_runtime::function::Callable> {
    Rc::new(StdFunction {
        name: "make_mutex".to_string(),
        arity: 0,
        callback: |ctx, _args| {
            let mutex = Arc::new(ScriptMutex::new());
            let handle_id = ctx.resources.lock().unwrap().insert(mutex);
            let mut map = IndexMap::new();
            map.insert("_handle".to_string(), RuntimeValue::Int(handle_id as i64));
            Ok(RuntimeValue::Map {
                entries: Rc::new(RefCell::new(map)),
                is_const: false,
                module_name: None,
            })
        },
    })
}

fn mutex_lock_fn() -> Rc<dyn techscript_runtime::function::Callable> {
    Rc::new(StdFunction {
        name: "mutex_lock".to_string(),
        arity: 1,
        callback: |ctx, args| {
            if let RuntimeValue::Map { entries, .. } = &args[0] {
                let handle_id = entries
                    .borrow()
                    .get("_handle")
                    .cloned()
                    .unwrap_or(RuntimeValue::Null)
                    .try_into_int()? as u32;
                let mutex = {
                    let resources = ctx.resources.lock().unwrap();
                    resources.get::<Arc<ScriptMutex>>(handle_id).cloned()
                };
                if let Some(mutex) = mutex {
                    mutex.lock();
                }
            }
            Ok(RuntimeValue::Null)
        },
    })
}

fn mutex_unlock_fn() -> Rc<dyn techscript_runtime::function::Callable> {
    Rc::new(StdFunction {
        name: "mutex_unlock".to_string(),
        arity: 1,
        callback: |ctx, args| {
            if let RuntimeValue::Map { entries, .. } = &args[0] {
                let handle_id = entries
                    .borrow()
                    .get("_handle")
                    .cloned()
                    .unwrap_or(RuntimeValue::Null)
                    .try_into_int()? as u32;
                let mutex = {
                    let resources = ctx.resources.lock().unwrap();
                    resources.get::<Arc<ScriptMutex>>(handle_id).cloned()
                };
                if let Some(mutex) = mutex {
                    mutex.unlock();
                }
            }
            Ok(RuntimeValue::Null)
        },
    })
}

fn shared_new_fn() -> Rc<dyn techscript_runtime::function::Callable> {
    Rc::new(StdFunction {
        name: "shared".to_string(),
        arity: 1,
        callback: |_ctx, args| {
            let sv = SharedValue::from_runtime(&args[0])?;
            Ok(RuntimeValue::Shared(Arc::new(Mutex::new(sv))))
        },
    })
}

fn shared_get_fn() -> Rc<dyn techscript_runtime::function::Callable> {
    Rc::new(StdFunction {
        name: "shared_get".to_string(),
        arity: 1,
        callback: |_ctx, args| match &args[0] {
            RuntimeValue::Shared(arc) => Ok(arc.lock().unwrap().into_runtime()),
            other => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "shared".to_string(),
                    found: other.runtime_type().to_string(),
                },
                None,
                None,
            )),
        },
    })
}

fn shared_set_fn() -> Rc<dyn techscript_runtime::function::Callable> {
    Rc::new(StdFunction {
        name: "shared_set".to_string(),
        arity: 2,
        callback: |_ctx, args| match &args[0] {
            RuntimeValue::Shared(arc) => {
                let sv = SharedValue::from_runtime(&args[1])?;
                *arc.lock().unwrap() = sv;
                Ok(RuntimeValue::Null)
            }
            other => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "shared".to_string(),
                    found: other.runtime_type().to_string(),
                },
                None,
                None,
            )),
        },
    })
}

fn shared_add_fn() -> Rc<dyn techscript_runtime::function::Callable> {
    Rc::new(StdFunction {
        name: "shared_add".to_string(),
        arity: 2,
        callback: |_ctx, args| match &args[0] {
            RuntimeValue::Shared(arc) => {
                let mut guard = arc.lock().unwrap();
                match (&mut *guard, &args[1]) {
                    (SharedValue::Int(cur), RuntimeValue::Int(delta)) => {
                        *cur = cur.checked_add(*delta).ok_or_else(|| {
                            RuntimeError::new(
                                RuntimeErrorKind::InvalidOperation(
                                    "Integer overflow in shared_add".to_string(),
                                ),
                                None,
                                None,
                            )
                        })?;
                        Ok(RuntimeValue::Int(*cur))
                    }
                    (SharedValue::Float(cur), RuntimeValue::Float(delta)) => {
                        *cur += *delta;
                        Ok(RuntimeValue::Float(*cur))
                    }
                    (SharedValue::Float(cur), RuntimeValue::Int(delta)) => {
                        *cur += *delta as f64;
                        Ok(RuntimeValue::Float(*cur))
                    }
                    (SharedValue::Int(cur), RuntimeValue::Float(delta)) => {
                        let next = *cur as f64 + *delta;
                        *guard = SharedValue::Float(next);
                        Ok(RuntimeValue::Float(next))
                    }
                    _ => Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "numeric shared value and numeric delta".to_string(),
                            found: args[1].runtime_type().to_string(),
                        },
                        None,
                        None,
                    )),
                }
            }
            other => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "shared".to_string(),
                    found: other.runtime_type().to_string(),
                },
                None,
                None,
            )),
        },
    })
}

impl StdlibRegistry {
    pub fn register_sync(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert("make_mutex".to_string(), make_mutex_fn());
        exports.insert("mutex_lock".to_string(), mutex_lock_fn());
        exports.insert("mutex_unlock".to_string(), mutex_unlock_fn());
        exports.insert("shared".to_string(), shared_new_fn());
        exports.insert("shared_get".to_string(), shared_get_fn());
        exports.insert("shared_set".to_string(), shared_set_fn());
        exports.insert("shared_add".to_string(), shared_add_fn());

        self.register_module(
            "std.sync",
            StdlibModule {
                name: "std.sync".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_script_mutex_new() {
        let mutex = ScriptMutex::new();
        let guard = mutex.locked.lock().unwrap();
        assert_eq!(*guard, false);
    }

    #[test]
    fn test_script_mutex_lock_unlock() {
        use std::sync::Arc;
        use std::thread;
        use std::time::Duration;

        let mutex = Arc::new(ScriptMutex::new());

        // Lock it in the main thread
        mutex.lock();
        assert_eq!(*mutex.locked.lock().unwrap(), true);

        let mutex_clone = Arc::clone(&mutex);

        // Spawn a thread that will block on lock()
        let handle = thread::spawn(move || {
            // This will block until the main thread calls unlock()
            mutex_clone.lock();
            assert_eq!(*mutex_clone.locked.lock().unwrap(), true);
            mutex_clone.unlock();
        });

        // Give the spawned thread some time to block
        thread::sleep(Duration::from_millis(50));

        // Unlock it in the main thread, this should wake up the spawned thread
        mutex.unlock();

        // Wait for the spawned thread to finish
        handle.join().unwrap();

        // Finally, it should be unlocked
        assert_eq!(*mutex.locked.lock().unwrap(), false);
    }
}
