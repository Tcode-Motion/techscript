use crate::error::VMError;
use crate::value::VMValue;

/// Bounded execution value stack storing 8-byte NaN-boxed `VMValue`s.
pub struct ValueStack {
    data: Vec<VMValue>,
    max_size: usize,
}

impl ValueStack {
    pub fn new(max_size: usize) -> Self {
        Self {
            data: Vec::with_capacity(max_size.min(4096)),
            max_size,
        }
    }

    #[inline(always)]
    pub fn push(&mut self, val: VMValue) -> Result<(), VMError> {
        if self.data.len() >= self.max_size {
            return Err(VMError::StackOverflow(format!(
                "stack exceeded limit of {} values",
                self.max_size
            )));
        }
        self.data.push(val);
        Ok(())
    }

    #[inline(always)]
    pub fn pop(&mut self) -> Result<VMValue, VMError> {
        self.data.pop().ok_or(VMError::StackUnderflow)
    }

    #[inline(always)]
    pub fn peek(&self) -> Result<VMValue, VMError> {
        self.data.last().copied().ok_or(VMError::StackUnderflow)
    }

    #[inline(always)]
    pub fn peek_at(&self, depth_from_top: usize) -> Result<VMValue, VMError> {
        let len = self.data.len();
        if depth_from_top >= len {
            return Err(VMError::StackUnderflow);
        }
        Ok(self.data[len - 1 - depth_from_top])
    }

    #[inline(always)]
    pub fn get(&self, idx: usize) -> Result<VMValue, VMError> {
        self.data.get(idx).copied().ok_or(VMError::StackUnderflow)
    }

    #[inline(always)]
    pub fn set(&mut self, idx: usize, val: VMValue) -> Result<(), VMError> {
        if idx >= self.max_size {
            return Err(VMError::StackOverflow(format!(
                "stack exceeded limit of {} values",
                self.max_size
            )));
        }
        if idx >= self.data.len() {
            self.data.resize(idx + 1, VMValue::NULL);
        }
        self.data[idx] = val;
        Ok(())
    }

    #[inline(always)]
    pub fn truncate(&mut self, size: usize) {
        self.data.truncate(size);
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.data.len()
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    #[inline(always)]
    pub fn data_slice(&self) -> &[VMValue] {
        &self.data
    }
}
