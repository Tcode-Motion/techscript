use crate::error::VMError;
use crate::frame::{CallFrame, ExceptionHandler};
use crate::vm::VM;
use std::cell::RefCell;
use std::rc::Rc;
use techscript_ast::LiteralVal;
use techscript_bytecode::{Opcode, Operand};
use techscript_runtime::{collections, RuntimeValue};

impl VM {
    /// Inner instruction fetch-decode-execute loop with unified exception unwinding.
    pub(crate) fn execute_loop(&mut self) -> Result<RuntimeValue, VMError> {
        while self.running {
            let (func_idx, ip_before) = {
                let frame = self.frames.last().ok_or(VMError::StackUnderflow)?;
                (frame.function_idx as usize, frame.ip)
            };

            match self.step_instruction() {
                Ok(Some(val)) => return Ok(val),
                Ok(None) => {}
                Err(err) => {
                    if let Some(func) = self.module.functions.get(func_idx) {
                        self.last_error_span = func.source_map.resolve(ip_before as u32);
                    }
                    if matches!(err, VMError::StackOverflow(_)) {
                        self.running = false;
                        return Err(err);
                    }
                    let msg = err.to_string();
                    let mut handler_found = false;
                    while let Some(frame) = self.frames.last_mut() {
                        if let Some(handler) = frame.handlers.pop() {
                            self.stack.truncate(handler.stack_depth);
                            self.stack.push(RuntimeValue::Str(msg.clone()))?;
                            frame.ip = handler.catch_ip;
                            handler_found = true;
                            break;
                        }
                        self.frames.pop();
                    }
                    if !handler_found {
                        self.running = false;
                        return Err(err);
                    }
                }
            }
        }

        Ok(RuntimeValue::Null)
    }

