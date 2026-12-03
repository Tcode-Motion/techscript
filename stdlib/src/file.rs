use crate::{StdFunction, StdlibModule, StdlibRegistry};
use std::collections::HashMap;
use std::fs;
use std::rc::Rc;
use techscript_runtime::{
    context::Capability,
    error::{RuntimeError, RuntimeErrorKind},
    value::RuntimeValue,
    RuntimeContext,
};

impl StdlibRegistry {
    pub fn register_file(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "read".to_string(),
            Rc::new(StdFunction {
                name: "read".to_string(),
                arity: 1,
                callback: file_read,
            }),
        );

        exports.insert(
            "write".to_string(),
            Rc::new(StdFunction {
                name: "write".to_string(),
                arity: 2,
                callback: file_write,
            }),
        );

        exports.insert(
            "copy".to_string(),
            Rc::new(StdFunction {
                name: "copy".to_string(),
                arity: 2,
                callback: file_copy,
            }),
        );

        exports.insert(
            "remove".to_string(),
            Rc::new(StdFunction {
                name: "remove".to_string(),
                arity: 1,
                callback: file_remove,
            }),
        );

        exports.insert(
            "exists".to_string(),
            Rc::new(StdFunction {
                name: "exists".to_string(),
                arity: 1,
                callback: file_exists,
            }),
        );

        self.register_module(
            "std.file",
            StdlibModule {
                name: "std.file".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: vec![Capability::FileSystem],
            },
        );
    }
}

fn file_read(
    ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let path = match &args[0] {
        RuntimeValue::Str(s) => s.clone(),
        _ => {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "string".to_string(),
                    found: "other".to_string(),
                },
                None,
                None,
            ))
        }
    };
    ctx.config.check_read(std::path::Path::new(&path))?;
    let content = fs::read_to_string(&path).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(e.to_string()),
            None,
            None,
        )
    })?;
    Ok(RuntimeValue::Str(content))
}

fn file_write(
    ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let path = match &args[0] {
        RuntimeValue::Str(s) => s.clone(),
        _ => {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "string".to_string(),
                    found: "other".to_string(),
                },
                None,
                None,
            ))
        }
    };
    ctx.config.check_write(std::path::Path::new(&path))?;
    let content = match &args[1] {
        RuntimeValue::Str(s) => s.clone(),
        _ => {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "string".to_string(),
                    found: "other".to_string(),
                },
                None,
                None,
            ))
        }
    };
    fs::write(&path, &content).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(e.to_string()),
            None,
            None,
        )
    })?;
    Ok(RuntimeValue::Null)
}

fn file_copy(
    ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let src = match &args[0] {
        RuntimeValue::Str(s) => s.clone(),
        _ => {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "string".to_string(),
                    found: "other".to_string(),
                },
                None,
                None,
            ))
        }
    };
    let dest = match &args[1] {
        RuntimeValue::Str(s) => s.clone(),
        _ => {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "string".to_string(),
                    found: "other".to_string(),
                },
                None,
                None,
            ))
        }
    };
    ctx.config.check_read(std::path::Path::new(&src))?;
    ctx.config.check_write(std::path::Path::new(&dest))?;
    fs::copy(&src, &dest).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(e.to_string()),
            None,
            None,
        )
    })?;
    Ok(RuntimeValue::Null)
}

fn file_remove(
    ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let path = match &args[0] {
        RuntimeValue::Str(s) => s.clone(),
        _ => {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "string".to_string(),
                    found: "other".to_string(),
                },
                None,
                None,
            ))
        }
    };
    ctx.config.check_write(std::path::Path::new(&path))?;
    fs::remove_file(&path).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(e.to_string()),
            None,
            None,
        )
    })?;
    Ok(RuntimeValue::Null)
}

fn file_exists(
    ctx: &mut RuntimeContext,
    args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let path = match &args[0] {
        RuntimeValue::Str(s) => s.clone(),
        _ => {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "string".to_string(),
                    found: "other".to_string(),
                },
                None,
                None,
            ))
        }
    };
    ctx.config.check_read(std::path::Path::new(&path))?;
    Ok(RuntimeValue::Bool(std::path::Path::new(&path).exists()))
}
