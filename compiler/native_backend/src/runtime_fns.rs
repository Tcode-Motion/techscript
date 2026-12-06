//! Runtime helper functions called from JIT-compiled code.
//!
//! Every helper mirrors the corresponding bytecode VM executor behaviour on
//! `RuntimeValue`s (the VM converts its NaN-boxed words to `RuntimeValue`
//! for these operations too, so results are identical by construction).
//! On error a helper records the error in the context and `longjmp`s back
//! to the execution driver; it never returns a wrong value.

use std::os::raw::c_int;
use std::rc::Rc;

use techscript_runtime::collections;
use techscript_runtime::error::RuntimeError;
use techscript_runtime::RuntimeValue;
use techscript_vm::value::VMValue;

use crate::context::NativeContext;
use crate::{NativeErrorKind, MAX_NATIVE_PARAMS};

// ---------------------------------------------------------------------------
// setjmp / longjmp (same pattern as runtime/native_runtime)
// ---------------------------------------------------------------------------

#[repr(C, align(16))]
pub struct JmpBuf {
    data: [u64; 256],
}

impl JmpBuf {
    pub fn zeroed() -> Self {
        Self { data: [0; 256] }
    }
}

extern "C" {
    #[cfg_attr(target_os = "windows", link_name = "_setjmp")]
    pub fn setjmp(env: *mut JmpBuf) -> c_int;
    pub fn longjmp(env: *mut JmpBuf, val: c_int) -> !;
}

// ---------------------------------------------------------------------------
// Error handling
// ---------------------------------------------------------------------------

/// Records the error in the context and unwinds to the driver via longjmp.
/// # Safety: `ctx` must point to a live `NativeContext`.
pub(crate) unsafe fn fail(ctx: *mut NativeContext, kind: NativeErrorKind, message: String) -> ! {
    let c = &mut *ctx;
    c.set_error(kind, message);
    if !c.jmp_buf.is_null() {
        longjmp(c.jmp_buf, 1);
    }
    panic!("native backend runtime error without a recovery point");
}

unsafe fn fail_rt(ctx: *mut NativeContext, message: String) -> ! {
    fail(ctx, NativeErrorKind::Runtime, message)
}

unsafe fn fail_type(ctx: *mut NativeContext, message: String) -> ! {
    fail(ctx, NativeErrorKind::TypeError, message)
}

unsafe fn fail_div0(ctx: *mut NativeContext) -> ! {
    fail(
        ctx,
        NativeErrorKind::DivisionByZero,
        "Division by zero".to_string(),
    )
}

/// Converts a runtime-crate error into the native error path (the VM maps
/// these to `VMError::RuntimeException`).
unsafe fn fail_from_runtime_error(ctx: *mut NativeContext, e: RuntimeError) -> ! {
    fail_rt(ctx, e.to_string())
}

#[inline]
unsafe fn ctx_mut<'a>(ctx: *mut NativeContext) -> &'a mut NativeContext {
    &mut *ctx
}

#[inline]
fn to_rt(c: &NativeContext, w: u64) -> RuntimeValue {
    c.to_rt(w)
}

fn type_name(v: &RuntimeValue) -> String {
    v.runtime_type().to_string()
}

// ---------------------------------------------------------------------------
// Arithmetic (mirrors Opcode::Add/Sub/Mul/Div/Mod/IntDiv/Pow/Neg)
// ---------------------------------------------------------------------------

macro_rules! arith_op {
    ($name:ident, $body:expr) => {
        #[no_mangle]
        pub extern "C" fn $name(ctx: *mut NativeContext, a: u64, b: u64) -> u64 {
            let c = unsafe { ctx_mut(ctx) };
            let left = to_rt(c, a);
            let right = to_rt(c, b);
            let result: RuntimeValue = $body(ctx, &left, &right);
            c.from_rt(&result)
        }
    };
}

