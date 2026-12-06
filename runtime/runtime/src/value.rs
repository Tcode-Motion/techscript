use crate::error::{RuntimeError, RuntimeErrorKind};
use crate::function::Callable;
use crate::object::{ModelInstance, StructInstance};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// The complete set of language types supported at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuntimeType {
    Int,
    Float,
    Bool,
    String,
    List,
    Map,
    Tuple,
    Struct,
    Enum,
    Model,
    Function,
    DslBlock,
    Shared,
    Null,
}

impl fmt::Display for RuntimeType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::String => "string",
            Self::List => "list",
            Self::Map => "map",
            Self::Tuple => "tuple",
            Self::Struct => "struct",
            Self::Enum => "enum",
            Self::Model => "model",
            Self::Function => "function",
            Self::DslBlock => "dsl_block",
            Self::Shared => "shared",
            Self::Null => "null",
        };
        write!(f, "{}", name)
    }
}

/// Thread-safe, `Send + Sync` value representation for cross-thread sharing.
#[derive(Debug, Clone)]
pub enum SharedValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<SharedValue>),
    Map(Vec<(String, SharedValue)>),
    Shared(Arc<Mutex<SharedValue>>),
}

impl SharedValue {
    pub fn from_runtime(val: &RuntimeValue) -> Result<Self, RuntimeError> {
        let mut visited = std::collections::HashSet::new();
        Self::from_runtime_inner(val, &mut visited)
    }

    fn from_runtime_inner(
        val: &RuntimeValue,
        visited: &mut std::collections::HashSet<usize>,
    ) -> Result<Self, RuntimeError> {
        match val {
            RuntimeValue::Null => Ok(Self::Null),
            RuntimeValue::Bool(b) => Ok(Self::Bool(*b)),
            RuntimeValue::Int(i) => Ok(Self::Int(*i)),
            RuntimeValue::Float(f) => Ok(Self::Float(*f)),
            RuntimeValue::Str(s) => Ok(Self::Str(s.clone())),
            RuntimeValue::List { items, .. } => {
                let ptr = Rc::as_ptr(items) as usize;
                if !visited.insert(ptr) {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::InvalidOperation(
                            "Cannot share cyclic list across threads".to_string(),
                        ),
                        None,
                        None,
                    ));
                }
                let converted: Result<Vec<Self>, _> = items
                    .borrow()
                    .iter()
                    .map(|v| Self::from_runtime_inner(v, visited))
                    .collect();
                visited.remove(&ptr);
                Ok(Self::List(converted?))
            }
            RuntimeValue::Map { entries, .. } => {
                let ptr = Rc::as_ptr(entries) as usize;
                if !visited.insert(ptr) {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::InvalidOperation(
                            "Cannot share cyclic map across threads".to_string(),
                        ),
                        None,
                        None,
                    ));
                }
                let mut converted = Vec::with_capacity(entries.borrow().len());
                for (k, v) in entries.borrow().iter() {
                    converted.push((k.clone(), Self::from_runtime_inner(v, visited)?));
                }
                visited.remove(&ptr);
                Ok(Self::Map(converted))
            }
            RuntimeValue::Shared(arc) => Ok(Self::Shared(Arc::clone(arc))),
            RuntimeValue::Upvalue(cell) => Self::from_runtime_inner(&cell.borrow(), visited),
            other => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected:
                        "sendable value (null, bool, int, float, string, list, map, or shared)"
                            .to_string(),
                    found: other.runtime_type().to_string(),
                },
                None,
                None,
            )),
        }
    }

    pub fn into_runtime(&self) -> RuntimeValue {
        match self {
            Self::Null => RuntimeValue::Null,
            Self::Bool(b) => RuntimeValue::Bool(*b),
            Self::Int(i) => RuntimeValue::Int(*i),
            Self::Float(f) => RuntimeValue::Float(*f),
            Self::Str(s) => RuntimeValue::Str(s.clone()),
            Self::List(items) => RuntimeValue::List {
                items: Rc::new(RefCell::new(items.iter().map(Self::into_runtime).collect())),
                is_const: false,
            },
            Self::Map(entries) => {
                let mut map = IndexMap::with_capacity(entries.len());
                for (k, v) in entries {
                    map.insert(k.clone(), v.into_runtime());
                }
                RuntimeValue::new_map(map, false)
            }
            Self::Shared(arc) => RuntimeValue::Shared(Arc::clone(arc)),
        }
    }
}

