use crate::{StdFunction, StdlibModule, StdlibRegistry};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use techscript_runtime::{
    error::RuntimeError,
    value::{RuntimeValue, SharedValue},
};

fn global_cache() -> &'static Mutex<IndexMap<String, (SharedValue, Instant, u64)>> {
    static CACHE: OnceLock<Mutex<IndexMap<String, (SharedValue, Instant, u64)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(IndexMap::new()))
}

impl StdlibRegistry {
    pub fn register_cache(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "set".to_string(),
            Rc::new(StdFunction {
                name: "set".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let key = args[0].to_string();
                    let val = SharedValue::from_runtime(&args[1])?;
                    global_cache()
                        .lock()
                        .unwrap()
                        .insert(key, (val, Instant::now(), 0));
                    Ok(RuntimeValue::Null)
                },
            }),
        );

        exports.insert(
            "set_ttl".to_string(),
            Rc::new(StdFunction {
                name: "set_ttl".to_string(),
                arity: 3,
                callback: |_ctx, args| {
                    let key = args[0].to_string();
                    let val = SharedValue::from_runtime(&args[1])?;
                    let ttl = args[2].try_into_int().unwrap_or(0) as u64;
                    global_cache()
                        .lock()
                        .unwrap()
                        .insert(key, (val, Instant::now(), ttl));
                    Ok(RuntimeValue::Null)
                },
            }),
        );

        exports.insert(
            "get".to_string(),
            Rc::new(StdFunction {
                name: "get".to_string(),
                arity: 1,
                callback: |_ctx, args| {
                    let key = args[0].to_string();
                    let mut cache = global_cache().lock().unwrap();
                    if let Some((val, time, ttl)) = cache.get(&key) {
                        if *ttl > 0 && time.elapsed().as_secs() > *ttl {
                            cache.shift_remove(&key);
                            return Ok(RuntimeValue::Null);
                        }
                        Ok(val.into_runtime())
                    } else {
                        Ok(RuntimeValue::Null)
                    }
                },
            }),
        );

        exports.insert(
            "remove".to_string(),
            Rc::new(StdFunction {
                name: "remove".to_string(),
                arity: 1,
                callback: |_ctx, args| {
                    let key = args[0].to_string();
                    global_cache().lock().unwrap().shift_remove(&key);
                    Ok(RuntimeValue::Null)
                },
            }),
        );

        exports.insert(
            "clear".to_string(),
            Rc::new(StdFunction {
                name: "clear".to_string(),
                arity: 0,
                callback: |_ctx, _args| {
                    global_cache().lock().unwrap().clear();
                    Ok(RuntimeValue::Null)
                },
            }),
        );

        self.register_module(
            "std.cache",
            StdlibModule {
                name: "std.cache".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}
