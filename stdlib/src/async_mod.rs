use crate::{async_runtime, StdFunction, StdlibModule, StdlibRegistry};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use techscript_runtime::{error::RuntimeError, value::RuntimeValue, RuntimeContext};

impl StdlibRegistry {
    pub fn register_async(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "spawn_async".to_string(),
            Rc::new(StdFunction {
                name: "spawn_async".to_string(),
                arity: 1,
                callback: |ctx, args| {
                    let callback = args[0].clone();
                    let mut fut_map = IndexMap::with_capacity(2);
                    fut_map.insert(
                        "state".to_string(),
                        RuntimeValue::Str("pending".to_string()),
                    );
                    fut_map.insert("value".to_string(), RuntimeValue::Null);
                    let fut = RuntimeValue::Map {
                        entries: Rc::new(RefCell::new(fut_map)),
                        is_const: false,
                        module_name: None,
                    };
                    let mut sub_ctx = ctx.clone_for_subcall();
                    async_runtime::spawn_task(fut.clone(), move || {
                        sub_ctx
                            .call_value(&callback, vec![])
                            .map_err(|e| e.to_string())
                    });
                    Ok(fut)
                },
            }),
        );

        self.register_module(
            "std.async",
            StdlibModule {
                name: "std.async".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }

    pub fn register_future(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "make_future".to_string(),
            Rc::new(StdFunction {
                name: "make_future".to_string(),
                arity: 0,
                callback: |_ctx, _args| {
                    // ⚡ Bolt Performance Optimization: Pre-allocated IndexMap capacity to avoid re-hashing during insertion.
                    let mut fut_map = IndexMap::with_capacity(2);
                    fut_map.insert(
                        "state".to_string(),
                        RuntimeValue::Str("pending".to_string()),
                    );
                    fut_map.insert("value".to_string(), RuntimeValue::Null);
                    Ok(RuntimeValue::Map {
                        entries: Rc::new(RefCell::new(fut_map)),
                        is_const: false,
                        module_name: None,
                    })
                },
            }),
        );

        self.register_module(
            "std.future",
            StdlibModule {
                name: "std.future".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }

    pub fn register_channel(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "make_channel".to_string(),
            Rc::new(StdFunction {
                name: "make_channel".to_string(),
                arity: 0,
                callback: |ctx, _args| {
                    let (tx, rx) =
                        std::sync::mpsc::channel::<techscript_runtime::value::SharedValue>();
                    let rx_arc = std::sync::Arc::new(std::sync::Mutex::new(rx));
                    let mut resources = ctx.resources.lock().unwrap();
                    let tx_id = resources.insert(tx);
                    let rx_id = resources.insert(rx_arc);
                    drop(resources);
                    // ⚡ Bolt Performance Optimization: Pre-allocated IndexMap capacity to avoid re-hashing during insertion.
                    let mut map = IndexMap::with_capacity(2);
                    map.insert("_tx_handle".to_string(), RuntimeValue::Int(tx_id as i64));
                    map.insert("_rx_handle".to_string(), RuntimeValue::Int(rx_id as i64));
                    Ok(RuntimeValue::Map {
                        entries: Rc::new(RefCell::new(map)),
                        is_const: false,
                        module_name: None,
                    })
                },
            }),
        );

        exports.insert(
            "send_channel".to_string(),
            Rc::new(StdFunction {
                name: "send_channel".to_string(),
                arity: 2,
                callback: |ctx, args| {
                    if let RuntimeValue::Map { entries, .. } = &args[0] {
                        let raw_id = entries
                            .borrow()
                            .get("_tx_handle")
                            .cloned()
                            .unwrap_or(RuntimeValue::Null)
                            .try_into_int()?;
                        let handle_id = u32::try_from(raw_id).map_err(|_| {
                            techscript_runtime::error::RuntimeError::new(
                                techscript_runtime::error::RuntimeErrorKind::InvalidOperation(
                                    format!("Invalid channel tx handle: {}", raw_id),
                                ),
                                None,
                                None,
                            )
                        })?;
                        let shared_val =
                            techscript_runtime::value::SharedValue::from_runtime(&args[1])?;
                        let tx_opt = {
                            let resources = ctx.resources.lock().unwrap();
                            resources
                                .get::<std::sync::mpsc::Sender<techscript_runtime::value::SharedValue>>(
                                    handle_id,
                                )
                                .cloned()
                        };
                        if let Some(tx) = tx_opt {
                            tx.send(shared_val).ok();
                        }
                    }
                    Ok(RuntimeValue::Null)
                },
            }),
        );

        exports.insert(
            "recv_channel".to_string(),
            Rc::new(StdFunction {
                name: "recv_channel".to_string(),
                arity: 1,
                callback: |ctx, args| {
                    if let RuntimeValue::Map { entries, .. } = &args[0] {
                        let raw_id = entries
                            .borrow()
                            .get("_rx_handle")
                            .cloned()
                            .unwrap_or(RuntimeValue::Null)
                            .try_into_int()?;
                        let handle_id = u32::try_from(raw_id).map_err(|_| {
                            techscript_runtime::error::RuntimeError::new(
                                techscript_runtime::error::RuntimeErrorKind::InvalidOperation(
                                    format!("Invalid channel rx handle: {}", raw_id),
                                ),
                                None,
                                None,
                            )
                        })?;
                        let rx_opt = {
                            let resources = ctx.resources.lock().unwrap();
                            resources
                                .get::<std::sync::Arc<
                                    std::sync::Mutex<
                                        std::sync::mpsc::Receiver<
                                            techscript_runtime::value::SharedValue,
                                        >,
                                    >,
                                >>(handle_id)
                                .cloned()
                        };
                        if let Some(rx_arc) = rx_opt {
                            if let Ok(val) = rx_arc.lock().unwrap().recv() {
                                return Ok(val.into_runtime());
                            }
                        }
                    }
                    Ok(RuntimeValue::Null)
                },
            }),
        );

        self.register_module(
            "std.channel",
            StdlibModule {
                name: "std.channel".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}
