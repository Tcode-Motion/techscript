use techscript_runtime::{RuntimeError, RuntimeErrorKind, RuntimeValue};

/// Evaluates a unary operator on a value.
pub fn eval_unary(op: &str, right: RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    match op {
        "-" => match right {
            RuntimeValue::Int(i) => {
                let neg = i.checked_neg().ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::InvalidOperation(
                            "Integer overflow in unary '-'".to_string(),
                        ),
                        None,
                        None,
                    )
                })?;
                Ok(RuntimeValue::Int(neg))
            }
            RuntimeValue::Float(f) => Ok(RuntimeValue::Float(-f)),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "number".to_string(),
                    found: right.runtime_type().to_string(),
                },
                None,
                None,
            )),
        },
        "+" => match right {
            RuntimeValue::Int(_) | RuntimeValue::Float(_) => Ok(right),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "number".to_string(),
                    found: right.runtime_type().to_string(),
                },
                None,
                None,
            )),
        },
        "not" | "!" => Ok(RuntimeValue::Bool(!right.is_truthy())),
        "await" => {
            if let RuntimeValue::Map { entries, .. } = &right {
                let mut is_future = false;
                {
                    let entries_borrow = entries.borrow();
                    if entries_borrow.contains_key("state") && entries_borrow.contains_key("value")
                    {
                        is_future = true;
                    }
                }
                if is_future {
                    loop {
                        let state = {
                            let entries_borrow = entries.borrow();
                            entries_borrow
                                .get("state")
                                .cloned()
                                .unwrap_or(RuntimeValue::Null)
                        };
                        if let RuntimeValue::Str(s) = &state {
                            if s == "pending" {
                                techscript_stdlib::async_runtime::tick();
                                std::thread::yield_now();
                                continue;
                            } else if s == "resolved" {
                                let val = entries
                                    .borrow()
                                    .get("value")
                                    .cloned()
                                    .unwrap_or(RuntimeValue::Null);
                                return Ok(val);
                            } else if s == "rejected" {
                                let err_val = entries
                                    .borrow()
                                    .get("value")
                                    .cloned()
                                    .unwrap_or(RuntimeValue::Null);
                                return Err(RuntimeError::new(
                                    RuntimeErrorKind::InvalidOperation(format!(
                                        "Awaited future was rejected: {:?}",
                                        err_val
                                    )),
                                    None,
                                    None,
                                ));
                            }
                        }
                        break;
                    }
                }
            }
            Ok(right)
        }
        _ => Err(RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(format!("Unknown unary operator '{}'", op)),
            None,
            None,
        )),
    }
}

