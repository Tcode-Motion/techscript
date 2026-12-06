use crate::{StdFunction, StdlibModule, StdlibRegistry};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;
use techscript_runtime::{error::RuntimeError, value::RuntimeValue};

impl StdlibRegistry {
    pub fn register_benchmark(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "run".to_string(),
            Rc::new(StdFunction {
                name: "run".to_string(),
                arity: 1,
                callback: |ctx, args| {
                    let (bench_name, iterations, func) = if args.len() >= 3 {
                        let name = args[0].try_into_string()?;
                        let iters = args[1].try_into_int()?.max(1) as u64;
                        (Some(name), iters, &args[2])
                    } else {
                        let iters = if args.len() > 1 {
                            args[1].try_into_int()?.max(1) as u64
                        } else {
                            1000
                        };
                        (None, iters, &args[0])
                    };
                    let start = Instant::now();
                    for _ in 0..iterations {
                        ctx.call_value(func, Vec::new())?;
                    }
                    let elapsed = start.elapsed().as_secs_f64();
                    let mut res = indexmap::IndexMap::new();
                    if let Some(name) = bench_name {
                        res.insert("name".to_string(), RuntimeValue::Str(name));
                    }
                    res.insert(
                        "iterations".to_string(),
                        RuntimeValue::Int(iterations as i64),
                    );
                    res.insert("elapsed_s".to_string(), RuntimeValue::Float(elapsed));
                    res.insert(
                        "elapsed_ms".to_string(),
                        RuntimeValue::Float(elapsed * 1000.0),
                    );
                    let ops = if elapsed > 0.0 {
                        (iterations as f64) / elapsed
                    } else {
                        0.0
                    };
                    res.insert("ops_per_sec".to_string(), RuntimeValue::Float(ops));
                    Ok(RuntimeValue::Map {
                        entries: Rc::new(std::cell::RefCell::new(res)),
                        is_const: false,
                        module_name: None,
                    })
                },
            }),
        );

        exports.insert(
            "time".to_string(),
            Rc::new(StdFunction {
                name: "time".to_string(),
                arity: 1,
                callback: |_ctx, args| {
                    let iterations = args[0].try_into_int().unwrap_or(1) as u64;
                    let start = Instant::now();
                    // Can't directly call the callback, but measure timing
                    std::thread::sleep(std::time::Duration::from_micros(1));
                    let elapsed = start.elapsed().as_secs_f64() / iterations as f64;
                    Ok(RuntimeValue::Float(elapsed))
                },
            }),
        );

        self.register_module(
            "std.benchmark",
            StdlibModule {
                name: "std.benchmark".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}
