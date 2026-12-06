//! Executor for self-hosted compiler output (`.tbc` files).
//!
//! The self-hosting compiler (`selfhost/compiler.txs`) emits a program as a
//! JSON document: `{ "version": ..., "main": [instr...], "funcs": {...} }`,
//! where each instruction is a map `{"op": <string>, "arg": <value>}`. This
//! module loads such a file and executes it on `RuntimeValue`s with exactly
//! the semantics of the compiler's own TechScript stack VM (`vm_exec` in
//! `compiler.txs`), whose operators in turn run on the Rust engines. Binary
//! operations, comparisons, `in`, indexing and index assignment therefore
//! mirror the Rust VM's match tables (the same tables the Cranelift native
//! backend mirrors in `compiler/native_backend/src/runtime_fns.rs`).
//!
//! Dotted calls (`collections.push`, `file.read`, `json.encode`, ...) are
//! dispatched to the real stdlib module maps, built exactly like
//! `VM::initialize_std` builds them, and invoked through
//! `RuntimeContext::call_value`. Capability checks (file read/write sandbox)
//! therefore apply to `.tbc` programs exactly as they do to `.txs` programs,
//! because the stdlib functions consult the same `RuntimeConfig` this
//! executor is constructed with.
//!
//! This is what makes the self-hosting fixed point real: the artifact the
//! TechScript compiler produces can be executed by `tsc run file.tbc`, so
//! the compiled compiler can itself be run to compile again.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use indexmap::IndexMap;
use techscript_runtime::collections;
use techscript_runtime::context::RuntimeConfig;
use techscript_runtime::error::{RuntimeError, RuntimeErrorKind};
use techscript_runtime::native_function::runtime_value_length;
use techscript_runtime::{RuntimeContext, RuntimeValue};

/// Maximum nesting of subset function calls. The host engines cap TechScript
/// call depth at 1000 frames, but a subset program's calls nest inside the
/// compiler's own `vm_exec` recursion when the compiler interprets it, so
/// this executor (which has no host program above it) uses a larger cap
/// that only guards against runaway recursion.
const MAX_CALL_DEPTH: usize = 10_000;

fn err_invalid(msg: String) -> RuntimeError {
    RuntimeError::new(RuntimeErrorKind::InvalidOperation(msg), None, None)
}

fn err_type(msg: String) -> RuntimeError {
    // The native backend maps these to its E1011 type error; on this
    // executor's error surface the message text is what is reported.
    err_invalid(msg)
}

fn type_name(v: &RuntimeValue) -> String {
    v.runtime_type().to_string()
}

/// Reads a field of an instruction/program map; missing or non-map yields Null.
fn field(v: &RuntimeValue, key: &str) -> RuntimeValue {
    collections::map_get(v, key).unwrap_or(RuntimeValue::Null)
}

fn field_string(v: &RuntimeValue, key: &str) -> Result<String, RuntimeError> {
    match field(v, key) {
        RuntimeValue::Str(s) => Ok(s),
        other => Err(err_invalid(format!(
            "malformed .tbc: field '{}' must be a string, found {}",
            key,
            type_name(&other)
        ))),
    }
}

fn arg_string(arg: &RuntimeValue) -> Result<String, RuntimeError> {
    match arg {
        RuntimeValue::Str(s) => Ok(s.clone()),
        other => Err(err_invalid(format!(
            "malformed .tbc: expected a string argument, found {}",
            type_name(other)
        ))),
    }
}

fn arg_i64(arg: &RuntimeValue) -> Result<i64, RuntimeError> {
    match arg {
        RuntimeValue::Int(i) => Ok(*i),
        other => Err(err_invalid(format!(
            "malformed .tbc: expected an integer argument, found {}",
            type_name(other)
        ))),
    }
}

fn arg_index(arg: &RuntimeValue) -> Result<usize, RuntimeError> {
    let i = arg_i64(arg)?;
    if i < 0 {
        return Err(err_invalid(format!(
            "malformed .tbc: negative jump target {}",
            i
        )));
    }
    Ok(i as usize)
}

