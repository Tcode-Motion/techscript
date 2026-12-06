use crate::{StdFunction, StdlibModule, StdlibRegistry};
use std::collections::HashMap;
use std::rc::Rc;
use techscript_runtime::{
    error::{RuntimeError, RuntimeErrorKind},
    value::RuntimeValue,
};

fn register_list_functions(
    exports: &mut HashMap<String, Rc<dyn techscript_runtime::function::Callable>>,
) {
    exports.insert(
        "push".to_string(),
        Rc::new(StdFunction {
            name: "push".to_string(),
            arity: 2,
            callback: |_ctx, args| {
                if let RuntimeValue::List { items, is_const } = &args[0] {
                    if *is_const {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation(
                                "Cannot modify constant list".to_string(),
                            ),
                            None,
                            None,
                        ));
                    }
                    items.borrow_mut().push(args[1].clone());
                    Ok(RuntimeValue::Null)
                } else {
                    Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "List".to_string(),
                            found: args[0].runtime_type().to_string(),
                        },
                        None,
                        None,
                    ))
                }
            },
        }),
    );

    exports.insert(
        "pop".to_string(),
        Rc::new(StdFunction {
            name: "pop".to_string(),
            arity: 1,
            callback: |_ctx, args| {
                if let RuntimeValue::List { items, is_const } = &args[0] {
                    if *is_const {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation(
                                "Cannot modify constant list".to_string(),
                            ),
                            None,
                            None,
                        ));
                    }
                    let popped = items.borrow_mut().pop().unwrap_or(RuntimeValue::Null);
                    Ok(popped)
                } else {
                    Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "List".to_string(),
                            found: args[0].runtime_type().to_string(),
                        },
                        None,
                        None,
                    ))
                }
            },
        }),
    );

    exports.insert(
        "sort".to_string(),
        Rc::new(StdFunction {
            name: "sort".to_string(),
            arity: 1,
            callback: |_ctx, args| {
                if let RuntimeValue::List { items, is_const } = &args[0] {
                    if *is_const {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation(
                                "Cannot modify constant list".to_string(),
                            ),
                            None,
                            None,
                        ));
                    }
                    let mut borrowed = items.borrow_mut();
                    // Validate pairwise comparability before sorting
                    for pair in borrowed.windows(2) {
                        compare_sort_values(&pair[0], &pair[1])?;
                    }
                    let mut sort_err: Option<RuntimeError> = None;
                    borrowed.sort_by(|a, b| match compare_sort_values(a, b) {
                        Ok(ord) => ord,
                        Err(e) => {
                            if sort_err.is_none() {
                                sort_err = Some(e);
                            }
                            std::cmp::Ordering::Equal
                        }
                    });
                    if let Some(e) = sort_err {
                        return Err(e);
                    }
                    Ok(RuntimeValue::Null)
                } else {
                    Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "List".to_string(),
                            found: args[0].runtime_type().to_string(),
                        },
                        None,
                        None,
                    ))
                }
            },
        }),
    );

    exports.insert(
        "sort_by".to_string(),
        Rc::new(StdFunction {
            name: "sort_by".to_string(),
            arity: 2,
            callback: |_ctx, args| {
                let key = args[1].try_into_string()?;
                if let RuntimeValue::List { items, is_const } = &args[0] {
                    if *is_const {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation("Const".to_string()),
                            None,
                            None,
                        ));
                    }
                    let mut borrow = items.borrow_mut();
                    borrow.sort_by(|a, b| {
                        let va = match a {
                            RuntimeValue::Map { entries, .. } => entries
                                .borrow()
                                .get(&key)
                                .cloned()
                                .unwrap_or(RuntimeValue::Null),
                            _ => RuntimeValue::Null,
                        };
                        let vb = match b {
                            RuntimeValue::Map { entries, .. } => entries
                                .borrow()
                                .get(&key)
                                .cloned()
                                .unwrap_or(RuntimeValue::Null),
                            _ => RuntimeValue::Null,
                        };
                        match (&va, &vb) {
                            (RuntimeValue::Int(x), RuntimeValue::Int(y)) => x.cmp(y),
                            (RuntimeValue::Float(x), RuntimeValue::Float(y)) => {
                                x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal)
                            }
                            (RuntimeValue::Int(x), RuntimeValue::Float(y)) => {
                                techscript_runtime::value::cmp_int_float(*x, *y)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            }
                            (RuntimeValue::Float(x), RuntimeValue::Int(y)) => {
                                techscript_runtime::value::cmp_int_float(*y, *x)
                                    .map(|o| o.reverse())
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            }
                            (RuntimeValue::Str(x), RuntimeValue::Str(y)) => x.cmp(y),
                            _ => va.to_string().cmp(&vb.to_string()),
                        }
                    });
                    Ok(RuntimeValue::Null)
                } else {
                    Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "List".to_string(),
                            found: args[0].runtime_type().to_string(),
                        },
                        None,
                        None,
                    ))
                }
            },
        }),
    );

    exports.insert(
        "reverse".to_string(),
        Rc::new(StdFunction {
            name: "reverse".to_string(),
            arity: 1,
            callback: |_ctx, args| {
                if let RuntimeValue::List { items, is_const } = &args[0] {
                    if *is_const {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation(
                                "Cannot modify constant list".to_string(),
                            ),
                            None,
                            None,
                        ));
                    }
                    items.borrow_mut().reverse();
                    Ok(RuntimeValue::Null)
                } else {
                    Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "List".to_string(),
                            found: args[0].runtime_type().to_string(),
                        },
                        None,
                        None,
                    ))
                }
            },
        }),
    );
}

