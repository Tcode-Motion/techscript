use crate::builder::IRBuilder;
use crate::instruction::{Op, TerminatorKind};
use crate::module::{DslBlockIR, Module};
use crate::types::{BlockId, DslBlockId, IRType, LocalId};
use crate::value::Value;
use std::collections::{HashMap, HashSet};
use techscript_ast::{
    AssignmentExpr, BinaryExpr, Block, DSLBlock, DSLChild, DSLProperty, Expression, FuncDecl,
    LiteralVal, ModelDecl, Parameter, Pattern, Program, Statement, StructDecl, UnaryExpr, VarDecl,
};
use techscript_common::Span;
use techscript_errors::Diagnostic;

/// Mapping context holding current symbol registers and loop targets.
#[derive(Debug, Clone)]
pub enum SymbolBinding {
    Local(LocalId, IRType),
    Global(crate::types::GlobalId, IRType),
    Cell(LocalId, IRType),
    Upvalue(u32, IRType),
}

/// The final lowering results containing the IR Module and any diagnostics.
pub struct LoweringResult {
    pub module: Module,
    pub diagnostics: Vec<Diagnostic>,
}

/// Dynamic context orchestrating AST lowering to intermediate blocks.
pub struct LoweringContext {
    builder: IRBuilder,
    symbol_map: HashMap<String, SymbolBinding>,
    break_stack: Vec<BlockId>,
    continue_stack: Vec<BlockId>,
    try_depth: usize,
    loop_try_depths: Vec<usize>,
    diagnostics: Vec<Diagnostic>,
    in_function: bool,
    block_depth: usize,
    func_params: HashMap<String, Vec<techscript_ast::Parameter>>,
    captured_locals: HashSet<String>,
    closure_counter: usize,
}

impl Default for LoweringContext {
    fn default() -> Self {
        Self::new()
    }
}

impl LoweringContext {
    /// Creates a new LoweringContext.
    pub fn new() -> Self {
        Self {
            builder: IRBuilder::new(),
            symbol_map: HashMap::new(),
            break_stack: Vec::new(),
            continue_stack: Vec::new(),
            try_depth: 0,
            loop_try_depths: Vec::new(),
            diagnostics: Vec::new(),
            in_function: false,
            block_depth: 0,
            func_params: HashMap::new(),
            captured_locals: HashSet::new(),
            closure_counter: 0,
        }
    }

    /// Translates an AST Program into an IR Module.
    pub fn lower(mut self, program: &Program, name: &str) -> LoweringResult {
        // First pass: declare functions and models as global symbols or constructor slots
        for stmt in &program.statements {
            match stmt {
                Statement::FuncDecl(decl) => {
                    self.func_params
                        .insert(decl.name.name.clone(), decl.params.clone());
                    let ty = IRType::Any;
                    let global_id = self
                        .builder
                        .declare_global(decl.name.name.clone(), ty.clone());
                    self.symbol_map
                        .insert(decl.name.name.clone(), SymbolBinding::Global(global_id, ty));
                }
                Statement::ModelDecl(decl) => {
                    let ty = IRType::Model(decl.name.name.clone());
                    let global_id = self
                        .builder
                        .declare_global(decl.name.name.clone(), ty.clone());
                    self.symbol_map
                        .insert(decl.name.name.clone(), SymbolBinding::Global(global_id, ty));
                }
                Statement::StructDecl(decl) => {
                    let ty = IRType::Struct(decl.name.name.clone());
                    let global_id = self
                        .builder
                        .declare_global(decl.name.name.clone(), ty.clone());
                    self.symbol_map
                        .insert(decl.name.name.clone(), SymbolBinding::Global(global_id, ty));
                }
                _ => {}
            }
        }

        // Lower top-level statements sequentially inside synthetic __entry__
        let _main_id = self
            .builder
            .start_function("__entry__".to_string(), IRType::Void);
        let entry_id = self.builder.new_block("entry".to_string());
        self.builder.enter_block(entry_id, "entry".to_string());

        let has_top_level_main_call = program.statements.iter().any(|s| {
            !matches!(s, Statement::FuncDecl(_))
                && matches!(
                    s,
                    Statement::Expression(expr_stmt)
                        if matches!(
                            &expr_stmt.expression,
                            Expression::Call(c)
                                if matches!(&*c.callee, Expression::Identifier(id) if id.name == "main")
                        )
                )
        });

        for stmt in &program.statements {
            if !matches!(stmt, Statement::FuncDecl(_)) {
                self.lower_statement(stmt);
            }
        }

        // Auto-invoke explicit `main()` only if top-level statements did not already call `main()`
        let has_main_decl = program.statements.iter().any(|s| {
            matches!(s, Statement::FuncDecl(decl) if decl.name.name == "main" && decl.params.is_empty())
        });
        if has_main_decl && !has_top_level_main_call {
            let main_gid = self.builder.declare_global("main".to_string(), IRType::Any);
            let res_temp = self.builder.emit_instruction(
                Op::Call {
                    callee: Value::Global(main_gid),
                    args: Vec::new(),
                },
                IRType::Any,
                program.span,
            );
            self.builder.emit_terminator(
                TerminatorKind::Return(Some(Value::Temp(res_temp))),
                program.span,
            );
        } else {
            // Emit final return terminator if __entry__ has no terminator
            self.builder
                .emit_terminator(TerminatorKind::Return(None), program.span);
        }
        self.builder.seal_function();

        // Lower all function declarations (including `main`) and model constructors/methods at the module level
        for stmt in &program.statements {
            match stmt {
                Statement::FuncDecl(decl) => self.lower_func_decl(decl),
                Statement::ModelDecl(decl) => self.lower_model_functions(decl),
                _ => {}
            }
        }

        LoweringResult {
            module: self.builder.build(name.to_string()),
            diagnostics: self.diagnostics,
        }
    }

    fn map_type_spec(&self, spec: &Option<techscript_ast::TypeSpec>) -> IRType {
        if let Some(ref s) = spec {
            match s.name.name.as_str() {
                "int" | "int64" | "Int" => IRType::Int64,
                "float" | "float64" | "Float" => IRType::Float64,
                "bool" | "Bool" => IRType::Bool,
                "string" | "String" => IRType::String,
                "list" | "List" => IRType::List,
                "map" | "Map" => IRType::Map,
                "void" | "Void" => IRType::Void,
                other => IRType::Struct(other.to_string()),
            }
        } else {
            IRType::Any
        }
    }

    fn lower_statement(&mut self, stmt: &Statement) {
        match stmt {
            Statement::VarDecl(decl) => self.lower_var_decl(decl),
            Statement::ConstDecl(decl) => self.lower_const_decl(decl),
            Statement::Block(block) => self.lower_block(block),
            Statement::Expression(expr_stmt) => {
                let _ = self.lower_expression(&expr_stmt.expression);
            }
            Statement::If(if_stmt) => self.lower_if(if_stmt),
            Statement::While(while_stmt) => self.lower_while(while_stmt),
            Statement::For(for_stmt) => self.lower_for(for_stmt),
            Statement::Repeat(repeat_stmt) => self.lower_repeat(repeat_stmt),
            Statement::Break(break_stmt) => {
                if let Some(target) = self.break_stack.last().cloned() {
                    let loop_depth = self.loop_try_depths.last().copied().unwrap_or(0);
                    for _ in 0..self.try_depth.saturating_sub(loop_depth) {
                        self.builder.emit_effect(Op::EndTry, break_stmt.span);
                    }
                    self.builder
                        .emit_terminator(TerminatorKind::Jump(target), break_stmt.span);
                }
            }
            Statement::Continue(continue_stmt) => {
                if let Some(target) = self.continue_stack.last().cloned() {
                    let loop_depth = self.loop_try_depths.last().copied().unwrap_or(0);
                    for _ in 0..self.try_depth.saturating_sub(loop_depth) {
                        self.builder.emit_effect(Op::EndTry, continue_stmt.span);
                    }
                    self.builder
                        .emit_terminator(TerminatorKind::Jump(target), continue_stmt.span);
                }
            }
            Statement::Return(ret_stmt) => {
                let val = ret_stmt
                    .value
                    .as_ref()
                    .map(|expr| self.lower_expression(expr));
                self.builder
                    .emit_terminator(TerminatorKind::Return(val), ret_stmt.span);
            }
            Statement::Throw(throw_stmt) => {
                let val = self.lower_expression(&throw_stmt.value);
                self.builder
                    .emit_terminator(TerminatorKind::Throw(val), throw_stmt.span);
            }
            Statement::Try(try_stmt) => self.lower_try(try_stmt),
            Statement::Say(say_stmt) => {
                let val = self.lower_expression(&say_stmt.value);
                self.builder.emit_effect(
                    Op::Call {
                        callee: Value::Global(crate::types::GlobalId(999)), // native "say" global slot
                        args: vec![val],
                    },
                    say_stmt.span,
                );
            }
            Statement::FuncDecl(decl) => {
                self.lower_func_decl(decl);
            }
            Statement::StructDecl(decl) => {
                self.lower_struct_decl(decl);
            }
            Statement::ModelDecl(decl) => {
                self.lower_model_decl(decl);
            }
            Statement::ExportDecl(decl) => {
                self.lower_statement(&decl.declaration);
            }
            Statement::Import(import_stmt) => {
                self.lower_import(import_stmt);
            }
            Statement::EnumDecl(decl) => {
                let global_id = self
                    .builder
                    .declare_global(decl.name.name.clone(), IRType::Enum(decl.name.name.clone()));
                self.symbol_map.insert(
                    decl.name.name.clone(),
                    SymbolBinding::Global(global_id, IRType::Enum(decl.name.name.clone())),
                );
                let mut entries = Vec::with_capacity(decl.variants.len());
                for v in &decl.variants {
                    let key_val = Value::Const(LiteralVal::Str(v.name.name.clone()));
                    let enum_temp = self.builder.emit_instruction(
                        Op::MakeEnum {
                            name: decl.name.name.clone(),
                            variant: v.name.name.clone(),
                            value: None,
                        },
                        IRType::Enum(decl.name.name.clone()),
                        decl.span,
                    );
                    entries.push((key_val, Value::Temp(enum_temp)));
                }
                let map_temp =
                    self.builder
                        .emit_instruction(Op::MakeMap(entries), IRType::Map, decl.span);
                self.builder.emit_effect(
                    Op::Store {
                        target: Value::Global(global_id),
                        value: Value::Temp(map_temp),
                    },
                    decl.span,
                );
            }
            Statement::DSL(block) => {
                // Lower DSL blocks to structured IR with properties, children, and args.
                // Emit a MakeDslBlock instruction and store the DSL block in the module.
                let dsl_id = self.lower_dsl_block(block);
                let _ = self
                    .builder
                    .declare_global(block.kind.clone(), IRType::DslBlock(block.kind.clone()));
            }
        }
    }