fn pop(stack: &mut Vec<RuntimeValue>) -> Result<RuntimeValue, RuntimeError> {
    stack
        .pop()
        .ok_or_else(|| err_invalid("stack underflow in .tbc program".to_string()))
}

/// Builds the stdlib short-name module maps exactly like
/// `VM::initialize_std` (including the canonical `env.args` list insert),
/// keyed by short module name ("collections", "file", "json", "env", ...).
fn build_module_maps(ctx: &RuntimeContext) -> HashMap<String, RuntimeValue> {
    let stdlib = techscript_stdlib::StdlibRegistry::new();
    let mut modules = HashMap::new();
    for module in stdlib.modules.values() {
        let short_name = module
            .name
            .strip_prefix("std.")
            .unwrap_or(&module.name)
            .to_string();
        let mut entries = IndexMap::new();
        for (func_name, func) in &module.exports {
            entries.insert(func_name.clone(), RuntimeValue::Function(Rc::clone(func)));
        }
        for (const_name, const_val) in &module.constants {
            entries.insert(const_name.clone(), const_val.clone());
        }
        if short_name == "env" {
            // Canonical `env.args`: the List of script arguments (Phase 2).
            let args_list: Vec<RuntimeValue> = ctx
                .script_args
                .iter()
                .cloned()
                .map(RuntimeValue::Str)
                .collect();
            entries.insert(
                "args".to_string(),
                RuntimeValue::List {
                    items: Rc::new(RefCell::new(args_list)),
                    is_const: false,
                },
            );
        }
        modules.insert(
            short_name.clone(),
            RuntimeValue::new_module_map(short_name, entries),
        );
    }
    modules
}

struct FuncDef {
    params: Vec<String>,
    code: Vec<RuntimeValue>,
}

pub struct TbcExecutor {
    ctx: RuntimeContext,
    modules: HashMap<String, RuntimeValue>,
    funcs: HashMap<String, Rc<FuncDef>>,
    main: Vec<RuntimeValue>,
    depth: usize,
}

impl TbcExecutor {
    /// Parses a loaded `.tbc` program value (as produced by the stdlib JSON
    /// parser) into an executor.
    pub fn from_program(
        ctx: RuntimeContext,
        modules: HashMap<String, RuntimeValue>,
        program: &RuntimeValue,
    ) -> Result<Self, RuntimeError> {
        let main = match field(program, "main") {
            RuntimeValue::List { items, .. } => items.borrow().clone(),
            other => {
                return Err(err_invalid(format!(
                    "malformed .tbc: 'main' must be a list of instructions, found {}",
                    type_name(&other)
                )))
            }
        };
        let mut funcs: HashMap<String, Rc<FuncDef>> = HashMap::new();
        match field(program, "funcs") {
            RuntimeValue::Map { entries, .. } => {
                for (name, def) in entries.borrow().iter() {
                    let params = match field(def, "params") {
                        RuntimeValue::List { items, .. } => items
                            .borrow()
                            .iter()
                            .map(|p| match p {
                                RuntimeValue::Str(s) => Ok(s.clone()),
                                other => Err(err_invalid(format!(
                                    "malformed .tbc: parameter of '{}' must be a string, found {}",
                                    name,
                                    type_name(other)
                                ))),
                            })
                            .collect::<Result<Vec<String>, RuntimeError>>()?,
                        other => {
                            return Err(err_invalid(format!(
                                "malformed .tbc: 'params' of '{}' must be a list, found {}",
                                name,
                                type_name(&other)
                            )))
                        }
                    };
                    let code = match field(def, "code") {
                        RuntimeValue::List { items, .. } => items.borrow().clone(),
                        other => {
                            return Err(err_invalid(format!(
                                "malformed .tbc: 'code' of '{}' must be a list, found {}",
                                name,
                                type_name(&other)
                            )))
                        }
                    };
                    funcs.insert(name.clone(), Rc::new(FuncDef { params, code }));
                }
            }
            other => {
                return Err(err_invalid(format!(
                    "malformed .tbc: 'funcs' must be a map, found {}",
                    type_name(&other)
                )))
            }
        }
        Ok(Self {
            ctx,
            modules,
            funcs,
            main,
            depth: 0,
        })
    }