/// A named property in a DSL block.
#[derive(Debug, Clone, PartialEq)]
pub struct DslProperty {
    pub name: String,
    pub value: Option<RuntimeValue>,
}

/// A DSL block value — declarative scene/world definition.
#[derive(Debug, Clone)]
pub struct DslBlockValue {
    pub kind: String,
    pub args: Vec<RuntimeValue>,
    pub properties: Vec<DslProperty>,
    pub children: Vec<DslBlockValue>,
}

/// The universal runtime value representing any dynamic object in the language.
#[derive(Clone)]
pub enum RuntimeValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List {
        items: Rc<RefCell<Vec<RuntimeValue>>>,
        is_const: bool,
    },
    Map {
        entries: Rc<RefCell<IndexMap<String, RuntimeValue>>>,
        is_const: bool,
        module_name: Option<String>,
    },
    Tuple(Vec<RuntimeValue>),
    StructInstance(Rc<RefCell<StructInstance>>),
    EnumVariant {
        name: String,
        payload: Option<Vec<RuntimeValue>>,
    },
    ModelInstance(Rc<RefCell<ModelInstance>>),
    Function(Rc<dyn Callable>),
    Closure {
        func_name: String,
        upvalues: Vec<Rc<RefCell<RuntimeValue>>>,
    },
    Upvalue(Rc<RefCell<RuntimeValue>>),
    DslBlock(Rc<DslBlockValue>),
    Shared(Arc<Mutex<SharedValue>>),
}

impl RuntimeValue {
    /// Creates a plain data map (`module_name: None`).
    pub fn new_map(entries: IndexMap<String, RuntimeValue>, is_const: bool) -> Self {
        Self::Map {
            entries: Rc::new(RefCell::new(entries)),
            is_const,
            module_name: None,
        }
    }

    /// Creates a read-only module namespace map that rejects unknown field access.
    pub fn new_module_map(
        module_name: impl Into<String>,
        entries: IndexMap<String, RuntimeValue>,
    ) -> Self {
        Self::Map {
            entries: Rc::new(RefCell::new(entries)),
            is_const: true,
            module_name: Some(module_name.into()),
        }
    }