    fn lower_import(&mut self, import_stmt: &techscript_ast::ImportStmt) {
        let path_str = import_stmt
            .path
            .iter()
            .map(|ident| ident.name.clone())
            .collect::<Vec<_>>()
            .join("/");
        self.builder.declare_import(path_str);

        if let Some(symbols) = &import_stmt.symbols {
            if symbols.len() == 1 && !symbols[0].name.contains(':') && symbols[0].name != "*" {
                let alias_name = symbols[0].name.clone();
                // For namespace alias (`use mod as alias`), bind alias to the module's root namespace
                let root_name = import_stmt.path[0].name.clone();
                let global_id = self.builder.declare_global(root_name, IRType::Any);
                self.symbol_map
                    .insert(alias_name, SymbolBinding::Global(global_id, IRType::Any));
            } else {
                for sym in symbols {
                    if sym.name == "*" {
                        let module_path = import_stmt
                            .path
                            .iter()
                            .map(|i| i.name.clone())
                            .collect::<Vec<_>>()
                            .join(".");
                        let registry = techscript_stdlib::StdlibRegistry::new();
                        if let Some(module) = registry.get_module(&module_path) {
                            for func_name in module.exports.keys() {
                                let global_id =
                                    self.builder.declare_global(func_name.clone(), IRType::Any);
                                self.symbol_map.insert(
                                    func_name.clone(),
                                    SymbolBinding::Global(global_id, IRType::Any),
                                );
                            }
                        }
                    } else if sym.name.contains(':') {
                        let parts: Vec<&str> = sym.name.split(':').collect();
                        let orig_name = parts[0].to_string();
                        let alias_name = parts[1].to_string();
                        let global_id = self.builder.declare_global(orig_name, IRType::Any);
                        self.symbol_map
                            .insert(alias_name, SymbolBinding::Global(global_id, IRType::Any));
                    } else {
                        let global_id = self.builder.declare_global(sym.name.clone(), IRType::Any);
                        self.symbol_map.insert(
                            sym.name.clone(),
                            SymbolBinding::Global(global_id, IRType::Any),
                        );
                    }
                }
            }
        } else if !import_stmt.path.is_empty() {
            let root_name = import_stmt.path[0].name.clone();
            let global_id = self.builder.declare_global(root_name.clone(), IRType::Any);
            self.symbol_map.insert(
                root_name.clone(),
                SymbolBinding::Global(global_id, IRType::Any),
            );
        }
    }

    fn enter_scope(&mut self) -> HashMap<String, SymbolBinding> {
        self.block_depth += 1;
        self.symbol_map.clone()
    }

    fn exit_scope(&mut self, saved: HashMap<String, SymbolBinding>) {
        self.block_depth = self.block_depth.saturating_sub(1);
        self.symbol_map = saved;
    }

    fn lower_var_decl(&mut self, decl: &VarDecl) {
        let ty = self.map_type_spec(&decl.type_ann);
        let init_val = self.lower_expression(&decl.initializer);
        self.bind_pattern(&decl.pattern, init_val, ty, decl.span);
    }

    fn lower_const_decl(&mut self, decl: &techscript_ast::ConstDecl) {
        let ty = self.map_type_spec(&decl.type_ann);
        let init_val = self.lower_expression(&decl.initializer);
        self.bind_pattern(&decl.pattern, init_val, ty, decl.span);
    }

    fn bind_local_or_cell(&mut self, name: String, val: Value, ty: IRType, span: Span) {
        if self.captured_locals.contains(&name) {
            let cell_local = self.builder.allocate_local(IRType::Any);
            let cell_val = self
                .builder
                .emit_instruction(Op::AllocCell(val), IRType::Any, span);
            self.builder.emit_effect(
                Op::Store {
                    target: Value::Local(cell_local),
                    value: Value::Temp(cell_val),
                },
                span,
            );
            self.symbol_map
                .insert(name, SymbolBinding::Cell(cell_local, ty));
        } else {
            let local_id = self.builder.allocate_local(ty.clone());
            self.builder.emit_effect(
                Op::Store {
                    target: Value::Local(local_id),
                    value: val,
                },
                span,
            );
            self.symbol_map
                .insert(name, SymbolBinding::Local(local_id, ty));
        }
    }

    fn bind_pattern(&mut self, pattern: &Pattern, val: Value, ty: IRType, span: Span) {
        match pattern {
            Pattern::Single(ident) => {
                if !self.in_function && self.block_depth == 0 {
                    let global_id = self.builder.declare_global(ident.name.clone(), ty.clone());
                    self.builder.emit_effect(
                        Op::Store {
                            target: Value::Global(global_id),
                            value: val,
                        },
                        span,
                    );
                    self.symbol_map
                        .insert(ident.name.clone(), SymbolBinding::Global(global_id, ty));
                } else {
                    self.bind_local_or_cell(ident.name.clone(), val, ty, span);
                }
            }
            Pattern::Tuple(idents) | Pattern::List(idents) => {
                for (idx, ident) in idents.iter().enumerate() {
                    let el_val = self.builder.emit_instruction(
                        Op::IndexLoad {
                            base: val.clone(),
                            index: Value::Const(LiteralVal::Int(idx as i64)),
                        },
                        IRType::Any,
                        span,
                    );
                    if !self.in_function && self.block_depth == 0 {
                        let global_id =
                            self.builder.declare_global(ident.name.clone(), IRType::Any);
                        self.builder.emit_effect(
                            Op::Store {
                                target: Value::Global(global_id),
                                value: Value::Temp(el_val),
                            },
                            span,
                        );
                        self.symbol_map.insert(
                            ident.name.clone(),
                            SymbolBinding::Global(global_id, IRType::Any),
                        );
                    } else {
                        self.bind_local_or_cell(
                            ident.name.clone(),
                            Value::Temp(el_val),
                            IRType::Any,
                            span,
                        );
                    }
                }
            }
            Pattern::Struct(idents) => {
                for ident in idents {
                    let field_val = self.builder.emit_instruction(
                        Op::FieldLoad {
                            base: val.clone(),
                            field: ident.name.clone(),
                        },
                        IRType::Any,
                        span,
                    );
                    if !self.in_function && self.block_depth == 0 {
                        let global_id =
                            self.builder.declare_global(ident.name.clone(), IRType::Any);
                        self.builder.emit_effect(
                            Op::Store {
                                target: Value::Global(global_id),
                                value: Value::Temp(field_val),
                            },
                            span,
                        );
                        self.symbol_map.insert(
                            ident.name.clone(),
                            SymbolBinding::Global(global_id, IRType::Any),
                        );
                    } else {
                        self.bind_local_or_cell(
                            ident.name.clone(),
                            Value::Temp(field_val),
                            IRType::Any,
                            span,
                        );
                    }
                }
            }
        }
    }

    fn lower_block(&mut self, block: &Block) {
        for stmt in &block.statements {
            self.lower_statement(stmt);
        }
    }