    /// Runs the program's `main` instruction list in a fresh environment
    /// seeded with `env.args` (the same name the compiled compiler's driver
    /// reads through its `LOAD "env.args"`).
    pub fn run_main(&mut self) -> Result<RuntimeValue, RuntimeError> {
        let mut entries = IndexMap::new();
        if let Some(env_module) = self.modules.get("env") {
            let args = collections::map_get(env_module, "args")?;
            entries.insert("env.args".to_string(), args);
        }
        let env = RuntimeValue::new_map(entries, false);
        let main = std::mem::take(&mut self.main);
        self.exec(&main, &env)
    }

    fn exec(
        &mut self,
        code: &[RuntimeValue],
        env: &RuntimeValue,
    ) -> Result<RuntimeValue, RuntimeError> {
        let mut stack: Vec<RuntimeValue> = Vec::new();
        let mut ip: usize = 0;
        while ip < code.len() {
            self.ctx.tick_step()?;
            let instr = code[ip].clone();
            ip += 1;
            let op = field_string(&instr, "op")?;
            let arg = field(&instr, "arg");
            match op.as_str() {
                "PUSH_CONST" => stack.push(arg),
                "POP" => {
                    let _ = stack.pop();
                }
                "LOAD" => {
                    let name = arg_string(&arg)?;
                    stack.push(collections::map_get(env, &name)?);
                }
                "STORE" => {
                    let name = arg_string(&arg)?;
                    let v = pop(&mut stack)?;
                    collections::map_set(env, name, v)?;
                }
                "MAKE_LIST" => {
                    let n = arg_i64(&arg)? as usize;
                    if stack.len() < n {
                        return Err(err_invalid("stack underflow in MAKE_LIST".to_string()));
                    }
                    let items: Vec<RuntimeValue> = stack.drain(stack.len() - n..).collect();
                    stack.push(RuntimeValue::List {
                        items: Rc::new(RefCell::new(items)),
                        is_const: false,
                    });
                }
                "MAKE_MAP" => {
                    let n = arg_i64(&arg)? as usize;
                    if stack.len() < 2 * n {
                        return Err(err_invalid("stack underflow in MAKE_MAP".to_string()));
                    }
                    let flat: Vec<RuntimeValue> = stack.drain(stack.len() - 2 * n..).collect();
                    let mut entries = IndexMap::with_capacity(n);
                    for pair in flat.chunks_exact(2) {
                        let key = pair[0].try_into_map_key().map_err(|_| {
                            err_type("map keys must be strings, ints, or bools".to_string())
                        })?;
                        entries.insert(key, pair[1].clone());
                    }
                    stack.push(RuntimeValue::new_map(entries, false));
                }
                "INDEX" => {
                    let idx = pop(&mut stack)?;
                    let base = pop(&mut stack)?;
                    stack.push(index_load(&base, &idx)?);
                }
                "STORE_INDEX" => {
                    let v = pop(&mut stack)?;
                    let idx = pop(&mut stack)?;
                    let base = pop(&mut stack)?;
                    index_store(&base, &idx, v)?;
                }
                "NEG" => {
                    let v = pop(&mut stack)?;
                    stack.push(neg(&v)?);
                }
                "NOT" => {
                    let v = pop(&mut stack)?;
                    stack.push(RuntimeValue::Bool(!v.is_truthy()));
                }
                "BIN" => {
                    let b = pop(&mut stack)?;
                    let a = pop(&mut stack)?;
                    stack.push(binop(&arg_string(&arg)?, &a, &b)?);
                }
                "SAY" => {
                    let v = pop(&mut stack)?;
                    println!("{}", v);
                }
                "JUMP" => {
                    ip = arg_index(&arg)?;
                }
                "JUMP_IF_FALSE" => {
                    let c = pop(&mut stack)?;
                    if !c.is_truthy() {
                        ip = arg_index(&arg)?;
                    }
                }
                "CALL" => {
                    let name = field_string(&arg, "name")?;
                    let argc = field(&arg, "argc");
                    let argc = match argc {
                        RuntimeValue::Int(i) if i >= 0 => i as usize,
                        other => {
                            return Err(err_invalid(format!(
                                "malformed .tbc: CALL argc must be a non-negative integer, found {}",
                                type_name(&other)
                            )))
                        }
                    };
                    if stack.len() < argc {
                        return Err(err_invalid("stack underflow in CALL".to_string()));
                    }
                    let args: Vec<RuntimeValue> = stack.drain(stack.len() - argc..).collect();
                    let result = self.call(&name, args)?;
                    stack.push(result);
                }
                "RET" => {
                    return Ok(stack.pop().unwrap_or(RuntimeValue::Null));
                }
                "HALT" => {
                    return Ok(RuntimeValue::Null);
                }
                other => {
                    return Err(err_invalid(format!(
                        "unknown opcode '{}' in .tbc program",
                        other
                    )));
                }
            }
        }
        Ok(RuntimeValue::Null)
    }

