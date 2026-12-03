use crate::chunk::Chunk;
use crate::constant_pool::ConstantPool;
use crate::debug::DebugSymbols;
use crate::function::BytecodeFunction;
use crate::instruction::BytecodeInstruction;
use crate::opcode::Opcode;
use crate::operand::Operand;
use crate::source_map::SourceMap;
use std::collections::HashMap;
use techscript_common::Span;
use techscript_ir::types::InstructionId;

/// Reference placeholder for relative branch offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Label(pub u32);

/// Assembler emitting instructions with lazy label references and auto stack estimation.
pub struct BytecodeBuilder {
    pub name: String,
    pub param_count: u32,
    pub min_arity: u32,
    pub local_count: u32,
    pub instructions: Vec<BytecodeInstruction>,
    pub constants: ConstantPool,
    pub source_map: SourceMap,
    pub debug_symbols: DebugSymbols,

    label_counter: u32,
    labels: HashMap<u32, Option<u32>>,
    label_references: Vec<(usize, u32)>, // Instruction index -> Label ID
}

impl BytecodeBuilder {
    /// Creates a new assembler for a function.
    pub fn new(name: String, param_count: u32) -> Self {
        Self {
            name,
            param_count,
            min_arity: param_count,
            local_count: 0,
            instructions: Vec::new(),
            constants: ConstantPool::new(),
            source_map: SourceMap::new(),
            debug_symbols: DebugSymbols::new(),
            label_counter: 0,
            labels: HashMap::new(),
            label_references: Vec::new(),
        }
    }

    /// Allocates a new local variable slot.
    pub fn allocate_local(&mut self, name: String) -> u32 {
        let idx = self.local_count;
        self.local_count += 1;
        self.debug_symbols.local_names.insert(idx, name);
        idx
    }

    /// Creates a new unresolved label.
    pub fn make_label(&mut self) -> Label {
        let id = self.label_counter;
        self.label_counter += 1;
        self.labels.insert(id, None);
        Label(id)
    }

    /// Binds the label to the current instruction offset point.
    pub fn mark_label(&mut self, label: Label) {
        let offset = self.instructions.len() as u32;
        self.labels.insert(label.0, Some(offset));
    }

    /// Emits a single stack instruction.
    pub fn emit(&mut self, op: Opcode, operands: Vec<Operand>, span: Span, inst_id: InstructionId) {
        let offset = self.instructions.len() as u32;
        self.source_map.add(offset, span);

        let inst = BytecodeInstruction::new(inst_id, op, operands, span);
        self.instructions.push(inst);
    }

    /// Emits a branch instruction targeting a lazy label.
    pub fn emit_jump(&mut self, op: Opcode, label: Label, span: Span, inst_id: InstructionId) {
        let offset = self.instructions.len();
        self.label_references.push((offset, label.0));

        // Placeholder offset operand
        self.emit(op, vec![Operand::JumpOffset(9999)], span, inst_id);
    }

    /// Finalizes compilation, patching label offsets and calculating stack limits.
    pub fn finish(mut self) -> BytecodeFunction {
        // Patch jump offsets
        for &(inst_idx, label_id) in &self.label_references {
            if let Some(Some(target_offset)) = self.labels.get(&label_id) {
                let jump_offset = (*target_offset as i32) - (inst_idx as i32);
                if let Some(ref mut inst) = self.instructions.get_mut(inst_idx) {
                    inst.operands = vec![Operand::JumpOffset(jump_offset)];
                }
            }
        }

        // P1 peephole superinstruction fusion (jump-target safe)
        self.peephole_optimize();

        // Calculate max stack size via static traversal
        let mut max_stack_size = 0;
        let mut curr_stack = 0i32;

        for inst in &self.instructions {
            let effect = inst.op.stack_effect();
            curr_stack += effect;
            if curr_stack < 0 {
                // Stack underflows are normalized
                curr_stack = 0;
            }
            if curr_stack > max_stack_size {
                max_stack_size = curr_stack;
            }
        }

        let mut chunk = Chunk::new();
        chunk.instructions = std::mem::take(&mut self.instructions);
        chunk.constants = std::mem::take(&mut self.constants);

        BytecodeFunction {
            name: self.name,
            param_count: self.param_count,
            min_arity: self.min_arity,
            local_count: self.local_count,
            max_stack_size: max_stack_size as u32,
            chunk,
            source_map: self.source_map,
            debug_symbols: self.debug_symbols,
        }
    }