/// Evaluates a binary operator between two values.
pub fn eval_binary(
    op: &str,
    left: RuntimeValue,
    right: RuntimeValue,
) -> Result<RuntimeValue, RuntimeError> {
    match op {
        "+" => match (&left, &right) {
            (RuntimeValue::Int(i1), RuntimeValue::Int(i2)) => {
                let sum = i1.checked_add(*i2).ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::InvalidOperation("Integer overflow in '+'".to_string()),
                        None,
                        None,
                    )
                })?;
                Ok(RuntimeValue::Int(sum))
            }
            (RuntimeValue::Float(f1), RuntimeValue::Float(f2)) => Ok(RuntimeValue::Float(f1 + f2)),
            (RuntimeValue::Int(i), RuntimeValue::Float(f)) => {
                Ok(RuntimeValue::Float(*i as f64 + f))
            }
            (RuntimeValue::Float(f), RuntimeValue::Int(i)) => {
                Ok(RuntimeValue::Float(f + *i as f64))
            }
            (RuntimeValue::Str(s1), RuntimeValue::Str(s2)) => {
                Ok(RuntimeValue::Str(format!("{}{}", s1, s2)))
            }
            (RuntimeValue::List { items: a, .. }, RuntimeValue::List { items: b, .. }) => {
                let a_borrow = a.borrow();
                let b_borrow = b.borrow();
                let mut combined = Vec::with_capacity(a_borrow.len() + b_borrow.len());
                combined.extend(a_borrow.iter().cloned());
                combined.extend(b_borrow.iter().cloned());
                Ok(RuntimeValue::List {
                    items: std::rc::Rc::new(std::cell::RefCell::new(combined)),
                    is_const: false,
                })
            }
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "compatible numbers, strings, or lists for '+'".to_string(),
                    found: format!("{} and {}", left.runtime_type(), right.runtime_type()),
                },
                None,
                None,
            )),
        },
        "-" => match (left, right) {
            (RuntimeValue::Int(i1), RuntimeValue::Int(i2)) => {
                let diff = i1.checked_sub(i2).ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::InvalidOperation("Integer overflow in '-'".to_string()),
                        None,
                        None,
                    )
                })?;
                Ok(RuntimeValue::Int(diff))
            }
            (RuntimeValue::Float(f1), RuntimeValue::Float(f2)) => Ok(RuntimeValue::Float(f1 - f2)),
            (RuntimeValue::Int(i), RuntimeValue::Float(f)) => Ok(RuntimeValue::Float(i as f64 - f)),
            (RuntimeValue::Float(f), RuntimeValue::Int(i)) => Ok(RuntimeValue::Float(f - i as f64)),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "numbers".to_string(),
                    found: "mismatched types".to_string(),
                },
                None,
                None,
            )),
        },
        "*" => match (left, right) {
            (RuntimeValue::Int(i1), RuntimeValue::Int(i2)) => {
                let prod = i1.checked_mul(i2).ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::InvalidOperation("Integer overflow in '*'".to_string()),
                        None,
                        None,
                    )
                })?;
                Ok(RuntimeValue::Int(prod))
            }
            (RuntimeValue::Float(f1), RuntimeValue::Float(f2)) => Ok(RuntimeValue::Float(f1 * f2)),
            (RuntimeValue::Int(i), RuntimeValue::Float(f)) => Ok(RuntimeValue::Float(i as f64 * f)),
            (RuntimeValue::Float(f), RuntimeValue::Int(i)) => Ok(RuntimeValue::Float(f * i as f64)),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "numbers".to_string(),
                    found: "mismatched types".to_string(),
                },
                None,
                None,
            )),
        },
        "/" => {
            let (f1, f2) = match (left, right) {
                (RuntimeValue::Int(i1), RuntimeValue::Int(i2)) => (i1 as f64, i2 as f64),
                (RuntimeValue::Float(f1), RuntimeValue::Float(f2)) => (f1, f2),
                (RuntimeValue::Int(i), RuntimeValue::Float(f)) => (i as f64, f),
                (RuntimeValue::Float(f), RuntimeValue::Int(i)) => (f, i as f64),
                _ => {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "numbers".to_string(),
                            found: "mismatched types".to_string(),
                        },
                        None,
                        None,
                    ))
                }
            };
            if f2 == 0.0 {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::DivisionByZero,
                    None,
                    None,
                ));
            }
            Ok(RuntimeValue::Float(f1 / f2))
        }
        "//" => {
            let (i1, i2) = match (left, right) {
                (RuntimeValue::Int(i1), RuntimeValue::Int(i2)) => (i1, i2),
                _ => {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "integers".to_string(),
                            found: "mismatched types".to_string(),
                        },
                        None,
                        None,
                    ))
                }
            };
            if i2 == 0 {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::DivisionByZero,
                    None,
                    None,
                ));
            }
            let quot = i1.checked_div(i2).ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidOperation("Integer overflow in '//'".to_string()),
                    None,
                    None,
                )
            })?;
            Ok(RuntimeValue::Int(quot))
        }
        "**" => {
            let (f1, f2) = match (left, right) {
                (RuntimeValue::Int(i1), RuntimeValue::Int(i2)) => (i1 as f64, i2 as f64),
                (RuntimeValue::Float(f1), RuntimeValue::Float(f2)) => (f1, f2),
                (RuntimeValue::Int(i), RuntimeValue::Float(f)) => (i as f64, f),
                (RuntimeValue::Float(f), RuntimeValue::Int(i)) => (f, i as f64),
                _ => {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "numbers".to_string(),
                            found: "mismatched types".to_string(),
                        },
                        None,
                        None,
                    ))
                }
            };
            Ok(RuntimeValue::Float(f1.powf(f2)))
        }
        "%" => {
            match (&left, &right) {
                (RuntimeValue::Int(_), RuntimeValue::Int(0)) => Err(RuntimeError::new(
                    RuntimeErrorKind::DivisionByZero,
                    None,
                    None,
                )),
                (RuntimeValue::Float(_), RuntimeValue::Float(f)) if *f == 0.0 => Err(
                    RuntimeError::new(RuntimeErrorKind::DivisionByZero, None, None),
                ),
                (RuntimeValue::Int(_), RuntimeValue::Float(f)) if *f == 0.0 => Err(
                    RuntimeError::new(RuntimeErrorKind::DivisionByZero, None, None),
                ),
                (RuntimeValue::Float(_), RuntimeValue::Int(0)) => Err(RuntimeError::new(
                    RuntimeErrorKind::DivisionByZero,
                    None,
                    None,
                )),
                (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
                    Ok(RuntimeValue::Int(a.wrapping_rem(*b)))
                }
                (RuntimeValue::Float(a), RuntimeValue::Float(b)) => Ok(RuntimeValue::Float(a % b)),
                (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                    Ok(RuntimeValue::Float((*a as f64) % b))
                }
                (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                    Ok(RuntimeValue::Float(a % (*b as f64)))
                }
                _ => Err(RuntimeError::new(
                    RuntimeErrorKind::TypeMismatch {
                        expected: "numbers for '%'".to_string(),
                        found: format!("{} and {}", left.runtime_type(), right.runtime_type()),
                    },
                    None,
                    None,
                )),
            }
        }
        "<" => match (left, right) {
            (RuntimeValue::Int(i1), RuntimeValue::Int(i2)) => Ok(RuntimeValue::Bool(i1 < i2)),
            (RuntimeValue::Float(f1), RuntimeValue::Float(f2)) => Ok(RuntimeValue::Bool(f1 < f2)),
            (RuntimeValue::Int(i), RuntimeValue::Float(f)) => Ok(RuntimeValue::Bool(
                techscript_runtime::value::cmp_int_float(i, f) == Some(std::cmp::Ordering::Less),
            )),
            (RuntimeValue::Float(f), RuntimeValue::Int(i)) => Ok(RuntimeValue::Bool(
                techscript_runtime::value::cmp_int_float(i, f) == Some(std::cmp::Ordering::Greater),
            )),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "numbers".to_string(),
                    found: "mismatched types".to_string(),
                },
                None,
                None,
            )),
        },
        "<=" => match (left, right) {
            (RuntimeValue::Int(i1), RuntimeValue::Int(i2)) => Ok(RuntimeValue::Bool(i1 <= i2)),
            (RuntimeValue::Float(f1), RuntimeValue::Float(f2)) => Ok(RuntimeValue::Bool(f1 <= f2)),
            (RuntimeValue::Int(i), RuntimeValue::Float(f)) => Ok(RuntimeValue::Bool(matches!(
                techscript_runtime::value::cmp_int_float(i, f),
                Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
            ))),
            (RuntimeValue::Float(f), RuntimeValue::Int(i)) => Ok(RuntimeValue::Bool(matches!(
                techscript_runtime::value::cmp_int_float(i, f),
                Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
            ))),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "numbers".to_string(),
                    found: "mismatched types".to_string(),
                },
                None,
                None,
            )),
        },
        ">" => match (left, right) {
            (RuntimeValue::Int(i1), RuntimeValue::Int(i2)) => Ok(RuntimeValue::Bool(i1 > i2)),
            (RuntimeValue::Float(f1), RuntimeValue::Float(f2)) => Ok(RuntimeValue::Bool(f1 > f2)),
            (RuntimeValue::Int(i), RuntimeValue::Float(f)) => Ok(RuntimeValue::Bool(
                techscript_runtime::value::cmp_int_float(i, f) == Some(std::cmp::Ordering::Greater),
            )),
            (RuntimeValue::Float(f), RuntimeValue::Int(i)) => Ok(RuntimeValue::Bool(
                techscript_runtime::value::cmp_int_float(i, f) == Some(std::cmp::Ordering::Less),
            )),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "numbers".to_string(),
                    found: "mismatched types".to_string(),
                },
                None,
                None,
            )),
        },
        ">=" => match (left, right) {
            (RuntimeValue::Int(i1), RuntimeValue::Int(i2)) => Ok(RuntimeValue::Bool(i1 >= i2)),
            (RuntimeValue::Float(f1), RuntimeValue::Float(f2)) => Ok(RuntimeValue::Bool(f1 >= f2)),
            (RuntimeValue::Int(i), RuntimeValue::Float(f)) => Ok(RuntimeValue::Bool(matches!(
                techscript_runtime::value::cmp_int_float(i, f),
                Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
            ))),
            (RuntimeValue::Float(f), RuntimeValue::Int(i)) => Ok(RuntimeValue::Bool(matches!(
                techscript_runtime::value::cmp_int_float(i, f),
                Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
            ))),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "numbers".to_string(),
                    found: "mismatched types".to_string(),
                },
                None,
                None,
            )),
        },
        "==" => Ok(RuntimeValue::Bool(left == right)),
        "!=" => Ok(RuntimeValue::Bool(left != right)),
        "===" => Ok(RuntimeValue::Bool(left.physical_eq(&right))),
        "in" => match (left, right) {
            (RuntimeValue::Str(needle), RuntimeValue::Str(haystack)) => {
                Ok(RuntimeValue::Bool(haystack.contains(&needle)))
            }
            (val, RuntimeValue::List { items, .. }) => {
                Ok(RuntimeValue::Bool(items.borrow().contains(&val)))
            }
            (val, RuntimeValue::Tuple(elements)) => Ok(RuntimeValue::Bool(elements.contains(&val))),
            (RuntimeValue::Str(key), RuntimeValue::Map { entries, .. }) => {
                Ok(RuntimeValue::Bool(entries.borrow().contains_key(&key)))
            }
            (_, other) => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "string, list, tuple, or map".to_string(),
                    found: other.runtime_type().to_string(),
                },
                None,
                None,
            )),
        },
        _ => Err(RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(format!("Unknown binary operator '{}'", op)),
            None,
            None,
        )),
    }
}
