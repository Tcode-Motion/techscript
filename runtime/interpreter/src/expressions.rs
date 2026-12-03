use crate::control_flow::{EvalResult, ExecResult};
use crate::interpreter::Interpreter;
use crate::operations::{eval_binary, eval_unary};
use crate::visitor::AstVisitor;
use indexmap::IndexMap;
use std::cell::RefCell;
use std::rc::Rc;
use techscript_ast::{Expression, FStringPart, LiteralVal};
use techscript_runtime::{
    list_get, list_set, map_get, map_set, RuntimeError, RuntimeErrorKind, RuntimeValue,
};

impl AstVisitor for Interpreter {
    fn visit_statement(&mut self, stmt: &techscript_ast::Statement) -> ExecResult {
        self.execute_statement(stmt)
    }

    fn visit_expression(&mut self, expr: &Expression) -> EvalResult {
        match expr {
            Expression::Literal(lit) => self.eval_literal(lit),
            Expression::Identifier(ident) => self.eval_identifier(ident),
            Expression::Unary(un) => self.eval_unary_expr(un),
            Expression::Binary(bin) => self.eval_binary_expr(bin),
            Expression::Assignment(assign) => self.eval_assignment_expr(assign),
            Expression::Group(inner) => self.visit_expression(inner),
            Expression::List(list) => self.eval_list(list),
            Expression::Map(map) => self.eval_map(map),
            Expression::FString(fstr) => self.eval_fstring(fstr),
            Expression::Call(call) => self.eval_call(call),
            Expression::Member(mem) => self.eval_member_expr(mem),
            Expression::Index(idx) => self.eval_index_expr(idx),
            Expression::New(new_expr) => self.eval_new(new_expr),
            Expression::Range(range) => self.eval_range(range),
            Expression::Ask(ask) => self.eval_ask(ask),
            Expression::Lambda(lambda) => self.eval_lambda(lambda),
        }
    }
}

impl Interpreter {
    fn eval_literal(&self, lit: &techscript_ast::LiteralExpr) -> EvalResult {
        match &lit.value {
            LiteralVal::Int(i) => Ok(RuntimeValue::Int(*i)),
            LiteralVal::Float(f) => Ok(RuntimeValue::Float(*f)),
            LiteralVal::Str(s) => Ok(RuntimeValue::Str(s.clone())),
            LiteralVal::Bool(b) => Ok(RuntimeValue::Bool(*b)),
            LiteralVal::None => Ok(RuntimeValue::Null),
        }
    }

    fn eval_identifier(&self, ident: &techscript_ast::Ident) -> EvalResult {
        let name = &ident.name;
        if name == "self" {
            return self.env.borrow().lookup("self");
        }
        self.env.borrow().lookup(name)
    }

    fn eval_unary_expr(&mut self, un: &techscript_ast::UnaryExpr) -> EvalResult {
        let right_val = self.visit_expression(&un.right)?;
        eval_unary(&un.op, right_val)
    }

    fn eval_binary_expr(&mut self, bin: &techscript_ast::BinaryExpr) -> EvalResult {
        // Handle short-circuiting logical operators
        if bin.op == "and" || bin.op == "&&" {
            let left_val = self.visit_expression(&bin.left)?;
            if !left_val.is_truthy() {
                return Ok(left_val);
            }
            return self.visit_expression(&bin.right);
        }
        if bin.op == "or" || bin.op == "||" {
            let left_val = self.visit_expression(&bin.left)?;
            if left_val.is_truthy() {
                return Ok(left_val);
            }
            return self.visit_expression(&bin.right);
        }
        if bin.op == "??" {
            let left_val = self.visit_expression(&bin.left)?;
            if left_val != RuntimeValue::Null {
                return Ok(left_val);
            }
            return self.visit_expression(&bin.right);
        }
        if bin.op == "?." {
            let left_val = self.visit_expression(&bin.left)?;
            if left_val == RuntimeValue::Null {
                return Ok(RuntimeValue::Null);
            }
            // Evaluate RHS with left_val context
            return self.eval_optional_chain(left_val, &bin.right);
        }

        let left_val = self.visit_expression(&bin.left)?;
        let right_val = self.visit_expression(&bin.right)?;
        eval_binary(&bin.op, left_val, right_val)
    }

    fn eval_assignment_expr(&mut self, assign: &techscript_ast::AssignmentExpr) -> EvalResult {
        let value_val = self.visit_expression(&assign.value)?;
        self.eval_assignment(&assign.target, &assign.op, value_val, assign.span)
    }

