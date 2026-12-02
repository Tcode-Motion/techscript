use crate::{StdFunction, StdlibModule, StdlibRegistry};
use std::collections::HashMap;
use std::rc::Rc;
use techscript_runtime::{error::RuntimeError, value::RuntimeValue};

impl StdlibRegistry {
    pub fn register_mock(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "fn".to_string(),
            Rc::new(StdFunction {
                name: "fn".to_string(),
                arity: 1,
                callback: |_ctx, _args| Ok(RuntimeValue::Null),
            }),
        );

        self.register_module(
            "std.mock",
            StdlibModule {
                name: "std.mock".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}