    fn lower_closure_body(
        &mut self,
        func_name: String,
        params: &[Parameter],
        return_type: IRType,
        body: &Block,
        span: Span,
    ) -> Value {
        let mut free_vars: Vec<String> = collect_free_vars_func(params, body).into_iter().collect();
        free_vars.sort();

        let mut captures = Vec::new();
        let mut upvalue_bindings = Vec::new();
        for name in free_vars {
            if let Some(binding) = self.symbol_map.get(&name).cloned() {
                match binding {
                    SymbolBinding::Cell(cell_local, ty) => {
                        let idx = captures.len() as u32;
                        let loaded = self.builder.emit_instruction(
                            Op::Load(Value::Local(cell_local)),
                            IRType::Any,
                            span,
                        );
                        captures.push(Value::Temp(loaded));
                        upvalue_bindings.push((name, idx, ty));
                    }
                    SymbolBinding::Upvalue(outer_idx, ty) => {
                        let idx = captures.len() as u32;
                        let loaded = self.builder.emit_instruction(
                            Op::LoadUpvalueCell(outer_idx),
                            IRType::Any,
                            span,
                        );
                        captures.push(Value::Temp(loaded));
                        upvalue_bindings.push((name, idx, ty));
                    }
                    _ => {}
                }
            }
        }

        let saved_builder = self.builder.push_function_context();
        let saved_symbols = self.symbol_map.clone();
        let saved_captured = std::mem::take(&mut self.captured_locals);
        let prev_in_function = self.in_function;
        let prev_block_depth = self.block_depth;
        self.in_function = true;
        self.block_depth = 0;

        self.builder.start_function(func_name.clone(), return_type);
        let min_arity = params.iter().filter(|p| p.default.is_none()).count() as u32;
        self.builder.set_min_arity(min_arity);
        let child_captured = collect_captured_in_block(body);
        self.captured_locals = child_captured;

        // Bind captured upvalues first
        for (name, idx, ty) in upvalue_bindings {
            self.symbol_map
                .insert(name, SymbolBinding::Upvalue(idx, ty));
        }

        // Bind parameters (before entry block? add_parameter pushes to func.params; cell wrapping goes in entry block)
        let mut param_cells = Vec::new();
        for param in params {
            let ty = self.map_type_spec(&param.type_ann);
            let local_id = self
                .builder
                .add_parameter(param.name.name.clone(), ty.clone());
            if self.captured_locals.contains(&param.name.name) {
                param_cells.push((param.name.name.clone(), local_id, ty));
            } else {
                self.symbol_map
                    .insert(param.name.name.clone(), SymbolBinding::Local(local_id, ty));
            }
        }

        let entry = self.builder.new_block("closure_entry".to_string());
        self.builder.enter_block(entry, "closure_entry".to_string());
        for (pname, plocal, pty) in param_cells {
            self.bind_local_or_cell(pname, Value::Local(plocal), pty, span);
        }

        self.lower_block(body);
        self.builder
            .emit_terminator(TerminatorKind::Return(None), span);
        self.builder.seal_function();

        self.builder.pop_function_context(saved_builder);
        self.symbol_map = saved_symbols;
        self.captured_locals = saved_captured;
        self.in_function = prev_in_function;
        self.block_depth = prev_block_depth;

        let temp = self.builder.emit_instruction(
            Op::MakeClosure {
                func_name,
                captures,
            },
            IRType::Any,
            span,
        );
        Value::Temp(temp)
    }

    fn lower_func_decl(&mut self, decl: &FuncDecl) {
        if self.in_function {
            let func_name = format!("{}__{}", decl.name.name, self.closure_counter);
            self.closure_counter += 1;
            let ret_ty = self.map_type_spec(&decl.return_type);
            let closure_val =
                self.lower_closure_body(func_name, &decl.params, ret_ty, &decl.body, decl.span);
            self.bind_local_or_cell(decl.name.name.clone(), closure_val, IRType::Any, decl.span);
            return;
        }

        let saved_symbols = self.symbol_map.clone();
        let saved_captured = std::mem::take(&mut self.captured_locals);
        let prev_in_function = self.in_function;
        let prev_block_depth = self.block_depth;
        self.in_function = true;
        self.block_depth = 0;
        self.captured_locals = collect_captured_in_block(&decl.body);

        let ret_ty = self.map_type_spec(&decl.return_type);
        self.builder.start_function(decl.name.name.clone(), ret_ty);
        let min_arity = decl.params.iter().filter(|p| p.default.is_none()).count() as u32;
        self.builder.set_min_arity(min_arity);

        let mut param_cells = Vec::new();
        for param in &decl.params {
            let ty = self.map_type_spec(&param.type_ann);
            let local_id = self
                .builder
                .add_parameter(param.name.name.clone(), ty.clone());
            if self.captured_locals.contains(&param.name.name) {
                param_cells.push((param.name.name.clone(), local_id, ty));
            } else {
                self.symbol_map
                    .insert(param.name.name.clone(), SymbolBinding::Local(local_id, ty));
            }
        }

        let entry = self.builder.new_block("func_entry".to_string());
        self.builder.enter_block(entry, "func_entry".to_string());
        for (pname, plocal, pty) in param_cells {
            self.bind_local_or_cell(pname, Value::Local(plocal), pty, decl.span);
        }

        self.lower_block(&decl.body);

        self.builder
            .emit_terminator(TerminatorKind::Return(None), decl.span);
        self.builder.seal_function();

        self.symbol_map = saved_symbols;
        self.captured_locals = saved_captured;
        self.in_function = prev_in_function;
        self.block_depth = prev_block_depth;
    }

    fn lower_struct_decl(&mut self, decl: &StructDecl) {
        let _fields = decl
            .fields
            .iter()
            .map(|f| (f.name.name.clone(), IRType::Any))
            .collect::<Vec<_>>();
        let global_id = self.builder.declare_global(
            decl.name.name.clone(),
            IRType::Struct(decl.name.name.clone()),
        );
        self.symbol_map.insert(
            decl.name.name.clone(),
            SymbolBinding::Global(global_id, IRType::Struct(decl.name.name.clone())),
        );
    }

    fn lower_model_decl(&mut self, decl: &ModelDecl) {
        let global_id = self.builder.declare_global(
            decl.name.name.clone(),
            IRType::Model(decl.name.name.clone()),
        );
        self.symbol_map.insert(
            decl.name.name.clone(),
            SymbolBinding::Global(global_id, IRType::Model(decl.name.name.clone())),
        );
    }

    fn lower_model_functions(&mut self, decl: &ModelDecl) {
        // 1. Constructor function `ModelName()` returning a Map instance with fields and bound methods
        let saved_map = self.symbol_map.clone();
        let _ctor_id = self
            .builder
            .start_function(decl.name.name.clone(), IRType::Map);
        let entry_id = self.builder.new_block("entry".to_string());
        self.builder.enter_block(entry_id, "entry".to_string());

        let inst_temp =
            self.builder
                .emit_instruction(Op::MakeMap(Vec::new()), IRType::Map, decl.span);

        for field in &decl.fields {
            if let Pattern::Single(ident) = &field.pattern {
                let val = self.lower_expression(&field.initializer);
                self.builder.emit_effect(
                    Op::FieldStore {
                        base: Value::Temp(inst_temp),
                        field: ident.name.clone(),
                        value: val,
                    },
                    field.span,
                );
            }
        }

        for method in &decl.methods {
            let fn_name = format!("__{}_{}", decl.name.name, method.name.name);
            let clos_temp = self.builder.emit_instruction(
                Op::MakeClosure {
                    func_name: fn_name,
                    captures: vec![Value::Temp(inst_temp)],
                },
                IRType::Any,
                method.span,
            );
            self.builder.emit_effect(
                Op::FieldStore {
                    base: Value::Temp(inst_temp),
                    field: method.name.name.clone(),
                    value: Value::Temp(clos_temp),
                },
                method.span,
            );
        }

        self.builder.emit_terminator(
            TerminatorKind::Return(Some(Value::Temp(inst_temp))),
            decl.span,
        );
        self.builder.seal_function();
        self.symbol_map = saved_map.clone();

        // 2. Method functions `__{Model}_{method}` with `self` captured at Upvalue(0)
        for method in &decl.methods {
            let fn_name = format!("__{}_{}", decl.name.name, method.name.name);
            let _m_id = self.builder.start_function(fn_name, IRType::Any);
            let m_entry = self.builder.new_block("entry".to_string());
            self.builder.enter_block(m_entry, "entry".to_string());

            self.symbol_map = saved_map.clone();
            self.symbol_map
                .insert("self".to_string(), SymbolBinding::Upvalue(0, IRType::Map));
            for param in &method.params {
                let ty = self.map_type_spec(&param.type_ann);
                let local_id = self
                    .builder
                    .add_parameter(param.name.name.clone(), ty.clone());
                self.symbol_map
                    .insert(param.name.name.clone(), SymbolBinding::Local(local_id, ty));
            }
            self.lower_block(&method.body);
            self.builder
                .emit_terminator(TerminatorKind::Return(None), method.span);
            self.builder.seal_function();
        }
        self.symbol_map = saved_map;
    }