fn compare_sort_values(
    a: &RuntimeValue,
    b: &RuntimeValue,
) -> Result<std::cmp::Ordering, RuntimeError> {
    match (a, b) {
        (RuntimeValue::Int(x), RuntimeValue::Int(y)) => Ok(x.cmp(y)),
        (RuntimeValue::Float(x), RuntimeValue::Float(y)) => x.partial_cmp(y).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidOperation("Cannot sort NaN float values".to_string()),
                None,
                None,
            )
        }),
        (RuntimeValue::Int(x), RuntimeValue::Float(y)) => {
            techscript_runtime::value::cmp_int_float(*x, *y).ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidOperation("Cannot sort NaN float values".to_string()),
                    None,
                    None,
                )
            })
        }
        (RuntimeValue::Float(x), RuntimeValue::Int(y)) => {
            techscript_runtime::value::cmp_int_float(*y, *x)
                .map(|o| o.reverse())
                .ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::InvalidOperation(
                            "Cannot sort NaN float values".to_string(),
                        ),
                        None,
                        None,
                    )
                })
        }
        (RuntimeValue::Str(x), RuntimeValue::Str(y)) => Ok(x.cmp(y)),
        (RuntimeValue::Bool(x), RuntimeValue::Bool(y)) => Ok(x.cmp(y)),
        _ => Err(RuntimeError::new(
            RuntimeErrorKind::TypeMismatch {
                expected: format!("comparable {}", a.runtime_type()),
                found: b.runtime_type().to_string(),
            },
            None,
            None,
        )),
    }
}

