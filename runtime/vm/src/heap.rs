use crate::value::VMValue;
use techscript_runtime::RuntimeValue;

struct HeapEntry {
    val: RuntimeValue,
    marked: bool,
}

/// Mark-sweep managed heap for non-inline VM objects (`Str`, `List`, `Map`, `Closure`, `Shared`, etc.).
pub struct VMHeap {
    slots: Vec<Option<HeapEntry>>,
    free_list: Vec<u32>,
    live_count: usize,
    gc_threshold: usize,
}

impl Default for VMHeap {
    fn default() -> Self {
        Self::new()
    }
}

impl VMHeap {
    pub fn new() -> Self {
        Self {
            slots: Vec::with_capacity(256),
            free_list: Vec::new(),
            live_count: 0,
            gc_threshold: 16_384,
        }
    }

    #[inline(always)]
    pub fn alloc(&mut self, val: RuntimeValue) -> u32 {
        self.live_count += 1;
        if let Some(idx) = self.free_list.pop() {
            self.slots[idx as usize] = Some(HeapEntry { val, marked: false });
            idx
        } else {
            let idx = self.slots.len() as u32;
            self.slots.push(Some(HeapEntry { val, marked: false }));
            idx
        }
    }

    #[inline(always)]
    pub fn get(&self, idx: u32) -> &RuntimeValue {
        &self.slots[idx as usize]
            .as_ref()
            .expect("dangling VMHeap reference")
            .val
    }

    #[inline(always)]
    pub fn get_mut(&mut self, idx: u32) -> &mut RuntimeValue {
        &mut self.slots[idx as usize]
            .as_mut()
            .expect("dangling VMHeap reference")
            .val
    }

    #[inline(always)]
    pub fn should_gc(&self) -> bool {
        self.live_count >= self.gc_threshold
    }

    pub fn mark_and_sweep(&mut self, stack: &[VMValue], globals: &[VMValue], global_set: &[bool]) {
        for slot in &mut self.slots {
            if let Some(entry) = slot.as_mut() {
                entry.marked = false;
            }
        }
        for v in stack {
            if let Some(idx) = v.as_obj() {
                if let Some(entry) = self.slots.get_mut(idx as usize).and_then(|s| s.as_mut()) {
                    entry.marked = true;
                }
            }
        }
        for (i, v) in globals.iter().enumerate() {
            if global_set.get(i).copied().unwrap_or(false) {
                if let Some(idx) = v.as_obj() {
                    if let Some(entry) = self.slots.get_mut(idx as usize).and_then(|s| s.as_mut()) {
                        entry.marked = true;
                    }
                }
            }
        }
        let mut live = 0usize;
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if let Some(entry) = slot {
                if entry.marked {
                    live += 1;
                } else {
                    *slot = None;
                    self.free_list.push(idx as u32);
                }
            }
        }
        self.live_count = live;
        if self.live_count * 2 >= self.gc_threshold {
            self.gc_threshold = (self.gc_threshold * 2).max(16_384);
        }
    }
}