    /// Lower a DSL block recursively, returning its DSL block ID.
    fn lower_dsl_block(&mut self, block: &DSLBlock) -> DslBlockId {
        let id = self.builder.next_dsl_block_id();

        // Lower args: try to extract as LiteralVal constants
        let mut lowered_args: Vec<LiteralVal> = Vec::new();
        for expr in &block.args {
            if let Expression::Literal(lit) = expr {
                lowered_args.push(lit.value.clone());
            } else {
                lowered_args.push(LiteralVal::Str(self.expr_to_debug_string(expr)));
            }
        }

        // Lower properties: name -> (name, optional literal value)
        let mut lowered_props: Vec<(String, Option<LiteralVal>)> = Vec::new();
        for prop in &block.properties {
            let val = prop.value.as_ref().and_then(|expr| {
                if let Expression::Literal(lit) = expr {
                    Some(lit.value.clone())
                } else {
                    Some(LiteralVal::Str(self.expr_to_debug_string(expr)))
                }
            });
            lowered_props.push((prop.name.clone(), val));
        }

        // Lower children recursively, building a mapping of child_id -> child_kind
        let mut lowered_children: Vec<(DslBlockId, String)> = Vec::new();
        for child in &block.children {
            match child {
                DSLChild::Block(sub_block) => {
                    let child_id = self.lower_dsl_block(sub_block);
                    lowered_children.push((child_id, sub_block.kind.clone()));
                }
                DSLChild::Code(code_block) => {
                    // Lower code blocks inline
                    for stmt in &code_block.statements {
                        self.lower_statement(stmt);
                    }
                }
                DSLChild::Property(prop) => {
                    let val = prop.value.as_ref().and_then(|expr| {
                        if let Expression::Literal(lit) = expr {
                            Some(lit.value.clone())
                        } else {
                            Some(LiteralVal::Str(self.expr_to_debug_string(expr)))
                        }
                    });
                    lowered_props.push((prop.name.clone(), val));
                }
            }
        }

        // Emit the DSL block instruction
        let span_start = block.span.start;
        let span_end = block.span.end;

        let dsl_ir = DslBlockIR {
            id,
            kind: block.kind.clone(),
            args: lowered_args,
            properties: lowered_props,
            children: lowered_children,
            span: (span_start as u32, span_end as u32),
        };
        self.builder.declare_dsl_block(dsl_ir);

        id
    }
    /// Convert an expression to a debug string for IR fallback.
    fn expr_to_debug_string(&self, expr: &Expression) -> String {
        match expr {
            Expression::Literal(lit) => literal_val_to_string(&lit.value),
            Expression::Identifier(ident) => ident.name.clone(),
            _ => "<expr>".to_string(),
        }
    }

    fn lower_std_call(
        &mut self,
        module: &str,
        method: &str,
        args: Vec<Value>,
        span: Span,
    ) -> Value {
        let std_ty = IRType::Any;
        let std_global_id = self
            .builder
            .declare_global("std".to_string(), std_ty.clone());
        let std_val = Value::Temp(self.builder.emit_instruction(
            Op::Load(Value::Global(std_global_id)),
            std_ty,
            span,
        ));
        let mod_val = Value::Temp(self.builder.emit_instruction(
            Op::FieldLoad {
                base: std_val,
                field: module.to_string(),
            },
            IRType::Any,
            span,
        ));
        let method_val = Value::Temp(self.builder.emit_instruction(
            Op::FieldLoad {
                base: mod_val,
                field: method.to_string(),
            },
            IRType::Any,
            span,
        ));
        let temp = self.builder.emit_instruction(
            Op::Call {
                callee: method_val,
                args,
            },
            IRType::Any,
            span,
        );
        Value::Temp(temp)
    }

    fn lower_expression(&mut self, expr: &Expression) -> Value {
        match expr {
            Expression::Literal(lit) => match &lit.value {
                LiteralVal::None => Value::Null,
                other => Value::Const(other.clone()),
            },
            Expression::Identifier(ident) => {
                if let Some(binding) = self.symbol_map.get(&ident.name) {
                    match binding {
                        SymbolBinding::Local(local_id, ty) => {
                            let temp = self.builder.emit_instruction(
                                Op::Load(Value::Local(*local_id)),
                                ty.clone(),
                                ident.span,
                            );
                            Value::Temp(temp)
                        }
                        SymbolBinding::Global(global_id, ty) => {
                            let temp = self.builder.emit_instruction(
                                Op::Load(Value::Global(*global_id)),
                                ty.clone(),
                                ident.span,
                            );
                            Value::Temp(temp)
                        }
                        SymbolBinding::Cell(cell_local, ty) => {
                            let temp = self.builder.emit_instruction(
                                Op::LoadCell(Value::Local(*cell_local)),
                                ty.clone(),
                                ident.span,
                            );
                            Value::Temp(temp)
                        }
                        SymbolBinding::Upvalue(idx, ty) => {
                            let temp = self.builder.emit_instruction(
                                Op::LoadUpvalue(*idx),
                                ty.clone(),
                                ident.span,
                            );
                            Value::Temp(temp)
                        }
                    }
                } else {
                    let ty = IRType::Any;
                    let global_id = self.builder.declare_global(ident.name.clone(), ty.clone());
                    self.symbol_map.insert(
                        ident.name.clone(),
                        SymbolBinding::Global(global_id, ty.clone()),
                    );
                    let temp = self.builder.emit_instruction(
                        Op::Load(Value::Global(global_id)),
                        ty,
                        ident.span,
                    );
                    Value::Temp(temp)
                }
            }
            Expression::Binary(bin) => self.lower_binary(bin),
            Expression::Unary(un) => self.lower_unary(un),
            Expression::Call(call) => {
                if let Expression::Identifier(ref ident) = *call.callee {
                    if ident.name == "env" {
                        let arg_val = self.lower_expression(&call.args[0]);
                        return self.lower_std_call("env", "get", vec![arg_val], call.span);
                    } else if ident.name == "file" {
                        let arg_val = self.lower_expression(&call.args[0]);
                        return self.lower_std_call("file", "read", vec![arg_val], call.span);
                    } else if ident.name == "json" {
                        let file_arg = self.lower_expression(&call.args[0]);
                        let read_val =
                            self.lower_std_call("file", "read", vec![file_arg], call.span);
                        return self.lower_std_call("json", "parse", vec![read_val], call.span);
                    }
                }
                let callee_val = self.lower_expression(&call.callee);
                let mut args = Vec::new();
                for arg in &call.args {
                    args.push(self.lower_expression(arg));
                }
                if let Expression::Identifier(ref ident) = *call.callee {
                    if let Some(params) = self.func_params.get(&ident.name).cloned() {
                        if args.len() < params.len() {
                            for param in params.iter().skip(args.len()) {
                                if let Some(ref default_expr) = param.default {
                                    args.push(self.lower_expression(default_expr));
                                }
                            }
                        }
                    }
                }
                let temp = self.builder.emit_instruction(
                    Op::Call {
                        callee: callee_val,
                        args,
                    },
                    IRType::Any,
                    call.span,
                );
                Value::Temp(temp)
            }
            Expression::Assignment(assign) => self.lower_assignment(assign),
            Expression::Group(inner) => self.lower_expression(inner),
            Expression::List(list) => {
                let mut elements = Vec::new();
                for item in &list.items {
                    elements.push(self.lower_expression(item));
                }
                let temp =
                    self.builder
                        .emit_instruction(Op::MakeList(elements), IRType::List, list.span);
                Value::Temp(temp)
            }
            Expression::Map(map) => {
                let mut entries = Vec::new();
                for (k, v) in &map.entries {
                    entries.push((self.lower_expression(k), self.lower_expression(v)));
                }
                let temp =
                    self.builder
                        .emit_instruction(Op::MakeMap(entries), IRType::Map, map.span);
                Value::Temp(temp)
            }
            Expression::Member(mem) => {
                let base = self.lower_expression(&mem.object);
                let temp = self.builder.emit_instruction(
                    Op::FieldLoad {
                        base,
                        field: mem.member.name.clone(),
                    },
                    IRType::Any,
                    mem.span,
                );
                Value::Temp(temp)
            }
            Expression::Index(idx) => {
                let base = self.lower_expression(&idx.object);
                let index = self.lower_expression(&idx.index);
                let temp = self.builder.emit_instruction(
                    Op::IndexLoad { base, index },
                    IRType::Any,
                    idx.span,
                );
                Value::Temp(temp)
            }
            Expression::New(new_expr) => {
                let mut args = Vec::new();
                for arg in &new_expr.args {
                    args.push(self.lower_expression(arg));
                }
                let callee = if let Some(SymbolBinding::Global(global_id, _)) =
                    self.symbol_map.get(&new_expr.class_name.name)
                {
                    Value::Global(*global_id)
                } else {
                    Value::Global(crate::types::GlobalId(1))
                };
                let temp = self.builder.emit_instruction(
                    Op::Call { callee, args },
                    IRType::Model(new_expr.class_name.name.clone()),
                    new_expr.span,
                );
                Value::Temp(temp)
            }
            Expression::Range(range) => {
                let start = self.lower_expression(&range.start);
                let end = self.lower_expression(&range.end);
                let one = Value::Const(LiteralVal::Int(1));
                let inc_end = self.builder.emit_instruction(
                    Op::BinaryOp {
                        op: techscript_syntax::TokenKind::Plus,
                        left: end,
                        right: one,
                    },
                    IRType::Int64,
                    range.span,
                );
                let temp = self.builder.emit_instruction(
                    Op::Call {
                        callee: Value::Global(crate::types::GlobalId(998)), // native "range" global slot
                        args: vec![start, Value::Temp(inc_end)],
                    },
                    IRType::List,
                    range.span,
                );
                Value::Temp(temp)
            }
            Expression::Ask(ask) => {
                let prompt = self.lower_expression(&ask.prompt);
                let temp = self.builder.emit_instruction(
                    Op::Call {
                        callee: Value::Global(crate::types::GlobalId(997)), // native "ask" global slot
                        args: vec![prompt],
                    },
                    IRType::String,
                    ask.span,
                );
                Value::Temp(temp)
            }
            Expression::Lambda(lambda) => {
                let func_name = format!("lambda_{}_{}", lambda.id.0, self.closure_counter);
                self.closure_counter += 1;
                self.lower_closure_body(
                    func_name,
                    &lambda.params,
                    IRType::Any,
                    &lambda.body,
                    lambda.span,
                )
            }
            Expression::FString(fstr) => {
                let mut parts = Vec::new();
                for part in &fstr.parts {
                    match part {
                        techscript_ast::FStringPart::Literal(s) => {
                            parts.push(Value::Const(LiteralVal::Str(s.clone())));
                        }
                        techscript_ast::FStringPart::Expr(expr) => {
                            parts.push(self.lower_expression(expr));
                        }
                    }
                }
                let temp = self.builder.emit_instruction(
                    Op::Call {
                        callee: Value::Global(crate::types::GlobalId(996)), // native "fstring_concat" global slot
                        args: parts,
                    },
                    IRType::String,
                    fstr.span,
                );
                Value::Temp(temp)
            }
        }
    }