fn register_common_functions(
    exports: &mut HashMap<String, Rc<dyn techscript_runtime::function::Callable>>,
) {
    exports.insert(
        "insert".to_string(),
        Rc::new(StdFunction {
            name: "insert".to_string(),
            arity: 3,
            callback: |_ctx, args| match &args[0] {
                RuntimeValue::List { items, is_const } => {
                    if *is_const {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation("Const".to_string()),
                            None,
                            None,
                        ));
                    }
                    let idx = args[1].try_into_int()? as usize;
                    if idx <= items.borrow().len() {
                        items.borrow_mut().insert(idx, args[2].clone());
                    }
                    Ok(RuntimeValue::Null)
                }
                RuntimeValue::Map {
                    entries, is_const, ..
                } => {
                    if *is_const {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation("Const".to_string()),
                            None,
                            None,
                        ));
                    }
                    let key = args[1].try_into_map_key()?;
                    entries.borrow_mut().insert(key, args[2].clone());
                    Ok(RuntimeValue::Null)
                }
                _ => Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidOperation("Type error".to_string()),
                    None,
                    None,
                )),
            },
        }),
    );

    exports.insert(
        "remove".to_string(),
        Rc::new(StdFunction {
            name: "remove".to_string(),
            arity: 2,
            callback: |_ctx, args| match &args[0] {
                RuntimeValue::List { items, is_const } => {
                    if *is_const {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation("Const".to_string()),
                            None,
                            None,
                        ));
                    }
                    let raw_idx = args[1].try_into_int()?;
                    let len = items.borrow().len();
                    if raw_idx < 0 || (raw_idx as usize) >= len {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation(format!(
                                "Index {} out of bounds for list of length {}",
                                raw_idx, len
                            )),
                            None,
                            None,
                        ));
                    }
                    let val = items.borrow_mut().remove(raw_idx as usize);
                    Ok(val)
                }
                RuntimeValue::Map {
                    entries, is_const, ..
                } => {
                    if *is_const {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation("Const".to_string()),
                            None,
                            None,
                        ));
                    }
                    let key = args[1].try_into_map_key()?;
                    let val = entries
                        .borrow_mut()
                        .shift_remove(&key)
                        .unwrap_or(RuntimeValue::Null);
                    Ok(val)
                }
                _ => Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidOperation("Type error".to_string()),
                    None,
                    None,
                )),
            },
        }),
    );

    exports.insert(
        "length".to_string(),
        Rc::new(StdFunction {
            name: "length".to_string(),
            arity: 1,
            callback: |_ctx, args| {
                techscript_runtime::native_function::runtime_value_length(&args[0])
            },
        }),
    );

    exports.insert(
        "clear".to_string(),
        Rc::new(StdFunction {
            name: "clear".to_string(),
            arity: 1,
            callback: |_ctx, args| {
                match &args[0] {
                    RuntimeValue::List { items, is_const } => {
                        if *is_const {
                            return Err(RuntimeError::new(
                                RuntimeErrorKind::InvalidOperation("Const".to_string()),
                                None,
                                None,
                            ));
                        }
                        items.borrow_mut().clear();
                    }
                    RuntimeValue::Map {
                        entries, is_const, ..
                    } => {
                        if *is_const {
                            return Err(RuntimeError::new(
                                RuntimeErrorKind::InvalidOperation("Const".to_string()),
                                None,
                                None,
                            ));
                        }
                        entries.borrow_mut().clear();
                    }
                    _ => {}
                }
                Ok(RuntimeValue::Null)
            },
        }),
    );
}

fn register_map_functions(
    exports: &mut HashMap<String, Rc<dyn techscript_runtime::function::Callable>>,
) {
    exports.insert(
        "keys".to_string(),
        Rc::new(StdFunction {
            name: "keys".to_string(),
            arity: 1,
            callback: |_ctx, args| {
                if let RuntimeValue::Map { entries, .. } = &args[0] {
                    let k_list: Vec<RuntimeValue> = entries
                        .borrow()
                        .keys()
                        .map(|k| RuntimeValue::Str(k.clone()))
                        .collect();
                    Ok(RuntimeValue::List {
                        items: Rc::new(std::cell::RefCell::new(k_list)),
                        is_const: false,
                    })
                } else {
                    Ok(RuntimeValue::List {
                        items: Rc::new(std::cell::RefCell::new(vec![])),
                        is_const: false,
                    })
                }
            },
        }),
    );

    exports.insert(
        "values".to_string(),
        Rc::new(StdFunction {
            name: "values".to_string(),
            arity: 1,
            callback: |_ctx, args| {
                if let RuntimeValue::Map { entries, .. } = &args[0] {
                    let v_list: Vec<RuntimeValue> = entries.borrow().values().cloned().collect();
                    Ok(RuntimeValue::List {
                        items: Rc::new(std::cell::RefCell::new(v_list)),
                        is_const: false,
                    })
                } else {
                    Ok(RuntimeValue::List {
                        items: Rc::new(std::cell::RefCell::new(vec![])),
                        is_const: false,
                    })
                }
            },
        }),
    );

    exports.insert(
        "contains".to_string(),
        Rc::new(StdFunction {
            name: "contains".to_string(),
            arity: 2,
            callback: |_ctx, args| {
                let found = match &args[0] {
                    RuntimeValue::List { items, .. } => items.borrow().iter().any(|x| {
                        x.try_into_string().unwrap_or_default()
                            == args[1].try_into_string().unwrap_or_default()
                    }),
                    RuntimeValue::Map { entries, .. } => {
                        let k = args[1].try_into_string().unwrap_or_default();
                        entries.borrow().contains_key(&k)
                    }
                    _ => false,
                };
                Ok(RuntimeValue::Bool(found))
            },
        }),
    );
}

impl StdlibRegistry {
    pub fn register_collections(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        register_list_functions(&mut exports);
        register_common_functions(&mut exports);
        register_map_functions(&mut exports);

        self.register_module(
            "std.collections",
            StdlibModule {
                name: "std.collections".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}