arith_op!(tsn_add, |ctx: *mut NativeContext, left: &RuntimeValue, right: &RuntimeValue| {
    match (left, right) {
        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => match a.checked_add(*b) {
            Some(v) => RuntimeValue::Int(v),
            None => unsafe { fail_rt(ctx, "Integer overflow in '+'".to_string()) },
        },
        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => RuntimeValue::Float(a + b),
        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => RuntimeValue::Float(*a as f64 + b),
        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => RuntimeValue::Float(a + *b as f64),
        (RuntimeValue::Str(a), RuntimeValue::Str(b)) => {
            let mut combined = String::with_capacity(a.len() + b.len());
            combined.push_str(a);
            combined.push_str(b);
            RuntimeValue::Str(combined)
        }
        (RuntimeValue::List { items: a, .. }, RuntimeValue::List { items: b, .. }) => {
            let a_borrow = a.borrow();
            let b_borrow = b.borrow();
            let mut combined = Vec::with_capacity(a_borrow.len() + b_borrow.len());
            combined.extend(a_borrow.iter().cloned());
            combined.extend(b_borrow.iter().cloned());
            RuntimeValue::List {
                items: Rc::new(std::cell::RefCell::new(combined)),
                is_const: false,
            }
        }
        _ => unsafe {
            fail_type(
                ctx,
                format!(
                    "cannot add {} and {} with '+'",
                    type_name(left),
                    type_name(right)
                ),
            )
        },
    }
});

arith_op!(tsn_sub, |ctx: *mut NativeContext, left: &RuntimeValue, right: &RuntimeValue| {
    match (left, right) {
        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => match a.checked_sub(*b) {
            Some(v) => RuntimeValue::Int(v),
            None => unsafe { fail_rt(ctx, "Integer overflow in '-'".to_string()) },
        },
        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => RuntimeValue::Float(a - b),
        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => RuntimeValue::Float(*a as f64 - b),
        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => RuntimeValue::Float(a - *b as f64),
        _ => unsafe {
            fail_type(
                ctx,
                format!(
                    "cannot subtract {} from {} with '-'",
                    type_name(right),
                    type_name(left)
                ),
            )
        },
    }
});

arith_op!(tsn_mul, |ctx: *mut NativeContext, left: &RuntimeValue, right: &RuntimeValue| {
    match (left, right) {
        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => match a.checked_mul(*b) {
            Some(v) => RuntimeValue::Int(v),
            None => unsafe { fail_rt(ctx, "Integer overflow in '*'".to_string()) },
        },
        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => RuntimeValue::Float(a * b),
        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => RuntimeValue::Float(*a as f64 * b),
        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => RuntimeValue::Float(a * *b as f64),
        _ => unsafe {
            fail_type(
                ctx,
                format!(
                    "cannot multiply {} and {} with '*'",
                    type_name(left),
                    type_name(right)
                ),
            )
        },
    }
});

arith_op!(tsn_div, |ctx: *mut NativeContext, left: &RuntimeValue, right: &RuntimeValue| {
    let (f1, f2) = match (left, right) {
        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => (*a as f64, *b as f64),
        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => (*a, *b),
        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => (*a as f64, *b),
        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => (*a, *b as f64),
        _ => unsafe {
            fail_type(
                ctx,
                format!(
                    "cannot divide {} by {} with '/'",
                    type_name(left),
                    type_name(right)
                ),
            )
        },
    };
    if f2 == 0.0 {
        unsafe { fail_div0(ctx) }
    }
    RuntimeValue::Float(f1 / f2)
});

arith_op!(tsn_mod, |ctx: *mut NativeContext, left: &RuntimeValue, right: &RuntimeValue| {
    match (left, right) {
        (RuntimeValue::Int(_), RuntimeValue::Int(0)) => unsafe { fail_div0(ctx) },
        (RuntimeValue::Float(_), RuntimeValue::Float(f)) if *f == 0.0 => unsafe {
            fail_div0(ctx)
        },
        (RuntimeValue::Int(_), RuntimeValue::Float(f)) if *f == 0.0 => unsafe {
            fail_div0(ctx)
        },
        (RuntimeValue::Float(_), RuntimeValue::Int(0)) => unsafe { fail_div0(ctx) },
        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => RuntimeValue::Int(a.wrapping_rem(*b)),
        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => RuntimeValue::Float(a % b),
        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => RuntimeValue::Float((*a as f64) % b),
        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => RuntimeValue::Float(a % (*b as f64)),
        _ => unsafe {
            fail_type(
                ctx,
                format!(
                    "cannot compute remainder of {} and {} with '%'",
                    type_name(left),
                    type_name(right)
                ),
            )
        },
    }
});