    fn lower_unary(&mut self, un: &UnaryExpr) -> Value {
        let val = self.lower_expression(&un.right);
        let temp = self.builder.emit_instruction(
            Op::UnaryOp {
                op: lookup_operator(&un.op),
                right: val,
            },
            IRType::Any,
            un.span,
        );
        Value::Temp(temp)
    }

    fn lower_binary(&mut self, bin: &BinaryExpr) -> Value {
        // Optional Chaining Short-Circuit Lowering
        if bin.op == "?." {
            let left_val = self.lower_expression(&bin.left);
            let not_null_block = self.builder.new_block("opt_not_null".to_string());
            let null_block = self.builder.new_block("opt_null".to_string());
            let merge_block = self.builder.new_block("opt_merge".to_string());

            self.builder.emit_terminator(
                TerminatorKind::ConditionalJump {
                    cond: left_val.clone(),
                    then_block: not_null_block,
                    else_block: null_block,
                },
                bin.span,
            );

            // Not Null
            self.builder
                .enter_block(not_null_block, "opt_not_null".to_string());
            let rhs_val = self.lower_expression(&bin.right);
            let res_var = self.builder.allocate_local(IRType::Any);
            self.builder.emit_effect(
                Op::Store {
                    target: Value::Local(res_var),
                    value: rhs_val,
                },
                bin.span,
            );
            self.builder
                .emit_terminator(TerminatorKind::Jump(merge_block), bin.span);

            // Null
            self.builder.enter_block(null_block, "opt_null".to_string());
            self.builder.emit_effect(
                Op::Store {
                    target: Value::Local(res_var),
                    value: Value::Null,
                },
                bin.span,
            );
            self.builder
                .emit_terminator(TerminatorKind::Jump(merge_block), bin.span);

            // Merge
            self.builder
                .enter_block(merge_block, "opt_merge".to_string());
            let load_res = self.builder.emit_instruction(
                Op::Load(Value::Local(res_var)),
                IRType::Any,
                bin.span,
            );
            return Value::Temp(load_res);
        }

        // Null Coalescing Short-Circuit Lowering
        if bin.op == "??" {
            let left_val = self.lower_expression(&bin.left);
            let null_block = self.builder.new_block("coal_null".to_string());
            let not_null_block = self.builder.new_block("coal_not_null".to_string());
            let merge_block = self.builder.new_block("coal_merge".to_string());

            self.builder.emit_terminator(
                TerminatorKind::ConditionalJump {
                    cond: left_val.clone(),
                    then_block: not_null_block,
                    else_block: null_block,
                },
                bin.span,
            );

            // Not Null
            self.builder
                .enter_block(not_null_block, "coal_not_null".to_string());
            let res_var = self.builder.allocate_local(IRType::Any);
            self.builder.emit_effect(
                Op::Store {
                    target: Value::Local(res_var),
                    value: left_val,
                },
                bin.span,
            );
            self.builder
                .emit_terminator(TerminatorKind::Jump(merge_block), bin.span);

            // Null
            self.builder
                .enter_block(null_block, "coal_null".to_string());
            let rhs_val = self.lower_expression(&bin.right);
            self.builder.emit_effect(
                Op::Store {
                    target: Value::Local(res_var),
                    value: rhs_val,
                },
                bin.span,
            );
            self.builder
                .emit_terminator(TerminatorKind::Jump(merge_block), bin.span);

            // Merge
            self.builder
                .enter_block(merge_block, "coal_merge".to_string());
            let load_res = self.builder.emit_instruction(
                Op::Load(Value::Local(res_var)),
                IRType::Any,
                bin.span,
            );
            return Value::Temp(load_res);
        }

        // Short-circuit logical operators
        if bin.op == "and" || bin.op == "&&" || bin.op == "or" || bin.op == "||" {
            let is_and = bin.op == "and" || bin.op == "&&";
            let res_local = self.builder.allocate_local(IRType::Bool);
            let left = self.lower_expression(&bin.left);
            self.builder.emit_effect(
                Op::Store {
                    target: Value::Local(res_local),
                    value: left.clone(),
                },
                bin.span,
            );

            let rhs_block = self.builder.new_block("logic_rhs".to_string());
            let end_block = self.builder.new_block("logic_end".to_string());

            if is_and {
                self.builder.emit_terminator(
                    TerminatorKind::ConditionalJump {
                        cond: left,
                        then_block: rhs_block,
                        else_block: end_block,
                    },
                    bin.span,
                );
            } else {
                self.builder.emit_terminator(
                    TerminatorKind::ConditionalJump {
                        cond: left,
                        then_block: end_block,
                        else_block: rhs_block,
                    },
                    bin.span,
                );
            }

            self.builder.enter_block(rhs_block, "logic_rhs".to_string());
            let right = self.lower_expression(&bin.right);
            self.builder.emit_effect(
                Op::Store {
                    target: Value::Local(res_local),
                    value: right,
                },
                bin.span,
            );
            self.builder
                .emit_terminator(TerminatorKind::Jump(end_block), bin.span);

            self.builder.enter_block(end_block, "logic_end".to_string());
            let load_res = self.builder.emit_instruction(
                Op::Load(Value::Local(res_local)),
                IRType::Bool,
                bin.span,
            );
            return Value::Temp(load_res);
        }

        // Standard Binary Operations
        let left = self.lower_expression(&bin.left);
        let right = self.lower_expression(&bin.right);

        if bin.op == "=="
            || bin.op == "!="
            || bin.op == "==="
            || bin.op == "<"
            || bin.op == "<="
            || bin.op == ">"
            || bin.op == ">="
            || bin.op == "in"
        {
            let temp = self.builder.emit_instruction(
                Op::Compare {
                    op: lookup_operator(&bin.op),
                    left,
                    right,
                },
                IRType::Bool,
                bin.span,
            );
            Value::Temp(temp)
        } else {
            let temp = self.builder.emit_instruction(
                Op::BinaryOp {
                    op: lookup_operator(&bin.op),
                    left,
                    right,
                },
                IRType::Any,
                bin.span,
            );
            Value::Temp(temp)
        }
    }

    fn lower_assignment(&mut self, assign: &AssignmentExpr) -> Value {
        let value = self.lower_expression(&assign.value);

        match &*assign.target {
            Expression::Identifier(ident) => {
                if assign.op == "is" && (self.in_function || self.block_depth > 0) {
                    self.bind_local_or_cell(
                        ident.name.clone(),
                        value.clone(),
                        IRType::Any,
                        assign.span,
                    );
                    return value;
                }
                let binding = if let Some(binding) = self.symbol_map.get(&ident.name) {
                    binding.clone()
                } else {
                    if self.in_function {
                        self.bind_local_or_cell(
                            ident.name.clone(),
                            value.clone(),
                            IRType::Any,
                            assign.span,
                        );
                        return value;
                    } else {
                        let global_id =
                            self.builder.declare_global(ident.name.clone(), IRType::Any);
                        let b = SymbolBinding::Global(global_id, IRType::Any);
                        self.symbol_map.insert(ident.name.clone(), b.clone());
                        b
                    }
                };

                match binding {
                    SymbolBinding::Local(local_id, _) => {
                        self.builder.emit_effect(
                            Op::Store {
                                target: Value::Local(local_id),
                                value: value.clone(),
                            },
                            assign.span,
                        );
                    }
                    SymbolBinding::Global(global_id, _) => {
                        self.builder.emit_effect(
                            Op::Store {
                                target: Value::Global(global_id),
                                value: value.clone(),
                            },
                            assign.span,
                        );
                    }
                    SymbolBinding::Cell(cell_local, _) => {
                        self.builder.emit_effect(
                            Op::StoreCell {
                                cell: Value::Local(cell_local),
                                value: value.clone(),
                            },
                            assign.span,
                        );
                    }
                    SymbolBinding::Upvalue(idx, _) => {
                        self.builder.emit_effect(
                            Op::StoreUpvalue {
                                index: idx,
                                value: value.clone(),
                            },
                            assign.span,
                        );
                    }
                }
            }
            Expression::Member(mem) => {
                let base = self.lower_expression(&mem.object);
                self.builder.emit_effect(
                    Op::FieldStore {
                        base,
                        field: mem.member.name.clone(),
                        value: value.clone(),
                    },
                    assign.span,
                );
            }
            Expression::Index(idx) => {
                let base = self.lower_expression(&idx.object);
                let index = self.lower_expression(&idx.index);
                self.builder.emit_effect(
                    Op::IndexStore {
                        base,
                        index,
                        value: value.clone(),
                    },
                    assign.span,
                );
            }
            _ => {}
        }

        value
    }

