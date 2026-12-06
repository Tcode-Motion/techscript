//! Cranelift lowering of the TechScript IR.
//!
//! Every IR value (locals and SSA temps) becomes a Cranelift `Variable`
//! holding a NaN-boxed word (the VM's `VMValue` bit layout). Hot integer and
//! float operations are inlined; everything else calls the runtime helpers
//! in `runtime_fns.rs`, which mirror the VM executor exactly.

use std::collections::HashMap;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, Block, FuncRef, InstBuilder, MemFlagsData, Signature, StackSlotData,
    StackSlotKind, TrapCode, Value as ClifValue,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::JITModule;
use cranelift_module::{FuncId, Linkage, Module};

use techscript_ast::LiteralVal;
use techscript_ir::instruction::{Op, TerminatorKind};
use techscript_ir::{Function, Module as IrModule, Value};
use techscript_syntax::TokenKind;
use techscript_vm::value::VMValue;

use crate::context::{ModulePlan, NativeContext};
use crate::runtime_fns::{CMP_EQ, CMP_GE, CMP_GT, CMP_IN, CMP_LE, CMP_LT, CMP_NE, CMP_STRICT_EQ};
use crate::NativeError;

// NaN-box layout (identical to techscript_vm::value::VMValue).
const TAG_MASK: i64 = 0xFFFF_0000_0000_0000u64 as i64;
const PAYLOAD_MASK: i64 = 0x0000_FFFF_FFFF_FFFFu64 as i64;
const TAG_SPECIAL: i64 = 0x7FF9_0000_0000_0000u64 as i64;
const TAG_INT: i64 = 0x7FFA_0000_0000_0000u64 as i64;
const TAG_FN: i64 = 0x7FFB_0000_0000_0000u64 as i64;
const TAG_OBJ: i64 = 0x7FFC_0000_0000_0000u64 as i64;
const QNAN: i64 = 0x7FF8_0000_0000_0000u64 as i64;
const MIN_INLINE: i64 = -(1i64 << 47);
const MAX_INLINE: i64 = (1i64 << 47) - 1;

const OFF_GLOBALS: i32 = 0;
const OFF_CONSTS: i32 = 8;
const OFF_DEPTH: i32 = 16;
const MAX_DEPTH: i64 = 1000;

/// FuncIds of the runtime helpers.
pub struct HelperIds {
    pub add: FuncId,
    pub sub: FuncId,
    pub mul: FuncId,
    pub div: FuncId,
    pub modulo: FuncId,
    pub intdiv: FuncId,
    pub pow: FuncId,
    pub neg: FuncId,
    pub cmp: FuncId,
    pub index_load: FuncId,
    pub index_store: FuncId,
    pub field_load: FuncId,
    pub field_store: FuncId,
    pub make_list: FuncId,
    pub make_map: FuncId,
    pub call: FuncId,
    pub from_i64: FuncId,
    pub fail_depth: FuncId,
}

