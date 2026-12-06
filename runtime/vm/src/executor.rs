use crate::error::VMError;
use crate::frame::{CallFrame, ExceptionHandler};
use crate::value::VMValue;
use crate::vm::VM;
use std::cell::RefCell;
use std::rc::Rc;
use techscript_ast::LiteralVal;
use techscript_bytecode::{Opcode, Operand};
use techscript_runtime::{collections, RuntimeValue};

impl VM {
    #[inline(always)]
    fn val_to_rt(&self, val: VMValue) -> RuntimeValue {
        val.to_runtime(&self.heap, &self.fn_names)
    }

    #[inline(always)]
    fn rt_to_val(&mut self, val: &RuntimeValue) -> VMValue {
        VMValue::from_runtime(val, &mut self.heap)
    }

    #[inline(always)]
    fn pop_rt(&mut self) -> Result<RuntimeValue, VMError> {
        let v = self.stack.pop()?;
        Ok(self.val_to_rt(v))
    }

    #[inline(always)]
    fn push_rt(&mut self, val: RuntimeValue) -> Result<(), VMError> {
        let v = self.rt_to_val(&val);
        self.stack.push(v)
    }

    /// Inner instruction fetch-decode-execute loop with unified exception unwinding.
    pub(crate) fn execute_loop(&mut self) -> Result<RuntimeValue, VMError> {
        let has_step_limit = self.ctx.config.max_steps.is_some();
        let mut gc_tick = 0u32;
        while self.running {
            if has_step_limit {
                if let Err(e) = self.ctx.tick_step() {
                    self.running = false;
                    return Err(VMError::RuntimeException(e.to_string()));
                }
            }
            gc_tick = gc_tick.wrapping_add(1);
            if (gc_tick & 4095) == 0 && self.heap.should_gc() {
                self.heap
                    .mark_and_sweep(self.stack.data_slice(), &self.global_slots, &self.global_set);
            }
            let (func_idx, ip_before) = {
                let frame = self.frames.last().ok_or(VMError::StackUnderflow)?;
                (frame.function_idx as usize, frame.ip)
            };

            match self.step_instruction() {
                Ok(Some(val)) => return Ok(self.val_to_rt(val)),
                Ok(None) => {}
                Err(err) => {
                    if let Some(func) = self.module.functions.get(func_idx) {
                        self.last_error_span = func.source_map.resolve(ip_before as u32);
                    }
                    if matches!(err, VMError::StackOverflow(_)) {
                        self.running = false;
                        return Err(err);
                    }
                    let kind_str = match &err {
                        VMError::DivisionByZero => "DivisionByZero",
                        VMError::TypeError(_) => "TypeError",
                        VMError::StackOverflow(_) => "StackOverflow",
                        _ => "RuntimeError",
                    };
                    let msg = err.to_string();
                    let mut handler_found = false;
                    while let Some(frame) = self.frames.last_mut() {
                        if let Some(handler) = frame.handlers.pop() {
                            frame.ip = handler.catch_ip;
                            self.stack.truncate(handler.stack_depth);
                            let mut err_map = indexmap::IndexMap::with_capacity(2);
                            err_map.insert("message".to_string(), RuntimeValue::Str(msg.clone()));
                            err_map.insert(
                                "kind".to_string(),
                                RuntimeValue::Str(kind_str.to_string()),
                            );
                            let err_val = RuntimeValue::Map {
                                entries: Rc::new(RefCell::new(err_map)),
                                is_const: false,
                                module_name: None,
                            };
                            self.push_rt(err_val)?;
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

    #[inline(always)]
    fn step_instruction(&mut self) -> Result<Option<VMValue>, VMError> {
        let frame = self.frames.last_mut().ok_or(VMError::StackUnderflow)?;
        let func = &self.module.functions[frame.function_idx as usize];

        if frame.ip >= func.chunk.instructions.len() {
            // Implicit return from function
            let popped = match self.frames.pop() {
                Some(f) => f,
                None => {
                    self.running = false;
                    return Ok(Some(VMValue::NULL));
                }
            };
            if self.frames.is_empty() {
                self.stack.truncate(popped.base_pointer);
                self.running = false;
                return Ok(Some(VMValue::NULL));
            }
            self.stack.truncate(popped.base_pointer - 1);
            self.stack.push(VMValue::NULL)?;
            return Ok(None);
        }

        let inst = &func.chunk.instructions[frame.ip];
        let inst_op = inst.op;
        let ip = frame.ip;
        let caller_fn_idx = frame.function_idx;
        frame.ip += 1;

        let inst_operands = inst.operands.as_slice();

        if self.debugger.is_enabled() {
            let rt_slice: Vec<RuntimeValue> = self
                .stack
                .data_slice()
                .iter()
                .map(|v| v.to_runtime(&self.heap, &self.fn_names))
                .collect();
            self.debugger.trace_instruction(
                func,
                ip,
                inst_op,
                inst_operands,
                &rt_slice,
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
                        let val = VMValue::from_literal(lit, &mut self.heap);
                        self.stack.push(val)?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::LoadLocal => {
                    if let Some(Operand::LocalIndex(l_idx)) = inst_operands.first() {
                        let bp = frame.base_pointer;
                        let val = self.stack.get(bp + *l_idx as usize)?;
                        self.stack.push(val)?;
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
                        let g = *g_idx as usize;
                        if g < self.global_slots.len() {
                            if self.global_set[g] {
                                self.stack.push(self.global_slots[g])?;
                            } else {
                                let name = &self.module.globals[g].0;
                                if let Some(val) = self.globals.get(name) {
                                    let v = VMValue::from_runtime(val, &mut self.heap);
                                    self.stack.push(v)?;
                                } else if let Some(fn_idx) = self.global_is_fn[g] {
                                    self.stack.push(VMValue::fn_ref(fn_idx))?;
                                } else if self.native_bridge.has_function(name) {
                                    let rt = RuntimeValue::Str(name.clone());
                                    self.push_rt(rt)?;
                                } else {
                                    self.stack.push(VMValue::NULL)?;
                                }
                            }
                        } else {
                            let name = match *g_idx {
                                999 => "say",
                                998 => "range",
                                997 => "ask",
                                996 => "fstring_concat",
                                idx => {
                                    return Err(VMError::RuntimeException(format!(
                                        "Global index {} out of bounds",
                                        idx
                                    )));
                                }
                            };
                            let rt = if let Some(val) = self.globals.get(name) {
                                val.clone()
                            } else if self.fn_index_map.contains_key(name)
                                || self.native_bridge.has_function(name)
                            {
                                RuntimeValue::Str(name.to_string())
                            } else {
                                RuntimeValue::Null
                            };
                            self.push_rt(rt)?;
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::StoreGlobal => {
                    if let Some(Operand::GlobalIndex(g_idx)) = inst_operands.first() {
                        let g = *g_idx as usize;
                        let val = self.stack.pop()?;
                        if g < self.global_slots.len() {
                            let need_sync = val.is_obj()
                                && matches!(
                                    self.heap.get(val.as_obj().unwrap()),
                                    RuntimeValue::Shared(_) | RuntimeValue::Map { .. }
                                )
                                || std::sync::Arc::strong_count(&self.ctx.shared_user_globals) > 1;
                            if need_sync {
                                let rt = self.val_to_rt(val);
                                if let Ok(sv) =
                                    techscript_runtime::value::SharedValue::from_runtime(&rt)
                                {
                                    self.ctx
                                        .shared_user_globals
                                        .lock()
                                        .unwrap()
                                        .insert(self.module.globals[g].0.clone(), sv);
                                }
                            }
                            self.global_slots[g] = val;
                            self.global_set[g] = true;
                        } else {
                            let name = match *g_idx {
                                999 => "say".to_string(),
                                998 => "range".to_string(),
                                997 => "ask".to_string(),
                                996 => "fstring_concat".to_string(),
                                idx => {
                                    return Err(VMError::RuntimeException(format!(
                                        "Global index {} out of bounds",
                                        idx
                                    )));
                                }
                            };
                            let rt = self.val_to_rt(val);
                            if let Ok(sv) =
                                techscript_runtime::value::SharedValue::from_runtime(&rt)
                            {
                                self.ctx
                                    .shared_user_globals
                                    .lock()
                                    .unwrap()
                                    .insert(name.clone(), sv);
                            }
                            self.globals.insert(name, rt);
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::Pop => {
                    let _ = self.stack.pop()?;
                }

                Opcode::Dup => {
                    let val = self.stack.peek()?;
                    self.stack.push(val)?;
                }

                Opcode::Add => {
                    let right_v = self.stack.pop()?;
                    let left_v = self.stack.pop()?;
                    if let (Some(a), Some(b)) = (left_v.as_int_inline(), right_v.as_int_inline()) {
                        let sum = a.checked_add(b).ok_or_else(|| {
                            VMError::RuntimeException("Integer overflow in '+'".to_string())
                        })?;
                        self.stack.push(VMValue::int(sum, &mut self.heap))?;
                    } else if let (Some(a), Some(b)) = (left_v.as_float(), right_v.as_float()) {
                        self.stack.push(VMValue::float(a + b))?;
                    } else if let (Some(a), Some(b)) = (left_v.as_int_inline(), right_v.as_float()) {
                        self.stack.push(VMValue::float(a as f64 + b))?;
                    } else if let (Some(a), Some(b)) = (left_v.as_float(), right_v.as_int_inline()) {
                        self.stack.push(VMValue::float(a + b as f64))?;
                    } else {
                        if let (Some(l_idx), Some(r_idx)) = (left_v.as_obj(), right_v.as_obj()) {
                            if let (RuntimeValue::Str(a), RuntimeValue::Str(b)) =
                                (self.heap.get(l_idx), self.heap.get(r_idx))
                            {
                                let mut combined = String::with_capacity(a.len() + b.len());
                                combined.push_str(a);
                                combined.push_str(b);
                                self.push_rt(RuntimeValue::Str(combined))?;
                                return Ok(None);
                            }
                        }
                        let left = self.val_to_rt(left_v);
                        let right = self.val_to_rt(right_v);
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
                        self.push_rt(res)?;
                    }
                }

                Opcode::Sub => {
                    let right_v = self.stack.pop()?;
                    let left_v = self.stack.pop()?;
                    if let (Some(a), Some(b)) = (left_v.as_int_inline(), right_v.as_int_inline()) {
                        let diff = a.checked_sub(b).ok_or_else(|| {
                            VMError::RuntimeException("Integer overflow in '-'".to_string())
                        })?;
                        self.stack.push(VMValue::int(diff, &mut self.heap))?;
                    } else if let (Some(a), Some(b)) = (left_v.as_float(), right_v.as_float()) {
                        self.stack.push(VMValue::float(a - b))?;
                    } else if let (Some(a), Some(b)) = (left_v.as_int_inline(), right_v.as_float()) {
                        self.stack.push(VMValue::float(a as f64 - b))?;
                    } else if let (Some(a), Some(b)) = (left_v.as_float(), right_v.as_int_inline()) {
                        self.stack.push(VMValue::float(a - b as f64))?;
                    } else {
                        let left = self.val_to_rt(left_v);
                        let right = self.val_to_rt(right_v);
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
                        self.push_rt(res)?;
                    }
                }

                Opcode::Mul => {
                    let right_v = self.stack.pop()?;
                    let left_v = self.stack.pop()?;
                    if let (Some(a), Some(b)) = (left_v.as_int_inline(), right_v.as_int_inline()) {
                        let prod = a.checked_mul(b).ok_or_else(|| {
                            VMError::RuntimeException("Integer overflow in '*'".to_string())
                        })?;
                        self.stack.push(VMValue::int(prod, &mut self.heap))?;
                    } else if let (Some(a), Some(b)) = (left_v.as_float(), right_v.as_float()) {
                        self.stack.push(VMValue::float(a * b))?;
                    } else {
                        let left = self.val_to_rt(left_v);
                        let right = self.val_to_rt(right_v);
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
                        self.push_rt(res)?;
                    }
                }

                Opcode::Div => {
                    let right = self.pop_rt()?;
                    let left = self.pop_rt()?;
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
                    self.stack.push(VMValue::float(f1 / f2))?;
                }

                Opcode::Mod => {
                    let right = self.pop_rt()?;
                    let left = self.pop_rt()?;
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
                    self.push_rt(res)?;
                }

                Opcode::IntDiv => {
                    let right = self.pop_rt()?;
                    let left = self.pop_rt()?;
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
                    self.push_rt(res)?;
                }

                Opcode::Pow => {
                    let right = self.pop_rt()?;
                    let left = self.pop_rt()?;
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
                    self.push_rt(res)?;
                }

                Opcode::Neg => {
                    let val = self.pop_rt()?;
                    let res = match &val {
                        RuntimeValue::Int(n) => {
                            let neg = n.checked_neg().ok_or_else(|| {
                                VMError::RuntimeException(
                                    "Integer overflow in unary '-'".to_string(),
                                )
                            })?;
                            RuntimeValue::Int(neg)
                        }
                        RuntimeValue::Float(f) => RuntimeValue::Float(-f),
                        _ => {
                            return Err(VMError::TypeError(format!(
                                "cannot apply unary '-' to {}",
                                val.runtime_type()
                            )))
                        }
                    };
                    self.push_rt(res)?;
                }

                Opcode::Not => {
                    let val = self.stack.pop()?;
                    self.stack.push(VMValue::bool_val(!val.is_truthy(&self.heap)))?;
                }

                Opcode::Await => {
                    let val = self.pop_rt()?;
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
                                        self.push_rt(resolved_val)?;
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
                                self.push_rt(val.clone())?;
                                break;
                            }
                        } else {
                            self.push_rt(val)?;
                        }
                    } else {
                        self.push_rt(val)?;
                    }
                }

                Opcode::Equal => {
                    let right_v = self.stack.pop()?;
                    let left_v = self.stack.pop()?;
                    let eq = if let (Some(a), Some(b)) =
                        (left_v.as_int_inline(), right_v.as_int_inline())
                    {
                        a == b
                    } else if let (Some(a), Some(b)) = (left_v.as_float(), right_v.as_float()) {
                        a == b
                    } else {
                        self.val_to_rt(left_v) == self.val_to_rt(right_v)
                    };
                    self.stack.push(VMValue::bool_val(eq))?;
                }

                Opcode::StrictEqual => {
                    let right = self.pop_rt()?;
                    let left = self.pop_rt()?;
                    let res = left.runtime_type() == right.runtime_type() && left == right;
                    self.stack.push(VMValue::bool_val(res))?;
                }

                Opcode::NotEqual => {
                    let right_v = self.stack.pop()?;
                    let left_v = self.stack.pop()?;
                    let eq = if let (Some(a), Some(b)) =
                        (left_v.as_int_inline(), right_v.as_int_inline())
                    {
                        a == b
                    } else if let (Some(a), Some(b)) = (left_v.as_float(), right_v.as_float()) {
                        a == b
                    } else {
                        self.val_to_rt(left_v) == self.val_to_rt(right_v)
                    };
                    self.stack.push(VMValue::bool_val(!eq))?;
                }

                Opcode::Or => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    self.stack.push(VMValue::bool_val(
                        left.is_truthy(&self.heap) || right.is_truthy(&self.heap),
                    ))?;
                }

                Opcode::And => {
                    let right = self.stack.pop()?;
                    let left = self.stack.pop()?;
                    self.stack.push(VMValue::bool_val(
                        left.is_truthy(&self.heap) && right.is_truthy(&self.heap),
                    ))?;
                }

                Opcode::Less => {
                    let right_v = self.stack.pop()?;
                    let left_v = self.stack.pop()?;
                    let res = if let (Some(a), Some(b)) =
                        (left_v.as_int_inline(), right_v.as_int_inline())
                    {
                        a < b
                    } else if let (Some(a), Some(b)) = (left_v.as_float(), right_v.as_float()) {
                        a < b
                    } else {
                        let left = self.val_to_rt(left_v);
                        let right = self.val_to_rt(right_v);
                        match (&left, &right) {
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
                        }
                    };
                    self.stack.push(VMValue::bool_val(res))?;
                }

                Opcode::LessEqual => {
                    let right_v = self.stack.pop()?;
                    let left_v = self.stack.pop()?;
                    let res = if let (Some(a), Some(b)) =
                        (left_v.as_int_inline(), right_v.as_int_inline())
                    {
                        a <= b
                    } else if let (Some(a), Some(b)) = (left_v.as_float(), right_v.as_float()) {
                        a <= b
                    } else {
                        let left = self.val_to_rt(left_v);
                        let right = self.val_to_rt(right_v);
                        match (&left, &right) {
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
                        }
                    };
                    self.stack.push(VMValue::bool_val(res))?;
                }

                Opcode::Greater => {
                    let right_v = self.stack.pop()?;
                    let left_v = self.stack.pop()?;
                    let res = if let (Some(a), Some(b)) =
                        (left_v.as_int_inline(), right_v.as_int_inline())
                    {
                        a > b
                    } else if let (Some(a), Some(b)) = (left_v.as_float(), right_v.as_float()) {
                        a > b
                    } else {
                        let left = self.val_to_rt(left_v);
                        let right = self.val_to_rt(right_v);
                        match (&left, &right) {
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
                        }
                    };
                    self.stack.push(VMValue::bool_val(res))?;
                }

                Opcode::AddGlobalToGlobal => {
                    if let (Some(Operand::GlobalIndex(dst_idx)), Some(Operand::GlobalIndex(src_idx))) =
                        (inst_operands.first(), inst_operands.get(1))
                    {
                        let dst = *dst_idx as usize;
                        let src = *src_idx as usize;
                        if dst >= self.global_slots.len() || src >= self.global_slots.len() {
                            return Err(VMError::RuntimeException(
                                "Global index out of bounds".to_string(),
                            ));
                        }
                        let left_v = if self.global_set[dst] {
                            self.global_slots[dst]
                        } else {
                            VMValue::NULL
                        };
                        let right_v = if self.global_set[src] {
                            self.global_slots[src]
                        } else {
                            VMValue::NULL
                        };
                        if let (Some(a), Some(b)) =
                            (left_v.as_int_inline(), right_v.as_int_inline())
                        {
                            let sum = a.checked_add(b).ok_or_else(|| {
                                VMError::RuntimeException("Integer overflow in '+'".to_string())
                            })?;
                            self.global_slots[dst] = VMValue::int(sum, &mut self.heap);
                            self.global_set[dst] = true;
                        } else {
                            let left = self.val_to_rt(left_v);
                            let right = self.val_to_rt(right_v);
                            let res = match (&left, &right) {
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
                                _ => {
                                    return Err(VMError::TypeError(format!(
                                        "cannot add {} and {} with '+'",
                                        left.runtime_type(),
                                        right.runtime_type()
                                    )));
                                }
                            };
                            self.global_slots[dst] = self.rt_to_val(&res);
                            self.global_set[dst] = true;
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::IncGlobalInt => {
                    if let Some(Operand::GlobalIndex(g_idx)) = inst_operands.first() {
                        let g = *g_idx as usize;
                        if g >= self.global_slots.len() {
                            return Err(VMError::RuntimeException(format!(
                                "Global index {} out of bounds",
                                g
                            )));
                        }
                        if !self.global_set[g] {
                            return Err(VMError::TypeError(
                                "cannot add none and int with '+'".to_string(),
                            ));
                        }
                        let v = self.global_slots[g];
                        if let Some(i) = v.as_int_inline() {
                            let next = i.checked_add(1).ok_or_else(|| {
                                VMError::RuntimeException("Integer overflow in '+'".to_string())
                            })?;
                            self.global_slots[g] = VMValue::int(next, &mut self.heap);
                        } else {
                            let rt = self.val_to_rt(v);
                            match rt {
                                RuntimeValue::Int(i) => {
                                    let next = i.checked_add(1).ok_or_else(|| {
                                        VMError::RuntimeException(
                                            "Integer overflow in '+'".to_string(),
                                        )
                                    })?;
                                    self.global_slots[g] = VMValue::int(next, &mut self.heap);
                                }
                                other => {
                                    return Err(VMError::TypeError(format!(
                                        "cannot add {} and int with '+'",
                                        other.runtime_type()
                                    )));
                                }
                            }
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::LoadGlobalAdd => {
                    if let Some(Operand::GlobalIndex(g_idx)) = inst_operands.first() {
                        let g = *g_idx as usize;
                        if g >= self.global_slots.len() {
                            return Err(VMError::RuntimeException(format!(
                                "Global index {} out of bounds",
                                g
                            )));
                        }
                        let right_v = if self.global_set[g] {
                            self.global_slots[g]
                        } else {
                            VMValue::NULL
                        };
                        let left_v = self.stack.pop()?;
                        if let (Some(a), Some(b)) =
                            (left_v.as_int_inline(), right_v.as_int_inline())
                        {
                            let sum = a.checked_add(b).ok_or_else(|| {
                                VMError::RuntimeException("Integer overflow in '+'".to_string())
                            })?;
                            self.stack.push(VMValue::int(sum, &mut self.heap))?;
                        } else {
                            let left = left_v.to_runtime(&self.heap, &self.fn_names);
                            let right = right_v.to_runtime(&self.heap, &self.fn_names);
                            let res = match (&left, &right) {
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
                                _ => {
                                    return Err(VMError::TypeError(format!(
                                        "cannot add {} and {} with '+'",
                                        left.runtime_type(),
                                        right.runtime_type()
                                    )));
                                }
                            };
                            self.push_rt(res)?;
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::LoadGlobalLessConstJumpIfFalse => {
                    if let (
                        Some(Operand::GlobalIndex(g_idx)),
                        Some(Operand::ConstantIndex(c_idx)),
                        Some(Operand::JumpOffset(offset)),
                    ) = (
                        inst_operands.first(),
                        inst_operands.get(1),
                        inst_operands.get(2),
                    ) {
                        let g = *g_idx as usize;
                        if g >= self.global_slots.len() {
                            return Err(VMError::RuntimeException(format!(
                                "Global index {} out of bounds",
                                g
                            )));
                        }
                        let left_v = if self.global_set[g] {
                            self.global_slots[g]
                        } else {
                            VMValue::NULL
                        };
                        let lit = func
                            .chunk
                            .constants
                            .get(*c_idx)
                            .ok_or(VMError::InvalidConstant(*c_idx))?;
                        let is_less = match (left_v.as_int_inline(), lit) {
                            (Some(a), techscript_ast::LiteralVal::Int(b)) => a < *b,
                            _ => {
                                let left = self.val_to_rt(left_v);
                                match (&left, lit) {
                                    (RuntimeValue::Int(a), techscript_ast::LiteralVal::Int(b)) => {
                                        *a < *b
                                    }
                                    (
                                        RuntimeValue::Float(a),
                                        techscript_ast::LiteralVal::Float(b),
                                    ) => *a < *b,
                                    (
                                        RuntimeValue::Int(a),
                                        techscript_ast::LiteralVal::Float(b),
                                    ) => {
                                        techscript_runtime::value::cmp_int_float(*a, *b)
                                            == Some(std::cmp::Ordering::Less)
                                    }
                                    (
                                        RuntimeValue::Float(a),
                                        techscript_ast::LiteralVal::Int(b),
                                    ) => {
                                        techscript_runtime::value::cmp_int_float(*b, *a)
                                            == Some(std::cmp::Ordering::Greater)
                                    }
                                    _ => {
                                        return Err(VMError::TypeError(format!(
                                            "cannot compare {} with '<'",
                                            left.runtime_type()
                                        )));
                                    }
                                }
                            }
                        };
                        if !is_less {
                            let frame = self.frames.last_mut().unwrap();
                            frame.ip = ((frame.ip as i32 - 1) + offset) as usize;
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::IncLocalInt => {
                    if let Some(Operand::LocalIndex(l_idx)) = inst_operands.first() {
                        let slot = frame.base_pointer + *l_idx as usize;
                        let v = self.stack.get(slot)?;
                        if let Some(i) = v.as_int_inline() {
                            let next = i.checked_add(1).ok_or_else(|| {
                                VMError::RuntimeException("Integer overflow in '+'".to_string())
                            })?;
                            self.stack.set(slot, VMValue::int(next, &mut self.heap))?;
                        } else {
                            let val = self.val_to_rt(v);
                            match val {
                                RuntimeValue::Int(i) => {
                                    let next = i.checked_add(1).ok_or_else(|| {
                                        VMError::RuntimeException(
                                            "Integer overflow in '+'".to_string(),
                                        )
                                    })?;
                                    self.stack.set(slot, VMValue::int(next, &mut self.heap))?;
                                }
                                other => {
                                    return Err(VMError::TypeError(format!(
                                        "cannot add {} and int with '+'",
                                        other.runtime_type()
                                    )));
                                }
                            }
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::LoadLocalAdd => {
                    if let Some(Operand::LocalIndex(l_idx)) = inst_operands.first() {
                        let slot = frame.base_pointer + *l_idx as usize;
                        let left_v = self.stack.pop()?;
                        let right_v = self.stack.get(slot)?;
                        if let (Some(a), Some(b)) =
                            (left_v.as_int_inline(), right_v.as_int_inline())
                        {
                            let sum = a.checked_add(b).ok_or_else(|| {
                                VMError::RuntimeException("Integer overflow in '+'".to_string())
                            })?;
                            self.stack.push(VMValue::int(sum, &mut self.heap))?;
                        } else {
                            let left = left_v.to_runtime(&self.heap, &self.fn_names);
                            let right = right_v.to_runtime(&self.heap, &self.fn_names);
                            let res = match (&left, &right) {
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
                            self.push_rt(res)?;
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::LessJumpIfFalse => {
                    if let Some(Operand::JumpOffset(offset)) = inst_operands.first() {
                        let right_v = self.stack.pop()?;
                        let left_v = self.stack.pop()?;
                        let cond = if let (Some(a), Some(b)) =
                            (left_v.as_int_inline(), right_v.as_int_inline())
                        {
                            a < b
                        } else {
                            let left = left_v.to_runtime(&self.heap, &self.fn_names);
                            let right = right_v.to_runtime(&self.heap, &self.fn_names);
                            match (&left, &right) {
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
                    let right_v = self.stack.pop()?;
                    let left_v = self.stack.pop()?;
                    let res = if let (Some(a), Some(b)) =
                        (left_v.as_int_inline(), right_v.as_int_inline())
                    {
                        a >= b
                    } else {
                        let left = self.val_to_rt(left_v);
                        let right = self.val_to_rt(right_v);
                        match (&left, &right) {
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
                        }
                    };
                    self.stack.push(VMValue::bool_val(res))?;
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
                        if cond.is_truthy(&self.heap) {
                            frame.ip = ((frame.ip as i32 - 1) + offset) as usize;
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::JumpIfFalse => {
                    if let Some(Operand::JumpOffset(offset)) = inst_operands.first() {
                        let cond = self.stack.pop()?;
                        if !cond.is_truthy(&self.heap) {
                            frame.ip = ((frame.ip as i32 - 1) + offset) as usize;
                        }
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::Call => {
                    if let Some(Operand::Count(arg_count)) = inst_operands.first() {
                        let argc = *arg_count as usize;
                        let callee_v = self.stack.peek_at(argc)?;
                        if let Some(target_idx) = callee_v.as_fn_ref() {
                            if self.frames.len() >= 1000 {
                                return Err(VMError::StackOverflow(
                                    "call stack exceeded limit of 1000 frames".to_string(),
                                ));
                            }
                            let target_func = &self.module.functions[target_idx as usize];
                            let min_arity = target_func.min_arity as usize;
                            let max_arity = target_func.param_count as usize;
                            if argc < min_arity || argc > max_arity {
                                let expected = if min_arity == max_arity {
                                    format!("{}", max_arity)
                                } else {
                                    format!("{}..={}", min_arity, max_arity)
                                };
                                return Err(VMError::RuntimeException(format!(
                                    "Arity mismatch: '{}' expected {} argument(s), got {}",
                                    target_func.name, expected, argc
                                )));
                            }

                            let local_count = target_func.local_count as usize;
                            let bp = self.stack.len() - argc;
                            while self.stack.len() < bp + local_count {
                                self.stack.push(VMValue::NULL)?;
                            }
                            self.frames.push(CallFrame::new(target_idx, bp));
                            return Ok(None);
                        }

                        let fast_target = if let Some(&cached_idx) =
                            self.call_cache.get(&(caller_fn_idx, ip))
                        {
                            if let Some(obj_idx) = callee_v.as_obj() {
                                match self.heap.get(obj_idx) {
                                    RuntimeValue::Str(name)
                                        if self.module.functions[cached_idx as usize].name
                                            == *name =>
                                    {
                                        Some((cached_idx as usize, Vec::new()))
                                    }
                                    _ => None,
                                }
                            } else {
                                None
                            }
                        } else if let Some(obj_idx) = callee_v.as_obj() {
                            match self.heap.get(obj_idx) {
                                RuntimeValue::Str(name) => {
                                    if let Some(&idx) = self.fn_index_map.get(name) {
                                        self.call_cache.insert((caller_fn_idx, ip), idx);
                                        Some((idx as usize, Vec::new()))
                                    } else {
                                        None
                                    }
                                }
                                RuntimeValue::Closure {
                                    func_name,
                                    upvalues,
                                } => self
                                    .fn_index_map
                                    .get(func_name)
                                    .map(|&idx| (idx as usize, upvalues.clone())),
                                _ => None,
                            }
                        } else {
                            None
                        };

                        if let Some((target_idx, upvalues)) = fast_target {
                            if self.frames.len() >= 1000 {
                                return Err(VMError::StackOverflow(
                                    "call stack exceeded limit of 1000 frames".to_string(),
                                ));
                            }
                            let target_func = &self.module.functions[target_idx];
                            let min_arity = target_func.min_arity as usize;
                            let max_arity = target_func.param_count as usize;
                            if argc < min_arity || argc > max_arity {
                                let expected = if min_arity == max_arity {
                                    format!("{}", max_arity)
                                } else {
                                    format!("{}..={}", min_arity, max_arity)
                                };
                                return Err(VMError::RuntimeException(format!(
                                    "Arity mismatch: '{}' expected {} argument(s), got {}",
                                    target_func.name, expected, argc
                                )));
                            }

                            let local_count = target_func.local_count as usize;
                            let bp = self.stack.len() - argc;
                            while self.stack.len() < bp + local_count {
                                self.stack.push(VMValue::NULL)?;
                            }

                            let new_frame = if upvalues.is_empty() {
                                CallFrame::new(target_idx as u32, bp)
                            } else {
                                CallFrame::with_upvalues(target_idx as u32, bp, upvalues)
                            };
                            self.frames.push(new_frame);
                            return Ok(None);
                        }

                        // Native / Function / Fallback path
                        let mut args = Vec::with_capacity(argc.min(self.stack.len()));
                        for _ in 0..argc {
                            args.push(self.pop_rt()?);
                        }
                        args.reverse();

                        let callee = self.pop_rt()?;
                        match callee {
                            RuntimeValue::Str(name) => {
                                if self.native_bridge.has_function(&name) {
                                    let ret = self.native_bridge.call(&name, &args)?;
                                    self.push_rt(ret)?;
                                } else {
                                    return Err(VMError::InvalidFunction(0));
                                }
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
                                        self.push_rt(future)?;
                                        return Ok(None);
                                    }
                                }
                                let ret = func
                                    .call(&mut self.ctx, args)
                                    .map_err(|err| VMError::RuntimeException(err.to_string()))?;
                                self.push_rt(ret)?;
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
                            VMValue::NULL
                        }
                    } else {
                        VMValue::NULL
                    };
                    if self.frames.len() == 1 {
                        if let Some(frame) = self.frames.last() {
                            let func = &self.module.functions[frame.function_idx as usize];
                            for (slot, name) in &func.debug_symbols.local_names {
                                if let Ok(v) = self.stack.get(frame.base_pointer + *slot as usize) {
                                    let rt = self.val_to_rt(v);
                                    self.globals.insert(name.clone(), rt);
                                }
                            }
                        }
                    }
                    if let Some(frame) = self.frames.pop() {
                        if self.frames.is_empty() {
                            self.stack.truncate(frame.base_pointer);
                            self.running = false;
                            return Ok(Some(ret));
                        }
                        self.stack.truncate(frame.base_pointer - 1);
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
                        .pop_rt()
                        .unwrap_or(RuntimeValue::Str("RuntimeException".to_string()));
                    let msg = match msg_val {
                        RuntimeValue::Str(s) => s,
                        other => other.to_string(),
                    };

                    // Search for a try-catch handler in the frame stack
                    let mut handler_found = false;
                    while let Some(frame) = self.frames.last_mut() {
                        if let Some(handler) = frame.handlers.pop() {
                            frame.ip = handler.catch_ip;
                            self.stack.truncate(handler.stack_depth);
                            let mut err_map = indexmap::IndexMap::with_capacity(2);
                            err_map.insert("message".to_string(), RuntimeValue::Str(msg.clone()));
                            err_map.insert(
                                "kind".to_string(),
                                RuntimeValue::Str("RuntimeError".to_string()),
                            );
                            let err_val = RuntimeValue::Map {
                                entries: Rc::new(RefCell::new(err_map)),
                                is_const: false,
                                module_name: None,
                            };
                            self.push_rt(err_val)?;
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
                        let mut items = Vec::with_capacity((*n as usize).min(self.stack.len()));
                        for _ in 0..*n {
                            items.push(self.pop_rt()?);
                        }
                        items.reverse();
                        self.push_rt(RuntimeValue::List {
                            items: Rc::new(RefCell::new(items)),
                            is_const: false,
                        })?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::MakeMap => {
                    if let Some(Operand::Count(n)) = inst_operands.first() {
                        let cap = (*n as usize).min(self.stack.len() / 2);
                        let mut pairs = Vec::with_capacity(cap);
                        for _ in 0..*n {
                            let val = self.pop_rt()?;
                            let key_val = self.pop_rt()?;
                            let key = match key_val {
                                RuntimeValue::Str(s) => s,
                                other => other.to_string(),
                            };
                            pairs.push((key, val));
                        }
                        pairs.reverse();
                        let mut entries = indexmap::IndexMap::with_capacity(cap);
                        for (k, v) in pairs {
                            entries.insert(k, v);
                        }
                        self.push_rt(RuntimeValue::Map {
                            entries: Rc::new(RefCell::new(entries)),
                            is_const: false,
                            module_name: None,
                        })?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::IndexLoad => {
                    let index_v = self.stack.pop()?;
                    let base_v = self.stack.pop()?;
                    if let (Some(base_idx), Some(idx)) = (base_v.as_obj(), index_v.as_int_inline())
                    {
                        if let RuntimeValue::List { items, .. } = self.heap.get(base_idx) {
                            let elem_opt = {
                                let borrowed = items.borrow();
                                let len = borrowed.len() as i64;
                                let final_idx = if idx < 0 { len + idx } else { idx };
                                if final_idx < 0 || final_idx >= len {
                                    return Err(VMError::RuntimeException(
                                        "Index out of bounds".to_string(),
                                    ));
                                }
                                borrowed[final_idx as usize].clone()
                            };
                            let pushed = self.rt_to_val(&elem_opt);
                            self.stack.push(pushed)?;
                            return Ok(None);
                        }
                    }
                    let index = self.val_to_rt(index_v);
                    let base = self.val_to_rt(base_v);
                    match &base {
                        RuntimeValue::List { .. } | RuntimeValue::Str(_) => match &index {
                            RuntimeValue::Int(idx) => {
                                let res = collections::list_get(&base, *idx)
                                    .map_err(|e| VMError::RuntimeException(e.to_string()))?;
                                self.push_rt(res)?;
                            }
                            RuntimeValue::List { items, .. } => {
                                let res = collections::slice_get(&base, &items.borrow())
                                    .map_err(|e| VMError::RuntimeException(e.to_string()))?;
                                self.push_rt(res)?;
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
                                self.push_rt(elements[final_idx as usize].clone())?;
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
                            self.push_rt(res)?;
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
                    let value_v = self.stack.pop()?;
                    let index_v = self.stack.pop()?;
                    let base_v = self.stack.pop()?;
                    if let (Some(base_idx), Some(idx)) = (base_v.as_obj(), index_v.as_int_inline())
                    {
                        let rt_val = self.val_to_rt(value_v);
                        let handled = if let RuntimeValue::List { items, is_const } =
                            self.heap.get(base_idx)
                        {
                            if *is_const {
                                return Err(VMError::RuntimeException(
                                    "Cannot mutate constant list".to_string(),
                                ));
                            }
                            let mut borrowed = items.borrow_mut();
                            let len = borrowed.len() as i64;
                            let final_idx = if idx < 0 { len + idx } else { idx };
                            if final_idx < 0 || final_idx >= len {
                                return Err(VMError::RuntimeException(
                                    "Index out of bounds".to_string(),
                                ));
                            }
                            borrowed[final_idx as usize] = rt_val;
                            true
                        } else {
                            false
                        };
                        if handled {
                            self.stack.push(value_v)?;
                            return Ok(None);
                        }
                    }
                    let value = self.val_to_rt(value_v);
                    let index = self.val_to_rt(index_v);
                    let base = self.val_to_rt(base_v);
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
                    self.push_rt(value)?;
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

                        let base = self.stack.pop()?.to_runtime(&self.heap, &self.fn_names);
                        let res = match &base {
                            RuntimeValue::Map {
                                entries,
                                is_const,
                                module_name,
                            } => {
                                let cache_key = (caller_fn_idx, ip);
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
                        self.push_rt(res)?;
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

                        let value = self.stack.pop()?.to_runtime(&self.heap, &self.fn_names);
                        let base = self.stack.pop()?.to_runtime(&self.heap, &self.fn_names);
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
                        self.push_rt(value)?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::AllocCell => {
                    let val = self.pop_rt()?;
                    self.push_rt(RuntimeValue::Upvalue(Rc::new(RefCell::new(val))))?;
                }
                Opcode::LoadCell => {
                    let cell = self.pop_rt()?;
                    match cell {
                        RuntimeValue::Upvalue(rc) => {
                            let v = rc.borrow().clone();
                            self.push_rt(v)?;
                        }
                        other => self.push_rt(other)?,
                    }
                }
                Opcode::StoreCell => {
                    let val = self.pop_rt()?;
                    let cell = self.pop_rt()?;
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
                        self.push_rt(v)?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }
                Opcode::StoreUpvalue => {
                    if let Some(Operand::Count(idx)) = inst_operands.first() {
                        let val = self.stack.pop()?.to_runtime(&self.heap, &self.fn_names);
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
                        self.push_rt(RuntimeValue::Upvalue(cell))?;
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
                            let v = self.pop_rt()?;
                            match v {
                                RuntimeValue::Upvalue(rc) => upvalues.push(rc),
                                other => upvalues.push(Rc::new(RefCell::new(other))),
                            }
                        }
                        upvalues.reverse();
                        self.push_rt(RuntimeValue::Closure {
                            func_name,
                            upvalues,
                        })?;
                    } else {
                        return Err(VMError::InvalidOpcode);
                    }
                }

                Opcode::MakeEnum => {
                    let variant = match self.pop_rt()? {
                        RuntimeValue::Str(s) => s,
                        other => other.to_string(),
                    };
                    self.push_rt(RuntimeValue::EnumVariant {
                        name: variant,
                        payload: None,
                    })?;
                }

                Opcode::In => {
                    let right = self.pop_rt()?;
                    let left = self.pop_rt()?;
                    let found = match &right {
                        RuntimeValue::Str(haystack) => match &left {
                            RuntimeValue::Str(needle) => haystack.contains(needle.as_str()),
                            _ => {
                                return Err(VMError::TypeError(format!(
                                    "'in <string>' requires string left operand, not {}",
                                    left.runtime_type()
                                )));
                            }
                        },
                        RuntimeValue::List { items, .. } => {
                            items.borrow().iter().any(|x| x == &left)
                        }
                        RuntimeValue::Tuple(elements) => elements.iter().any(|x| x == &left),
                        RuntimeValue::Map { entries, .. } => {
                            let key = left.try_into_map_key().map_err(|_| {
                                VMError::TypeError(
                                    "map keys must be strings, ints, or bools".to_string(),
                                )
                            })?;
                            entries.borrow().contains_key(&key)
                        }
                        other => {
                            return Err(VMError::TypeError(format!(
                                "argument of type '{}' is not iterable",
                                other.runtime_type()
                            )));
                        }
                    };
                    self.stack.push(VMValue::bool_val(found))?;
                }

                _ => return Err(VMError::InvalidOpcode),
        }

        Ok(None)
    }
}