    fn call(&mut self, name: &str, args: Vec<RuntimeValue>) -> Result<RuntimeValue, RuntimeError> {
        match name {
            "length" => {
                let v = args
                    .into_iter()
                    .next()
                    .ok_or_else(|| err_invalid("length() expects 1 argument".to_string()))?;
                runtime_value_length(&v)
            }
            "to_string" | "to_text" => {
                let v = args
                    .into_iter()
                    .next()
                    .ok_or_else(|| err_invalid("to_string() expects 1 argument".to_string()))?;
                Ok(RuntimeValue::Str(v.to_string()))
            }
            "to_int" => {
                let v = args
                    .into_iter()
                    .next()
                    .ok_or_else(|| err_invalid("to_int() expects 1 argument".to_string()))?;
                v.try_into_int().map(RuntimeValue::Int)
            }
            "to_float" => {
                let v = args
                    .into_iter()
                    .next()
                    .ok_or_else(|| err_invalid("to_float() expects 1 argument".to_string()))?;
                v.try_into_float().map(RuntimeValue::Float)
            }
            _ if name.contains('.') => {
                let (module_name, func_name) = name.split_once('.').unwrap();
                let module = self.modules.get(module_name).ok_or_else(|| {
                    err_invalid(format!("unknown module '{}' in .tbc program", module_name))
                })?;
                let callee = collections::map_get(module, func_name)?;
                if callee == RuntimeValue::Null {
                    return Err(err_invalid(format!(
                        "module '{}' has no function '{}'",
                        module_name, func_name
                    )));
                }
                self.ctx.call_value(&callee, args)
            }
            _ => {
                let def = match self.funcs.get(name) {
                    Some(d) => Rc::clone(d),
                    None => {
                        return Err(err_invalid(format!(
                            "call to undefined function '{}' in .tbc program",
                            name
                        )))
                    }
                };
                if self.depth >= MAX_CALL_DEPTH {
                    return Err(err_invalid(format!(
                        "call depth limit ({}) exceeded in .tbc program",
                        MAX_CALL_DEPTH
                    )));
                }
                // Fresh environment per call, parameters only (mirrors vm_exec).
                let mut entries = IndexMap::with_capacity(def.params.len());
                for (i, param) in def.params.iter().enumerate() {
                    if i >= args.len() {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::IndexOutOfBounds,
                            None,
                            None,
                        ));
                    }
                    entries.insert(param.clone(), args[i].clone());
                }
                let env = RuntimeValue::new_map(entries, false);
                self.depth += 1;
                let result = self.exec(&def.code, &env);
                self.depth -= 1;
                result
            }
        }
    }
}