arith_op!(tsn_intdiv, |ctx: *mut NativeContext, left: &RuntimeValue, right: &RuntimeValue| {
    match (left, right) {
        (RuntimeValue::Int(_), RuntimeValue::Int(0)) => unsafe { fail_div0(ctx) },
        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => match a.checked_div(*b) {
            Some(v) => RuntimeValue::Int(v),
            None => unsafe { fail_rt(ctx, "Integer overflow in '//'".to_string()) },
        },
        _ => unsafe {
            fail_type(
                ctx,
                format!(
                    "cannot integer-divide {} by {} with '//'",
                    type_name(left),
                    type_name(right)
                ),
            )
        },
    }
});

arith_op!(tsn_pow, |ctx: *mut NativeContext, left: &RuntimeValue, right: &RuntimeValue| {
    match (left, right) {
        (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
            RuntimeValue::Float((*a as f64).powf(*b as f64))
        }
        (RuntimeValue::Float(a), RuntimeValue::Float(b)) => RuntimeValue::Float(a.powf(*b)),
        (RuntimeValue::Int(a), RuntimeValue::Float(b)) => RuntimeValue::Float((*a as f64).powf(*b)),
        (RuntimeValue::Float(a), RuntimeValue::Int(b)) => RuntimeValue::Float(a.powf(*b as f64)),
        _ => unsafe {
            fail_type(
                ctx,
                format!(
                    "cannot raise {} to power {} with '**'",
                    type_name(left),
                    type_name(right)
                ),
            )
        },
    }
});

#[no_mangle]
pub extern "C" fn tsn_neg(ctx: *mut NativeContext, a: u64) -> u64 {
    let c = unsafe { ctx_mut(ctx) };
    let val = to_rt(c, a);
    let result = match &val {
        RuntimeValue::Int(n) => match n.checked_neg() {
            Some(v) => RuntimeValue::Int(v),
            None => unsafe { fail_rt(ctx, "Integer overflow in unary '-'".to_string()) },
        },
        RuntimeValue::Float(f) => RuntimeValue::Float(-f),
        _ => unsafe {
            fail_type(
                ctx,
                format!("cannot apply unary '-' to {}", type_name(&val)),
            )
        },
    };
    c.from_rt(&result)
}

// ---------------------------------------------------------------------------
// Comparisons (mirrors Opcode::Equal/NotEqual/StrictEqual/Less/LessEqual/
// Greater/GreaterEqual/In). Op codes: 0 Eq, 1 Ne, 2 StrictEq, 3 Lt, 4 Le,
// 5 Gt, 6 Ge, 7 In.
// ---------------------------------------------------------------------------

pub const CMP_EQ: u64 = 0;
pub const CMP_NE: u64 = 1;
pub const CMP_STRICT_EQ: u64 = 2;
pub const CMP_LT: u64 = 3;
pub const CMP_LE: u64 = 4;
pub const CMP_GT: u64 = 5;
pub const CMP_GE: u64 = 6;
pub const CMP_IN: u64 = 7;

#[no_mangle]
pub extern "C" fn tsn_cmp(ctx: *mut NativeContext, op: u64, a: u64, b: u64) -> u64 {
    let c = unsafe { ctx_mut(ctx) };
    let left = to_rt(c, a);
    let right = to_rt(c, b);
    let result = cmp_values(ctx, op, &left, &right);
    VMValue::bool_val(result).0
}

fn cmp_values(
    ctx: *mut NativeContext,
    op: u64,
    left: &RuntimeValue,
    right: &RuntimeValue,
) -> bool {
    use std::cmp::Ordering;
    match op {
        CMP_EQ => left == right,
        CMP_NE => left != right,
        CMP_STRICT_EQ => left.runtime_type() == right.runtime_type() && left == right,
        CMP_LT | CMP_LE | CMP_GT | CMP_GE => {
            let (sym, want): (&str, &[Option<Ordering>]) = match op {
                CMP_LT => ("<", &[Some(Ordering::Less)]),
                CMP_LE => ("<=", &[Some(Ordering::Less), Some(Ordering::Equal)]),
                CMP_GT => (">", &[Some(Ordering::Greater)]),
                _ => (">=", &[Some(Ordering::Greater), Some(Ordering::Equal)]),
            };
            let ord = match (left, right) {
                (RuntimeValue::Int(a), RuntimeValue::Int(b)) => Some(a.cmp(b)),
                (RuntimeValue::Float(a), RuntimeValue::Float(b)) => a.partial_cmp(b),
                (RuntimeValue::Int(a), RuntimeValue::Float(b)) => {
                    techscript_runtime::value::cmp_int_float(*a, *b)
                }
                (RuntimeValue::Float(a), RuntimeValue::Int(b)) => {
                    techscript_runtime::value::cmp_int_float(*b, *a).map(|o| o.reverse())
                }
                _ => unsafe {
                    fail_type(
                        ctx,
                        format!(
                            "cannot compare {} and {} with '{}'",
                            type_name(left),
                            type_name(right),
                            sym
                        ),
                    )
                },
            };
            want.contains(&ord)
        }
        CMP_IN => cmp_in(ctx, left, right),
        _ => unsafe { fail_rt(ctx, format!("unknown comparison op {}", op)) },
    }
}