impl HelperIds {
    fn get(&self, helper: Helper) -> FuncId {
        match helper {
            Helper::Add => self.add,
            Helper::Sub => self.sub,
            Helper::Mul => self.mul,
            Helper::Div => self.div,
            Helper::Mod => self.modulo,
            Helper::IntDiv => self.intdiv,
            Helper::Pow => self.pow,
            Helper::Neg => self.neg,
            Helper::Cmp => self.cmp,
            Helper::IndexLoad => self.index_load,
            Helper::IndexStore => self.index_store,
            Helper::FieldLoad => self.field_load,
            Helper::FieldStore => self.field_store,
            Helper::MakeList => self.make_list,
            Helper::MakeMap => self.make_map,
            Helper::Call => self.call,
            Helper::FromI64 => self.from_i64,
            Helper::FailDepth => self.fail_depth,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Helper {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    IntDiv,
    Pow,
    Neg,
    Cmp,
    IndexLoad,
    IndexStore,
    FieldLoad,
    FieldStore,
    MakeList,
    MakeMap,
    Call,
    FromI64,
    FailDepth,
}

const ALL_HELPERS: &[Helper] = &[
    Helper::Add,
    Helper::Sub,
    Helper::Mul,
    Helper::Div,
    Helper::Mod,
    Helper::IntDiv,
    Helper::Pow,
    Helper::Neg,
    Helper::Cmp,
    Helper::IndexLoad,
    Helper::IndexStore,
    Helper::FieldLoad,
    Helper::FieldStore,
    Helper::MakeList,
    Helper::MakeMap,
    Helper::Call,
    Helper::FromI64,
    Helper::FailDepth,
];

fn sig_i64s(module: &mut JITModule, params: usize) -> Signature {
    let mut sig = module.make_signature();
    for _ in 0..params {
        sig.params.push(AbiParam::new(types::I64));
    }
    sig.returns.push(AbiParam::new(types::I64));
    sig
}

/// Declares all runtime helpers as imported functions.
pub fn declare_helpers(module: &mut JITModule) -> Result<HelperIds, NativeError> {
    let binop = sig_i64s(module, 3);
    let unop = sig_i64s(module, 2);
    let quad = sig_i64s(module, 4);
    let one = sig_i64s(module, 1);
    let mut decl = |name: &str, sig: &Signature| -> Result<FuncId, NativeError> {
        module
            .declare_function(name, Linkage::Import, sig)
            .map_err(|e| NativeError::Compile(format!("declare {}: {}", name, e)))
    };
    Ok(HelperIds {
        add: decl("tsn_add", &binop)?,
        sub: decl("tsn_sub", &binop)?,
        mul: decl("tsn_mul", &binop)?,
        div: decl("tsn_div", &binop)?,
        modulo: decl("tsn_mod", &binop)?,
        intdiv: decl("tsn_intdiv", &binop)?,
        pow: decl("tsn_pow", &binop)?,
        neg: decl("tsn_neg", &unop)?,
        cmp: decl("tsn_cmp", &quad)?,
        index_load: decl("tsn_index_load", &binop)?,
        index_store: decl("tsn_index_store", &quad)?,
        field_load: decl("tsn_field_load", &binop)?,
        field_store: decl("tsn_field_store", &quad)?,
        make_list: decl("tsn_make_list", &binop)?,
        make_map: decl("tsn_make_map", &binop)?,
        call: decl("tsn_call", &quad)?,
        from_i64: decl("tsn_from_i64", &unop)?,
        fail_depth: decl("tsn_fail_depth", &one)?,
    })
}

/// The shared user-function signature: (ctx, arg0..arg7) -> word.
pub fn user_signature(module: &mut JITModule) -> Signature {
    sig_i64s(module, 1 + crate::MAX_NATIVE_PARAMS)
}

/// Compiles every function of the module and records entry points in `ctx`.
pub fn compile_module(
    module: &mut JITModule,
    ir: &IrModule,
    plan: &ModulePlan,
    helpers: &HelperIds,
    ctx: &mut NativeContext,
) -> Result<(), NativeError> {
    let sig = user_signature(module);
    let mut fn_ids: Vec<FuncId> = Vec::with_capacity(ir.functions.len());
    for i in 0..ir.functions.len() {
        let id = module
            .declare_function(&format!("ts_fn_{}", i), Linkage::Export, &sig)
            .map_err(|e| NativeError::Compile(format!("declare fn {}: {}", i, e)))?;
        fn_ids.push(id);
    }

    let frontend_config = module.isa().frontend_config();
    let mut builder_ctx = FunctionBuilderContext::new();
    for (i, func) in ir.functions.iter().enumerate() {
        let mut clif_ctx = module.make_context();
        clif_ctx.func.signature = sig.clone();
        // Pre-declare all callable FuncRefs inside this function.
        let user_refs: Vec<FuncRef> = fn_ids
            .iter()
            .map(|id| module.declare_func_in_func(*id, &mut clif_ctx.func))
            .collect();
        let mut helper_refs: HashMap<Helper, FuncRef> = HashMap::new();
        for h in ALL_HELPERS {
            let id = helpers.get(*h);
            helper_refs.insert(*h, module.declare_func_in_func(id, &mut clif_ctx.func));
        }
        {
            let mut builder = FunctionBuilder::new(&mut clif_ctx.func, &mut builder_ctx);
            let mut gen = FnGen::new(ir, plan, ctx, &user_refs, &helper_refs, func);
            gen.generate(&mut builder);
            builder.finalize(frontend_config);
        }
        module
            .define_function(fn_ids[i], &mut clif_ctx)
            .map_err(|e| NativeError::Compile(format!("define fn {}: {:?}", func.name, e)))?;
        module.clear_context(&mut clif_ctx);
    }
    module
        .finalize_definitions()
        .map_err(|e| NativeError::Compile(format!("finalize: {:?}", e)))?;
    for (i, id) in fn_ids.iter().enumerate() {
        ctx.fn_ptrs[i] = module.get_finalized_function(*id) as usize;
    }
    Ok(())
}

struct FnGen<'a> {
    plan: &'a ModulePlan,
    ctx: &'a NativeContext,
    user_refs: &'a [FuncRef],
    helper_refs: &'a HashMap<Helper, FuncRef>,
    func: &'a Function,
    ctx_var: Option<Variable>,
    local_vars: HashMap<u32, Variable>,
    temp_vars: HashMap<u32, Variable>,
    blocks: HashMap<u32, Block>,
    /// (pred block, target block) -> [(phi result temp, operand)]
    phi_map: HashMap<(u32, u32), Vec<(u32, Value)>>,
    /// temp id -> function index for temps defined by Load(Global(fn)).
    direct_callee: HashMap<u32, u32>,
    args_slot: Option<cranelift_codegen::ir::StackSlot>,
}

impl<'a> FnGen<'a> {
    fn new(
        ir: &'a IrModule,
        plan: &'a ModulePlan,
        ctx: &'a NativeContext,
        user_refs: &'a [FuncRef],
        helper_refs: &'a HashMap<Helper, FuncRef>,
        func: &'a Function,
    ) -> Self {
        let _ = ir;
        let mut phi_map: HashMap<(u32, u32), Vec<(u32, Value)>> = HashMap::new();
        let mut direct_callee: HashMap<u32, u32> = HashMap::new();
        for block in &func.blocks {
            for inst in &block.instructions {
                if let Op::Phi(entries) = &inst.op {
                    if let Some(result) = inst.result {
                        for (pred, operand) in entries {
                            phi_map
                                .entry((pred.0, block.id.0))
                                .or_default()
                                .push((result.0, operand.clone()));
                        }
                    }
                }
                if let (Some(result), Op::Load(Value::Global(gid))) = (inst.result, &inst.op) {
                    if let Some(&fn_idx) = ctx.direct_globals.get(&gid.0) {
                        direct_callee.insert(result.0, fn_idx);
                    }
                }
            }
        }
        Self {
            plan,
            ctx,
            user_refs,
            helper_refs,
            func,
            ctx_var: None,
            local_vars: HashMap::new(),
            temp_vars: HashMap::new(),
            blocks: HashMap::new(),
            phi_map,
            direct_callee,
            args_slot: None,
        }
    }

    fn fresh_var(&mut self, builder: &mut FunctionBuilder) -> Variable {
        builder.declare_var(types::I64)
    }

    fn local_var(&mut self, builder: &mut FunctionBuilder, id: u32) -> Variable {
        if let Some(v) = self.local_vars.get(&id) {
            return *v;
        }
        let v = self.fresh_var(builder);
        self.local_vars.insert(id, v);
        v
    }

    fn temp_var(&mut self, builder: &mut FunctionBuilder, id: u32) -> Variable {
        if let Some(v) = self.temp_vars.get(&id) {
            return *v;
        }
        let v = self.fresh_var(builder);
        self.temp_vars.insert(id, v);
        v
    }

    fn ctx_value(&mut self, builder: &mut FunctionBuilder) -> ClifValue {
        let var = self.ctx_var.expect("ctx var initialized");
        builder.use_var(var)
    }

    fn generate(&mut self, builder: &mut FunctionBuilder) {
        // The trampoline block is created first: Cranelift treats the
        // first block in layout order as the function entry block.
        let entry = builder.create_block();
        builder.append_block_params_for_function_params(entry);
        for block in &self.func.blocks {
            let b = builder.create_block();
            self.blocks.insert(block.id.0, b);
        }
        let first = self.func.blocks.first().map(|b| b.id.0);
        builder.switch_to_block(entry);
        let params: Vec<ClifValue> = builder.block_params(entry).to_vec();
        let ctxv = params[0];
        let ctx_var = self.fresh_var(builder);
        self.ctx_var = Some(ctx_var);
        builder.def_var(ctx_var, ctxv);

        // Initialize all locals and temps to NULL (the VM pads frames with NULL).
        let null = builder.ins().iconst(types::I64, VMValue::NULL.0 as i64);
        let mut local_ids: Vec<u32> = self.func.local_types.keys().map(|l| l.0).collect();
        for (lid, _, _) in &self.func.params {
            local_ids.push(lid.0);
        }
        local_ids.sort_unstable();
        local_ids.dedup();
        for id in &local_ids {
            let v = self.local_var(builder, *id);
            builder.def_var(v, null);
        }
        let mut temp_ids: Vec<u32> = Vec::new();
        for block in &self.func.blocks {
            for inst in &block.instructions {
                if let Some(r) = inst.result {
                    temp_ids.push(r.0);
                }
                if let Op::Move { target, .. } = &inst.op {
                    temp_ids.push(target.0);
                }
            }
        }
        temp_ids.sort_unstable();
        temp_ids.dedup();
        for id in &temp_ids {
            let v = self.temp_var(builder, *id);
            builder.def_var(v, null);
        }
        // Bind parameters into their locals.
        for (i, (lid, _, _)) in self.func.params.iter().enumerate() {
            let v = self.local_var(builder, lid.0);
            builder.def_var(v, params[1 + i]);
        }

        // Depth prologue: fail at the VM's 1000-frame limit.
        let fail_block = builder.create_block();
        let body_block = builder.create_block();
        let depth = builder
            .ins()
            .load(types::I64, MemFlagsData::new(), ctxv, OFF_DEPTH);
        let over = builder
            .ins()
            .icmp_imm(IntCC::SignedGreaterThanOrEqual, depth, MAX_DEPTH);
        builder.ins().brif(over, fail_block, &[], body_block, &[]);
        builder.switch_to_block(fail_block);
        builder.seal_block(fail_block);
        self.call_helper(builder, Helper::FailDepth, &[ctxv]);
        builder.ins().trap(TrapCode::unwrap_user(1));
        builder.switch_to_block(body_block);
        let depth2 = builder
            .ins()
            .load(types::I64, MemFlagsData::new(), ctxv, OFF_DEPTH);
        let depth_inc = builder.ins().iadd_imm(depth2, 1);
        builder.ins().store(MemFlagsData::new(), depth_inc, ctxv, OFF_DEPTH);
        if let Some(first_id) = first {
            let target = self.blocks[&first_id];
            builder.ins().jump(target, &[]);
        } else {
            builder.ins().return_(&[null]);
        }

        // Function bodies.
        for block in &self.func.blocks {
            let cb = self.blocks[&block.id.0];
            builder.switch_to_block(cb);
            for inst in &block.instructions {
                self.gen_inst(builder, inst);
            }
            self.gen_term(builder, block);
        }
        builder.seal_all_blocks();
    }

    // -- value materialisation ------------------------------------------------

    fn value(&mut self, builder: &mut FunctionBuilder, v: &Value) -> ClifValue {
        match v {
            Value::Temp(id) => {
                let var = self.temp_var(builder, id.0);
                builder.use_var(var)
            }
            Value::Local(id) => {
                let var = self.local_var(builder, id.0);
                builder.use_var(var)
            }
            Value::Global(gid) => {
                let ctxv = self.ctx_value(builder);
                let base = builder
                    .ins()
                    .load(types::I64, MemFlagsData::new(), ctxv, OFF_GLOBALS);
                let addr = builder.ins().iadd_imm(base, (gid.0 as i64) * 8);
                builder.ins().load(types::I64, MemFlagsData::new(), addr, 0)
            }
            Value::Const(lit) => self.constant(builder, lit),
            Value::Null => builder.ins().iconst(types::I64, VMValue::NULL.0 as i64),
            Value::DslBlock { .. } => builder.ins().iconst(types::I64, VMValue::NULL.0 as i64),
        }
    }

    fn constant(&mut self, builder: &mut FunctionBuilder, lit: &LiteralVal) -> ClifValue {
        match lit {
            LiteralVal::Int(i) => {
                if let Some(w) = VMValue::from_int_inline(*i) {
                    builder.ins().iconst(types::I64, w.0 as i64)
                } else {
                    self.const_from_table(builder, lit)
                }
            }
            LiteralVal::Float(f) => builder.ins().iconst(types::I64, VMValue::float(*f).0 as i64),
            LiteralVal::Bool(b) => {
                builder.ins().iconst(types::I64, VMValue::bool_val(*b).0 as i64)
            }
            LiteralVal::None => builder.ins().iconst(types::I64, VMValue::NULL.0 as i64),
            LiteralVal::Str(_) => self.const_from_table(builder, lit),
        }
    }

    fn const_from_table(&mut self, builder: &mut FunctionBuilder, lit: &LiteralVal) -> ClifValue {
        let key = format!("{:?}", lit);
        let idx = *self.plan.const_index.get(&key).expect("planned constant");
        let ctxv = self.ctx_value(builder);
        let base = builder
            .ins()
            .load(types::I64, MemFlagsData::new(), ctxv, OFF_CONSTS);
        let addr = builder.ins().iadd_imm(base, (idx as i64) * 8);
        builder.ins().load(types::I64, MemFlagsData::new(), addr, 0)
    }

    // -- helpers ---------------------------------------------------------------

    fn call_helper(
        &mut self,
        builder: &mut FunctionBuilder,
        helper: Helper,
        args: &[ClifValue],
    ) -> ClifValue {
        let fref = self.helper_refs[&helper];
        let call = builder.ins().call(fref, args);
        builder.inst_results(call)[0]
    }

    fn def_result(
        &mut self,
        builder: &mut FunctionBuilder,
        result: Option<techscript_ir::types::ValueId>,
        val: ClifValue,
    ) {
        if let Some(r) = result {
            let var = self.temp_var(builder, r.0);
            builder.def_var(var, val);
        }
    }

    // -- shared predicates ------------------------------------------------------

    fn is_int(&self, builder: &mut FunctionBuilder, w: ClifValue) -> ClifValue {
        let masked = builder.ins().band_imm(w, TAG_MASK);
        builder.ins().icmp_imm(IntCC::Equal, masked, TAG_INT)
    }

    fn is_float(&self, builder: &mut FunctionBuilder, w: ClifValue) -> ClifValue {
        let tag = builder.ins().band_imm(w, TAG_MASK);
        let a = builder.ins().icmp_imm(IntCC::NotEqual, tag, TAG_SPECIAL);
        let b = builder.ins().icmp_imm(IntCC::NotEqual, tag, TAG_INT);
        let c = builder.ins().icmp_imm(IntCC::NotEqual, tag, TAG_FN);
        let d = builder.ins().icmp_imm(IntCC::NotEqual, tag, TAG_OBJ);
        let ab = builder.ins().band(a, b);
        let cd = builder.ins().band(c, d);
        builder.ins().band(ab, cd)
    }

    fn extract_int(&self, builder: &mut FunctionBuilder, w: ClifValue) -> ClifValue {
        let shifted = builder.ins().ishl_imm(w, 16);
        builder.ins().sshr_imm(shifted, 16)
    }

    fn int_in_range(&self, builder: &mut FunctionBuilder, raw: ClifValue) -> ClifValue {
        let ge = builder
            .ins()
            .icmp_imm(IntCC::SignedGreaterThanOrEqual, raw, MIN_INLINE);
        let le = builder
            .ins()
            .icmp_imm(IntCC::SignedLessThanOrEqual, raw, MAX_INLINE);
        builder.ins().band(ge, le)
    }

    fn make_int_word(&self, builder: &mut FunctionBuilder, raw: ClifValue) -> ClifValue {
        let payload = builder.ins().band_imm(raw, PAYLOAD_MASK);
        builder.ins().bor_imm(payload, TAG_INT)
    }

    fn float_word(&self, builder: &mut FunctionBuilder, fr: ClifValue) -> ClifValue {
        let bits = builder.ins().bitcast(types::I64, MemFlagsData::new(), fr);
        let is_nan = builder.ins().fcmp(FloatCC::Unordered, fr, fr);
        let qnan = builder.ins().iconst(types::I64, QNAN);
        builder.ins().select(is_nan, qnan, bits)
    }

    fn truthy(&self, builder: &mut FunctionBuilder, w: ClifValue) -> ClifValue {
        let not_false = builder
            .ins()
            .icmp_imm(IntCC::NotEqual, w, VMValue::FALSE.0 as i64);
        let not_null = builder
            .ins()
            .icmp_imm(IntCC::NotEqual, w, VMValue::NULL.0 as i64);
        builder.ins().band(not_false, not_null)
    }

    fn bool_word(&self, builder: &mut FunctionBuilder, cond: ClifValue) -> ClifValue {
        let t = builder.ins().iconst(types::I64, VMValue::TRUE.0 as i64);
        let f = builder.ins().iconst(types::I64, VMValue::FALSE.0 as i64);
        builder.ins().select(cond, t, f)
    }

    // -- instructions -------------------------------------------------------------

    fn gen_inst(
        &mut self,
        builder: &mut FunctionBuilder,
        inst: &techscript_ir::instruction::Instruction,
    ) {
        match &inst.op {
            Op::Constant(lit) => {
                let v = self.constant(builder, lit);
                self.def_result(builder, inst.result, v);
            }
            Op::Load(v) => {
                let val = self.value(builder, v);
                self.def_result(builder, inst.result, val);
            }
            Op::Store { target, value } => {
                let val = self.value(builder, value);
                self.store(builder, target, val);
            }
            Op::Move { target, value } => {
                let val = self.value(builder, value);
                let var = self.temp_var(builder, target.0);
                builder.def_var(var, val);
            }
            Op::Allocate(_) => {
                let null = builder.ins().iconst(types::I64, VMValue::NULL.0 as i64);
                self.def_result(builder, inst.result, null);
            }
            Op::NoOp | Op::Phi(_) => {}
            Op::BinaryOp { op, left, right } => {
                self.gen_binary(builder, *op, left, right, inst.result);
            }
            Op::UnaryOp { op, right } => {
                self.gen_unary(builder, *op, right, inst.result);
            }
            Op::Compare { op, left, right } => {
                self.gen_compare(builder, *op, left, right, inst.result);
            }
            Op::Call { callee, args } => {
                self.gen_call(builder, callee, args, inst.result);
            }
            Op::IndexLoad { base, index } => {
                let ctxv = self.ctx_value(builder);
                let b = self.value(builder, base);
                let i = self.value(builder, index);
                let v = self.call_helper(builder, Helper::IndexLoad, &[ctxv, b, i]);
                self.def_result(builder, inst.result, v);
            }
            Op::IndexStore { base, index, value } => {
                let ctxv = self.ctx_value(builder);
                let b = self.value(builder, base);
                let i = self.value(builder, index);
                let v = self.value(builder, value);
                self.call_helper(builder, Helper::IndexStore, &[ctxv, b, i, v]);
            }
            Op::FieldLoad { base, field } => {
                let ctxv = self.ctx_value(builder);
                let b = self.value(builder, base);
                let fidx = *self.plan.field_index.get(field).expect("planned field");
                let fi = builder.ins().iconst(types::I64, fidx as i64);
                let v = self.call_helper(builder, Helper::FieldLoad, &[ctxv, b, fi]);
                self.def_result(builder, inst.result, v);
            }
            Op::FieldStore { base, field, value } => {
                let ctxv = self.ctx_value(builder);
                let b = self.value(builder, base);
                let fidx = *self.plan.field_index.get(field).expect("planned field");
                let fi = builder.ins().iconst(types::I64, fidx as i64);
                let v = self.value(builder, value);
                self.call_helper(builder, Helper::FieldStore, &[ctxv, b, fi, v]);
            }
            Op::MakeList(elems) => {
                let ctxv = self.ctx_value(builder);
                let vals: Vec<_> = elems.iter().map(|e| self.value(builder, e)).collect();
                let addr = self.spill_words(builder, &vals);
                let n = builder.ins().iconst(types::I64, vals.len() as i64);
                let v = self.call_helper(builder, Helper::MakeList, &[ctxv, addr, n]);
                self.def_result(builder, inst.result, v);
            }
            Op::MakeMap(entries) => {
                let ctxv = self.ctx_value(builder);
                let mut vals = Vec::with_capacity(entries.len() * 2);
                for (k, v) in entries {
                    vals.push(self.value(builder, k));
                    vals.push(self.value(builder, v));
                }
                let addr = self.spill_words(builder, &vals);
                let n = builder.ins().iconst(types::I64, entries.len() as i64);
                let v = self.call_helper(builder, Helper::MakeMap, &[ctxv, addr, n]);
                self.def_result(builder, inst.result, v);
            }
            _ => {
                // Analysis rejects every other op before codegen; trap defensively.
                builder.ins().trap(TrapCode::unwrap_user(2));
            }
        }
    }

    fn store(&mut self, builder: &mut FunctionBuilder, target: &Value, val: ClifValue) {
        match target {
            Value::Local(id) => {
                let var = self.local_var(builder, id.0);
                builder.def_var(var, val);
            }
            Value::Temp(id) => {
                let var = self.temp_var(builder, id.0);
                builder.def_var(var, val);
            }
            Value::Global(gid) => {
                let ctxv = self.ctx_value(builder);
                let base = builder
                    .ins()
                    .load(types::I64, MemFlagsData::new(), ctxv, OFF_GLOBALS);
                let addr = builder.ins().iadd_imm(base, (gid.0 as i64) * 8);
                builder.ins().store(MemFlagsData::new(), val, addr, 0);
            }
            _ => {}
        }
    }

    fn spill_words(&mut self, builder: &mut FunctionBuilder, vals: &[ClifValue]) -> ClifValue {
        let size = ((vals.len().max(1) * 8) as u32).max(8);
        let slot = builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            size,
            3,
        ));
        let base = builder.ins().stack_addr(types::I64, slot, 0);
        for (i, v) in vals.iter().enumerate() {
            builder.ins().store(MemFlagsData::new(), *v, base, (i as i32) * 8);
        }
        base
    }