    /// Determines whether the value resolves to true in conditions.
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(b) => *b,
            _ => true,
        }
    }

    /// Queries the RuntimeType category of this value.
    pub fn runtime_type(&self) -> RuntimeType {
        match self {
            Self::Null => RuntimeType::Null,
            Self::Bool(_) => RuntimeType::Bool,
            Self::Int(_) => RuntimeType::Int,
            Self::Float(_) => RuntimeType::Float,
            Self::Str(_) => RuntimeType::String,
            Self::List { .. } => RuntimeType::List,
            Self::Map { .. } => RuntimeType::Map,
            Self::Tuple(_) => RuntimeType::Tuple,
            Self::StructInstance(_) => RuntimeType::Struct,
            Self::EnumVariant { .. } => RuntimeType::Enum,
            Self::ModelInstance(_) => RuntimeType::Model,
            Self::Function(_) | Self::Closure { .. } => RuntimeType::Function,
            Self::Upvalue(cell) => cell.borrow().runtime_type(),
            Self::DslBlock(_) => RuntimeType::DslBlock,
            Self::Shared(_) => RuntimeType::Shared,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_float(&self) -> Option<f64> {
        match self {
            Self::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_string(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn try_into_strict_int(&self) -> Result<i64, RuntimeError> {
        match self {
            Self::Int(i) => Ok(*i),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "int".to_string(),
                    found: self.runtime_type().to_string(),
                },
                None,
                None,
            )),
        }
    }

    pub fn try_into_map_key(&self) -> Result<String, RuntimeError> {
        match self {
            Self::Str(s) => Ok(s.clone()),
            Self::Int(i) => Ok(i.to_string()),
            Self::Bool(b) => Ok(b.to_string()),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "string, int, or bool (map keys must be strings, ints, or bools)"
                        .to_string(),
                    found: self.runtime_type().to_string(),
                },
                None,
                None,
            )),
        }
    }

    pub fn try_into_int(&self) -> Result<i64, RuntimeError> {
        match self {
            Self::Int(i) => Ok(*i),
            Self::Float(f) => Ok(*f as i64),
            Self::Str(s) => s.parse::<i64>().map_err(|_| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidCast(format!("Cannot cast string '{}' to int", s)),
                    None,
                    None,
                )
            }),
            Self::Bool(b) => Ok(if *b { 1 } else { 0 }),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "int".to_string(),
                    found: self.runtime_type().to_string(),
                },
                None,
                None,
            )),
        }
    }

    pub fn try_into_float(&self) -> Result<f64, RuntimeError> {
        match self {
            Self::Float(f) => Ok(*f),
            Self::Int(i) => Ok(*i as f64),
            Self::Str(s) => s.parse::<f64>().map_err(|_| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidCast(format!("Cannot cast string '{}' to float", s)),
                    None,
                    None,
                )
            }),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "float".to_string(),
                    found: self.runtime_type().to_string(),
                },
                None,
                None,
            )),
        }
    }

    pub fn try_into_bool(&self) -> Result<bool, RuntimeError> {
        match self {
            Self::Bool(b) => Ok(*b),
            Self::Int(i) => Ok(*i != 0),
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "bool".to_string(),
                    found: self.runtime_type().to_string(),
                },
                None,
                None,
            )),
        }
    }

    pub fn try_into_string(&self) -> Result<String, RuntimeError> {
        match self {
            Self::Str(s) => Ok(s.clone()),
            other => Ok(other.to_string()),
        }
    }

    pub fn into_string(self) -> Result<String, RuntimeError> {
        match self {
            Self::Str(s) => Ok(s),
            other => other.try_into_string(),
        }
    }

    /// Verifies reference identity check (===).
    pub fn physical_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::StructInstance(s1), Self::StructInstance(s2)) => {
                s1.borrow().id == s2.borrow().id
            }
            (Self::ModelInstance(m1), Self::ModelInstance(m2)) => m1.borrow().id == m2.borrow().id,
            (Self::List { items: i1, .. }, Self::List { items: i2, .. }) => Rc::ptr_eq(i1, i2),
            (Self::Map { entries: e1, .. }, Self::Map { entries: e2, .. }) => Rc::ptr_eq(e1, e2),
            (Self::Function(f1), Self::Function(f2)) => Rc::ptr_eq(f1, f2),
            _ => self == other,
        }
    }
}

/// Exact comparison between `i64` and `f64` without `i64 -> f64` precision loss.
pub fn cmp_int_float(i: i64, f: f64) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    if f.is_nan() {
        return None;
    }
    if f.is_infinite() {
        return Some(if f.is_sign_positive() {
            Ordering::Less
        } else {
            Ordering::Greater
        });
    }
    if f < (i64::MIN as f64) {
        return Some(Ordering::Greater);
    }
    if f >= 9223372036854775808.0 {
        return Some(Ordering::Less);
    }
    let trunc = f.trunc() as i128;
    let i128_val = i as i128;
    match i128_val.cmp(&trunc) {
        Ordering::Less => Some(Ordering::Less),
        Ordering::Greater => Some(Ordering::Greater),
        Ordering::Equal => {
            let frac = f.fract();
            if frac == 0.0 {
                Some(Ordering::Equal)
            } else if frac > 0.0 {
                Some(Ordering::Less)
            } else {
                Some(Ordering::Greater)
            }
        }
    }
}

