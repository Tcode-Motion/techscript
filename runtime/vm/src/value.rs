use crate::heap::VMHeap;
use techscript_ast::LiteralVal;
use techscript_runtime::RuntimeValue;

const QNAN_CANONICAL: u64 = 0x7FF8_0000_0000_0000;
const TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const PAYLOAD_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

const TAG_SPECIAL: u64 = 0x7FF9_0000_0000_0000;
const TAG_INT: u64 = 0x7FFA_0000_0000_0000;
const TAG_FN: u64 = 0x7FFB_0000_0000_0000;
const TAG_OBJ: u64 = 0x7FFC_0000_0000_0000;

const MIN_INLINE_INT: i64 = -(1i64 << 47);
const MAX_INLINE_INT: i64 = (1i64 << 47) - 1;

/// 64-bit NaN-boxed VM value (`Copy`, zero `Drop` overhead).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[repr(transparent)]
pub struct VMValue(pub u64);

impl VMValue {
    pub const NULL: Self = Self(TAG_SPECIAL | 1);
    pub const FALSE: Self = Self(TAG_SPECIAL | 2);
    pub const TRUE: Self = Self(TAG_SPECIAL | 3);

    #[inline(always)]
    pub const fn bool_val(b: bool) -> Self {
        if b {
            Self::TRUE
        } else {
            Self::FALSE
        }
    }

    #[inline(always)]
    pub const fn fn_ref(idx: u32) -> Self {
        Self(TAG_FN | (idx as u64))
    }

    #[inline(always)]
    pub const fn obj_ref(idx: u32) -> Self {
        Self(TAG_OBJ | (idx as u64))
    }

    #[inline(always)]
    pub fn float(f: f64) -> Self {
        if f.is_nan() {
            Self(QNAN_CANONICAL)
        } else {
            Self(f.to_bits())
        }
    }

    #[inline(always)]
    pub fn int(i: i64, heap: &mut VMHeap) -> Self {
        if (MIN_INLINE_INT..=MAX_INLINE_INT).contains(&i) {
            Self(TAG_INT | ((i as u64) & PAYLOAD_MASK))
        } else {
            let idx = heap.alloc(RuntimeValue::Int(i));
            Self::obj_ref(idx)
        }
    }

    #[inline(always)]
    pub fn from_int_inline(i: i64) -> Option<Self> {
        if (MIN_INLINE_INT..=MAX_INLINE_INT).contains(&i) {
            Some(Self(TAG_INT | ((i as u64) & PAYLOAD_MASK)))
        } else {
            None
        }
    }

    #[inline(always)]
    pub const fn is_null(self) -> bool {
        self.0 == Self::NULL.0
    }

    #[inline(always)]
    pub const fn is_bool(self) -> bool {
        self.0 == Self::TRUE.0 || self.0 == Self::FALSE.0
    }

    #[inline(always)]
    pub const fn is_int(self) -> bool {
        (self.0 & TAG_MASK) == TAG_INT
    }

    #[inline(always)]
    pub const fn as_int_inline(self) -> Option<i64> {
        if self.is_int() {
            // Sign-extend 48-bit signed integer
            let raw = (self.0 & PAYLOAD_MASK) as i64;
            Some((raw << 16) >> 16)
        } else {
            None
        }
    }

    #[inline(always)]
    pub const fn is_fn_ref(self) -> bool {
        (self.0 & TAG_MASK) == TAG_FN
    }

    #[inline(always)]
    pub const fn as_fn_ref(self) -> Option<u32> {
        if self.is_fn_ref() {
            Some((self.0 & 0xFFFF_FFFF) as u32)
        } else {
            None
        }
    }

    #[inline(always)]
    pub const fn is_obj(self) -> bool {
        (self.0 & TAG_MASK) == TAG_OBJ
    }

    #[inline(always)]
    pub const fn as_obj(self) -> Option<u32> {
        if self.is_obj() {
            Some((self.0 & 0xFFFF_FFFF) as u32)
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn is_float(self) -> bool {
        let tag = self.0 & TAG_MASK;
        tag != TAG_SPECIAL && tag != TAG_INT && tag != TAG_FN && tag != TAG_OBJ
    }

    #[inline(always)]
    pub fn as_float(self) -> Option<f64> {
        if self.is_float() {
            Some(f64::from_bits(self.0))
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn is_truthy(self, _heap: &VMHeap) -> bool {
        self.0 != Self::FALSE.0 && self.0 != Self::NULL.0
    }

    #[inline]
    pub fn from_literal(lit: &LiteralVal, heap: &mut VMHeap) -> Self {
        match lit {
            LiteralVal::Int(n) => Self::int(*n, heap),
            LiteralVal::Float(f) => Self::float(*f),
            LiteralVal::Bool(b) => Self::bool_val(*b),
            LiteralVal::Str(s) => Self::obj_ref(heap.alloc(RuntimeValue::Str(s.clone()))),
            LiteralVal::None => Self::NULL,
        }
    }

    #[inline]
    pub fn from_runtime(val: &RuntimeValue, heap: &mut VMHeap) -> Self {
        match val {
            RuntimeValue::Null => Self::NULL,
            RuntimeValue::Bool(b) => Self::bool_val(*b),
            RuntimeValue::Int(i) => Self::int(*i, heap),
            RuntimeValue::Float(f) => Self::float(*f),
            other => Self::obj_ref(heap.alloc(other.clone())),
        }
    }

    #[inline]
    pub fn to_runtime(self, heap: &VMHeap, func_names: &[String]) -> RuntimeValue {
        if self.0 == Self::NULL.0 {
            RuntimeValue::Null
        } else if self.0 == Self::TRUE.0 {
            RuntimeValue::Bool(true)
        } else if self.0 == Self::FALSE.0 {
            RuntimeValue::Bool(false)
        } else if let Some(i) = self.as_int_inline() {
            RuntimeValue::Int(i)
        } else if let Some(fn_idx) = self.as_fn_ref() {
            RuntimeValue::Str(
                func_names
                    .get(fn_idx as usize)
                    .cloned()
                    .unwrap_or_default(),
            )
        } else if let Some(idx) = self.as_obj() {
            heap.get(idx).clone()
        } else {
            RuntimeValue::Float(f64::from_bits(self.0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nan_boxing_roundtrip() {
        let mut heap = VMHeap::new();
        assert!(VMValue::NULL.is_null());
        assert_eq!(VMValue::bool_val(true).0, VMValue::TRUE.0);
        assert_eq!(VMValue::bool_val(false).0, VMValue::FALSE.0);

        for n in [0i64, 1, -1, 42, -42, MIN_INLINE_INT, MAX_INLINE_INT] {
            let v = VMValue::int(n, &mut heap);
            assert_eq!(v.as_int_inline(), Some(n));
        }

        // Outside 48-bit inline range falls back to VMHeap
        let big = VMValue::int(i64::MAX, &mut heap);
        assert!(big.is_obj());
        assert_eq!(big.to_runtime(&heap, &[]), RuntimeValue::Int(i64::MAX));

        let f = VMValue::float(3.14159);
        assert_eq!(f.as_float(), Some(3.14159));

        let nan = VMValue::float(f64::NAN);
        assert!(nan.as_float().unwrap().is_nan());
    }
}