fn cmp_in(ctx: *mut NativeContext, left: &RuntimeValue, right: &RuntimeValue) -> bool {
    match right {
        RuntimeValue::Str(haystack) => match left {
            RuntimeValue::Str(needle) => haystack.contains(needle.as_str()),
            _ => unsafe {
                fail_type(
                    ctx,
                    format!(
                        "'in <string>' requires string left operand, not {}",
                        type_name(left)
                    ),
                )
            },
        },
        RuntimeValue::List { items, .. } => items.borrow().iter().any(|x| x == left),
        RuntimeValue::Tuple(elements) => elements.iter().any(|x| x == left),
        RuntimeValue::Map { entries, .. } => {
            let key = match left.try_into_map_key() {
                Ok(k) => k,
                Err(_) => unsafe {
                    fail_type(
                        ctx,
                        "map keys must be strings, ints, or bools".to_string(),
                    )
                },
            };
            entries.borrow().contains_key(&key)
        }
        other => unsafe {
            fail_type(
                ctx,
                format!(
                    "'in' is not supported for right operand of type {}",
                    type_name(other)
                ),
            )
        },
    }
}

// ---------------------------------------------------------------------------
// Indexing (mirrors Opcode::IndexLoad / IndexStore)
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn tsn_index_load(ctx: *mut NativeContext, base: u64, index: u64) -> u64 {
    let c = unsafe { ctx_mut(ctx) };
    // Fast path mirroring the VM: inline-int index into a list object.
    let base_v = VMValue(base);
    let index_v = VMValue(index);
    let fast_elem: Option<RuntimeValue> = 'fast: {
        let (Some(base_idx), Some(idx)) = (base_v.as_obj(), index_v.as_int_inline()) else {
            break 'fast None;
        };
        let RuntimeValue::List { items, .. } = c.heap.get(base_idx) else {
            break 'fast None;
        };
        let borrowed = items.borrow();
        let len = borrowed.len() as i64;
        let final_idx = if idx < 0 { len + idx } else { idx };
        if final_idx < 0 || final_idx >= len {
            unsafe { fail_rt(ctx, "Index out of bounds".to_string()) }
        }
        Some(borrowed[final_idx as usize].clone())
    };
    if let Some(elem) = fast_elem {
        return c.from_rt(&elem);
    }
    let base_rt = to_rt(c, base);
    let index_rt = to_rt(c, index);
    let result = match &base_rt {
        RuntimeValue::List { .. } | RuntimeValue::Str(_) => match &index_rt {
            RuntimeValue::Int(idx) => match collections::list_get(&base_rt, *idx) {
                Ok(v) => v,
                Err(e) => unsafe { fail_rt(ctx, e.to_string()) },
            },
            RuntimeValue::List { items, .. } => {
                let indices = items.borrow().clone();
                match collections::slice_get(&base_rt, &indices) {
                    Ok(v) => v,
                    Err(e) => unsafe { fail_rt(ctx, e.to_string()) },
                }
            }
            other => unsafe {
                fail_type(
                    ctx,
                    format!(
                        "list/string indices must be integers, not {}",
                        type_name(other)
                    ),
                )
            },
        },
        RuntimeValue::Tuple(elements) => match &index_rt {
            RuntimeValue::Int(idx) => {
                let len = elements.len() as i64;
                let final_idx = if *idx < 0 { len + idx } else { *idx };
                if final_idx < 0 || final_idx >= len {
                    unsafe { fail_rt(ctx, "Index out of bounds".to_string()) }
                }
                elements[final_idx as usize].clone()
            }
            other => unsafe {
                fail_type(
                    ctx,
                    format!(
                        "tuple indices must be integers, not {}",
                        type_name(other)
                    ),
                )
            },
        },
        RuntimeValue::Map { .. } => {
            let key = match index_rt.try_into_map_key() {
                Ok(k) => k,
                Err(_) => unsafe {
                    fail_type(
                        ctx,
                        "map keys must be strings, ints, or bools".to_string(),
                    )
                },
            };
            match collections::map_get(&base_rt, &key) {
                Ok(v) => v,
                Err(e) => unsafe { fail_rt(ctx, e.to_string()) },
            }
        }
        other => unsafe {
            fail_type(ctx, format!("cannot index {}", type_name(other)))
        },
    };
    c.from_rt(&result)
}

