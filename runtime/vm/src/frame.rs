use std::cell::RefCell;
use std::rc::Rc;
use techscript_runtime::value::RuntimeValue;

/// Exception handler tracking execution jump catch points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExceptionHandler {
    pub catch_ip: usize,
    pub stack_depth: usize,
}

/// Call frame containing current instruction pointer and local variable offsets.
#[derive(Debug, Clone)]
pub struct CallFrame {
    pub function_idx: u32,
    pub ip: usize,
    pub base_pointer: usize,
    pub handlers: Vec<ExceptionHandler>,
    pub upvalues: Vec<Rc<RefCell<RuntimeValue>>>,
}

impl CallFrame {
    /// Creates a new CallFrame.
    pub fn new(function_idx: u32, base_pointer: usize) -> Self {
        Self {
            function_idx,
            ip: 0,
            base_pointer,
            handlers: Vec::new(),
            upvalues: Vec::new(),
        }
    }

    /// Creates a new CallFrame with captured upvalues.
    pub fn with_upvalues(
        function_idx: u32,
        base_pointer: usize,
        upvalues: Vec<Rc<RefCell<RuntimeValue>>>,
    ) -> Self {
        Self {
            function_idx,
            ip: 0,
            base_pointer,
            handlers: Vec::new(),
            upvalues,
        }
    }
}