/// Exact equality between `i64` and `f64` (`NaN` is always `false`).
pub fn eq_int_float(i: i64, f: f64) -> bool {
    cmp_int_float(i, f) == Some(std::cmp::Ordering::Equal)
}

impl RuntimeValue {
    fn eq_with_visited(
        &self,
        other: &Self,
        visited: &mut std::collections::HashSet<(usize, usize)>,
    ) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Bool(b1), Self::Bool(b2)) => b1 == b2,
            (Self::Int(i1), Self::Int(i2)) => i1 == i2,
            (Self::Float(f1), Self::Float(f2)) => f1 == f2,
            (Self::Int(i), Self::Float(f)) => eq_int_float(*i, *f),
            (Self::Float(f), Self::Int(i)) => eq_int_float(*i, *f),
            (Self::Str(s1), Self::Str(s2)) => s1 == s2,
            (Self::Tuple(t1), Self::Tuple(t2)) => {
                t1.len() == t2.len()
                    && t1
                        .iter()
                        .zip(t2.iter())
                        .all(|(a, b)| a.eq_with_visited(b, visited))
            }
            (
                Self::EnumVariant {
                    name: n1,
                    payload: p1,
                },
                Self::EnumVariant {
                    name: n2,
                    payload: p2,
                },
            ) => {
                n1 == n2
                    && match (p1, p2) {
                        (None, None) => true,
                        (Some(a), Some(b)) => {
                            a.len() == b.len()
                                && a.iter()
                                    .zip(b.iter())
                                    .all(|(x, y)| x.eq_with_visited(y, visited))
                        }
                        _ => false,
                    }
            }
            (Self::List { items: i1, .. }, Self::List { items: i2, .. }) => {
                if Rc::ptr_eq(i1, i2) {
                    return true;
                }
                let pair = (Rc::as_ptr(i1) as usize, Rc::as_ptr(i2) as usize);
                if !visited.insert(pair) {
                    return true;
                }
                let b1 = i1.borrow();
                let b2 = i2.borrow();
                let res = b1.len() == b2.len()
                    && b1
                        .iter()
                        .zip(b2.iter())
                        .all(|(a, b)| a.eq_with_visited(b, visited));
                visited.remove(&pair);
                res
            }
            (Self::Map { entries: e1, .. }, Self::Map { entries: e2, .. }) => {
                if Rc::ptr_eq(e1, e2) {
                    return true;
                }
                let pair = (Rc::as_ptr(e1) as usize, Rc::as_ptr(e2) as usize);
                if !visited.insert(pair) {
                    return true;
                }
                let b1 = e1.borrow();
                let b2 = e2.borrow();
                let res = b1.len() == b2.len()
                    && b1
                        .iter()
                        .all(|(k, v1)| b2.get(k).is_some_and(|v2| v1.eq_with_visited(v2, visited)));
                visited.remove(&pair);
                res
            }
            (Self::StructInstance(s1), Self::StructInstance(s2)) => {
                if Rc::ptr_eq(s1, s2) {
                    return true;
                }
                let b1 = s1.borrow();
                let b2 = s2.borrow();
                b1.name == b2.name
                    && b1.fields.len() == b2.fields.len()
                    && b1.fields.iter().all(|(k, v1)| {
                        b2.fields
                            .get(k)
                            .is_some_and(|v2| v1.eq_with_visited(v2, visited))
                    })
            }
            (Self::ModelInstance(m1), Self::ModelInstance(m2)) => {
                if Rc::ptr_eq(m1, m2) {
                    return true;
                }
                let b1 = m1.borrow();
                let b2 = m2.borrow();
                b1.name == b2.name
                    && b1.fields.len() == b2.fields.len()
                    && b1.fields.iter().all(|(k, v1)| {
                        b2.fields
                            .get(k)
                            .is_some_and(|v2| v1.eq_with_visited(v2, visited))
                    })
            }
            (Self::Function(f1), Self::Function(f2)) => Rc::ptr_eq(f1, f2),
            (
                Self::Closure {
                    func_name: fn1,
                    upvalues: u1,
                },
                Self::Closure {
                    func_name: fn2,
                    upvalues: u2,
                },
            ) => {
                fn1 == fn2
                    && u1.len() == u2.len()
                    && u1.iter().zip(u2.iter()).all(|(a, b)| Rc::ptr_eq(a, b))
            }
            (Self::Upvalue(a), Self::Upvalue(b)) => Rc::ptr_eq(a, b),
            (Self::DslBlock(d1), Self::DslBlock(d2)) => Rc::ptr_eq(d1, d2),
            (Self::Shared(s1), Self::Shared(s2)) => Arc::ptr_eq(s1, s2),
            _ => false,
        }
    }
}