    fn lower_if(&mut self, if_stmt: &techscript_ast::IfStmt) {
        let cond_val = self.lower_expression(&if_stmt.condition);
        let then_block = self.builder.new_block("if_then".to_string());
        let else_block = self.builder.new_block("if_else".to_string());
        let merge_block = self.builder.new_block("if_merge".to_string());

        self.builder.emit_terminator(
            TerminatorKind::ConditionalJump {
                cond: cond_val,
                then_block,
                else_block,
            },
            if_stmt.span,
        );

        // Then path
        self.builder.enter_block(then_block, "if_then".to_string());
        let saved_then = self.enter_scope();
        self.lower_block(&if_stmt.body);
        self.exit_scope(saved_then);
        self.builder
            .emit_terminator(TerminatorKind::Jump(merge_block), if_stmt.span);

        // Else path (with nested else-ifs mapped)
        self.builder.enter_block(else_block, "if_else".to_string());
        for (elif_cond, elif_body) in &if_stmt.else_ifs {
            let elif_cond_val = self.lower_expression(elif_cond);
            let elif_then = self.builder.new_block("elif_then".to_string());
            let next_else = self.builder.new_block("elif_else".to_string());

            self.builder.emit_terminator(
                TerminatorKind::ConditionalJump {
                    cond: elif_cond_val,
                    then_block: elif_then,
                    else_block: next_else,
                },
                if_stmt.span,
            );

            // elif then
            self.builder.enter_block(elif_then, "elif_then".to_string());
            let saved_elif = self.enter_scope();
            self.lower_block(elif_body);
            self.exit_scope(saved_elif);
            self.builder
                .emit_terminator(TerminatorKind::Jump(merge_block), if_stmt.span);

            self.builder.enter_block(next_else, "elif_else".to_string());
        }

        if let Some(ref else_body) = if_stmt.else_body {
            let saved_else = self.enter_scope();
            self.lower_block(else_body);
            self.exit_scope(saved_else);
        }
        self.builder
            .emit_terminator(TerminatorKind::Jump(merge_block), if_stmt.span);

        // Merge path
        self.builder
            .enter_block(merge_block, "if_merge".to_string());
    }

    fn lower_while(&mut self, while_stmt: &techscript_ast::WhileStmt) {
        let cond_block = self.builder.new_block("while_cond".to_string());
        let body_block = self.builder.new_block("while_body".to_string());
        let exit_block = self.builder.new_block("while_exit".to_string());

        self.builder
            .emit_terminator(TerminatorKind::Jump(cond_block), while_stmt.span);

        // Cond path
        self.builder
            .enter_block(cond_block, "while_cond".to_string());
        let cond_val = self.lower_expression(&while_stmt.condition);
        self.builder.emit_terminator(
            TerminatorKind::ConditionalJump {
                cond: cond_val,
                then_block: body_block,
                else_block: exit_block,
            },
            while_stmt.span,
        );

        // Body path
        self.break_stack.push(exit_block);
        self.continue_stack.push(cond_block);
        self.loop_try_depths.push(self.try_depth);

        self.builder
            .enter_block(body_block, "while_body".to_string());
        let saved_while = self.enter_scope();
        self.lower_block(&while_stmt.body);
        self.exit_scope(saved_while);
        self.builder
            .emit_terminator(TerminatorKind::Jump(cond_block), while_stmt.span);

        self.break_stack.pop();
        self.continue_stack.pop();
        self.loop_try_depths.pop();

        // Exit path
        self.builder
            .enter_block(exit_block, "while_exit".to_string());
    }

    fn lower_for(&mut self, for_stmt: &techscript_ast::ForStmt) {
        let _init_block = self.builder.new_block("for_init".to_string());
        let cond_block = self.builder.new_block("for_cond".to_string());
        let body_block = self.builder.new_block("for_body".to_string());
        let inc_block = self.builder.new_block("for_inc".to_string());
        let exit_block = self.builder.new_block("for_exit".to_string());

        // Init path: evaluate iterable, store list and index=0.
        // The iterable is first normalized by the internal `__for_iterable`
        // native: a Map becomes a List of its keys in insertion order (the
        // documented `for key in map` semantics), everything else passes
        // through unchanged. Without this, the length()+IndexLoad loop
        // below ran once per map entry and loaded Null for every key.
        let raw_iter = self.lower_expression(&for_stmt.iterable);
        let iter_fn = self
            .builder
            .declare_global("__for_iterable".to_string(), IRType::Any);
        let iter_temp = self.builder.emit_instruction(
            Op::Call {
                callee: Value::Global(iter_fn),
                args: vec![raw_iter],
            },
            IRType::Any,
            for_stmt.span,
        );
        let iter_val = Value::Temp(iter_temp);
        let iter_local = self.builder.allocate_local(IRType::Any);
        let idx_local = self.builder.allocate_local(IRType::Any);
        self.builder.emit_effect(
            Op::Store {
                target: Value::Local(iter_local),
                value: iter_val,
            },
            for_stmt.span,
        );
        let zero_idx = self.builder.emit_instruction(
            Op::Constant(LiteralVal::Int(0)),
            IRType::Int64,
            for_stmt.span,
        );
        self.builder.emit_effect(
            Op::Store {
                target: Value::Local(idx_local),
                value: Value::Temp(zero_idx),
            },
            for_stmt.span,
        );

        self.builder
            .emit_terminator(TerminatorKind::Jump(cond_block), for_stmt.span);

        // Cond path: load index, load len(list), compare index < len(list)
        self.builder.enter_block(cond_block, "for_cond".to_string());
        let idx_load = self.builder.emit_instruction(
            Op::Load(Value::Local(idx_local)),
            IRType::Int64,
            for_stmt.span,
        );
        let iter_load = self.builder.emit_instruction(
            Op::Load(Value::Local(iter_local)),
            IRType::Any,
            for_stmt.span,
        );
        let len_global = self
            .builder
            .declare_global("length".to_string(), IRType::Any);
        let len_call = self.builder.emit_instruction(
            Op::Call {
                callee: Value::Global(len_global),
                args: vec![Value::Temp(iter_load)],
            },
            IRType::Int64,
            for_stmt.span,
        );
        let cond_val = self.builder.emit_instruction(
            Op::Compare {
                op: techscript_syntax::TokenKind::Less,
                left: Value::Temp(idx_load),
                right: Value::Temp(len_call),
            },
            IRType::Bool,
            for_stmt.span,
        );
        self.builder.emit_terminator(
            TerminatorKind::ConditionalJump {
                cond: Value::Temp(cond_val),
                then_block: body_block,
                else_block: exit_block,
            },
            for_stmt.span,
        );

        // Body path: load list[idx] into loop variable
        self.break_stack.push(exit_block);
        self.continue_stack.push(inc_block);
        self.loop_try_depths.push(self.try_depth);

        self.builder.enter_block(body_block, "for_body".to_string());
        let iter_load_body = self.builder.emit_instruction(
            Op::Load(Value::Local(iter_local)),
            IRType::Any,
            for_stmt.span,
        );
        let idx_load_body = self.builder.emit_instruction(
            Op::Load(Value::Local(idx_local)),
            IRType::Int64,
            for_stmt.span,
        );
        let elem = self.builder.emit_instruction(
            Op::IndexLoad {
                base: Value::Temp(iter_load_body),
                index: Value::Temp(idx_load_body),
            },
            IRType::Any,
            for_stmt.span,
        );
        let saved_for = self.enter_scope();
        let loop_param = self.builder.allocate_local(IRType::Any);
        self.symbol_map.insert(
            for_stmt.item.name.clone(),
            SymbolBinding::Local(loop_param, IRType::Any),
        );
        self.builder.emit_effect(
            Op::Store {
                target: Value::Local(loop_param),
                value: Value::Temp(elem),
            },
            for_stmt.span,
        );

        self.lower_block(&for_stmt.body);
        self.exit_scope(saved_for);
        self.builder
            .emit_terminator(TerminatorKind::Jump(inc_block), for_stmt.span);

        // Increment path: idx = idx + 1
        self.builder.enter_block(inc_block, "for_inc".to_string());
        let old_idx = self.builder.emit_instruction(
            Op::Load(Value::Local(idx_local)),
            IRType::Int64,
            for_stmt.span,
        );
        let one = self.builder.emit_instruction(
            Op::Constant(LiteralVal::Int(1)),
            IRType::Int64,
            for_stmt.span,
        );
        let new_idx = self.builder.emit_instruction(
            Op::BinaryOp {
                op: techscript_syntax::TokenKind::Plus,
                left: Value::Temp(old_idx),
                right: Value::Temp(one),
            },
            IRType::Int64,
            for_stmt.span,
        );
        self.builder.emit_effect(
            Op::Store {
                target: Value::Local(idx_local),
                value: Value::Temp(new_idx),
            },
            for_stmt.span,
        );
        self.builder
            .emit_terminator(TerminatorKind::Jump(cond_block), for_stmt.span);

        self.break_stack.pop();
        self.continue_stack.pop();
        self.loop_try_depths.pop();

        // Exit path
        self.builder.enter_block(exit_block, "for_exit".to_string());
    }

