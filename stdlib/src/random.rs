use crate::{StdFunction, StdlibModule, StdlibRegistry};
use std::collections::HashMap;
use std::rc::Rc;
use techscript_runtime::{error::RuntimeError, value::RuntimeValue};

impl StdlibRegistry {
    pub fn register_random(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "int".to_string(),
            Rc::new(StdFunction {
                name: "int".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let min = args[0].try_into_int()?;
                    let max = args[1].try_into_int()?;
                    let rand_num = min
                        + (std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_nanos() as i64
                            % (max - min + 1));
                    Ok(RuntimeValue::Int(rand_num))
                },
            }),
        );

        exports.insert(
            "float".to_string(),
            Rc::new(StdFunction {
                name: "float".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let min = args[0].try_into_float()?;
                    let max = args[1].try_into_float()?;
                    let nano = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .subsec_nanos() as f64;
                    let pct = nano / 1_000_000_000.0;
                    Ok(RuntimeValue::Float(min + pct * (max - min)))
                },
            }),
        );

        exports.insert(
            "choice".to_string(),
            Rc::new(StdFunction {
                name: "choice".to_string(),
                arity: 1,
                callback: |_ctx, args| {
                    if let RuntimeValue::List { items, .. } = &args[0] {
                        let borrow = items.borrow();
                        if !borrow.is_empty() {
                            let idx = (std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap()
                                .subsec_nanos() as usize)
                                % borrow.len();
                            return Ok(borrow[idx].clone());
                        }
                    }
                    Ok(RuntimeValue::Null)
                },
            }),
        );

        exports.insert(
            "random".to_string(),
            Rc::new(StdFunction {
                name: "random".to_string(),
                arity: 0,
                callback: |_ctx, _args| {
                    use std::cell::Cell;
                    thread_local! {
                        static SEED: Cell<u64> = Cell::new({
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_nanos() as u64
                        });
                    }
                    let next = SEED.with(|c| {
                        let s = c
                            .get()
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        c.set(s);
                        s
                    });
                    // Map upper 53 bits to [0.0, 1.0)
                    let f = ((next >> 11) as f64) / ((1u64 << 53) as f64);
                    Ok(RuntimeValue::Float(f))
                },
            }),
        );

        exports.insert(
            "range".to_string(),
            Rc::new(StdFunction {
                name: "range".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let min = args[0].try_into_int()?;
                    let max = args[1].try_into_int()?;
                    if max < min {
                        return Ok(RuntimeValue::Int(min));
                    }
                    let span = (max - min + 1) as u64;
                    let nanos = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos() as u64;
                    Ok(RuntimeValue::Int(min + (nanos % span) as i64))
                },
            }),
        );

        self.register_module(
            "std.random",
            StdlibModule {
                name: "std.random".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}