    fn eval_list(&mut self, list: &techscript_ast::ListExpr) -> EvalResult {
        let mut items = Vec::new();
        for expr in &list.items {
            items.push(self.visit_expression(expr)?);
        }
        Ok(RuntimeValue::List {
            items: Rc::new(RefCell::new(items)),
            is_const: false,
        })
    }

    fn eval_map(&mut self, map: &techscript_ast::MapExpr) -> EvalResult {
        let mut entries = IndexMap::new();
        for (k_expr, v_expr) in &map.entries {
            let k_val = self.visit_expression(k_expr)?;
            let k_str = k_val.try_into_string()?;
            let v_val = self.visit_expression(v_expr)?;
            entries.insert(k_str, v_val);
        }
        Ok(RuntimeValue::Map {
            entries: Rc::new(RefCell::new(entries)),
            is_const: false,
                module_name: None,
        })
    }

    fn eval_fstring(&mut self, fstr: &techscript_ast::FStringExpr) -> EvalResult {
        let mut result = String::new();
        for part in &fstr.parts {
            match part {
                FStringPart::Literal(s) => result.push_str(s),
                FStringPart::Expr(expr) => {
                    let val = self.visit_expression(expr)?;
                    result.push_str(&val.to_string());
                }
            }
        }
        Ok(RuntimeValue::Str(result))
    }

