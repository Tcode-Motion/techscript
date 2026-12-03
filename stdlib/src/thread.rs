use crate::{StdFunction, StdlibModule, StdlibRegistry};
use std::collections::HashMap;
use std::rc::Rc;
use techscript_runtime::{
    context::Capability,
    error::{RuntimeError, RuntimeErrorKind},
    value::{RuntimeValue, SharedValue},
};

impl StdlibRegistry {
    pub fn register_thread(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "spawn".to_string(),
            Rc::new(StdFunction {
                name: "spawn".to_string(),
                arity: 1,
                callback: |ctx, args| {
                    ctx.config.check_process()?;
                    let spawner = ctx.thread_spawner.clone().ok_or_else(|| {
                        RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation(
                                "thread.spawn is not supported in this execution context"
                                    .to_string(),
                            ),
                            None,
                            None,
                        )
                    })?;
                    let mut shared_args = Vec::with_capacity(args.len().saturating_sub(1));
                    for arg in args.iter().skip(1) {
                        shared_args.push(SharedValue::from_runtime(arg)?);
                    }
                    let handle = spawner(ctx, &args[0], shared_args)?;
                    let handle_id = ctx.resources.lock().unwrap().insert(handle);
                    Ok(RuntimeValue::Int(handle_id as i64))
                },
            }),
        );

        exports.insert(
            "join".to_string(),
            Rc::new(StdFunction {
                name: "join".to_string(),
                arity: 1,
                callback: |ctx, args| {
                    let raw_id = args[0].try_into_int()?;
                    let handle_id = u32::try_from(raw_id).map_err(|_| {
                        RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation(format!(
                                "Invalid thread handle: {}",
                                raw_id
                            )),
                            None,
                            None,
                        )
                    })?;
                    let handle = ctx
                        .resources
                        .lock()
                        .unwrap()
                        .remove::<std::thread::JoinHandle<Result<(), String>>>(handle_id);
                    if let Some(handle) = handle {
                        match handle.join() {
                            Ok(Ok(())) => {}
                            Ok(Err(msg)) => {
                                return Err(RuntimeError::new(
                                    RuntimeErrorKind::InvalidOperation(format!(
                                        "Spawned thread failed: {}",
                                        msg
                                    )),
                                    None,
                                    None,
                                ));
                            }
                            Err(_) => {
                                return Err(RuntimeError::new(
                                    RuntimeErrorKind::InvalidOperation(
                                        "Spawned thread panicked".to_string(),
                                    ),
                                    None,
                                    None,
                                ));
                            }
                        }
                    }
                    Ok(RuntimeValue::Null)
                },
            }),
        );

        self.register_module(
            "std.thread",
            StdlibModule {
                name: "std.thread".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: vec![Capability::Process],
            },
        );
    }
}