impl PartialEq for RuntimeValue {
    fn eq(&self, other: &Self) -> bool {
        let mut visited = std::collections::HashSet::new();
        self.eq_with_visited(other, &mut visited)
    }
}

impl fmt::Debug for RuntimeValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => write!(f, "Null"),
            Self::Bool(b) => write!(f, "Bool({})", b),
            Self::Int(i) => write!(f, "Int({})", i),
            Self::Float(fl) => write!(f, "Float({})", fl),
            Self::Str(s) => write!(f, "Str({:?})", s),
            Self::List { items, is_const } => {
                write!(f, "List(const={}, {:?})", is_const, items.borrow())
            }
            Self::Map {
                entries, is_const, ..
            } => {
                write!(f, "Map(const={}, {:?})", is_const, entries.borrow())
            }
            Self::Tuple(t) => write!(f, "Tuple({:?})", t),
            Self::StructInstance(s) => write!(
                f,
                "StructInstance({}, {:?})",
                s.borrow().name,
                s.borrow().fields
            ),
            Self::EnumVariant { name, payload } => {
                write!(f, "EnumVariant({}, {:?})", name, payload)
            }
            Self::ModelInstance(m) => write!(
                f,
                "ModelInstance({}, {:?})",
                m.borrow().name,
                m.borrow().fields
            ),
            Self::Function(func) => write!(f, "Function({})", func.name()),
            Self::Closure {
                func_name,
                upvalues,
            } => {
                write!(f, "Closure({}, {} upvalues)", func_name, upvalues.len())
            }
            Self::Upvalue(cell) => write!(f, "Upvalue({:?})", cell.borrow()),
            Self::DslBlock(dsl) => write!(
                f,
                "DslBlock({}, {} args, {} props, {} children)",
                dsl.kind,
                dsl.args.len(),
                dsl.properties.len(),
                dsl.children.len()
            ),
            Self::Shared(arc) => {
                let inner = arc.lock().unwrap();
                write!(f, "Shared({:?})", *inner)
            }
        }
    }
}