/// Loads and executes a `.tbc` file under the given runtime configuration
/// (capabilities, policy and script args are honoured exactly as for a
/// `.txs` run, because execution goes through the same stdlib functions).
pub fn execute(config: RuntimeConfig, path: &Path) -> Result<RuntimeValue, RuntimeError> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        err_invalid(format!(
            "cannot read .tbc file '{}': {}",
            path.display(),
            e
        ))
    })?;
    let mut ctx = RuntimeContext::new(config);
    let modules = build_module_maps(&ctx);
    // Parse the JSON document with the stdlib's own parser, so numbers,
    // strings and map ordering are interpreted exactly as the compiler's
    // `json.encode` wrote them.
    let json_module = modules
        .get("json")
        .ok_or_else(|| err_invalid("stdlib json module unavailable".to_string()))?;
    let parse_fn = collections::map_get(json_module, "parse")?;
    let program = ctx.call_value(&parse_fn, vec![RuntimeValue::Str(text)])?;
    let mut executor = TbcExecutor::from_program(ctx, modules, &program)?;
    executor.run_main()
}

// ---------------------------------------------------------------------------
// Operators (mirror the Rust VM's tables, as in native_backend::runtime_fns)
// ---------------------------------------------------------------------------

fn neg(v: &RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    match v {
        RuntimeValue::Int(n) => match n.checked_neg() {
            Some(x) => Ok(RuntimeValue::Int(x)),
            None => Err(err_invalid("Integer overflow in unary '-'".to_string())),
        },
        RuntimeValue::Float(f) => Ok(RuntimeValue::Float(-f)),
        _ => Err(err_type(format!("cannot apply unary '-' to {}", type_name(v)))),
    }
}

fn binop(op: &str, a: &RuntimeValue, b: &RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    match op {
        "+" => add(a, b),
        "-" => sub(a, b),
        "*" => mul(a, b),
        "/" => div(a, b),
        "%" => rem(a, b),
        "==" => Ok(RuntimeValue::Bool(a == b)),
        "!=" => Ok(RuntimeValue::Bool(a != b)),
        "<" | "<=" | ">" | ">=" => cmp_ord(op, a, b).map(RuntimeValue::Bool),
        "and" => Ok(if a.is_truthy() { b.clone() } else { a.clone() }),
        "or" => Ok(if a.is_truthy() { a.clone() } else { b.clone() }),
        "in" => cmp_in(a, b).map(RuntimeValue::Bool),
        other => Err(err_invalid(format!(
            "unknown binary operator '{}' in .tbc program",
            other
        ))),
    }
}

fn add(a: &RuntimeValue, b: &RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    match (a, b) {
        (RuntimeValue::Int(x), RuntimeValue::Int(y)) => match x.checked_add(*y) {
            Some(v) => Ok(RuntimeValue::Int(v)),
            None => Err(err_invalid("Integer overflow in '+'".to_string())),
        },
        (RuntimeValue::Float(x), RuntimeValue::Float(y)) => Ok(RuntimeValue::Float(x + y)),
        (RuntimeValue::Int(x), RuntimeValue::Float(y)) => Ok(RuntimeValue::Float(*x as f64 + y)),
        (RuntimeValue::Float(x), RuntimeValue::Int(y)) => Ok(RuntimeValue::Float(x + *y as f64)),
        (RuntimeValue::Str(x), RuntimeValue::Str(y)) => {
            let mut combined = String::with_capacity(x.len() + y.len());
            combined.push_str(x);
            combined.push_str(y);
            Ok(RuntimeValue::Str(combined))
        }
        (RuntimeValue::List { items: x, .. }, RuntimeValue::List { items: y, .. }) => {
            let xb = x.borrow();
            let yb = y.borrow();
            let mut combined = Vec::with_capacity(xb.len() + yb.len());
            combined.extend(xb.iter().cloned());
            combined.extend(yb.iter().cloned());
            Ok(RuntimeValue::List {
                items: Rc::new(RefCell::new(combined)),
                is_const: false,
            })
        }
        _ => Err(err_type(format!(
            "cannot add {} and {} with '+'",
            type_name(a),
            type_name(b)
        ))),
    }
}