    fn lower_repeat(&mut self, repeat_stmt: &techscript_ast::RepeatStmt) {
        let is_numeric = match &repeat_stmt.count {
            techscript_ast::Expression::Literal(lit) => {
                matches!(lit.value, techscript_ast::LiteralVal::Int(_))
            }
            _ => false,
        };

        if is_numeric {
            let count_val = self.lower_expression(&repeat_stmt.count);
            let counter_local = self.builder.allocate_local(IRType::Int64);
            self.builder.emit_effect(
                Op::Store {
                    target: Value::Local(counter_local),
                    value: count_val,
                },
                repeat_stmt.span,
            );

            let cond_block = self.builder.new_block("repeat_cond".to_string());
            let body_block = self.builder.new_block("repeat_body".to_string());
            let dec_block = self.builder.new_block("repeat_dec".to_string());
            let exit_block = self.builder.new_block("repeat_exit".to_string());

            self.builder
                .emit_terminator(TerminatorKind::Jump(cond_block), repeat_stmt.span);

            // Cond: counter > 0
            self.builder
                .enter_block(cond_block, "repeat_cond".to_string());
            let cur_val = self.builder.emit_instruction(
                Op::Load(Value::Local(counter_local)),
                IRType::Int64,
                repeat_stmt.span,
            );
            let zero = self.builder.emit_instruction(
                Op::Constant(techscript_ast::LiteralVal::Int(0)),
                IRType::Int64,
                repeat_stmt.span,
            );
            let has_more = self.builder.emit_instruction(
                Op::Compare {
                    op: techscript_syntax::TokenKind::Greater,
                    left: Value::Temp(cur_val),
                    right: Value::Temp(zero),
                },
                IRType::Bool,
                repeat_stmt.span,
            );
            self.builder.emit_terminator(
                TerminatorKind::ConditionalJump {
                    cond: Value::Temp(has_more),
                    then_block: body_block,
                    else_block: exit_block,
                },
                repeat_stmt.span,
            );

            // Body
            self.break_stack.push(exit_block);
            self.continue_stack.push(dec_block);
            self.loop_try_depths.push(self.try_depth);

            self.builder
                .enter_block(body_block, "repeat_body".to_string());
            let saved_rep = self.enter_scope();
            self.lower_block(&repeat_stmt.body);
            self.exit_scope(saved_rep);
            self.builder
                .emit_terminator(TerminatorKind::Jump(dec_block), repeat_stmt.span);

            // Decrement: counter = counter - 1
            self.builder
                .enter_block(dec_block, "repeat_dec".to_string());
            let old_val = self.builder.emit_instruction(
                Op::Load(Value::Local(counter_local)),
                IRType::Int64,
                repeat_stmt.span,
            );
            let one = self.builder.emit_instruction(
                Op::Constant(techscript_ast::LiteralVal::Int(1)),
                IRType::Int64,
                repeat_stmt.span,
            );
            let new_val = self.builder.emit_instruction(
                Op::BinaryOp {
                    op: techscript_syntax::TokenKind::Minus,
                    left: Value::Temp(old_val),
                    right: Value::Temp(one),
                },
                IRType::Int64,
                repeat_stmt.span,
            );
            self.builder.emit_effect(
                Op::Store {
                    target: Value::Local(counter_local),
                    value: Value::Temp(new_val),
                },
                repeat_stmt.span,
            );
            self.builder
                .emit_terminator(TerminatorKind::Jump(cond_block), repeat_stmt.span);

            self.break_stack.pop();
            self.continue_stack.pop();
            self.loop_try_depths.pop();

            self.builder
                .enter_block(exit_block, "repeat_exit".to_string());
        } else {
            let cond_block = self.builder.new_block("repeat_cond".to_string());
            let body_block = self.builder.new_block("repeat_body".to_string());
            let exit_block = self.builder.new_block("repeat_exit".to_string());

            self.builder
                .emit_terminator(TerminatorKind::Jump(cond_block), repeat_stmt.span);

            // Cond: evaluate condition each iteration
            self.builder
                .enter_block(cond_block, "repeat_cond".to_string());
            let cond_val = self.lower_expression(&repeat_stmt.count);
            self.builder.emit_terminator(
                TerminatorKind::ConditionalJump {
                    cond: cond_val,
                    then_block: body_block,
                    else_block: exit_block,
                },
                repeat_stmt.span,
            );

            // Body
            self.break_stack.push(exit_block);
            self.continue_stack.push(cond_block);
            self.loop_try_depths.push(self.try_depth);

            self.builder
                .enter_block(body_block, "repeat_body".to_string());
            let saved_rep2 = self.enter_scope();
            self.lower_block(&repeat_stmt.body);
            self.exit_scope(saved_rep2);
            self.builder
                .emit_terminator(TerminatorKind::Jump(cond_block), repeat_stmt.span);

            self.break_stack.pop();
            self.continue_stack.pop();
            self.loop_try_depths.pop();

            self.builder
                .enter_block(exit_block, "repeat_exit".to_string());
        }
    }

    fn lower_try(&mut self, try_stmt: &techscript_ast::TryStmt) {
        // Lower try blocks as consecutive basic blocks
        let try_block = self.builder.new_block("try_body".to_string());
        let try_next = self.builder.new_block("try_next".to_string());
        let catch_block = self.builder.new_block("catch_body".to_string());
        let merge_block = self.builder.new_block("try_merge".to_string());

        let catch_var = self.builder.allocate_local(IRType::String);
        self.symbol_map.insert(
            try_stmt.catch_var.name.clone(),
            SymbolBinding::Local(catch_var, IRType::String),
        );

        self.builder.emit_effect(
            Op::Try {
                catch_block,
                catch_var,
            },
            try_stmt.span,
        );

        self.builder
            .emit_terminator(TerminatorKind::Jump(try_block), try_stmt.span);

        // Try Body
        self.builder.enter_block(try_block, "try_body".to_string());
        self.try_depth += 1;
        let saved_try = self.enter_scope();
        self.lower_block(&try_stmt.body);
        self.exit_scope(saved_try);
        self.try_depth -= 1;
        if !self.builder.has_terminator() {
            self.builder
                .emit_terminator(TerminatorKind::Jump(try_next), try_stmt.span);
        }

        // Try next (normal completion path — runs EndTry then jumps to merge)
        self.builder.enter_block(try_next, "try_next".to_string());
        self.builder.emit_effect(Op::EndTry, try_stmt.span);
        self.builder
            .emit_terminator(TerminatorKind::Jump(merge_block), try_stmt.span);

        // Catch Body
        self.builder
            .enter_block(catch_block, "catch_body".to_string());
        let saved_catch = self.enter_scope();
        self.lower_block(&try_stmt.catch_body);
        self.exit_scope(saved_catch);
        self.builder
            .emit_terminator(TerminatorKind::Jump(merge_block), try_stmt.span);

        // Merge
        self.builder
            .enter_block(merge_block, "try_merge".to_string());
    }
}

fn lookup_operator(op: &str) -> techscript_syntax::TokenKind {
    match op {
        "+" => techscript_syntax::TokenKind::Plus,
        "-" => techscript_syntax::TokenKind::Minus,
        "*" => techscript_syntax::TokenKind::Star,
        "/" => techscript_syntax::TokenKind::Slash,
        "//" => techscript_syntax::TokenKind::DoubleSlash,
        "**" => techscript_syntax::TokenKind::DoubleStar,
        "%" => techscript_syntax::TokenKind::Percent,
        "<" => techscript_syntax::TokenKind::Less,
        "<=" => techscript_syntax::TokenKind::LessEqual,
        ">" => techscript_syntax::TokenKind::Greater,
        ">=" => techscript_syntax::TokenKind::GreaterEqual,
        "==" => techscript_syntax::TokenKind::EqualEqual,
        "!=" => techscript_syntax::TokenKind::BangEqual,
        "===" => techscript_syntax::TokenKind::TripleEqual,
        "in" => techscript_syntax::TokenKind::In,
        "&&" | "and" => techscript_syntax::TokenKind::And,
        "||" | "or" => techscript_syntax::TokenKind::Or,
        "!" | "not" => techscript_syntax::TokenKind::Not,
        _ => techscript_syntax::lookup_keyword(op).unwrap_or(techscript_syntax::TokenKind::Plus),
    }
}

fn literal_val_to_string(lv: &LiteralVal) -> String {
    match lv {
        LiteralVal::Str(s) => s.clone(),
        LiteralVal::Int(i) => i.to_string(),
        LiteralVal::Float(f) => f.to_string(),
        LiteralVal::Bool(b) => b.to_string(),
        LiteralVal::None => "none".to_string(),
    }
}

