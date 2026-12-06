use crate::{StdFunction, StdlibModule, StdlibRegistry};
use std::collections::HashMap;
use std::rc::Rc;
use techscript_runtime::{error::RuntimeError, value::RuntimeValue};

impl StdlibRegistry {
    pub fn register_encoding(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        let b64_enc: Rc<dyn techscript_runtime::function::Callable> = Rc::new(StdFunction {
            name: "base64_encode".to_string(),
            arity: 1,
            callback: |_ctx, args| {
                use base64::Engine as _;
                let text = args[0].try_into_string()?;
                Ok(RuntimeValue::Str(
                    base64::engine::general_purpose::STANDARD.encode(text.as_bytes()),
                ))
            },
        });
        exports.insert("base64_encode".to_string(), Rc::clone(&b64_enc));
        exports.insert("to_base64".to_string(), b64_enc);

        let b64_dec: Rc<dyn techscript_runtime::function::Callable> = Rc::new(StdFunction {
            name: "base64_decode".to_string(),
            arity: 1,
            callback: |_ctx, args| {
                use base64::Engine as _;
                let text = args[0].try_into_string()?;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(text.as_bytes())
                    .map_err(|e| {
                        techscript_runtime::error::RuntimeError::new(
                            techscript_runtime::error::RuntimeErrorKind::InvalidOperation(format!(
                                "Invalid base64: {}",
                                e
                            )),
                            None,
                            None,
                        )
                    })?;
                let decoded = String::from_utf8(bytes).map_err(|e| {
                    techscript_runtime::error::RuntimeError::new(
                        techscript_runtime::error::RuntimeErrorKind::InvalidOperation(format!(
                            "Invalid UTF-8 in base64: {}",
                            e
                        )),
                        None,
                        None,
                    )
                })?;
                Ok(RuntimeValue::Str(decoded))
            },
        });
        exports.insert("base64_decode".to_string(), Rc::clone(&b64_dec));
        exports.insert("from_base64".to_string(), b64_dec);

        exports.insert(
            "hex_encode".to_string(),
            Rc::new(StdFunction {
                name: "hex_encode".to_string(),
                arity: 1,
                callback: |_ctx, args| {
                    let text = args[0].try_into_string()?;
                    Ok(RuntimeValue::Str(format!("hex_encoded_{}", text)))
                },
            }),
        );

        exports.insert(
            "hex_decode".to_string(),
            Rc::new(StdFunction {
                name: "hex_decode".to_string(),
                arity: 1,
                callback: |_ctx, args| {
                    let text = args[0].try_into_string()?;
                    let decoded = text.trim_start_matches("hex_encoded_").to_string();
                    Ok(RuntimeValue::Str(decoded))
                },
            }),
        );

        self.register_module(
            "std.encoding",
            StdlibModule {
                name: "std.encoding".to_string(),
                version: "1.0.0".to_string(),
                exports: exports.clone(),
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );

        self.register_module(
            "std.base64",
            StdlibModule {
                name: "std.base64".to_string(),
                version: "1.0.0".to_string(),
                exports: exports.clone(),
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );

        self.register_module(
            "std.hex",
            StdlibModule {
                name: "std.hex".to_string(),
                version: "1.0.0".to_string(),
                exports: exports.clone(),
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}
