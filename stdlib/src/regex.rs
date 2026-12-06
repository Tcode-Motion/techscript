use crate::{StdFunction, StdlibModule, StdlibRegistry};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use techscript_runtime::{
    error::{RuntimeError, RuntimeErrorKind},
    value::RuntimeValue,
};

fn compile_regex(pat: &str) -> Result<regex::Regex, RuntimeError> {
    regex::Regex::new(pat).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(format!("Invalid regex '{}': {}", pat, e)),
            None,
            None,
        )
    })
}

impl StdlibRegistry {
    pub fn register_regex(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "matches".to_string(),
            Rc::new(StdFunction {
                name: "matches".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let pat = args[0].try_into_string()?;
                    let text = args[1].try_into_string()?;
                    let re = compile_regex(&pat)?;
                    Ok(RuntimeValue::Bool(re.is_match(&text)))
                },
            }),
        );

        exports.insert(
            "full_match".to_string(),
            Rc::new(StdFunction {
                name: "full_match".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let pat = args[0].try_into_string()?;
                    let text = args[1].try_into_string()?;
                    let anchored = format!("^(?:{})$", pat);
                    let re = compile_regex(&anchored)?;
                    Ok(RuntimeValue::Bool(re.is_match(&text)))
                },
            }),
        );

        exports.insert(
            "find".to_string(),
            Rc::new(StdFunction {
                name: "find".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let pat = args[0].try_into_string()?;
                    let text = args[1].try_into_string()?;
                    let re = compile_regex(&pat)?;
                    match re.find(&text) {
                        Some(m) => Ok(RuntimeValue::Str(m.as_str().to_string())),
                        None => Ok(RuntimeValue::Null),
                    }
                },
            }),
        );

        exports.insert(
            "find_all".to_string(),
            Rc::new(StdFunction {
                name: "find_all".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let pat = args[0].try_into_string()?;
                    let text = args[1].try_into_string()?;
                    let re = compile_regex(&pat)?;
                    let items: Vec<RuntimeValue> = re
                        .find_iter(&text)
                        .map(|m| RuntimeValue::Str(m.as_str().to_string()))
                        .collect();
                    Ok(RuntimeValue::List {
                        items: Rc::new(RefCell::new(items)),
                        is_const: false,
                    })
                },
            }),
        );

        exports.insert(
            "captures".to_string(),
            Rc::new(StdFunction {
                name: "captures".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let pat = args[0].try_into_string()?;
                    let text = args[1].try_into_string()?;
                    let re = compile_regex(&pat)?;
                    match re.captures(&text) {
                        Some(caps) => {
                            let items: Vec<RuntimeValue> = caps
                                .iter()
                                .map(|opt| match opt {
                                    Some(m) => RuntimeValue::Str(m.as_str().to_string()),
                                    None => RuntimeValue::Null,
                                })
                                .collect();
                            Ok(RuntimeValue::List {
                                items: Rc::new(RefCell::new(items)),
                                is_const: false,
                            })
                        }
                        None => Ok(RuntimeValue::Null),
                    }
                },
            }),
        );

        exports.insert(
            "replace".to_string(),
            Rc::new(StdFunction {
                name: "replace".to_string(),
                arity: 3,
                callback: |_ctx, args| {
                    let pat = args[0].try_into_string()?;
                    let text = args[1].try_into_string()?;
                    let repl = args[2].try_into_string()?;
                    let re = compile_regex(&pat)?;
                    Ok(RuntimeValue::Str(
                        re.replace_all(&text, repl.as_str()).into_owned(),
                    ))
                },
            }),
        );

        self.register_module(
            "std.regex",
            StdlibModule {
                name: "std.regex".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}