impl RuntimeValue {
    fn fmt_with_visited(
        &self,
        f: &mut fmt::Formatter<'_>,
        visited: &mut std::collections::HashSet<usize>,
    ) -> fmt::Result {
        match self {
            Self::Null => write!(f, "none"),
            Self::Bool(b) => write!(f, "{}", b),
            Self::Int(i) => write!(f, "{}", i),
            Self::Float(fl) => write!(f, "{}", crate::format::format_float(*fl)),
            Self::Str(s) => write!(f, "{}", s),
            Self::List { items, .. } => {
                let ptr = Rc::as_ptr(items) as usize;
                if !visited.insert(ptr) {
                    return write!(f, "[...]");
                }
                write!(f, "[")?;
                for (idx, item) in items.borrow().iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    item.fmt_with_visited(f, visited)?;
                }
                visited.remove(&ptr);
                write!(f, "]")
            }
            Self::Map { entries, .. } => {
                let ptr = Rc::as_ptr(entries) as usize;
                if !visited.insert(ptr) {
                    return write!(f, "{{...}}");
                }
                write!(f, "{{")?;
                for (idx, (k, v)) in entries.borrow().iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}: ", k)?;
                    v.fmt_with_visited(f, visited)?;
                }
                visited.remove(&ptr);
                write!(f, "}}")
            }
            Self::Tuple(t) => {
                write!(f, "(")?;
                for (idx, item) in t.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    item.fmt_with_visited(f, visited)?;
                }
                write!(f, ")")
            }
            Self::StructInstance(s) => write!(f, "struct {}", s.borrow().name),
            Self::EnumVariant {
                name,
                payload: None,
            } => write!(f, ".{}", name),
            Self::EnumVariant {
                name,
                payload: Some(payload),
            } => {
                write!(f, ".{}(", name)?;
                for (idx, item) in payload.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    item.fmt_with_visited(f, visited)?;
                }
                write!(f, ")")
            }
            Self::ModelInstance(m) => write!(f, "instance of model {}", m.borrow().name),
            Self::Function(func) => write!(f, "<function {}>", func.name()),
            Self::Closure { func_name, .. } => write!(f, "<closure {}>", func_name),
            Self::Upvalue(cell) => cell.borrow().fmt_with_visited(f, visited),
            Self::DslBlock(dsl) => write!(f, "<dsl_block {}>", dsl.kind),
            Self::Shared(arc) => {
                let val = arc.lock().unwrap().into_runtime();
                val.fmt_with_visited(f, visited)
            }
        }
    }
}

impl fmt::Display for RuntimeValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut visited = std::collections::HashSet::new();
        self.fmt_with_visited(f, &mut visited)
    }
}

/// Bound method on a `RuntimeValue::Shared` (`get`, `set`, `add`).
pub struct BoundSharedMethod {
    pub shared: Arc<Mutex<SharedValue>>,
    pub method: String,
}

impl Callable for BoundSharedMethod {
    fn name(&self) -> &str {
        &self.method
    }

    fn arity(&self) -> usize {
        match self.method.as_str() {
            "get" => 0,
            _ => 1,
        }
    }

    fn call(
        &self,
        _ctx: &mut crate::RuntimeContext,
        args: Vec<RuntimeValue>,
    ) -> Result<RuntimeValue, RuntimeError> {
        match self.method.as_str() {
            "get" => Ok(self.shared.lock().unwrap().into_runtime()),
            "set" => {
                let sv = SharedValue::from_runtime(&args[0])?;
                *self.shared.lock().unwrap() = sv;
                Ok(RuntimeValue::Null)
            }
            "add" => {
                let mut guard = self.shared.lock().unwrap();
                match (&mut *guard, &args[0]) {
                    (SharedValue::Int(cur), RuntimeValue::Int(delta)) => {
                        *cur = cur.checked_add(*delta).ok_or_else(|| {
                            RuntimeError::new(
                                RuntimeErrorKind::InvalidOperation(
                                    "Integer overflow in shared.add".to_string(),
                                ),
                                None,
                                None,
                            )
                        })?;
                        Ok(RuntimeValue::Int(*cur))
                    }
                    (SharedValue::Float(cur), RuntimeValue::Float(delta)) => {
                        *cur += *delta;
                        Ok(RuntimeValue::Float(*cur))
                    }
                    (SharedValue::Float(cur), RuntimeValue::Int(delta)) => {
                        *cur += *delta as f64;
                        Ok(RuntimeValue::Float(*cur))
                    }
                    (SharedValue::Int(cur), RuntimeValue::Float(delta)) => {
                        let next = *cur as f64 + *delta;
                        *guard = SharedValue::Float(next);
                        Ok(RuntimeValue::Float(next))
                    }
                    _ => Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "numeric shared value and numeric delta".to_string(),
                            found: args[0].runtime_type().to_string(),
                        },
                        None,
                        None,
                    )),
                }
            }
            other => Err(RuntimeError::new(
                RuntimeErrorKind::MemberNotFound(format!("shared has no method '{}'", other)),
                None,
                None,
            )),
        }
    }
}