    fn eval_call(&mut self, call: &techscript_ast::CallExpr) -> EvalResult {
        if let Expression::Identifier(ref ident) = *call.callee {
            if ident.name == "env" {
                let arg = self.visit_expression(&call.args[0])?;
                let std_val = self.env.borrow().lookup("std")?;
                let env_val = self.eval_member_access(std_val, "env", call.span)?;
                let get_val = self.eval_member_access(env_val, "get", call.span)?;
                if let RuntimeValue::Function(func) = get_val {
                    return func.call(&mut self.ctx, vec![arg]);
                }
            } else if ident.name == "file" {
                let arg = self.visit_expression(&call.args[0])?;
                let std_val = self.env.borrow().lookup("std")?;
                let file_val = self.eval_member_access(std_val, "file", call.span)?;
                let read_val = self.eval_member_access(file_val, "read", call.span)?;
                if let RuntimeValue::Function(func) = read_val {
                    return func.call(&mut self.ctx, vec![arg]);
                }
            } else if ident.name == "json" {
                let arg = self.visit_expression(&call.args[0])?;
                let std_val = self.env.borrow().lookup("std")?;
                let file_val = self.eval_member_access(std_val.clone(), "file", call.span)?;
                let read_val = self.eval_member_access(file_val, "read", call.span)?;
                let content = if let RuntimeValue::Function(func) = read_val {
                    func.call(&mut self.ctx, vec![arg])?
                } else {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::InvalidOperation("file.read not found".to_string()),
                        Some(call.span),
                        None,
                    ));
                };
                let json_val = self.eval_member_access(std_val, "json", call.span)?;
                let parse_val = self.eval_member_access(json_val, "parse", call.span)?;
                if let RuntimeValue::Function(func) = parse_val {
                    return func.call(&mut self.ctx, vec![content]);
                }
            }
        }
        let callee_val = self.visit_expression(&call.callee)?;
        let mut args = Vec::new();
        for arg_expr in &call.args {
            args.push(self.visit_expression(arg_expr)?);
        }

        if let RuntimeValue::Function(func) = callee_val {
            if !func.accepts_arity(args.len())
                && func.name() != "assert"
                && func.name() != "exit"
                && func.name() != "print"
                && func.name() != "println"
                && func.name() != "info"
                && func.name() != "warn"
                && func.name() != "error"
                && func.name() != "debug"
            {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::ArityMismatch {
                        expected: func.arity(),
                        found: args.len(),
                    },
                    Some(call.span),
                    None,
                ));
            }
            // Prevent stack overflows
            if self.call_stack.len() >= self.ctx.config.max_recursion_depth {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::StackOverflow,
                    Some(call.span),
                    None,
                ));
            }
            if func.name() == "main" {
                self.main_invoked = true;
            }
            self.call_stack.push(crate::control_flow::CallFrame::new(
                func.name().to_string(),
                Some(call.span),
            ));
            let res = func.call(&mut self.ctx, args);
            self.call_stack.pop();
            res
        } else {
            Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "function".to_string(),
                    found: callee_val.runtime_type().to_string(),
                },
                Some(call.span),
                None,
            ))
        }
    }

    fn eval_member_expr(&mut self, mem: &techscript_ast::MemberExpr) -> EvalResult {
        let obj_val = self.visit_expression(&mem.object)?;
        self.eval_member_access(obj_val, &mem.member.name, mem.span)
    }

    fn eval_index_expr(&mut self, idx: &techscript_ast::IndexExpr) -> EvalResult {
        let obj_val = self.visit_expression(&idx.object)?;
        let idx_val = self.visit_expression(&idx.index)?;
        self.eval_index_access(&obj_val, &idx_val, idx.span)
    }

    fn eval_new(&mut self, new_expr: &techscript_ast::NewExpr) -> EvalResult {
        // Instantiate model constructor
        let model_name = &new_expr.class_name.name;
        let ctor_val = self.env.borrow().lookup(model_name)?;
        let mut args = Vec::new();
        for arg in &new_expr.args {
            args.push(self.visit_expression(arg)?);
        }

        if let RuntimeValue::Function(func) = ctor_val {
            func.call(&mut self.ctx, args)
        } else {
            Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "model constructor".to_string(),
                    found: ctor_val.runtime_type().to_string(),
                },
                Some(new_expr.span),
                None,
            ))
        }
    }

    fn eval_range(&mut self, range: &techscript_ast::RangeExpr) -> EvalResult {
        let start_val = self.visit_expression(&range.start)?;
        let end_val = self.visit_expression(&range.end)?;
        let start = start_val.try_into_int()?;
        let end = end_val.try_into_int()?;
        // v1.0.8 defines `..` as inclusive (1..5 → 1,2,3,4,5).
        // `..=` is accepted as an explicit alias with the same semantics.
        // Both tokens produce an inclusive range — always add 1 for the
        // exclusive Rust range iterator.
        let final_end = end.saturating_add(1);
        let list = (start..final_end)
            .map(RuntimeValue::Int)
            .collect::<Vec<_>>();
        Ok(RuntimeValue::List {
            items: Rc::new(RefCell::new(list)),
            is_const: false,
        })
    }

    fn eval_ask(&mut self, ask: &techscript_ast::AskExpr) -> EvalResult {
        let prompt_val = self.visit_expression(&ask.prompt)?;
        let ask_fn = self.ctx.registry.lookup("ask").ok_or_else(|| {
            crate::RuntimeError::new(
                crate::RuntimeErrorKind::UndefinedVariable("ask".to_string()),
                None,
                None,
            )
        })?;
        ask_fn.call(&mut self.ctx, vec![prompt_val])
    }

    fn eval_lambda(&mut self, lambda: &techscript_ast::LambdaExpr) -> EvalResult {
        // Create a UserFunction representing the lambda and return it
        let mut params = Vec::new();
        for param in &lambda.params {
            params.push(param.name.name.clone());
        }
        let user_func = techscript_runtime::UserFunction {
            name: "lambda".to_string(),
            params,
            body: techscript_runtime::FunctionBody::Ast(lambda.body.clone()),
            closure: Rc::clone(&self.env),
        };
        Ok(RuntimeValue::Function(Rc::new(
            self.bridge_user_function(user_func),
        )))
    }

    pub(crate) fn eval_member_access(
        &mut self,
        obj_val: RuntimeValue,
        member: &str,
        span: techscript_common::Span,
    ) -> EvalResult {
        if let RuntimeValue::Str(message) = &obj_val {
            if member == "message" {
                return Ok(RuntimeValue::Str(message.clone()));
            }
        }
        match obj_val {
            RuntimeValue::StructInstance(inst) => {
                if let Some(val) = inst.borrow().fields.get(member) {
                    Ok(val.clone())
                } else {
                    Ok(RuntimeValue::Null)
                }
            }
            RuntimeValue::ModelInstance(inst) => {
                if let Some(val) = inst.borrow().fields.get(member) {
                    Ok(val.clone())
                } else {
                    Err(RuntimeError::new(
                        RuntimeErrorKind::MemberNotFound(member.to_string()),
                        Some(span),
                        None,
                    ))
                }
            }
            RuntimeValue::Map {
                entries,
                module_name,
                ..
            } => {
                if let Some(val) = entries.borrow().get(member) {
                    Ok(val.clone())
                } else if let Some(mod_name) = module_name {
                    let mut available: Vec<String> = entries.borrow().keys().cloned().collect();
                    available.sort();
                    Err(RuntimeError::new(
                        RuntimeErrorKind::MemberNotFound(format!(
                            "Module '{}' has no export '{}'. Available exports: {}",
                            mod_name,
                            member,
                            available.join(", ")
                        )),
                        Some(span),
                        None,
                    ))
                } else {
                    Ok(RuntimeValue::Null)
                }
            }
            RuntimeValue::Shared(arc) => match member {
                "get" | "set" | "add" => Ok(RuntimeValue::Function(Rc::new(
                    techscript_runtime::value::BoundSharedMethod {
                        shared: std::sync::Arc::clone(&arc),
                        method: member.to_string(),
                    },
                ))),
                other => Err(RuntimeError::new(
                    RuntimeErrorKind::MemberNotFound(format!(
                        "Shared value has no method '{}'",
                        other
                    )),
                    Some(span),
                    None,
                )),
            },
            other => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "struct, model, or map".to_string(),
                    found: other.runtime_type().to_string(),
                },
                Some(span),
                None,
            )),
        }
    }

    fn eval_index_access(
        &mut self,
        obj_val: &RuntimeValue,
        idx_val: &RuntimeValue,
        span: techscript_common::Span,
    ) -> EvalResult {
        match obj_val {
            RuntimeValue::List { .. } => {
                if let RuntimeValue::List { items, .. } = idx_val {
                    return techscript_runtime::collections::slice_get(&obj_val, &items.borrow())
                        .map_err(|mut e| {
                            e.span = Some(span);
                            e
                        });
                }
                let idx = idx_val.try_into_strict_int().map_err(|mut e| {
                    e.span = Some(span);
                    e
                })?;
                list_get(&obj_val, idx).map_err(|mut e| {
                    e.span = Some(span);
                    e
                })
            }
            RuntimeValue::Str(_) => {
                if let RuntimeValue::List { items, .. } = idx_val {
                    return techscript_runtime::collections::slice_get(&obj_val, &items.borrow())
                        .map_err(|mut e| {
                            e.span = Some(span);
                            e
                        });
                }
                let idx = idx_val.try_into_strict_int().map_err(|mut e| {
                    e.span = Some(span);
                    e
                })?;
                list_get(&obj_val, idx).map_err(|mut e| {
                    e.span = Some(span);
                    e
                })
            }
            RuntimeValue::Map { .. } => {
                let key = idx_val.try_into_map_key().map_err(|mut e| {
                    e.span = Some(span);
                    e
                })?;
                map_get(&obj_val, &key).map_err(|mut e| {
                    e.span = Some(span);
                    e
                })
            }
            RuntimeValue::Tuple(elements) => {
                let idx = idx_val.try_into_strict_int().map_err(|mut e| {
                    e.span = Some(span);
                    e
                })?;
                let len = elements.len() as i64;
                let final_idx = if idx < 0 { len + idx } else { idx };
                if final_idx < 0 || final_idx >= len {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::IndexOutOfBounds,
                        Some(span),
                        None,
                    ));
                }
                Ok(elements[final_idx as usize].clone())
            }
            other => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "list, map, or tuple".to_string(),
                    found: other.runtime_type().to_string(),
                },
                Some(span),
                None,
            )),
        }
    }

    fn eval_assignment(
        &mut self,
        target: &Expression,
        op: &str,
        value_val: RuntimeValue,
        span: techscript_common::Span,
    ) -> EvalResult {
        match target {
            Expression::Identifier(ident) => {
                let name = &ident.name;
                let is_direct_assign = matches!(op, "=" | "is" | "becomes" | "be");
                let final_val = if is_direct_assign {
                    value_val
                } else {
                    let current = self.env.borrow().lookup(name)?;
                    let basic_op = &op[0..op.len() - 1]; // e.g. "+=" -> "+"
                    eval_binary(basic_op, current, value_val)?
                };
                if op == "is" {
                    self.env
                        .borrow_mut()
                        .define(name.to_string(), final_val.clone(), false);
                } else {
                    self.env
                        .borrow_mut()
                        .assign(name, final_val.clone())
                        .map_err(|mut e| {
                            e.span = Some(span);
                            e
                        })?;
                }
                Ok(final_val)
            }
            Expression::Index(idx) => {
                let obj_val = self.visit_expression(&idx.object)?;
                let idx_val = self.visit_expression(&idx.index)?;
                let is_direct_assign = matches!(op, "=" | "is" | "becomes" | "be");
                let final_val = if is_direct_assign {
                    value_val
                } else {
                    let current = self.eval_index_access(&obj_val, &idx_val, span)?;
                    let basic_op = &op[0..op.len() - 1];
                    eval_binary(basic_op, current, value_val)?
                };

                match obj_val {
                    RuntimeValue::List { .. } => {
                        let i = idx_val.try_into_strict_int().map_err(|mut e| {
                            e.span = Some(span);
                            e
                        })?;
                        list_set(&obj_val, i, final_val.clone()).map_err(|mut e| {
                            e.span = Some(span);
                            e
                        })?;
                    }
                    RuntimeValue::Map { .. } => {
                        let k = idx_val.try_into_map_key().map_err(|mut e| {
                            e.span = Some(span);
                            e
                        })?;
                        map_set(&obj_val, k, final_val.clone()).map_err(|mut e| {
                            e.span = Some(span);
                            e
                        })?;
                    }
                    _ => {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::TypeMismatch {
                                expected: "mutable list or map".to_string(),
                                found: obj_val.runtime_type().to_string(),
                            },
                            Some(span),
                            None,
                        ))
                    }
                }
                Ok(final_val)
            }
            Expression::Member(mem) => {
                let obj_val = self.visit_expression(&mem.object)?;
                let is_direct_assign = matches!(op, "=" | "is" | "becomes" | "be");
                let final_val = if is_direct_assign {
                    value_val
                } else {
                    let current =
                        self.eval_member_access(obj_val.clone(), &mem.member.name, span)?;
                    let basic_op = &op[0..op.len() - 1];
                    eval_binary(basic_op, current, value_val)?
                };

                match obj_val {
                    RuntimeValue::StructInstance(ref inst) => {
                        if inst.borrow().is_const {
                            return Err(RuntimeError::new(
                                RuntimeErrorKind::InvalidOperation(
                                    "Cannot mutate const struct".to_string(),
                                ),
                                Some(span),
                                None,
                            ));
                        }
                        inst.borrow_mut()
                            .fields
                            .insert(mem.member.name.clone(), final_val.clone());
                    }
                    RuntimeValue::ModelInstance(ref inst) => {
                        inst.borrow_mut()
                            .fields
                            .insert(mem.member.name.clone(), final_val.clone());
                    }
                    RuntimeValue::Map {
                        ref entries,
                        is_const,
                        ..
                    } => {
                        if is_const {
                            return Err(RuntimeError::new(
                                RuntimeErrorKind::InvalidOperation(
                                    "Cannot mutate const map".to_string(),
                                ),
                                Some(span),
                                None,
                            ));
                        }
                        entries
                            .borrow_mut()
                            .insert(mem.member.name.clone(), final_val.clone());
                    }
                    _ => {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::TypeMismatch {
                                expected: "struct, model, or map".to_string(),
                                found: obj_val.runtime_type().to_string(),
                            },
                            Some(span),
                            None,
                        ))
                    }
                }
                Ok(final_val)
            }
            _ => Err(RuntimeError::new(
                RuntimeErrorKind::InvalidOperation("Invalid assignment target".to_string()),
                Some(span),
                None,
            )),
        }
    }

    fn eval_optional_chain(&mut self, left_val: RuntimeValue, right: &Expression) -> EvalResult {
        match right {
            Expression::Identifier(ident) => {
                // e.g. a ?. b
                self.eval_member_access(left_val, &ident.name, ident.span)
            }
            Expression::Member(mem) => {
                // nested access: e.g. a ?. b.c
                // Evaluate left side of MemberExpr first under LeftVal
                let intermediate = self.eval_optional_chain(left_val, &mem.object)?;
                self.eval_member_access(intermediate, &mem.member.name, mem.span)
            }
            Expression::Index(idx) => {
                // e.g. a ?. [idx]
                let idx_val = self.visit_expression(&idx.index)?;
                self.eval_index_access(&left_val, &idx_val, idx.span)
            }
            Expression::Call(call) => {
                // Method call: e.g. a ?. greet() or a ?. b.greet()
                // Let's resolve callee
                let method_val = self.eval_optional_chain(left_val, &call.callee)?;
                let mut args = Vec::new();
                for arg in &call.args {
                    args.push(self.visit_expression(arg)?);
                }
                if let RuntimeValue::Function(func) = method_val {
                    func.call(&mut self.ctx, args)
                } else {
                    Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch {
                            expected: "method".to_string(),
                            found: method_val.runtime_type().to_string(),
                        },
                        Some(call.span),
                        None,
                    ))
                }
            }
            _ => self.visit_expression(right),
        }
    }
}