#[no_mangle]
pub extern "C" fn tsn_index_store(
    ctx: *mut NativeContext,
    base: u64,
    index: u64,
    value: u64,
) -> u64 {
    let c = unsafe { ctx_mut(ctx) };
    let base_v = VMValue(base);
    let index_v = VMValue(index);
    if let (Some(base_idx), Some(idx)) = (base_v.as_obj(), index_v.as_int_inline()) {
        let value_rt = to_rt(c, value);
        let handled = if let RuntimeValue::List { items, is_const } = c.heap.get(base_idx) {
            if *is_const {
                unsafe { fail_rt(ctx, "Cannot mutate constant list".to_string()) }
            }
            let mut borrowed = items.borrow_mut();
            let len = borrowed.len() as i64;
            let final_idx = if idx < 0 { len + idx } else { idx };
            if final_idx < 0 || final_idx >= len {
                unsafe { fail_rt(ctx, "Index out of bounds".to_string()) }
            }
            borrowed[final_idx as usize] = value_rt;
            true
        } else {
            false
        };
        if handled {
            return value;
        }
    }
    let base_rt = to_rt(c, base);
    let index_rt = to_rt(c, index);
    let value_rt = to_rt(c, value);
    match &base_rt {
        RuntimeValue::List { .. } => match &index_rt {
            RuntimeValue::Int(idx) => {
                if let Err(e) = collections::list_set(&base_rt, *idx, value_rt) {
                    unsafe { fail_rt(ctx, e.to_string()) }
                }
            }
            other => unsafe {
                fail_type(
                    ctx,
                    format!(
                        "list indices must be integers, not {}",
                        type_name(other)
                    ),
                )
            },
        },
        RuntimeValue::Map { .. } => {
            let key = match index_rt.try_into_map_key() {
                Ok(k) => k,
                Err(_) => unsafe {
                    fail_type(
                        ctx,
                        "map keys must be strings, ints, or bools".to_string(),
                    )
                },
            };
            if let Err(e) = collections::map_set(&base_rt, key, value_rt) {
                unsafe { fail_rt(ctx, e.to_string()) }
            }
        }
        other => unsafe {
            fail_type(
                ctx,
                format!("cannot index-assign {}", type_name(other)),
            )
        },
    }
    value
}