fn collect_pattern_names(pattern: &Pattern, out: &mut HashSet<String>) {
    match pattern {
        Pattern::Single(id) => {
            out.insert(id.name.clone());
        }
        Pattern::Tuple(ids) | Pattern::List(ids) | Pattern::Struct(ids) => {
            for id in ids {
                out.insert(id.name.clone());
            }
        }
    }
}

fn collect_captured_in_block(block: &Block) -> HashSet<String> {
    let mut captured = HashSet::new();
    for stmt in &block.statements {
        collect_captured_in_stmt(stmt, &mut captured);
    }
    captured
}

fn collect_captured_in_stmt(stmt: &Statement, captured: &mut HashSet<String>) {
    match stmt {
        Statement::FuncDecl(decl) => {
            captured.extend(collect_free_vars_func(&decl.params, &decl.body));
        }
        Statement::VarDecl(decl) => collect_captured_in_expr(&decl.initializer, captured),
        Statement::ConstDecl(decl) => collect_captured_in_expr(&decl.initializer, captured),
        Statement::Block(b) => captured.extend(collect_captured_in_block(b)),
        Statement::Expression(e) => collect_captured_in_expr(&e.expression, captured),
        Statement::If(i) => {
            collect_captured_in_expr(&i.condition, captured);
            captured.extend(collect_captured_in_block(&i.body));
            for (cond, blk) in &i.else_ifs {
                collect_captured_in_expr(cond, captured);
                captured.extend(collect_captured_in_block(blk));
            }
            if let Some(ref e) = i.else_body {
                captured.extend(collect_captured_in_block(e));
            }
        }
        Statement::While(w) => {
            collect_captured_in_expr(&w.condition, captured);
            captured.extend(collect_captured_in_block(&w.body));
        }
        Statement::For(f) => {
            collect_captured_in_expr(&f.iterable, captured);
            captured.extend(collect_captured_in_block(&f.body));
        }
        Statement::Repeat(r) => {
            collect_captured_in_expr(&r.count, captured);
            captured.extend(collect_captured_in_block(&r.body));
        }
        Statement::Return(r) => {
            if let Some(ref v) = r.value {
                collect_captured_in_expr(v, captured);
            }
        }
        Statement::Throw(t) => collect_captured_in_expr(&t.value, captured),
        Statement::Try(t) => {
            captured.extend(collect_captured_in_block(&t.body));
            captured.extend(collect_captured_in_block(&t.catch_body));
        }
        Statement::Say(s) => collect_captured_in_expr(&s.value, captured),
        _ => {}
    }
}

fn collect_captured_in_expr(expr: &Expression, captured: &mut HashSet<String>) {
    match expr {
        Expression::Lambda(lam) => {
            captured.extend(collect_free_vars_func(&lam.params, &lam.body));
        }
        Expression::Binary(b) => {
            collect_captured_in_expr(&b.left, captured);
            collect_captured_in_expr(&b.right, captured);
        }
        Expression::Unary(u) => collect_captured_in_expr(&u.right, captured),
        Expression::Call(c) => {
            collect_captured_in_expr(&c.callee, captured);
            for a in &c.args {
                collect_captured_in_expr(a, captured);
            }
        }
        Expression::Assignment(a) => {
            collect_captured_in_expr(&a.target, captured);
            collect_captured_in_expr(&a.value, captured);
        }
        Expression::Group(g) => collect_captured_in_expr(g, captured),
        Expression::List(l) => {
            for i in &l.items {
                collect_captured_in_expr(i, captured);
            }
        }
        Expression::Map(m) => {
            for (k, v) in &m.entries {
                collect_captured_in_expr(k, captured);
                collect_captured_in_expr(v, captured);
            }
        }
        Expression::Member(m) => collect_captured_in_expr(&m.object, captured),
        Expression::Index(i) => {
            collect_captured_in_expr(&i.object, captured);
            collect_captured_in_expr(&i.index, captured);
        }
        Expression::Range(r) => {
            collect_captured_in_expr(&r.start, captured);
            collect_captured_in_expr(&r.end, captured);
        }
        Expression::FString(f) => {
            for p in &f.parts {
                if let techscript_ast::FStringPart::Expr(e) = p {
                    collect_captured_in_expr(e, captured);
                }
            }
        }
        _ => {}
    }
}

fn collect_free_vars_func(params: &[Parameter], body: &Block) -> HashSet<String> {
    let mut bound = HashSet::new();
    for p in params {
        bound.insert(p.name.name.clone());
    }
    let mut free = HashSet::new();
    collect_free_in_block(body, &mut bound, &mut free);
    free
}

fn collect_free_in_block(block: &Block, bound: &mut HashSet<String>, free: &mut HashSet<String>) {
    for stmt in &block.statements {
        collect_free_in_stmt(stmt, bound, free);
    }
}

fn collect_free_in_stmt(stmt: &Statement, bound: &mut HashSet<String>, free: &mut HashSet<String>) {
    match stmt {
        Statement::VarDecl(decl) => {
            collect_free_in_expr(&decl.initializer, bound, free);
            collect_pattern_names(&decl.pattern, bound);
        }
        Statement::ConstDecl(decl) => {
            collect_free_in_expr(&decl.initializer, bound, free);
            collect_pattern_names(&decl.pattern, bound);
        }
        Statement::FuncDecl(decl) => {
            bound.insert(decl.name.name.clone());
            for v in collect_free_vars_func(&decl.params, &decl.body) {
                if !bound.contains(&v) {
                    free.insert(v);
                }
            }
        }
        Statement::Block(b) => collect_free_in_block(b, bound, free),
        Statement::Expression(e) => collect_free_in_expr(&e.expression, bound, free),
        Statement::If(i) => {
            collect_free_in_expr(&i.condition, bound, free);
            collect_free_in_block(&i.body, bound, free);
            for (c, b) in &i.else_ifs {
                collect_free_in_expr(c, bound, free);
                collect_free_in_block(b, bound, free);
            }
            if let Some(ref e) = i.else_body {
                collect_free_in_block(e, bound, free);
            }
        }
        Statement::While(w) => {
            collect_free_in_expr(&w.condition, bound, free);
            collect_free_in_block(&w.body, bound, free);
        }
        Statement::For(f) => {
            collect_free_in_expr(&f.iterable, bound, free);
            bound.insert(f.item.name.clone());
            collect_free_in_block(&f.body, bound, free);
        }
        Statement::Repeat(r) => {
            collect_free_in_expr(&r.count, bound, free);
            collect_free_in_block(&r.body, bound, free);
        }
        Statement::Return(r) => {
            if let Some(ref v) = r.value {
                collect_free_in_expr(v, bound, free);
            }
        }
        Statement::Throw(t) => collect_free_in_expr(&t.value, bound, free),
        Statement::Try(t) => {
            collect_free_in_block(&t.body, bound, free);
            bound.insert(t.catch_var.name.clone());
            collect_free_in_block(&t.catch_body, bound, free);
        }
        Statement::Say(s) => collect_free_in_expr(&s.value, bound, free),
        _ => {}
    }
}

fn collect_free_in_expr(
    expr: &Expression,
    bound: &mut HashSet<String>,
    free: &mut HashSet<String>,
) {
    match expr {
        Expression::Identifier(id) => {
            if !bound.contains(&id.name) {
                free.insert(id.name.clone());
            }
        }
        Expression::Lambda(lam) => {
            for v in collect_free_vars_func(&lam.params, &lam.body) {
                if !bound.contains(&v) {
                    free.insert(v);
                }
            }
        }
        Expression::Binary(b) => {
            collect_free_in_expr(&b.left, bound, free);
            collect_free_in_expr(&b.right, bound, free);
        }
        Expression::Unary(u) => collect_free_in_expr(&u.right, bound, free),
        Expression::Call(c) => {
            collect_free_in_expr(&c.callee, bound, free);
            for a in &c.args {
                collect_free_in_expr(a, bound, free);
            }
        }
        Expression::Assignment(a) => {
            collect_free_in_expr(&a.value, bound, free);
            collect_free_in_expr(&a.target, bound, free);
        }
        Expression::Group(g) => collect_free_in_expr(g, bound, free),
        Expression::List(l) => {
            for i in &l.items {
                collect_free_in_expr(i, bound, free);
            }
        }
        Expression::Map(m) => {
            for (k, v) in &m.entries {
                collect_free_in_expr(k, bound, free);
                collect_free_in_expr(v, bound, free);
            }
        }
        Expression::Member(m) => collect_free_in_expr(&m.object, bound, free),
        Expression::Index(i) => {
            collect_free_in_expr(&i.object, bound, free);
            collect_free_in_expr(&i.index, bound, free);
        }
        Expression::Range(r) => {
            collect_free_in_expr(&r.start, bound, free);
            collect_free_in_expr(&r.end, bound, free);
        }
        Expression::FString(f) => {
            for p in &f.parts {
                if let techscript_ast::FStringPart::Expr(e) = p {
                    collect_free_in_expr(e, bound, free);
                }
            }
        }
        _ => {}
    }
}