    fn args_array(&mut self, builder: &mut FunctionBuilder, vals: &[ClifValue]) -> ClifValue {
        if self.args_slot.is_none() {
            let slot = builder.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                (crate::MAX_NATIVE_PARAMS * 8) as u32,
                3,
            ));
            self.args_slot = Some(slot);
        }
        let slot = self.args_slot.unwrap();
        let base = builder.ins().stack_addr(types::I64, slot, 0);
        for (i, v) in vals.iter().enumerate() {
            builder.ins().store(MemFlagsData::new(), *v, base, (i as i32) * 8);
        }
        base
    }

    // -- binary / unary / compare -------------------------------------------------

    fn gen_binary(
        &mut self,
        builder: &mut FunctionBuilder,
        op: TokenKind,
        left: &Value,
        right: &Value,
        result: Option<techscript_ir::types::ValueId>,
    ) {
        match op {
            TokenKind::Plus | TokenKind::Minus | TokenKind::Star => {
                let helper = match op {
                    TokenKind::Plus => Helper::Add,
                    TokenKind::Minus => Helper::Sub,
                    _ => Helper::Mul,
                };
                let l = self.value(builder, left);
                let r = self.value(builder, right);
                let v = self.arith_fast(builder, op, helper, l, r);
                self.def_result(builder, result, v);
            }
            TokenKind::Percent | TokenKind::DoubleSlash => {
                let helper = if op == TokenKind::Percent {
                    Helper::Mod
                } else {
                    Helper::IntDiv
                };
                let l = self.value(builder, left);
                let r = self.value(builder, right);
                let v = self.int_divmod_fast(builder, op, helper, l, r);
                self.def_result(builder, result, v);
            }
            TokenKind::Slash | TokenKind::DoubleStar => {
                let helper = if op == TokenKind::Slash {
                    Helper::Div
                } else {
                    Helper::Pow
                };
                let ctxv = self.ctx_value(builder);
                let l = self.value(builder, left);
                let r = self.value(builder, right);
                let v = self.call_helper(builder, helper, &[ctxv, l, r]);
                self.def_result(builder, result, v);
            }
            TokenKind::And | TokenKind::Or => {
                let l = self.value(builder, left);
                let r = self.value(builder, right);
                let lt = self.truthy(builder, l);
                let rt = self.truthy(builder, r);
                let both = if op == TokenKind::And {
                    builder.ins().band(lt, rt)
                } else {
                    builder.ins().bor(lt, rt)
                };
                let v = self.bool_word(builder, both);
                self.def_result(builder, result, v);
            }
            _ => {
                // Bytecode lowering maps unknown binary ops to Add.
                let ctxv = self.ctx_value(builder);
                let l = self.value(builder, left);
                let r = self.value(builder, right);
                let v = self.call_helper(builder, Helper::Add, &[ctxv, l, r]);
                self.def_result(builder, result, v);
            }
        }
    }

    /// Inlined int/float fast paths for + - *, with helper fallback.
    fn arith_fast(
        &mut self,
        builder: &mut FunctionBuilder,
        op: TokenKind,
        helper: Helper,
        l: ClifValue,
        r: ClifValue,
    ) -> ClifValue {
        let ctxv = self.ctx_value(builder);
        let result_var = self.fresh_var(builder);
        let null = builder.ins().iconst(types::I64, VMValue::NULL.0 as i64);
        builder.def_var(result_var, null);
        let merge = builder.create_block();
        let slow = builder.create_block();
        let int_blk = builder.create_block();
        let float_check = builder.create_block();
        let float_blk = builder.create_block();

        let li = self.is_int(builder, l);
        let ri = self.is_int(builder, r);
        let both_int = builder.ins().band(li, ri);
        builder.ins().brif(both_int, int_blk, &[], float_check, &[]);

        // Integer path.
        builder.switch_to_block(int_blk);
        let av = self.extract_int(builder, l);
        let bv = self.extract_int(builder, r);
        let (raw, ok) = match op {
            TokenKind::Plus => {
                let raw = builder.ins().iadd(av, bv);
                let ok = self.int_in_range(builder, raw);
                (raw, ok)
            }
            TokenKind::Minus => {
                let raw = builder.ins().isub(av, bv);
                let ok = self.int_in_range(builder, raw);
                (raw, ok)
            }
            _ => {
                // Star: guard imul overflow via divide-back check.
                let raw = builder.ins().imul(av, bv);
                let in_range = self.int_in_range(builder, raw);
                let bv_zero = builder.ins().icmp_imm(IntCC::Equal, bv, 0);
                let one = builder.ins().iconst(types::I64, 1);
                let safe_bv = builder.ins().select(bv_zero, one, bv);
                let quot = builder.ins().sdiv(raw, safe_bv);
                let exact = builder.ins().icmp(IntCC::Equal, quot, av);
                let ok1 = builder.ins().band(exact, in_range);
                let ok = builder.ins().bor(bv_zero, ok1);
                (raw, ok)
            }
        };
        let int_ok_blk = builder.create_block();
        builder.ins().brif(ok, int_ok_blk, &[], slow, &[]);
        builder.switch_to_block(int_ok_blk);
        let word = self.make_int_word(builder, raw);
        builder.def_var(result_var, word);
        builder.ins().jump(merge, &[]);

        // Float path.
        builder.switch_to_block(float_check);
        let lf = self.is_float(builder, l);
        let rf = self.is_float(builder, r);
        let both_float = builder.ins().band(lf, rf);
        builder.ins().brif(both_float, float_blk, &[], slow, &[]);
        builder.switch_to_block(float_blk);
        let fa = builder.ins().bitcast(types::F64, MemFlagsData::new(), l);
        let fb = builder.ins().bitcast(types::F64, MemFlagsData::new(), r);
        let fr = match op {
            TokenKind::Plus => builder.ins().fadd(fa, fb),
            TokenKind::Minus => builder.ins().fsub(fa, fb),
            _ => builder.ins().fmul(fa, fb),
        };
        let word = self.float_word(builder, fr);
        builder.def_var(result_var, word);
        builder.ins().jump(merge, &[]);

        // Slow path: full dynamic semantics in the helper.
        builder.switch_to_block(slow);
        let v = self.call_helper(builder, helper, &[ctxv, l, r]);
        builder.def_var(result_var, v);
        builder.ins().jump(merge, &[]);

        builder.switch_to_block(merge);
        builder.use_var(result_var)
    }

    /// Inlined int fast path for % and //, with helper fallback.
    fn int_divmod_fast(
        &mut self,
        builder: &mut FunctionBuilder,
        op: TokenKind,
        helper: Helper,
        l: ClifValue,
        r: ClifValue,
    ) -> ClifValue {
        let ctxv = self.ctx_value(builder);
        let result_var = self.fresh_var(builder);
        let null = builder.ins().iconst(types::I64, VMValue::NULL.0 as i64);
        builder.def_var(result_var, null);
        let merge = builder.create_block();
        let slow = builder.create_block();
        let int_blk = builder.create_block();

        let li = self.is_int(builder, l);
        let ri = self.is_int(builder, r);
        let both_int = builder.ins().band(li, ri);
        builder.ins().brif(both_int, int_blk, &[], slow, &[]);

        builder.switch_to_block(int_blk);
        let av = self.extract_int(builder, l);
        let bv = self.extract_int(builder, r);
        let bv_nz = builder.ins().icmp_imm(IntCC::NotEqual, bv, 0);
        let ok_blk = builder.create_block();
        builder.ins().brif(bv_nz, ok_blk, &[], slow, &[]);
        builder.switch_to_block(ok_blk);
        let raw = if op == TokenKind::Percent {
            builder.ins().srem(av, bv)
        } else {
            builder.ins().sdiv(av, bv)
        };
        let word = self.make_int_word(builder, raw);
        builder.def_var(result_var, word);
        builder.ins().jump(merge, &[]);

        builder.switch_to_block(slow);
        let v = self.call_helper(builder, helper, &[ctxv, l, r]);
        builder.def_var(result_var, v);
        builder.ins().jump(merge, &[]);

        builder.switch_to_block(merge);
        builder.use_var(result_var)
    }

    fn gen_unary(
        &mut self,
        builder: &mut FunctionBuilder,
        op: TokenKind,
        right: &Value,
        result: Option<techscript_ir::types::ValueId>,
    ) {
        match op {
            TokenKind::Minus => {
                let ctxv = self.ctx_value(builder);
                let r = self.value(builder, right);
                let result_var = self.fresh_var(builder);
                let null = builder.ins().iconst(types::I64, VMValue::NULL.0 as i64);
                builder.def_var(result_var, null);
                let merge = builder.create_block();
                let slow = builder.create_block();
                let int_blk = builder.create_block();
                let float_check = builder.create_block();
                let float_blk = builder.create_block();
                let is_i = self.is_int(builder, r);
                builder.ins().brif(is_i, int_blk, &[], float_check, &[]);
                builder.switch_to_block(int_blk);
                let av = self.extract_int(builder, r);
                let raw = builder.ins().ineg(av);
                let ok = self.int_in_range(builder, raw);
                let ok_blk = builder.create_block();
                builder.ins().brif(ok, ok_blk, &[], slow, &[]);
                builder.switch_to_block(ok_blk);
                let word = self.make_int_word(builder, raw);
                builder.def_var(result_var, word);
                builder.ins().jump(merge, &[]);
                builder.switch_to_block(float_check);
                let is_f = self.is_float(builder, r);
                builder.ins().brif(is_f, float_blk, &[], slow, &[]);
                builder.switch_to_block(float_blk);
                let fa = builder.ins().bitcast(types::F64, MemFlagsData::new(), r);
                let fr = builder.ins().fneg(fa);
                let word = self.float_word(builder, fr);
                builder.def_var(result_var, word);
                builder.ins().jump(merge, &[]);
                builder.switch_to_block(slow);
                let v = self.call_helper(builder, Helper::Neg, &[ctxv, r]);
                builder.def_var(result_var, v);
                builder.ins().jump(merge, &[]);
                builder.switch_to_block(merge);
                let v = builder.use_var(result_var);
                self.def_result(builder, result, v);
            }
            _ => {
                // Not (also the bytecode fallback for unknown unary ops).
                let r = self.value(builder, right);
                let t = self.truthy(builder, r);
                let not = builder.ins().icmp_imm(IntCC::Equal, t, 0);
                let v = self.bool_word(builder, not);
                self.def_result(builder, result, v);
            }
        }
    }

    fn gen_compare(
        &mut self,
        builder: &mut FunctionBuilder,
        op: TokenKind,
        left: &Value,
        right: &Value,
        result: Option<techscript_ir::types::ValueId>,
    ) {
        let code: u64 = match op {
            TokenKind::EqualEqual => CMP_EQ,
            TokenKind::BangEqual => CMP_NE,
            TokenKind::TripleEqual => CMP_STRICT_EQ,
            TokenKind::In => CMP_IN,
            TokenKind::Less => CMP_LT,
            TokenKind::LessEqual => CMP_LE,
            TokenKind::Greater => CMP_GT,
            TokenKind::GreaterEqual => CMP_GE,
            _ => CMP_EQ, // Bytecode lowering maps unknown comparisons to Equal.
        };
        let l = self.value(builder, left);
        let r = self.value(builder, right);
        let fast = matches!(
            op,
            TokenKind::Less
                | TokenKind::LessEqual
                | TokenKind::Greater
                | TokenKind::GreaterEqual
                | TokenKind::EqualEqual
                | TokenKind::BangEqual
        );
        if fast {
            let result_var = self.fresh_var(builder);
            let null = builder.ins().iconst(types::I64, VMValue::NULL.0 as i64);
            builder.def_var(result_var, null);
            let merge = builder.create_block();
            let slow = builder.create_block();
            let int_blk = builder.create_block();
            let float_check = builder.create_block();
            let float_blk = builder.create_block();
            let li = self.is_int(builder, l);
            let ri = self.is_int(builder, r);
            let both_int = builder.ins().band(li, ri);
            builder.ins().brif(both_int, int_blk, &[], float_check, &[]);
            builder.switch_to_block(int_blk);
            let av = self.extract_int(builder, l);
            let bv = self.extract_int(builder, r);
            let cc = match op {
                TokenKind::Less => IntCC::SignedLessThan,
                TokenKind::LessEqual => IntCC::SignedLessThanOrEqual,
                TokenKind::Greater => IntCC::SignedGreaterThan,
                TokenKind::GreaterEqual => IntCC::SignedGreaterThanOrEqual,
                TokenKind::EqualEqual => IntCC::Equal,
                _ => IntCC::NotEqual,
            };
            let cond = builder.ins().icmp(cc, av, bv);
            let word = self.bool_word(builder, cond);
            builder.def_var(result_var, word);
            builder.ins().jump(merge, &[]);
            builder.switch_to_block(float_check);
            let lf = self.is_float(builder, l);
            let rf = self.is_float(builder, r);
            let both_float = builder.ins().band(lf, rf);
            builder.ins().brif(both_float, float_blk, &[], slow, &[]);
            builder.switch_to_block(float_blk);
            let fa = builder.ins().bitcast(types::F64, MemFlagsData::new(), l);
            let fb = builder.ins().bitcast(types::F64, MemFlagsData::new(), r);
            let cc = match op {
                TokenKind::Less => FloatCC::LessThan,
                TokenKind::LessEqual => FloatCC::LessThanOrEqual,
                TokenKind::Greater => FloatCC::GreaterThan,
                TokenKind::GreaterEqual => FloatCC::GreaterThanOrEqual,
                TokenKind::EqualEqual => FloatCC::Equal,
                _ => FloatCC::NotEqual,
            };
            let cond = builder.ins().fcmp(cc, fa, fb);
            let word = self.bool_word(builder, cond);
            builder.def_var(result_var, word);
            builder.ins().jump(merge, &[]);
            builder.switch_to_block(slow);
            let ctxv = self.ctx_value(builder);
            let codev = builder.ins().iconst(types::I64, code as i64);
            let v = self.call_helper(builder, Helper::Cmp, &[ctxv, codev, l, r]);
            builder.def_var(result_var, v);
            builder.ins().jump(merge, &[]);
            builder.switch_to_block(merge);
            let v = builder.use_var(result_var);
            self.def_result(builder, result, v);
            return;
        }
        let ctxv = self.ctx_value(builder);
        let codev = builder.ins().iconst(types::I64, code as i64);
        let v = self.call_helper(builder, Helper::Cmp, &[ctxv, codev, l, r]);
        self.def_result(builder, result, v);
    }

    // -- calls ----------------------------------------------------------------------

    fn gen_call(
        &mut self,
        builder: &mut FunctionBuilder,
        callee: &Value,
        args: &[Value],
        result: Option<techscript_ir::types::ValueId>,
    ) {
        // Statically-known direct call to a user function?
        let direct: Option<u32> = match callee {
            Value::Global(gid) => self.ctx.direct_globals.get(&gid.0).copied(),
            Value::Temp(t) => self.direct_callee.get(&t.0).copied(),
            _ => None,
        };
        if let Some(fn_idx) = direct {
            let (min_arity, param_count, _) = &self.ctx.fn_arities[fn_idx as usize];
            if args.len() >= *min_arity as usize && args.len() <= *param_count as usize {
                let ctxv = self.ctx_value(builder);
                let mut call_args: Vec<ClifValue> = vec![ctxv];
                for a in args {
                    call_args.push(self.value(builder, a));
                }
                let null = builder.ins().iconst(types::I64, VMValue::NULL.0 as i64);
                while call_args.len() < 1 + crate::MAX_NATIVE_PARAMS {
                    call_args.push(null);
                }
                let fref = self.user_refs[fn_idx as usize];
                let call = builder.ins().call(fref, &call_args);
                let v = builder.inst_results(call)[0];
                self.def_result(builder, result, v);
                return;
            }
        }
        // Generic dynamic call.
        let ctxv = self.ctx_value(builder);
        let callee_word = self.value(builder, callee);
        let arg_vals: Vec<_> = args.iter().map(|a| self.value(builder, a)).collect();
        let addr = self.args_array(builder, &arg_vals);
        let argc = builder.ins().iconst(types::I64, args.len() as i64);
        let v = self.call_helper(builder, Helper::Call, &[ctxv, callee_word, addr, argc]);
        self.def_result(builder, result, v);
    }

    // -- terminators ------------------------------------------------------------------

    fn apply_phi_defs(&mut self, builder: &mut FunctionBuilder, pred: u32, target: u32) {
        if let Some(defs) = self.phi_map.get(&(pred, target)).cloned() {
            for (result_temp, operand) in &defs {
                let val = self.value(builder, operand);
                let var = self.temp_var(builder, *result_temp);
                builder.def_var(var, val);
            }
        }
    }

    fn gen_term(&mut self, builder: &mut FunctionBuilder, block: &techscript_ir::BasicBlock) {
        let cur = block.id.0;
        match &block.terminator {
            Some(term) => match &term.kind {
                TerminatorKind::Jump(target) => {
                    self.apply_phi_defs(builder, cur, target.0);
                    let tb = self.blocks[&target.0];
                    builder.ins().jump(tb, &[]);
                }
                TerminatorKind::ConditionalJump {
                    cond,
                    then_block,
                    else_block,
                } => {
                    let cond_word = self.value(builder, cond);
                    let truth = self.truthy(builder, cond_word);
                    let then_b = self.blocks[&then_block.0];
                    let else_b = self.blocks[&else_block.0];
                    let has_phi = self.phi_map.contains_key(&(cur, then_block.0))
                        || self.phi_map.contains_key(&(cur, else_block.0));
                    if !has_phi {
                        builder.ins().brif(truth, then_b, &[], else_b, &[]);
                    } else {
                        let edge_then = builder.create_block();
                        let edge_else = builder.create_block();
                        builder.ins().brif(truth, edge_then, &[], edge_else, &[]);
                        builder.switch_to_block(edge_then);
                        self.apply_phi_defs(builder, cur, then_block.0);
                        builder.ins().jump(then_b, &[]);
                        builder.switch_to_block(edge_else);
                        self.apply_phi_defs(builder, cur, else_block.0);
                        builder.ins().jump(else_b, &[]);
                    }
                }
                TerminatorKind::Return(v) => {
                    let ret = match v {
                        Some(val) => self.value(builder, val),
                        None => builder.ins().iconst(types::I64, VMValue::NULL.0 as i64),
                    };
                    let ctxv = self.ctx_value(builder);
                    let depth = builder
                        .ins()
                        .load(types::I64, MemFlagsData::new(), ctxv, OFF_DEPTH);
                    let dec = builder.ins().iadd_imm(depth, -1);
                    builder.ins().store(MemFlagsData::new(), dec, ctxv, OFF_DEPTH);
                    builder.ins().return_(&[ret]);
                }
                TerminatorKind::Unreachable => {
                    builder.ins().trap(TrapCode::unwrap_user(3));
                }
                TerminatorKind::Throw(_) => {
                    builder.ins().trap(TrapCode::unwrap_user(4));
                }
            },
            None => {
                let null = builder.ins().iconst(types::I64, VMValue::NULL.0 as i64);
                let ctxv = self.ctx_value(builder);
                let depth = builder
                    .ins()
                    .load(types::I64, MemFlagsData::new(), ctxv, OFF_DEPTH);
                let dec = builder.ins().iadd_imm(depth, -1);
                builder.ins().store(MemFlagsData::new(), dec, ctxv, OFF_DEPTH);
                builder.ins().return_(&[null]);
            }
        }
    }
}

/// ISA with JIT-friendly settings (speed optimisation level).
pub fn make_isa() -> std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa> {
    let mut flag_builder = settings::builder();
    flag_builder.set("use_colocated_libcalls", "false").unwrap();
    flag_builder.set("is_pic", "false").unwrap();
    flag_builder.set("opt_level", "speed").unwrap();
    let isa_builder = cranelift_native::builder().expect("host architecture must be supported");
    isa_builder
        .finish(settings::Flags::new(flag_builder))
        .expect("ISA construction")
}