    fn peephole_optimize(&mut self) {
        let n = self.instructions.len();
        if n < 2 {
            return;
        }
        let mut jump_targets = std::collections::HashSet::new();
        for (idx, inst) in self.instructions.iter().enumerate() {
            if let Some(Operand::JumpOffset(off)) = inst.operands.first() {
                let target = (idx as i32) + off;
                if target >= 0 && (target as usize) <= n {
                    jump_targets.insert(target as usize);
                }
            }
        }

        let mut new_insts = Vec::with_capacity(n);
        let mut old_to_new = vec![0usize; n + 1];
        let mut i = 0usize;
        while i < n {
            old_to_new[i] = new_insts.len();
            // Pattern 1: LoadLocal(l), LoadConst(1), Add, StoreLocal(l) -> IncLocalInt(l)
            if i + 3 < n
                && !jump_targets.contains(&(i + 1))
                && !jump_targets.contains(&(i + 2))
                && !jump_targets.contains(&(i + 3))
                && self.instructions[i].op == Opcode::LoadLocal
                && self.instructions[i + 1].op == Opcode::LoadConst
                && self.instructions[i + 2].op == Opcode::Add
                && self.instructions[i + 3].op == Opcode::StoreLocal
            {
                if let (
                    Some(Operand::LocalIndex(l1)),
                    Some(Operand::ConstantIndex(c_idx)),
                    Some(Operand::LocalIndex(l2)),
                ) = (
                    self.instructions[i].operands.first(),
                    self.instructions[i + 1].operands.first(),
                    self.instructions[i + 3].operands.first(),
                ) {
                    if l1 == l2
                        && matches!(
                            self.constants.get(*c_idx),
                            Some(techscript_ast::LiteralVal::Int(1))
                        )
                    {
                        new_insts.push(BytecodeInstruction::new(
                            self.instructions[i].id,
                            Opcode::IncLocalInt,
                            vec![Operand::LocalIndex(*l1)],
                            self.instructions[i].span,
                        ));
                        old_to_new[i + 1] = old_to_new[i];
                        old_to_new[i + 2] = old_to_new[i];
                        old_to_new[i + 3] = old_to_new[i];
                        i += 4;
                        continue;
                    }
                }
            }

            // Pattern 2: Less, JumpIfFalse(off) -> LessJumpIfFalse(off)
            if i + 1 < n
                && !jump_targets.contains(&(i + 1))
                && self.instructions[i].op == Opcode::Less
                && self.instructions[i + 1].op == Opcode::JumpIfFalse
            {
                if let Some(Operand::JumpOffset(off)) = self.instructions[i + 1].operands.first() {
                    let abs_target = ((i + 1) as i32 + off) as usize;
                    new_insts.push(BytecodeInstruction::new(
                        self.instructions[i].id,
                        Opcode::LessJumpIfFalse,
                        vec![Operand::JumpOffset(abs_target as i32)], // patched below
                        self.instructions[i].span,
                    ));
                    // Tag with old jump origin in old_to_new? Easier: store original abs_target and remap!
                    old_to_new[i + 1] = old_to_new[i];
                    i += 2;
                    continue;
                }
            }

            // Pattern 3: LoadLocal(l), Add -> LoadLocalAdd(l)
            if i + 1 < n
                && !jump_targets.contains(&(i + 1))
                && self.instructions[i].op == Opcode::LoadLocal
                && self.instructions[i + 1].op == Opcode::Add
            {
                if let Some(Operand::LocalIndex(l)) = self.instructions[i].operands.first() {
                    new_insts.push(BytecodeInstruction::new(
                        self.instructions[i].id,
                        Opcode::LoadLocalAdd,
                        vec![Operand::LocalIndex(*l)],
                        self.instructions[i].span,
                    ));
                    old_to_new[i + 1] = old_to_new[i];
                    i += 2;
                    continue;
                }
            }

            // Pattern 4: LoadGlobal(g), LoadConst(1), Add, StoreGlobal(g) -> IncGlobalInt(g)
            if i + 3 < n
                && !jump_targets.contains(&(i + 1))
                && !jump_targets.contains(&(i + 2))
                && !jump_targets.contains(&(i + 3))
                && self.instructions[i].op == Opcode::LoadGlobal
                && self.instructions[i + 1].op == Opcode::LoadConst
                && self.instructions[i + 2].op == Opcode::Add
                && self.instructions[i + 3].op == Opcode::StoreGlobal
            {
                if let (
                    Some(Operand::GlobalIndex(g1)),
                    Some(Operand::ConstantIndex(c_idx)),
                    Some(Operand::GlobalIndex(g2)),
                ) = (
                    self.instructions[i].operands.first(),
                    self.instructions[i + 1].operands.first(),
                    self.instructions[i + 3].operands.first(),
                ) {
                    if g1 == g2
                        && *g1 < 996
                        && matches!(
                            self.constants.get(*c_idx),
                            Some(techscript_ast::LiteralVal::Int(1))
                        )
                    {
                        new_insts.push(BytecodeInstruction::new(
                            self.instructions[i].id,
                            Opcode::IncGlobalInt,
                            vec![Operand::GlobalIndex(*g1)],
                            self.instructions[i].span,
                        ));
                        old_to_new[i + 1] = old_to_new[i];
                        old_to_new[i + 2] = old_to_new[i];
                        old_to_new[i + 3] = old_to_new[i];
                        i += 4;
                        continue;
                    }
                }
            }

            // Pattern 5: LoadGlobal(g), LoadConst(c), Less, JumpIfFalse(off) -> LoadGlobalLessConstJumpIfFalse(g, c, off)
            if i + 3 < n
                && !jump_targets.contains(&(i + 1))
                && !jump_targets.contains(&(i + 2))
                && !jump_targets.contains(&(i + 3))
                && self.instructions[i].op == Opcode::LoadGlobal
                && self.instructions[i + 1].op == Opcode::LoadConst
                && self.instructions[i + 2].op == Opcode::Less
                && self.instructions[i + 3].op == Opcode::JumpIfFalse
            {
                if let (
                    Some(Operand::GlobalIndex(g)),
                    Some(Operand::ConstantIndex(c_idx)),
                    Some(Operand::JumpOffset(off)),
                ) = (
                    self.instructions[i].operands.first(),
                    self.instructions[i + 1].operands.first(),
                    self.instructions[i + 3].operands.first(),
                ) {
                    if *g < 996 {
                        let abs_target = ((i + 3) as i32 + off) as usize;
                        new_insts.push(BytecodeInstruction::new(
                            self.instructions[i].id,
                            Opcode::LoadGlobalLessConstJumpIfFalse,
                            vec![
                                Operand::GlobalIndex(*g),
                                Operand::ConstantIndex(*c_idx),
                                Operand::JumpOffset(abs_target as i32),
                            ],
                            self.instructions[i].span,
                        ));
                        old_to_new[i + 1] = old_to_new[i];
                        old_to_new[i + 2] = old_to_new[i];
                        old_to_new[i + 3] = old_to_new[i];
                        i += 4;
                        continue;
                    }
                }
            }

            // Pattern 5b: LoadGlobal(dst), LoadGlobal(src), Add, StoreGlobal(dst) -> AddGlobalToGlobal(dst, src)
            if i + 3 < n
                && !jump_targets.contains(&(i + 1))
                && !jump_targets.contains(&(i + 2))
                && !jump_targets.contains(&(i + 3))
                && self.instructions[i].op == Opcode::LoadGlobal
                && self.instructions[i + 1].op == Opcode::LoadGlobal
                && self.instructions[i + 2].op == Opcode::Add
                && self.instructions[i + 3].op == Opcode::StoreGlobal
            {
                if let (
                    Some(Operand::GlobalIndex(dst1)),
                    Some(Operand::GlobalIndex(src)),
                    Some(Operand::GlobalIndex(dst2)),
                ) = (
                    self.instructions[i].operands.first(),
                    self.instructions[i + 1].operands.first(),
                    self.instructions[i + 3].operands.first(),
                ) {
                    if dst1 == dst2 && *dst1 < 996 && *src < 996 {
                        new_insts.push(BytecodeInstruction::new(
                            self.instructions[i].id,
                            Opcode::AddGlobalToGlobal,
                            vec![Operand::GlobalIndex(*dst1), Operand::GlobalIndex(*src)],
                            self.instructions[i].span,
                        ));
                        old_to_new[i + 1] = old_to_new[i];
                        old_to_new[i + 2] = old_to_new[i];
                        old_to_new[i + 3] = old_to_new[i];
                        i += 4;
                        continue;
                    }
                }
            }

            // Pattern 6: LoadGlobal(g), Add -> LoadGlobalAdd(g)
            if i + 1 < n
                && !jump_targets.contains(&(i + 1))
                && self.instructions[i].op == Opcode::LoadGlobal
                && self.instructions[i + 1].op == Opcode::Add
            {
                if let Some(Operand::GlobalIndex(g)) = self.instructions[i].operands.first() {
                    if *g < 996 {
                        new_insts.push(BytecodeInstruction::new(
                            self.instructions[i].id,
                            Opcode::LoadGlobalAdd,
                            vec![Operand::GlobalIndex(*g)],
                            self.instructions[i].span,
                        ));
                        old_to_new[i + 1] = old_to_new[i];
                        i += 2;
                        continue;
                    }
                }
            }

            // For normal jump instructions, convert relative offset to absolute target before compaction
            let mut inst = self.instructions[i].clone();
            if let Some(Operand::JumpOffset(off)) = inst.operands.first_mut() {
                let abs_target = (i as i32) + *off;
                *off = abs_target;
            }
            new_insts.push(inst);
            i += 1;
        }
        old_to_new[n] = new_insts.len();

        // Remap all JumpOffset operands from absolute old IP to relative new IP
        for (new_idx, inst) in new_insts.iter_mut().enumerate() {
            for op in &mut inst.operands {
                if let Operand::JumpOffset(abs_old_target) = op {
                    let target_old = (*abs_old_target).clamp(0, n as i32) as usize;
                    let target_new = old_to_new[target_old];
                    *abs_old_target = (target_new as i32) - (new_idx as i32);
                }
            }
        }

        // Remap source_map offsets
        for (off, _) in &mut self.source_map.mappings {
            let old_idx = (*off as usize).min(n);
            *off = old_to_new[old_idx] as u32;
        }

        self.instructions = new_insts;
    }
}