    fn step_instruction(&mut self) -> Result<Option<RuntimeValue>, VMError> {
        let frame = self.frames.last_mut().ok_or(VMError::StackUnderflow)?;
        let func = &self.module.functions[frame.function_idx as usize];

        if frame.ip >= func.chunk.instructions.len() {
            // Implicit return from function
            if self.frames.pop().is_none() {
                self.running = false;
                return Ok(Some(RuntimeValue::Null));
            }
            if self.frames.is_empty() {
                self.running = false;
                return Ok(Some(RuntimeValue::Null));
            }
            return Ok(None);
        }

        let inst = &func.chunk.instructions[frame.ip];
        let inst_op = inst.op;
        let ip = frame.ip;
        frame.ip += 1;

        let inst_operands = inst.operands.as_slice();

        // Diagnostics and tracing
        self.profiler.record_instruction();
        self.profiler.record_stack_height(self.stack.len());

        if self.debugger.is_enabled() {
            self.debugger.trace_instruction(
                func,
                ip,
                inst_op,
                inst_operands,
                self.stack.data_slice(),
            );
        }

        match inst_op {
                Opcode::NoOp => {}

                Opcode::LoadConst => {
                    if let Some(Operand::ConstantIndex(c_idx)) = inst_operands.first() {
                        let lit = func
                            .chunk
                            .constants
                            .get(*c_idx)
                            .ok_or(VMError::InvalidConstant(*c_idx))?;
                        let val = match lit {
                            LiteralVal::Int(n) => RuntimeValue::Int(*n),
                            LiteralVal::Float(f) => RuntimeValue::Float(*f),
                            LiteralVal::Str(s) => RuntimeValue::Str(s.clone()),
                            LiteralVal::Bool(b) => RuntimeValue::Bool(*b),
                            LiteralVal::None => RuntimeValue::Null,
                        };
                        self.stack.push(val)?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::LoadLocal => {
                    if let Some(Operand::LocalIndex(l_idx)) = inst_operands.first() {
                        let bp = frame.base_pointer;
                        let val = self.stack.get(bp + *l_idx as usize)?;
                        self.stack.push(val.clone())?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::StoreLocal => {
                    if let Some(Operand::LocalIndex(l_idx)) = inst_operands.first() {
                        let bp = frame.base_pointer;
                        let val = self.stack.pop()?;
                        self.stack.set(bp + *l_idx as usize, val)?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::LoadGlobal => {
                    if let Some(Operand::GlobalIndex(g_idx)) = inst_operands.first() {
                        let name = match *g_idx {
                            999 => "say".to_string(),
                            998 => "range".to_string(),
                            997 => "ask".to_string(),
                            996 => "fstring_concat".to_string(),
                            idx => {
                                if idx as usize >= self.module.globals.len() {
                                    return Err(VMError::RuntimeException(format!(
                                        "Global index {} out of bounds",
                                        idx
                                    )));
                                }
                                self.module.globals[idx as usize].0.clone()
                            }
                        };
                        let val = if let Some(val) = self.globals.get(&name) {
                            val.clone()
                        } else if self.module.functions.iter().any(|f| f.name == name)
                            || self.native_bridge.has_function(&name)
                        {
                            RuntimeValue::Str(name)
                        } else {
                            RuntimeValue::Null
                        };
                        self.stack.push(val)?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::StoreGlobal => {
                    if let Some(Operand::GlobalIndex(g_idx)) = inst_operands.first() {
                        let name = match *g_idx {
                            999 => "say".to_string(),
                            998 => "range".to_string(),
                            997 => "ask".to_string(),
                            996 => "fstring_concat".to_string(),
                            idx => {
                                if idx as usize >= self.module.globals.len() {
                                    return Err(VMError::RuntimeException(format!(
                                        "Global index {} out of bounds",
                                        idx
                                    )));
                                }
                                self.module.globals[idx as usize].0.clone()
                            }
                        };
                        let val = self.stack.pop()?;
                        self.globals.insert(name, val);
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::Pop => {
                    let _ = self.stack.pop()?;
                }

                Opcode::Dup => {
                    let val = self.stack.peek()?.clone();
                    self.stack.push(val)?;
                }

                Opcode::Add => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = match (&left, &right) {
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Int(a.checked_add(*b).ok_or_else(|| {
                                VMError::RuntimeException("Integer overflow in '+'".to_string())
                            })?)
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => {
                            RuntimeValue::Float(a + b)
                        }
                        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                            RuntimeValue::Float(*a as f64 + b)
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Float(a + *b as f64)
                        }
                        (RuntimeValue::Str(a), RuntimeValue::Str(b)) => {
                            let mut combined = String::with_capacity(a.len() + b.len());
                            combined.push_str(a);
                            combined.push_str(b);
                            RuntimeValue::Str(combined)
                        }
                        (
                            RuntimeValue::List { items: a, .. },
                            RuntimeValue::List { items: b, .. },
                        ) => {
                            let a_borrow = a.borrow();
                            let b_borrow = b.borrow();
                            let mut combined = Vec::with_capacity(a_borrow.len() + b_borrow.len());
                            combined.extend(a_borrow.iter().cloned());
                            combined.extend(b_borrow.iter().cloned());
                            RuntimeValue::List {
                                items: std::rc::Rc::new(std::cell::RefCell::new(combined)),
                                is_const: false,
                            }
                        }
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot add {} and {} with '+'",
                                left.runtime_type(),
                                right.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(res)?;
                }

                Opcode::Sub => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = match (&left, &right) {
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Int(a.checked_sub(*b).ok_or_else(|| {
                                VMError::RuntimeException("Integer overflow in '-'".to_string())
                            })?)
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => {
                            RuntimeValue::Float(a - b)
                        }
                        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                            RuntimeValue::Float(*a as f64 - b)
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Float(a - *b as f64)
                        }
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot subtract {} from {} with '-'",
                                right.runtime_type(),
                                left.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(res)?;
                }

                Opcode::Mul => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = match (&left, &right) {
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Int(a.checked_mul(*b).ok_or_else(|| {
                                VMError::RuntimeException("Integer overflow in '*'".to_string())
                            })?)
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => {
                            RuntimeValue::Float(a * b)
                        }
                        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                            RuntimeValue::Float(*a as f64 * b)
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Float(a * *b as f64)
                        }
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot multiply {} and {} with '*'",
                                left.runtime_type(),
                                right.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(res)?;
                }

                Opcode::Div => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let (f1, f2) = match (&left, &right) {
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => (*a as f64, *b as f64),
                        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => (*a, *b),
                        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => (*a as f64, *b),
                        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => (*a, *b as f64),
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot divide {} by {} with '/'",
                                left.runtime_type(),
                                right.runtime_type()
                            )))
                        }
                    };
                    if f2 == 0.0 {
                        return Err(VMError::DivisionByZero);
                    }
                    self.stack.push(RuntimeValue::Float(f1 / f2))?;
                }

                Opcode::Mod => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = match (&left, &right) {
                        (RuntimeValue::Int(_), RuntimeValue::Int(0)) => {
                            return Err(VMError::DivisionByZero)
                        }
                        (RuntimeValue::Float(_), RuntimeValue::Float(f)) if *f == 0.0 => {
                            return Err(VMError::DivisionByZero)
                        }
                        (RuntimeValue::Int(_), RuntimeValue::Float(f)) if *f == 0.0 => {
                            return Err(VMError::DivisionByZero)
                        }
                        (RuntimeValue::Float(_), RuntimeValue::Int(0)) => {
                            return Err(VMError::DivisionByZero)
                        }
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Int(a.wrapping_rem(*b))
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => {
                            RuntimeValue::Float(a % b)
                        }
                        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                            RuntimeValue::Float((*a as f64) % b)
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Float(a % (*b as f64))
                        }
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot compute remainder of {} and {} with '%'",
                                left.runtime_type(),
                                right.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(res)?;
                }

                Opcode::IntDiv => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = match (&left, &right) {
                        (RuntimeValue::Int(_), RuntimeValue::Int(0)) => {
                            return Err(VMError::DivisionByZero)
                        }
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Int(a.checked_div(*b).ok_or_else(|| {
                                VMError::RuntimeException("Integer overflow in '//'".to_string())
                            })?)
                        }
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot integer-divide {} by {} with '//'",
                                left.runtime_type(),
                                right.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(res)?;
                }

                Opcode::Pow => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = match (&left, &right) {
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Float((*a as f64).powf(*b as f64))
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => {
                            RuntimeValue::Float(a.powf(*b))
                        }
                        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                            RuntimeValue::Float((*a as f64).powf(*b))
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                            RuntimeValue::Float(a.powf(*b as f64))
                        }
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot raise {} to power {} with '**'",
                                left.runtime_type(),
                                right.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(res)?;
                }

                Opcode::Neg => {
                    let val = self.stack.pop()?;
                    let res = match &val {
                        RuntimeValue::Int(n) => RuntimeValue::Int(-n),
                        RuntimeValue::Float(f) => RuntimeValue::Float(-f),
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot apply unary '-' to {}",
                                val.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(res)?;
                }

                Opcode::Not => {
                    let val = self.stack.pop()?;
                    self.stack.push(RuntimeValue::Bool(!val.is_truthy()))?;
                }

                Opcode::Await => {
                    let val = self.stack.pop()?;
                    if let RuntimeValue::Map { entries, .. } = &val {
                        let mut is_future = false;
                        {
                            let entries_borrow = entries.borrow();
                            if entries_borrow.contains_key("state")
                                && entries_borrow.contains_key("value")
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
                                        return Ok(None);
                                    } else if s == "resolved" {
                                        let resolved_val = entries
                                            .borrow()
                                            .get("value")
                                            .cloned()
                                            .unwrap_or(RuntimeValue::Null);
                                        self.stack.push(resolved_val)?;
                                        break;
                                    } else if s == "rejected" {
                                        let err_val = entries
                                            .borrow()
                                            .get("value")
                                            .cloned()
                                            .unwrap_or(RuntimeValue::Null);
                                        return Err(VMError::RuntimeException(format!(
                                            "Awaited future was rejected: {:?}",
                                            err_val
                                        )));
                                    }
                                }
                                self.stack.push(val.clone())?;
                                break;
                            }
                        } else {
                            self.stack.push(val)?;
                        }
                    } else {
                        self.stack.push(val)?;
                    }
                }

                Opcode::Equal => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    self.stack.push(RuntimeValue::Bool(left == right))?;
                }

                Opcode::StrictEqual => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = left.runtime_type() == right.runtime_type() && left == right;
                    self.stack.push(RuntimeValue::Bool(res))?;
                }

                Opcode::NotEqual => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    self.stack.push(RuntimeValue::Bool(left != right))?;
                }

                Opcode::Or => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    self.stack
                        .push(RuntimeValue::Bool(left.is_truthy() || right.is_truthy()))?;
                }

                Opcode::And => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    self.stack
                        .push(RuntimeValue::Bool(left.is_truthy() && right.is_truthy()))?;
                }

                Opcode::Less => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = match (&left, &right) {
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => a < b,
                        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => a < b,
                        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                            techscript_runtime::value::cmp_int_float(*a, *b)
                                == Some(std::cmp::Ordering::Less)
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                            techscript_runtime::value::cmp_int_float(*b, *a)
                                == Some(std::cmp::Ordering::Greater)
                        }
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot compare {} and {} with '<'",
                                left.runtime_type(),
                                right.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(RuntimeValue::Bool(res))?;
                }

                Opcode::LessEqual => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = match (&left, &right) {
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => a <= b,
                        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => a <= b,
                        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => matches!(
                            techscript_runtime::value::cmp_int_float(*a, *b),
                            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
                        ),
                        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => matches!(
                            techscript_runtime::value::cmp_int_float(*b, *a),
                            Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
                        ),
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot compare {} and {} with '<='",
                                left.runtime_type(),
                                right.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(RuntimeValue::Bool(res))?;
                }

                Opcode::Greater => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = match (&left, &right) {
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => a > b,
                        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => a > b,
                        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                            techscript_runtime::value::cmp_int_float(*a, *b)
                                == Some(std::cmp::Ordering::Greater)
                        }
                        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                            techscript_runtime::value::cmp_int_float(*b, *a)
                                == Some(std::cmp::Ordering::Less)
                        }
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot compare {} and {} with '>'",
                                left.runtime_type(),
                                right.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(RuntimeValue::Bool(res))?;
                }

                Opcode::IncLocalInt => {
                    if let Some(Operand::LocalIndex(l_idx)) = inst_operands.first() {
                        let slot = frame.base_pointer + *l_idx as usize;
                        let val = self.stack.get(slot)?;
                        match val {
                            RuntimeValue::Int(i) => {
                                let next = i.checked_add(1).ok_or_else(|| {
                                    VMError::RuntimeException(
                                        "Integer overflow in '+'".to_string(),
                                    )
                                })?;
                                self.stack.set(slot, RuntimeValue::Int(next))?;
                            }
                            other => {
                                return Err(VMError::TypeError(format!(
                                    "cannot add {} and int with '+'",
                                    other.runtime_type()
                                )));
                            }
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::LoadLocalAdd => {
                    if let Some(Operand::LocalIndex(l_idx)) = inst_operands.first() {
                        let slot = frame.base_pointer + *l_idx as usize;
                        let left = self.stack.pop()?;
                        let right = self.stack.get(slot)?;
                        let res = match (&left, right) {
                            (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
                                RuntimeValue::Int(a.checked_add(*b).ok_or_else(|| {
                                    VMError::RuntimeException(
                                        "Integer overflow in '+'".to_string(),
                                    )
                                })?)
                            }
                            (RuntimeValue::Float(a), RuntimeValue::Float(b)) => {
                                RuntimeValue::Float(a + b)
                            }
                            (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                                RuntimeValue::Float(*a as f64 + b)
                            }
                            (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                                RuntimeValue::Float(a + *b as f64)
                            }
                            (RuntimeValue::Str(a), RuntimeValue::Str(b)) => {
                                let mut combined = String::with_capacity(a.len() + b.len());
                                combined.push_str(a);
                                combined.push_str(b);
                                RuntimeValue::Str(combined)
                            }
                            (
                                RuntimeValue::List { items: a, .. },
                                RuntimeValue::List { items: b, .. },
                            ) => {
                                let a_borrow = a.borrow();
                                let b_borrow = b.borrow();
                                let mut combined =
                                    Vec::with_capacity(a_borrow.len() + b_borrow.len());
                                combined.extend(a_borrow.iter().cloned());
                                combined.extend(b_borrow.iter().cloned());
                                RuntimeValue::List {
                                    items: std::rc::Rc::new(std::cell::RefCell::new(combined)),
                                    is_const: false,
                                }
                            }
                            _ => {
                                return Err(VMError::TypeError(format!(
                                    "cannot add {} and {} with '+'",
                                    left.runtime_type(),
                                    right.runtime_type()
                                )))
                            }
                        };
                        self.stack.push(res)?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::LessJumpIfFalse => {
                    if let Some(Operand::JumpOffset(offset)) = inst_operands.first() {
                        let right = self.stack.pop()?;
                        let left = self.stack.pop()?;
                        let cond = match (&left, &right) {
                            (RuntimeValue::Int(a), RuntimeValue::Int(b)) => a < b,
                            (RuntimeValue::Float(a), RuntimeValue::Float(b)) => a < b,
                            (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                                techscript_runtime::value::cmp_int_float(*a, *b)
                                    == Some(std::cmp::Ordering::Less)
                            }
                            (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                                techscript_runtime::value::cmp_int_float(*b, *a)
                                    == Some(std::cmp::Ordering::Greater)
                            }
                            _ => {
                                return Err(VMError::TypeError(format!(
                                    "cannot compare {} and {} with '<'",
                                    left.runtime_type(),
                                    right.runtime_type()
                                )))
                            }
                        };
                        if !cond {
                            frame.ip = ((frame.ip as i32 - 1) + offset) as usize;
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::GreaterEqual => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    let res = match (&left, &right) {
                        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => a >= b,
                        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => a >= b,
                        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => matches!(
                            techscript_runtime::value::cmp_int_float(*a, *b),
                            Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
                        ),
                        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => matches!(
                            techscript_runtime::value::cmp_int_float(*b, *a),
                            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
                        ),
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot compare {} and {} with '>='",
                                left.runtime_type(),
                                right.runtime_type()
                            )))
                        }
                    };
                    self.stack.push(RuntimeValue::Bool(res))?;
                }

                // PERFORMANCE OPTIMIZATION (Bolt):
                // We reuse the existing mutable `frame` reference acquired at the start of
                // the loop iteration rather than redundantly calling `self.frames.last_mut()`
                // for these control flow and exception opcodes. This reduces bounds checking
                // and RefCell borrow overhead on the hottest execution paths.
                Opcode::Jump => {
                    if let Some(Operand::JumpOffset(offset)) = inst_operands.first() {
                        frame.ip = ((frame.ip as i32 - 1) + offset) as usize;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::JumpIfTrue => {
                    if let Some(Operand::JumpOffset(offset)) = inst_operands.first() {
                        let cond = self.stack.pop()?;
                        if cond.is_truthy() {
                            frame.ip = ((frame.ip as i32 - 1) + offset) as usize;
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::JumpIfFalse => {
                    if let Some(Operand::JumpOffset(offset)) = inst_operands.first() {
                        let cond = self.stack.pop()?;
                        if !cond.is_truthy() {
                            frame.ip = ((frame.ip as i32 - 1) + offset) as usize;
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::Call => {
                    if let Some(Operand::Count(arg_count)) = inst_operands.first() {
                        // ⚡ Bolt Performance Optimization:
                        // Pre-allocate the argument vector capacity up to the available stack size.
                        // This avoids dynamic reallocation overhead in the hot VM loop while
                        // preventing potential OOM panics from malformed bytecode with huge argument counts.
                        let mut args =
                            Vec::with_capacity((*arg_count as usize).min(self.stack.len()));
                        for _ in 0..*arg_count {
                            args.push(self.stack.pop()?);
                        }
                        args.reverse();

                        let callee = self.stack.pop()?;
                        match callee {
                            RuntimeValue::Str(name) => {
                                // User-defined functions in the module take precedence over global native aliases
                                if let Some(target_idx) =
                                    self.module.functions.iter().position(|f| f.name == name)
                                {
                                    if self.frames.len() >= 1000 {
                                        return Err(VMError::StackOverflow(
                                            "call stack exceeded limit of 1000 frames".to_string(),
                                        ));
                                    }

                                    let target_func = &self.module.functions[target_idx];
                                    let min_arity = target_func.min_arity as usize;
                                    let max_arity = target_func.param_count as usize;
                                    if args.len() < min_arity || args.len() > max_arity {
                                        let expected = if min_arity == max_arity {
                                            format!("{}", max_arity)
                                        } else {
                                            format!("{}..={}", min_arity, max_arity)
                                        };
                                        return Err(VMError::RuntimeException(format!(
                                            "Arity mismatch: '{}' expected {} argument(s), got {}",
                                            target_func.name,
                                            expected,
                                            args.len()
                                        )));
                                    }

                                    let local_count = target_func.local_count as usize;
                                    let bp = self.stack.len();
                                    for arg in args {
                                        self.stack.push(arg)?;
                                    }
                                    while self.stack.len() < bp + local_count {
                                        self.stack.push(RuntimeValue::Null)?;
                                    }

                                    let new_frame = CallFrame::new(target_idx as u32, bp);
                                    self.frames.push(new_frame);
                                    self.profiler.record_call();
                                } else if self.native_bridge.has_function(&name) {
                                    let ret = self.native_bridge.call(&name, &args)?;
                                    self.stack.push(ret)?;
                                } else {
                                    return Err(VMError::InvalidFunction(0));
                                }
                            }
                            RuntimeValue::Closure {
                                func_name,
                                upvalues,
                            } => {
                                let target_idx = self
                                    .module
                                    .functions
                                    .iter()
                                    .position(|f| f.name == func_name)
                                    .ok_or(VMError::InvalidFunction(0))?;

                                if self.frames.len() >= 1000 {
                                    return Err(VMError::StackOverflow(
                                        "call stack exceeded limit of 1000 frames".to_string(),
                                    ));
                                }

                                let target_func = &self.module.functions[target_idx];
                                let min_arity = target_func.min_arity as usize;
                                let max_arity = target_func.param_count as usize;
                                if args.len() < min_arity || args.len() > max_arity {
                                    let expected = if min_arity == max_arity {
                                        format!("{}", max_arity)
                                    } else {
                                        format!("{}..={}", min_arity, max_arity)
                                    };
                                    return Err(VMError::RuntimeException(format!(
                                        "Arity mismatch: '{}' expected {} argument(s), got {}",
                                        target_func.name,
                                        expected,
                                        args.len()
                                    )));
                                }

                                let local_count = target_func.local_count as usize;
                                let bp = self.stack.len();
                                for arg in args {
                                    self.stack.push(arg)?;
                                }
                                while self.stack.len() < bp + local_count {
                                    self.stack.push(RuntimeValue::Null)?;
                                }

                                let new_frame =
                                    CallFrame::with_upvalues(target_idx as u32, bp, upvalues);
                                self.frames.push(new_frame);
                                self.profiler.record_call();
                            }
                            RuntimeValue::Function(func) => {
                                if func.name() == "spawn_async" {
                                    if let Some(RuntimeValue::Str(func_name)) =
                                        args.first().cloned()
                                    {
                                        let target_idx = self
                                            .module
                                            .functions
                                            .iter()
                                            .position(|f| f.name == func_name)
                                            .ok_or(VMError::InvalidFunction(0))?;

                                        let mut sub_vm =
                                            VM::with_config(self.module.clone(), self.ctx.config.clone());
                                        sub_vm.ctx.resources =
                                            std::sync::Arc::clone(&self.ctx.resources);
                                        sub_vm.ctx.script_args = self.ctx.script_args.clone();
                                        sub_vm.initialize_std();
                                        sub_vm.frames.push(CallFrame::new(target_idx as u32, 0));
                                        sub_vm.running = true;
                                        let val = sub_vm.execute_loop()?;

                                        let mut fut_map = indexmap::IndexMap::new();
                                        fut_map.insert(
                                            "state".to_string(),
                                            RuntimeValue::Str("resolved".to_string()),
                                        );
                                        fut_map.insert("value".to_string(), val);
                                        let future = RuntimeValue::Map {
                                            entries: Rc::new(RefCell::new(fut_map)),
                                            is_const: false,
                module_name: None,
                                        };
                                        self.stack.push(future)?;
                                        return Ok(None);
                                    }
                                }
                                let ret = func
                                    .call(&mut self.ctx, args)
                                    .map_err(|err| VMError::RuntimeException(err.to_string()))?;
                                self.stack.push(ret)?;
                            }
                            other => {
                                return Err(VMError::TypeError(format!(
                                    "cannot call value of type {} (expected Function or Callable)",
                                    other.runtime_type()
                                )))
                            }
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::Return => {
                    let ret = if let Some(frame) = self.frames.last() {
                        if self.stack.len() > frame.base_pointer {
                            self.stack.pop()?
                        } else {
                            RuntimeValue::Null
                        }
                    } else {
                        RuntimeValue::Null
                    };
                    if let Some(frame) = self.frames.last() {
                        if self.frames.len() == 1 {
                            let func = &self.module.functions[frame.function_idx as usize];
                            for (slot, name) in &func.debug_symbols.local_names {
                                if let Ok(val) = self.stack.get(frame.base_pointer + *slot as usize)
                                {
                                    self.globals.insert(name.clone(), val.clone());
                                }
                            }
                        }
                    }
                    if let Some(frame) = self.frames.pop() {
                        self.stack.truncate(frame.base_pointer);
                        if self.frames.is_empty() {
                            self.running = false;
                            return Ok(Some(ret));
                        }
                        self.stack.push(ret)?;
                    } else {
                        return Err(VMError::StackUnderflow);
                    }
                }

                Opcode::Try => {
                    if let Some(Operand::JumpOffset(offset)) = inst_operands.first() {
                        let catch_ip = ((frame.ip as i32 - 1) + offset) as usize;
                        frame.handlers.push(ExceptionHandler {
                            catch_ip,
                            stack_depth: self.stack.len(),
                        });
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::EndTry => {
                    frame.handlers.pop();
                }

                Opcode::Throw => {
                    let msg_val = self
                        .stack
                        .pop()
                        .unwrap_or(RuntimeValue::Str("RuntimeException".to_string()));
                    let msg = match msg_val {
                        RuntimeValue::Str(s) => s,
                        other => other.to_string(),
                    };

                    // Search for a try-catch handler in the frame stack
                    let mut handler_found = false;
                    while let Some(frame) = self.frames.last_mut() {
                        if let Some(handler) = frame.handlers.pop() {
                            self.stack.truncate(handler.stack_depth);
                            self.stack.push(RuntimeValue::Str(msg.clone()))?;
                            frame.ip = handler.catch_ip;
                            handler_found = true;
                            break;
                        }
                        self.frames.pop();
                    }

                    if !handler_found {
                        self.running = false;
                        return Err(VMError::RuntimeException(msg));
                    }
                }

                Opcode::MakeList => {
                    if let Some(Operand::Count(n)) = inst_operands.first() {
                        // ⚡ Bolt Performance Optimization:
                        // Pre-allocate the list capacity up to the available stack size.
                        // This avoids dynamic reallocation overhead in the hot VM loop while
                        // preventing potential OOM panics from malformed bytecode with huge item counts.
                        let mut items = Vec::with_capacity((*n as usize).min(self.stack.len()));
                        for _ in 0..*n {
                            items.push(self.stack.pop()?);
                        }
                        items.reverse();
                        self.stack.push(RuntimeValue::List {
                            items: Rc::new(RefCell::new(items)),
                            is_const: false,
                        })?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::MakeMap => {
                    if let Some(Operand::Count(n)) = inst_operands.first() {
                        // ⚡ Bolt Performance Optimization:
                        // Pre-allocate the map capacity up to half the available stack size
                        // (since each entry consumes a key and a value on the stack).
                        // This avoids dynamic reallocation overhead in the hot VM loop while
                        // preventing potential OOM panics from malformed bytecode with huge item counts.
                        let mut entries = indexmap::IndexMap::with_capacity(
                            (*n as usize).min(self.stack.len() / 2),
                        );
                        for _ in 0..*n {
                            let val = self.stack.pop()?;
                            let key_val = self.stack.pop()?;
                            let key = match key_val {
                                RuntimeValue::Str(s) => s,
                                other => other.to_string(),
                            };
                            entries.insert(key, val);
                        }
                        self.stack.push(RuntimeValue::Map {
                            entries: Rc::new(RefCell::new(entries)),
                            is_const: false,
                module_name: None,
                        })?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::IndexLoad => {
                    let index = self.stack.pop()?;
                    let base = self.stack.pop()?;
                    match &base {
                        RuntimeValue::List { .. } | RuntimeValue::Str(_) => match &index {
                            RuntimeValue::Int(idx) => {
                                let res = collections::list_get(&base, *idx)
                                    .map_err(|e| VMError::RuntimeException(e.to_string()))?;
                                self.stack.push(res)?;
                            }
                            RuntimeValue::List { items, .. } => {
                                let res = collections::slice_get(&base, &items.borrow())
                                    .map_err(|e| VMError::RuntimeException(e.to_string()))?;
                                self.stack.push(res)?;
                            }
                            other => {
                                return Err(VMError::TypeError(format!(
                                    "list/string indices must be integers, not {}",
                                    other.runtime_type()
                                )));
                            }
                        },
                        RuntimeValue::Tuple(elements) => match &index {
                            RuntimeValue::Int(idx) => {
                                let len = elements.len() as i64;
                                let final_idx = if *idx < 0 { len + *idx } else { *idx };
                                if final_idx < 0 || final_idx >= len {
                                    return Err(VMError::RuntimeException(
                                        "Index out of bounds".to_string(),
                                    ));
                                }
                                self.stack.push(elements[final_idx as usize].clone())?;
                            }
                            other => {
                                return Err(VMError::TypeError(format!(
                                    "tuple indices must be integers, not {}",
                                    other.runtime_type()
                                )));
                            }
                        },
                        RuntimeValue::Map { .. } => {
                            let key = index.try_into_map_key().map_err(|_| {
                                VMError::TypeError(
                                    "map keys must be strings, ints, or bools".to_string(),
                                )
                            })?;
                            let res = collections::map_get(&base, &key)
                                .map_err(|e| VMError::RuntimeException(e.to_string()))?;
                            self.stack.push(res)?;
                        }
                        other => {
                            return Err(VMError::TypeError(format!(
                                "cannot index {}",
                                other.runtime_type()
                            )));
                        }
                    }
                }

                Opcode::IndexStore => {
                    let value = self.stack.pop()?;
                    let index = self.stack.pop()?;
                    let base = self.stack.pop()?;
                    match &base {
                        RuntimeValue::List { .. } => match &index {
                            RuntimeValue::Int(idx) => {
                                collections::list_set(&base, *idx, value.clone())
                                    .map_err(|e| VMError::RuntimeException(e.to_string()))?;
                            }
                            other => {
                                return Err(VMError::TypeError(format!(
                                    "list indices must be integers, not {}",
                                    other.runtime_type()
                                )));
                            }
                        },
                        RuntimeValue::Map { .. } => {
                            let key = index.try_into_map_key().map_err(|_| {
                                VMError::TypeError(
                                    "map keys must be strings, ints, or bools".to_string(),
                                )
                            })?;
                            collections::map_set(&base, key, value.clone())
                                .map_err(|e| VMError::RuntimeException(e.to_string()))?;
                        }
                        other => {
                            return Err(VMError::TypeError(format!(
                                "cannot index-assign {}",
                                other.runtime_type()
                            )));
                        }
                    }
                    self.stack.push(value)?;
                }

                Opcode::FieldLoad => {
                    if let Some(Operand::ConstantIndex(c_idx)) = inst_operands.first() {
                        let lit = func
                            .chunk
                            .constants
                            .get(*c_idx)
                            .ok_or(VMError::InvalidConstant(*c_idx))?;
                        let name = match lit {
                            LiteralVal::Str(s) => s,
                            _ => {
                                return Err(VMError::TypeError(
                                    "cannot load field: field name constant must be String"
                                        .to_string(),
                                ))
                            }
                        };

                        let base = self.stack.pop()?;
                        let res = match &base {
                            RuntimeValue::Map {
                                entries,
                                is_const,
                                module_name,
                            } => {
                                let cache_key = (frame.function_idx, frame.ip - 1);
                                let entries_ptr = Rc::as_ptr(entries) as usize;
                                if *is_const && !self.debugger.is_enabled() {
                                    if let Some((cached_ptr, cached_val)) =
                                        self.field_cache.get(&cache_key)
                                    {
                                        if *cached_ptr == entries_ptr {
                                            cached_val.clone()
                                        } else if let Some(val) = entries.borrow().get(name) {
                                            self.field_cache
                                                .insert(cache_key, (entries_ptr, val.clone()));
                                            val.clone()
                                        } else if let Some(mod_name) = module_name {
                                            let mut available: Vec<String> =
                                                entries.borrow().keys().cloned().collect();
                                            available.sort();
                                            return Err(VMError::RuntimeException(format!(
                                                "Module '{}' has no export '{}'. Available exports: {}",
                                                mod_name,
                                                name,
                                                available.join(", ")
                                            )));
                                        } else {
                                            RuntimeValue::Null
                                        }
                                    } else if let Some(val) = entries.borrow().get(name) {
                                        self.field_cache
                                            .insert(cache_key, (entries_ptr, val.clone()));
                                        val.clone()
                                    } else if let Some(mod_name) = module_name {
                                        let mut available: Vec<String> =
                                            entries.borrow().keys().cloned().collect();
                                        available.sort();
                                        return Err(VMError::RuntimeException(format!(
                                            "Module '{}' has no export '{}'. Available exports: {}",
                                            mod_name,
                                            name,
                                            available.join(", ")
                                        )));
                                    } else {
                                        RuntimeValue::Null
                                    }
                                } else if let Some(val) = entries.borrow().get(name) {
                                    val.clone()
                                } else if let Some(mod_name) = module_name {
                                    let mut available: Vec<String> =
                                        entries.borrow().keys().cloned().collect();
                                    available.sort();
                                    return Err(VMError::RuntimeException(format!(
                                        "Module '{}' has no export '{}'. Available exports: {}",
                                        mod_name,
                                        name,
                                        available.join(", ")
                                    )));
                                } else {
                                    RuntimeValue::Null
                                }
                            }
                            RuntimeValue::Shared(arc) => match name.as_str() {
                                "get" | "set" | "add" => RuntimeValue::Function(Rc::new(
                                    techscript_runtime::value::BoundSharedMethod {
                                        shared: std::sync::Arc::clone(arc),
                                        method: name.clone(),
                                    },
                                )),
                                other => {
                                    return Err(VMError::RuntimeException(format!(
                                        "Shared value has no method '{}'",
                                        other
                                    )))
                                }
                            },
                            RuntimeValue::ModelInstance(inst) => {
                                if let Some(val) = inst.borrow().fields.get(name) {
                                    val.clone()
                                } else {
                                    return Err(VMError::RuntimeException(format!(
                                        "Field or method '{}' not found on model '{}'",
                                        name,
                                        inst.borrow().name
                                    )));
                                }
                            }
                            RuntimeValue::StructInstance(inst) => {
                                if let Some(val) = inst.borrow().fields.get(name) {
                                    val.clone()
                                } else {
                                    return Err(VMError::RuntimeException(format!(
                                        "Field '{}' not found on struct '{}'",
                                        name,
                                        inst.borrow().name
                                    )));
                                }
                            }
                            other => {
                                return Err(VMError::TypeError(format!(
                                    "cannot access field '{}' on {} (expected Map, Model, or Struct)",
                                    name,
                                    other.runtime_type()
                                )));
                            }
                        };
                        self.stack.push(res)?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::FieldStore => {
                    if let Some(Operand::ConstantIndex(c_idx)) = inst_operands.first() {
                        let lit = func
                            .chunk
                            .constants
                            .get(*c_idx)
                            .ok_or(VMError::InvalidConstant(*c_idx))?;
                        let name = match lit {
                            LiteralVal::Str(s) => s,
                            _ => {
                                return Err(VMError::TypeError(
                                    "cannot store field: field name constant must be String"
                                        .to_string(),
                                ))
                            }
                        };

                        let value = self.stack.pop()?;
                        let base = self.stack.pop()?;
                        match &base {
                            RuntimeValue::Map { .. } => {
                                collections::map_set(&base, name.clone(), value.clone())
                                    .map_err(|e| VMError::RuntimeException(e.to_string()))?;
                            }
                            RuntimeValue::ModelInstance(inst) => {
                                inst.borrow_mut().fields.insert(name.clone(), value.clone());
                            }
                            RuntimeValue::StructInstance(inst) => {
                                if inst.borrow().is_const {
                                    return Err(VMError::RuntimeException(
                                        "Cannot mutate const struct instance".to_string(),
                                    ));
                                }
                                inst.borrow_mut().fields.insert(name.clone(), value.clone());
                            }
                            other => {
                                return Err(VMError::TypeError(format!(
                                    "cannot assign field '{}' on {} (expected Map, Model, or Struct)",
                                    name,
                                    other.runtime_type()
                                )));
                            }
                        }
                        self.stack.push(value)?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::AllocCell => {
                    let val = self.stack.pop()?;
                    self.stack
                        .push(RuntimeValue::Upvalue(Rc::new(RefCell::new(val))))?;
                }
                Opcode::LoadCell => {
                    let cell = self.stack.pop()?;
                    match cell {
                        RuntimeValue::Upvalue(rc) => {
                            let v = rc.borrow().clone();
                            self.stack.push(v)?;
                        }
                        other => self.stack.push(other)?,
                    }
                }
                Opcode::StoreCell => {
                    let val = self.stack.pop()?;
                    let cell = self.stack.pop()?;
                    match cell {
                        RuntimeValue::Upvalue(rc) => {
                            *rc.borrow_mut() = val;
                        }
                        _ => {
                            return Err(VMError::TypeError(
                                "StoreCell expected Upvalue cell".to_string(),
                            ))
                        }
                    }
                }
                Opcode::LoadUpvalue => {
                    if let Some(Operand::Count(idx)) = inst_operands.first() {
                        let frame = self.frames.last().ok_or(VMError::StackUnderflow)?;
                        let cell = frame
                            .upvalues
                            .get(*idx as usize)
                            .ok_or(VMError::StackUnderflow)?;
                        let v = cell.borrow().clone();
                        self.stack.push(v)?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }
                Opcode::StoreUpvalue => {
                    if let Some(Operand::Count(idx)) = inst_operands.first() {
                        let val = self.stack.pop()?;
                        let frame = self.frames.last().ok_or(VMError::StackUnderflow)?;
                        let cell = frame
                            .upvalues
                            .get(*idx as usize)
                            .ok_or(VMError::StackUnderflow)?;
                        *cell.borrow_mut() = val;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }
                Opcode::Capture => {
                    if let Some(Operand::Count(idx)) = inst_operands.first() {
                        let frame = self.frames.last().ok_or(VMError::StackUnderflow)?;
                        let cell = frame
                            .upvalues
                            .get(*idx as usize)
                            .ok_or(VMError::StackUnderflow)?
                            .clone();
                        self.stack.push(RuntimeValue::Upvalue(cell))?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }
                Opcode::MakeClosure => {
                    if let (Some(Operand::ConstantIndex(c_idx)), Some(Operand::Count(cap_count))) =
                        (inst_operands.first(), inst_operands.get(1))
                    {
                        let lit = func
                            .chunk
                            .constants
                            .get(*c_idx)
                            .ok_or(VMError::InvalidConstant(*c_idx))?;
                        let func_name = match lit {
                            LiteralVal::Str(s) => s.clone(),
                            _ => {
                                return Err(VMError::TypeError(
                                    "MakeClosure function name must be String".to_string(),
                                ))
                            }
                        };
                        let mut upvalues = Vec::with_capacity(*cap_count as usize);
                        for _ in 0..*cap_count {
                            let v = self.stack.pop()?;
                            match v {
                                RuntimeValue::Upvalue(rc) => upvalues.push(rc),
                                other => upvalues.push(Rc::new(RefCell::new(other))),
                            }
                        }
                        upvalues.reverse();
                        self.stack.push(RuntimeValue::Closure {
                            func_name,
                            upvalues,
                        })?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                _ => return Err(VMError::InvalidOpcode),
        }

        Ok(None)
    }
}