// ---------------------------------------------------------------------------
// Field access (mirrors Opcode::FieldLoad / FieldStore)
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn tsn_field_load(ctx: *mut NativeContext, base: u64, field_idx: u64) -> u64 {
    let c = unsafe { ctx_mut(ctx) };
    let name = match c.field_names.get(field_idx as usize) {
        Some(n) => n.clone(),
        None => unsafe { fail_rt(ctx, format!("invalid field index {}", field_idx)) },
    };
    let base_rt = to_rt(c, base);
    let result = match &base_rt {
        RuntimeValue::Map {
            entries,
            module_name,
            ..
        } => {
            if let Some(val) = entries.borrow().get(&name) {
                val.clone()
            } else if let Some(mod_name) = module_name {
                let mut available: Vec<String> = entries.borrow().keys().cloned().collect();
                available.sort();
                unsafe {
                    fail_rt(
                        ctx,
                        format!(
                            "Module '{}' has no export '{}'. Available exports: {}",
                            mod_name,
                            name,
                            available.join(", ")
                        ),
                    )
                }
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
            other => unsafe {
                fail_rt(ctx, format!("Shared value has no method '{}'", other))
            },
        },
        RuntimeValue::ModelInstance(inst) => {
            let inst_ref = inst.borrow();
            if let Some(val) = inst_ref.fields.get(&name) {
                val.clone()
            } else {
                let model_name = inst_ref.name.clone();
                drop(inst_ref);
                unsafe {
                    fail_rt(
                        ctx,
                        format!(
                            "Field or method '{}' not found on model '{}'",
                            name, model_name
                        ),
                    )
                }
            }
        }
        RuntimeValue::StructInstance(inst) => {
            let inst_ref = inst.borrow();
            if let Some(val) = inst_ref.fields.get(&name) {
                val.clone()
            } else {
                let struct_name = inst_ref.name.clone();
                drop(inst_ref);
                unsafe {
                    fail_rt(
                        ctx,
                        format!("Field '{}' not found on struct '{}'", name, struct_name),
                    )
                }
            }
        }
        other => unsafe {
            fail_type(
                ctx,
                format!(
                    "cannot access field '{}' on {} (expected Map, Model, or Struct)",
                    name,
                    type_name(other)
                ),
            )
        },
    };
    c.from_rt(&result)
}

#[no_mangle]
pub extern "C" fn tsn_field_store(
    ctx: *mut NativeContext,
    base: u64,
    field_idx: u64,
    value: u64,
) -> u64 {
    let c = unsafe { ctx_mut(ctx) };
    let name = match c.field_names.get(field_idx as usize) {
        Some(n) => n.clone(),
        None => unsafe { fail_rt(ctx, format!("invalid field index {}", field_idx)) },
    };
    let base_rt = to_rt(c, base);
    let value_rt = to_rt(c, value);
    match &base_rt {
        RuntimeValue::Map { .. } => {
            if let Err(e) = collections::map_set(&base_rt, name, value_rt) {
                unsafe { fail_rt(ctx, e.to_string()) }
            }
        }
        RuntimeValue::ModelInstance(inst) => {
            inst.borrow_mut().fields.insert(name, value_rt);
        }
        RuntimeValue::StructInstance(inst) => {
            if inst.borrow().is_const {
                unsafe { fail_rt(ctx, "Cannot mutate const struct instance".to_string()) }
            }
            inst.borrow_mut().fields.insert(name, value_rt);
        }
        other => unsafe {
            fail_type(
                ctx,
                format!(
                    "cannot assign field '{}' on {} (expected Map, Model, or Struct)",
                    name,
                    type_name(other)
                ),
            )
        },
    }
    value
}

// ---------------------------------------------------------------------------
// Collection construction (mirrors Opcode::MakeList / MakeMap)
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn tsn_make_list(ctx: *mut NativeContext, items: *const u64, count: u64) -> u64 {
    let c = unsafe { ctx_mut(ctx) };
    let mut values = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let w = unsafe { *items.add(i) };
        values.push(to_rt(c, w));
    }
    let list = RuntimeValue::List {
        items: Rc::new(std::cell::RefCell::new(values)),
        is_const: false,
    };
    c.from_rt(&list)
}

#[no_mangle]
pub extern "C" fn tsn_make_map(ctx: *mut NativeContext, pairs: *const u64, count: u64) -> u64 {
    let c = unsafe { ctx_mut(ctx) };
    let mut entries = indexmap::IndexMap::new();
    for i in 0..count as usize {
        let kw = unsafe { *pairs.add(2 * i) };
        let vw = unsafe { *pairs.add(2 * i + 1) };
        let key_rt = to_rt(c, kw);
        let key = match key_rt.try_into_map_key() {
            Ok(k) => k,
            Err(_) => unsafe {
                fail_type(
                    ctx,
                    "map keys must be strings, ints, or bools".to_string(),
                )
            },
        };
        let val = to_rt(c, vw);
        entries.insert(key, val);
    }
    let map = RuntimeValue::new_map(entries, false);
    c.from_rt(&map)
}

// ---------------------------------------------------------------------------
// Calls (mirrors Opcode::Call)
// ---------------------------------------------------------------------------

type NativeFn = extern "C" fn(*mut NativeContext, u64, u64, u64, u64, u64, u64, u64, u64) -> u64;