fn sub(a: &RuntimeValue, b: &RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    match (a, b) {
        (RuntimeValue::Int(x), RuntimeValue::Int(y)) => match x.checked_sub(*y) {
            Some(v) => Ok(RuntimeValue::Int(v)),
            None => Err(err_invalid("Integer overflow in '-'".to_string())),
        },
        (RuntimeValue::Float(x), RuntimeValue::Float(y)) => Ok(RuntimeValue::Float(x - y)),
        (RuntimeValue::Int(x), RuntimeValue::Float(y)) => Ok(RuntimeValue::Float(*x as f64 - y)),
        (RuntimeValue::Float(x), RuntimeValue::Int(y)) => Ok(RuntimeValue::Float(x - *y as f64)),
        _ => Err(err_type(format!(
            "cannot subtract {} from {} with '-'",
            type_name(b),
            type_name(a)
        ))),
    }
}

fn mul(a: &RuntimeValue, b: &RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    match (a, b) {
        (RuntimeValue::Int(x), RuntimeValue::Int(y)) => match x.checked_mul(*y) {
            Some(v) => Ok(RuntimeValue::Int(v)),
            None => Err(err_invalid("Integer overflow in '*'".to_string())),
        },
        (RuntimeValue::Float(x), RuntimeValue::Float(y)) => Ok(RuntimeValue::Float(x * y)),
        (RuntimeValue::Int(x), RuntimeValue::Float(y)) => Ok(RuntimeValue::Float(*x as f64 * y)),
        (RuntimeValue::Float(x), RuntimeValue::Int(y)) => Ok(RuntimeValue::Float(x * *y as f64)),
        _ => Err(err_type(format!(
            "cannot multiply {} and {} with '*'",
            type_name(a),
            type_name(b)
        ))),
    }
}

