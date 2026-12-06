use crate::{StdFunction, StdlibModule, StdlibRegistry};
use std::collections::HashMap;
use std::rc::Rc;
use techscript_runtime::RuntimeContext;
use techscript_runtime::{error::RuntimeError, error::RuntimeErrorKind, value::RuntimeValue};

fn trim(_ctx: &mut RuntimeContext, args: Vec<RuntimeValue>) -> Result<RuntimeValue, RuntimeError> {
    let mut args_iter = args.into_iter();
    let s = args_iter.next().unwrap().into_string()?;
    Ok(RuntimeValue::Str(s.trim().to_string()))
}

fn replace(
    _ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let mut args_iter = args.into_iter();
    let source = args_iter.next().unwrap().into_string()?;
    let from = args_iter.next().unwrap().into_string()?;
    let to = args_iter.next().unwrap().into_string()?;
    Ok(RuntimeValue::Str(source.replace(&from, &to)))
}

fn split(_ctx: &mut RuntimeContext, args: Vec<RuntimeValue>) -> Result<RuntimeValue, RuntimeError> {
    let mut args_iter = args.into_iter();
    let s = args_iter.next().unwrap().into_string()?;
    let pat = args_iter.next().unwrap().into_string()?;
    let parts: Vec<RuntimeValue> = s
        .split(&pat)
        .map(|p| RuntimeValue::Str(p.to_string()))
        .collect();
    Ok(RuntimeValue::List {
        items: Rc::new(std::cell::RefCell::new(parts)),
        is_const: false,
    })
}

fn join(_ctx: &mut RuntimeContext, args: Vec<RuntimeValue>) -> Result<RuntimeValue, RuntimeError> {
    let mut args_iter = args.into_iter();
    let list = args_iter.next().unwrap();
    let sep = args_iter.next().unwrap().into_string()?;
    if let RuntimeValue::List { items, .. } = &list {
        let mut str_parts = Vec::new();
        for item in items.borrow().iter() {
            str_parts.push(item.try_into_string()?);
        }
        Ok(RuntimeValue::Str(str_parts.join(&sep)))
    } else {
        Err(RuntimeError::new(
            RuntimeErrorKind::TypeMismatch {
                expected: "List".to_string(),
                found: list.runtime_type().to_string(),
            },
            None,
            None,
        ))
    }
}

fn to_lower(
    _ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let mut args_iter = args.into_iter();
    let s = args_iter.next().unwrap().into_string()?;
    Ok(RuntimeValue::Str(s.to_lowercase()))
}

fn to_upper(
    _ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let mut args_iter = args.into_iter();
    let s = args_iter.next().unwrap().into_string()?;
    Ok(RuntimeValue::Str(s.to_uppercase()))
}

fn contains(
    _ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let mut args_iter = args.into_iter();
    let s = args_iter.next().unwrap().into_string()?;
    let sub = args_iter.next().unwrap().into_string()?;
    Ok(RuntimeValue::Bool(s.contains(&sub)))
}

fn from_int(
    _ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let val = args[0].try_into_int()?;
    Ok(RuntimeValue::Str(val.to_string()))
}

fn from_float(
    _ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let val = args[0].try_into_float()?;
    Ok(RuntimeValue::Str(val.to_string()))
}

fn from_bool(
    _ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let val = args[0].try_into_bool()?;
    Ok(RuntimeValue::Str(val.to_string()))
}

impl StdlibRegistry {
    pub fn register_strings(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "trim".to_string(),
            Rc::new(StdFunction {
                name: "trim".to_string(),
                arity: 1,
                callback: trim,
            }),
        );

        exports.insert(
            "replace".to_string(),
            Rc::new(StdFunction {
                name: "replace".to_string(),
                arity: 3,
                callback: replace,
            }),
        );

        exports.insert(
            "split".to_string(),
            Rc::new(StdFunction {
                name: "split".to_string(),
                arity: 2,
                callback: split,
            }),
        );

        exports.insert(
            "join".to_string(),
            Rc::new(StdFunction {
                name: "join".to_string(),
                arity: 2,
                callback: join,
            }),
        );

        exports.insert(
            "to_lower".to_string(),
            Rc::new(StdFunction {
                name: "to_lower".to_string(),
                arity: 1,
                callback: to_lower,
            }),
        );

        exports.insert(
            "to_upper".to_string(),
            Rc::new(StdFunction {
                name: "to_upper".to_string(),
                arity: 1,
                callback: to_upper,
            }),
        );

        exports.insert(
            "contains".to_string(),
            Rc::new(StdFunction {
                name: "contains".to_string(),
                arity: 2,
                callback: contains,
            }),
        );

        exports.insert(
            "lines".to_string(),
            Rc::new(StdFunction {
                name: "lines".to_string(),
                arity: 1,
                callback: |_ctx, args| {
                    let s = args[0].try_into_string()?;
                    let out: Vec<RuntimeValue> = s
                        .split("\r\n")
                        .flat_map(|seg| seg.split(['\n', '\r']))
                        .map(|l| RuntimeValue::Str(l.to_string()))
                        .collect();
                    Ok(RuntimeValue::List {
                        items: Rc::new(std::cell::RefCell::new(out)),
                        is_const: false,
                    })
                },
            }),
        );

        exports.insert(
            "starts_with".to_string(),
            Rc::new(StdFunction {
                name: "starts_with".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let s = args[0].try_into_string()?;
                    let p = args[1].try_into_string()?;
                    Ok(RuntimeValue::Bool(s.starts_with(&p)))
                },
            }),
        );

        exports.insert(
            "ends_with".to_string(),
            Rc::new(StdFunction {
                name: "ends_with".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let s = args[0].try_into_string()?;
                    let p = args[1].try_into_string()?;
                    Ok(RuntimeValue::Bool(s.ends_with(&p)))
                },
            }),
        );

        exports.insert(
            "index_of".to_string(),
            Rc::new(StdFunction {
                name: "index_of".to_string(),
                arity: 2,
                callback: |_ctx, args| {
                    let s = args[0].try_into_string()?;
                    let sub = args[1].try_into_string()?;
                    let idx = match s.find(&sub) {
                        Some(byte_idx) => s[..byte_idx].chars().count() as i64,
                        None => -1,
                    };
                    Ok(RuntimeValue::Int(idx))
                },
            }),
        );

        exports.insert(
            "format_number".to_string(),
            Rc::new(StdFunction {
                name: "format_number".to_string(),
                arity: 3,
                callback: |_ctx, args| {
                    let num = args[0].try_into_float()?;
                    let decimals = args[1].try_into_int()?.max(0) as usize;
                    let sep = args[2].try_into_string()?;
                    Ok(RuntimeValue::Str(
                        techscript_runtime::format::format_number(num, decimals, &sep),
                    ))
                },
            }),
        );

        exports.insert(
            "from_int".to_string(),
            Rc::new(StdFunction {
                name: "from_int".to_string(),
                arity: 1,
                callback: from_int,
            }),
        );

        exports.insert(
            "from_float".to_string(),
            Rc::new(StdFunction {
                name: "from_float".to_string(),
                arity: 1,
                callback: from_float,
            }),
        );

        exports.insert(
            "from_bool".to_string(),
            Rc::new(StdFunction {
                name: "from_bool".to_string(),
                arity: 1,
                callback: from_bool,
            }),
        );

        self.register_module(
            "std.string",
            StdlibModule {
                name: "std.string".to_string(),
                version: "1.0.0".to_string(),
                exports: exports.clone(),
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );

        self.register_module(
            "std.strings",
            StdlibModule {
                name: "std.strings".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}