/// Calls a user-defined function by index with word arguments.
/// # Safety: `ctx` must point to a live `NativeContext`.
pub(crate) unsafe fn call_user(ctx: *mut NativeContext, idx: u32, args: &[u64]) -> u64 {
    let c = &mut *ctx;
    let (min_arity, max_arity, name) = match c.fn_arities.get(idx as usize) {
        Some(a) => a.clone(),
        None => fail_rt(ctx, format!("invalid function index {}", idx)),
    };
    let argc = args.len();
    if (argc as u32) < min_arity || (argc as u32) > max_arity {
        let expected = if min_arity == max_arity {
            format!("{}", max_arity)
        } else {
            format!("{}..={}", min_arity, max_arity)
        };
        fail_rt(
            ctx,
            format!(
                "Arity mismatch: '{}' expected {} argument(s), got {}",
                name, expected, argc
            ),
        );
    }
    let ptr = c.fn_ptrs.get(idx as usize).copied().unwrap_or(0);
    if ptr == 0 {
        fail_rt(ctx, format!("function '{}' was not compiled", name));
    }
    let f: NativeFn = std::mem::transmute(ptr);
    let mut padded = [VMValue::NULL.0; MAX_NATIVE_PARAMS];
    padded[..argc].copy_from_slice(args);
    f(
        ctx,
        padded[0],
        padded[1],
        padded[2],
        padded[3],
        padded[4],
        padded[5],
        padded[6],
        padded[7],
    )
}

#[no_mangle]
pub extern "C" fn tsn_call(
    ctx: *mut NativeContext,
    callee: u64,
    args_ptr: *const u64,
    argc: u64,
) -> u64 {
    let c = unsafe { ctx_mut(ctx) };
    let argc = argc as usize;
    let mut args: Vec<u64> = Vec::with_capacity(argc);
    for i in 0..argc {
        args.push(unsafe { *args_ptr.add(i) });
    }

    // User function reference (direct index).
    if let Some(idx) = VMValue(callee).as_fn_ref() {
        return unsafe { call_user(ctx, idx, &args) };
    }

    let callee_rt = to_rt(c, callee);
    match callee_rt {
        RuntimeValue::Str(name) => {
            if let Some(&idx) = c.fn_index.get(&name) {
                return unsafe { call_user(ctx, idx, &args) };
            }
            if c.bridge.has_function(&name) {
                let args_rt: Vec<RuntimeValue> = args.iter().map(|&w| to_rt(c, w)).collect();
                return match c.bridge.call(&name, &args_rt) {
                    Ok(v) => c.from_rt(&v),
                    Err(e) => unsafe { fail_rt(ctx, e.to_string()) },
                };
            }
            unsafe { fail_rt(ctx, format!("Invalid function: {}", name)) }
        }
        RuntimeValue::Function(func) => {
            if func.name() == "spawn_async" {
                unsafe {
                    fail_rt(
                        ctx,
                        "spawn_async is not supported by the native backend".to_string(),
                    )
                }
            }
            let args_rt: Vec<RuntimeValue> = args.iter().map(|&w| to_rt(c, w)).collect();
            let call_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                func.call(&mut c.rt, args_rt)
            }));
            match call_result {
                Ok(Ok(v)) => c.from_rt(&v),
                Ok(Err(e)) => unsafe { fail_rt(ctx, e.to_string()) },
                Err(_) => unsafe {
                    fail_rt(
                        ctx,
                        format!("native function '{}' panicked", func.name()),
                    )
                },
            }
        }
        RuntimeValue::Closure {
            func_name,
            upvalues,
        } => {
            if upvalues.is_empty() {
                if let Some(&idx) = c.fn_index.get(&func_name) {
                    return unsafe { call_user(ctx, idx, &args) };
                }
            }
            unsafe {
                fail_rt(
                    ctx,
                    "closures with captured variables are not supported by the native backend"
                        .to_string(),
                )
            }
        }
        other => unsafe {
            fail_type(
                ctx,
                format!(
                    "cannot call value of type {} (expected Function or Callable)",
                    type_name(&other)
                ),
            )
        },
    }
}

// ---------------------------------------------------------------------------
// Misc helpers used by generated code
// ---------------------------------------------------------------------------

/// Converts an i64 to a word (inline when it fits, heap-boxed otherwise).
#[no_mangle]
pub extern "C" fn tsn_from_i64(ctx: *mut NativeContext, v: i64) -> u64 {
    let c = unsafe { ctx_mut(ctx) };
    VMValue::int(v, &mut c.heap).0
}

/// Depth-limit failure entry point for generated prologues. Never returns.
#[no_mangle]
pub extern "C" fn tsn_fail_depth(ctx: *mut NativeContext) -> u64 {
    unsafe {
        fail(
            ctx,
            NativeErrorKind::StackOverflow,
            "call stack exceeded limit of 1000 frames".to_string(),
        )
    }
}