fn div(a: &RuntimeValue, b: &RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    let (f1, f2) = match (a, b) {
        (RuntimeValue::Int(x), RuntimeValue::Int(y)) => (*x as f64, *y as f64),
        (RuntimeValue::Float(x), RuntimeValue::Float(y)) => (*x, *y),
        (RuntimeValue::Int(x), RuntimeValue::Float(y)) => (*x as f64, *y),
        (RuntimeValue::Float(x), RuntimeValue::Int(y)) => (*x, *y as f64),
        _ => {
            return Err(err_type(format!(
                "cannot divide {} by {} with '/'",
                type_name(a),
                type_name(b)
            )))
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

fn rem(a: &RuntimeValue, b: &RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    let numeric = matches!(a, RuntimeValue::Int(_) | RuntimeValue::Float(_));
    let divisor_is_zero = match b {
        RuntimeValue::Int(0) => numeric,
        RuntimeValue::Float(f) => numeric && *f == 0.0,
        _ => false,
    };
    if divisor_is_zero {
        return Err(RuntimeError::new(
            RuntimeErrorKind::DivisionByZero,
            None,
            None,
        ));
    }
    match (a, b) {
        (RuntimeValue::Int(x), RuntimeValue::Int(y)) => Ok(RuntimeValue::Int(x.wrapping_rem(*y))),
        (RuntimeValue::Float(x), RuntimeValue::Float(y)) => Ok(RuntimeValue::Float(x % y)),
        (RuntimeValue::Int(x), RuntimeValue::Float(y)) => Ok(RuntimeValue::Float((*x as f64) % y)),
        (RuntimeValue::Float(x), RuntimeValue::Int(y)) => Ok(RuntimeValue::Float(x % (*y as f64))),
        _ => Err(err_type(format!(
            "cannot compute remainder of {} and {} with '%'",
            type_name(a),
            type_name(b)
        ))),
    }
}

fn cmp_ord(op: &str, a: &RuntimeValue, b: &RuntimeValue) -> Result<bool, RuntimeError> {
    use std::cmp::Ordering;
    let want: &[Option<Ordering>] = match op {
        "<" => &[Some(Ordering::Less)],
        "<=" => &[Some(Ordering::Less), Some(Ordering::Equal)],
        ">" => &[Some(Ordering::Greater)],
        _ => &[Some(Ordering::Greater), Some(Ordering::Equal)],
    };
    let ord = match (a, b) {
        (RuntimeValue::Int(x), RuntimeValue::Int(y)) => Some(x.cmp(y)),
        (RuntimeValue::Float(x), RuntimeValue::Float(y)) => x.partial_cmp(y),
        (RuntimeValue::Int(x), RuntimeValue::Float(y)) => {
            techscript_runtime::value::cmp_int_float(*x, *y)
        }
        (RuntimeValue::Float(x), RuntimeValue::Int(y)) => {
            techscript_runtime::value::cmp_int_float(*y, *x).map(|o| o.reverse())
        }
        _ => {
            return Err(err_type(format!(
                "cannot compare {} and {} with '{}'",
                type_name(a),
                type_name(b),
                op
            )))
        }
    };
    Ok(want.contains(&ord))
}

fn cmp_in(a: &RuntimeValue, b: &RuntimeValue) -> Result<bool, RuntimeError> {
    match b {
        RuntimeValue::Str(haystack) => match a {
            RuntimeValue::Str(needle) => Ok(haystack.contains(needle.as_str())),
            _ => Err(err_type(format!(
                "'in <string>' requires string left operand, not {}",
                type_name(a)
            ))),
        },
        RuntimeValue::List { items, .. } => Ok(items.borrow().iter().any(|x| x == a)),
        RuntimeValue::Tuple(elements) => Ok(elements.iter().any(|x| x == a)),
        RuntimeValue::Map { entries, .. } => {
            let key = a
                .try_into_map_key()
                .map_err(|_| err_type("map keys must be strings, ints, or bools".to_string()))?;
            Ok(entries.borrow().contains_key(&key))
        }
        other => Err(err_type(format!(
            "'in' is not supported for right operand of type {}",
            type_name(other)
        ))),
    }
}

fn index_load(base: &RuntimeValue, index: &RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    match base {
        RuntimeValue::List { .. } | RuntimeValue::Str(_) => match index {
            RuntimeValue::Int(idx) => collections::list_get(base, *idx),
            RuntimeValue::List { items, .. } => {
                let indices = items.borrow().clone();
                collections::slice_get(base, &indices)
            }
            other => Err(err_type(format!(
                "list/string indices must be integers, not {}",
                type_name(other)
            ))),
        },
        RuntimeValue::Tuple(elements) => match index {
            RuntimeValue::Int(idx) => {
                let len = elements.len() as i64;
                let final_idx = if *idx < 0 { len + idx } else { *idx };
                if final_idx < 0 || final_idx >= len {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::IndexOutOfBounds,
                        None,
                        None,
                    ));
                }
                Ok(elements[final_idx as usize].clone())
            }
            other => Err(err_type(format!(
                "tuple indices must be integers, not {}",
                type_name(other)
            ))),
        },
        RuntimeValue::Map { .. } => {
            let key = index
                .try_into_map_key()
                .map_err(|_| err_type("map keys must be strings, ints, or bools".to_string()))?;
            collections::map_get(base, &key)
        }
        other => Err(err_type(format!("cannot index {}", type_name(other)))),
    }
}

fn index_store(
    base: &RuntimeValue,
    index: &RuntimeValue,
    value: RuntimeValue,
) -> Result<(), RuntimeError> {
    match base {
        RuntimeValue::List { .. } => match index {
            RuntimeValue::Int(idx) => collections::list_set(base, *idx, value),
            other => Err(err_type(format!(
                "list indices must be integers, not {}",
                type_name(other)
            ))),
        },
        RuntimeValue::Map { .. } => {
            let key = index
                .try_into_map_key()
                .map_err(|_| err_type("map keys must be strings, ints, or bools".to_string()))?;
            collections::map_set(base, key, value)
        }
        other => Err(err_type(format!(
            "cannot index-assign {}",
            type_name(other)
        ))),
    }
}
