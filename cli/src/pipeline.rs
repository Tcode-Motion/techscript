//! # TechScript Compiler Driver — Stage Compilation Pipeline
//!
//! Wires together Lexer → Parser → Semantic → IR Lowering → Optimization → Bytecode
//! Emits CompilationEvents to the EventBus at each stage boundary.

use colored::Colorize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use techscript_bytecode::BytecodeModule;
use techscript_common::{FileId, SourceManager};
use techscript_runtime::RuntimeValue;

use crate::artifacts::{ArtifactManager, BuildManifest, BuildOutput};
use crate::cache::BuildCache;
use crate::config::EffectiveConfig;
use crate::diagnostics::{DiagnosticStats, RichDiagnostic};
use crate::events::EventBus;
use crate::logging::Logger;
use crate::profiler::TimingProfiler;

/// Build profiles configuration settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildProfile {
    Debug,
    Release,
    ReleaseFast,
    ReleaseSmall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionBackend {
    Interpreter,
    Vm,
    Native,
}

/// Helper to resolve target triple.
pub fn get_host_target_triple() -> String {
    #[cfg(feature = "llvm")]
    {
        techscript_llvm_backend::get_host_target_triple()
    }
    #[cfg(not(feature = "llvm"))]
    {
        "x86_64-pc-windows-msvc".to_string()
    }
}

/// Compilation pipeline options.
#[derive(Debug, Clone)]
pub struct PipelineOptions {
    pub profile: BuildProfile,
    pub backend: ExecutionBackend,
    pub emit_source_map: bool,
    pub emit_debug_symbols: bool,
    pub emit_compile_db: bool,
    pub emit_build_manifest: bool,
}

/// The result details of compiling a single unit.
#[derive(Debug, Clone)]
pub struct CompilationResult {
    pub file_id: FileId,
    pub path: PathBuf,
    pub bytecode: Option<BytecodeModule>,
    /// The optimized IR module, retained for the native (Cranelift) backend.
    pub ir_module: Option<techscript_ir::Module>,
    pub diagnostics: Vec<RichDiagnostic>,
    pub duration: Duration,
    pub from_cache: bool,
}

pub struct CompilationPipeline {
    pub source_manager: SourceManager,
    pub config: EffectiveConfig,
    pub cache: BuildCache,
    pub artifacts: ArtifactManager,
    pub events: EventBus,
    pub logger: Logger,
    pub profiler: TimingProfiler,
    pub runtime_config: Option<techscript_runtime::context::RuntimeConfig>,
    /// Optional interpreter debug session (trace / breakpoints / REPL).
    /// Only consumed by the interpreter backend branch of `execute`.
    pub debug_config: Option<techscript_interpreter::DebugConfig>,
}

impl CompilationPipeline {
    pub fn new(
        source_manager: SourceManager,
        config: EffectiveConfig,
        cache: BuildCache,
        artifacts: ArtifactManager,
        events: EventBus,
        logger: Logger,
        profiler: TimingProfiler,
    ) -> Self {
        Self {
            source_manager,
            config,
            cache,
            artifacts,
            events,
            logger,
            profiler,
            runtime_config: None,
            debug_config: None,
        }
    }

    /// Compiles a single source file.
    pub fn compile_unit(
        &mut self,
        path: &Path,
        opts: &PipelineOptions,
    ) -> anyhow::Result<CompilationResult> {
        let start = Instant::now();
        let source = std::fs::read_to_string(path)?;
        let fid = self
            .source_manager
            .add_file(path.to_path_buf(), source.clone());

        let mut reporter = techscript_errors::DiagnosticReporter::new();

        // Stage 1: Lexer
        self.events
            .emit(&crate::events::CompilationEvent::BeforeLex { path });
        let lex_start = Instant::now();
        let tokens = match techscript_lexer::lex(&source, &mut reporter) {
            Ok(toks) => toks,
            Err(diags) => {
                let rich_diags = diags
                    .iter()
                    .map(|d| RichDiagnostic::from_legacy(d, fid))
                    .collect();
                return Ok(CompilationResult {
                    file_id: fid,
                    path: path.to_path_buf(),
                    bytecode: None, ir_module: None,
                    diagnostics: rich_diags,
                    duration: start.elapsed(),
                    from_cache: false,
                });
            }
        };
        let lex_dur = lex_start.elapsed();
        self.events
            .emit(&crate::events::CompilationEvent::AfterLex {
                path,
                token_count: tokens.len(),
                duration: lex_dur,
            });

        // Stage 2: Parser
        self.events
            .emit(&crate::events::CompilationEvent::BeforeParse { path });
        let parse_start = Instant::now();
        let mut program = match techscript_parser::parse(&tokens, &mut reporter) {
            Ok(ast) => ast,
            Err(diags) => {
                let rich_diags = diags
                    .iter()
                    .map(|d| RichDiagnostic::from_legacy(d, fid))
                    .collect();
                return Ok(CompilationResult {
                    file_id: fid,
                    path: path.to_path_buf(),
                    bytecode: None, ir_module: None,
                    diagnostics: rich_diags,
                    duration: start.elapsed(),
                    from_cache: false,
                });
            }
        };
        let parse_dur = parse_start.elapsed();
        self.events
            .emit(&crate::events::CompilationEvent::AfterParse {
                path,
                node_count: program.statements.len(),
                duration: parse_dur,
            });

        // Resolve local `.txs` module imports relative to the script's directory
        if let Some(parent_dir) = path.parent() {
            let mut visited = std::collections::HashSet::new();
            resolve_local_imports(&mut program, parent_dir, &mut visited, &mut reporter);
        }

        // Stage 3: Semantic Analysis
        self.events
            .emit(&crate::events::CompilationEvent::BeforeSemantic { path });
        let sem_start = Instant::now();
        let checked = match techscript_semantic::analyze(program, &mut reporter) {
            Ok(chk) => chk,
            Err(diags) => {
                let rich_diags = diags
                    .iter()
                    .map(|d| RichDiagnostic::from_legacy(d, fid))
                    .collect();
                return Ok(CompilationResult {
                    file_id: fid,
                    path: path.to_path_buf(),
                    bytecode: None, ir_module: None,
                    diagnostics: rich_diags,
                    duration: start.elapsed(),
                    from_cache: false,
                });
            }
        };
        let sem_dur = sem_start.elapsed();
        self.events
            .emit(&crate::events::CompilationEvent::AfterSemantic {
                path,
                symbol_count: checked.symbols.scopes.len(),
                duration: sem_dur,
            });

        // Stage 4: IR Lowering
        self.events
            .emit(&crate::events::CompilationEvent::BeforeLowering { path });
        let lower_start = Instant::now();
        let lowered = techscript_ir::lower(&checked.program, "main");
        for diag in &lowered.diagnostics {
            reporter.report(diag.clone());
        }
        if reporter.has_errors() {
            let rich_diags = reporter
                .get_diagnostics()
                .iter()
                .map(|d| RichDiagnostic::from_legacy(d, fid))
                .collect();
            return Ok(CompilationResult {
                file_id: fid,
                path: path.to_path_buf(),
                bytecode: None, ir_module: None,
                diagnostics: rich_diags,
                duration: start.elapsed(),
                from_cache: false,
            });
        }
        let lower_dur = lower_start.elapsed();
        self.events
            .emit(&crate::events::CompilationEvent::AfterLowering {
                path,
                function_count: lowered.module.functions.len(),
                duration: lower_dur,
            });

        // Stage 5: Optimization
        self.events
            .emit(&crate::events::CompilationEvent::BeforeOptimize { path });
        let opt_start = Instant::now();
        let mut module = lowered.module;
        let mut opt_ctx = techscript_optimizer::OptimizationContext::new();
        opt_ctx.level = match opts.profile {
            BuildProfile::Debug => techscript_optimizer::OptimizationLevel::O1,
            BuildProfile::Release => techscript_optimizer::OptimizationLevel::O2,
            BuildProfile::ReleaseFast => techscript_optimizer::OptimizationLevel::O3,
            BuildProfile::ReleaseSmall => techscript_optimizer::OptimizationLevel::Os,
        };
        opt_ctx.debug_mode = matches!(opts.profile, BuildProfile::Debug);
        opt_ctx.size_mode = matches!(opts.profile, BuildProfile::ReleaseSmall);
        let opt_res = techscript_optimizer::optimize(&mut module, &opt_ctx);
        let opt_dur = opt_start.elapsed();
        self.events
            .emit(&crate::events::CompilationEvent::AfterOptimize {
                path,
                passes_run: if opt_res.changed { 1 } else { 0 },
                duration: opt_dur,
            });

        let ir_module = module.clone();

        // Stage 6: Bytecode Compilation
        self.events
            .emit(&crate::events::CompilationEvent::BeforeBytecode { path });
        let bc_start = Instant::now();
        let bytecode_module = techscript_bytecode::compile(&module);
        let bc_dur = bc_start.elapsed();
        self.events
            .emit(&crate::events::CompilationEvent::AfterBytecode {
                path,
                instruction_count: bytecode_module
                    .functions
                    .iter()
                    .map(|f| f.chunk.instructions.len())
                    .sum(),
                duration: bc_dur,
            });

        // Stage 7: Native Compilation (if requested)
        if opts.backend == ExecutionBackend::Native {
            // The Cranelift native backend compiles the retained IR module at
            // execution time (see `execute`), so there is nothing to emit
            // here. The LLVM AOT object emission below only applies when the
            // optional `llvm` feature is enabled (used by `tsc build`).
            #[cfg(not(feature = "llvm"))]
            {
                let _ = &module;
            }

            #[cfg(feature = "llvm")]
            {
                let opt_level = match opts.profile {
                    BuildProfile::Debug => {
                        techscript_llvm_backend::LLVMCodeGenOptLevel::LLVMCodeGenLevelNone
                    }
                    BuildProfile::Release => {
                        techscript_llvm_backend::LLVMCodeGenOptLevel::LLVMCodeGenLevelDefault
                    }
                    BuildProfile::ReleaseFast => {
                        techscript_llvm_backend::LLVMCodeGenOptLevel::LLVMCodeGenLevelAggressive
                    }
                    BuildProfile::ReleaseSmall => {
                        techscript_llvm_backend::LLVMCodeGenOptLevel::LLVMCodeGenLevelDefault
                    }
                };

                let llvm_opts = techscript_llvm_backend::LLVMBackendOptions {
                    target_triple: get_host_target_triple(),
                    opt_level,
                    debug_symbols: opts.emit_debug_symbols,
                };

                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                let out_dir = path.parent().unwrap_or(path).join("build");
                std::fs::create_dir_all(&out_dir)?;
                let obj_ext = if cfg!(windows) { "obj" } else { "o" };
                let obj_path = out_dir.join(format!("{}.{}", name, obj_ext));

                techscript_llvm_backend::LLVMBackend::compile(&module, &llvm_opts, &obj_path)
                    .map_err(|e| anyhow::anyhow!("LLVM Native Compilation failed: {}", e))?;
            }
        }

        let duration = start.elapsed();
        let rich_diags = reporter
            .get_diagnostics()
            .iter()
            .map(|d| RichDiagnostic::from_legacy(d, fid))
            .collect();

        Ok(CompilationResult {
            file_id: fid,
            path: path.to_path_buf(),
            bytecode: Some(bytecode_module),
            ir_module: Some(ir_module),
            diagnostics: rich_diags,
            duration,
            from_cache: false,
        })
    }

    /// Compiles an entire project using topological sorting.
    pub fn compile_project(
        &mut self,
        graph: &mut crate::project::ProjectBuildGraph,
        opts: &PipelineOptions,
    ) -> anyhow::Result<Vec<CompilationResult>> {
        self.events
            .emit(&crate::events::CompilationEvent::BuildStarted {
                unit_count: graph.units.len(),
            });

        // For simple project compilation, we delegate to the scheduler
        let scheduler = crate::scheduler::CompilationScheduler::new(self.config.parallel_jobs);
        let results = scheduler.compile_parallel(graph, self, opts)?;

        let mut stats = DiagnosticStats {
            files_compiled: results.len(),
            elapsed: results.iter().map(|r| r.duration).sum(),
            ..Default::default()
        };

        for res in &results {
            for diag in &res.diagnostics {
                stats.record(diag);
            }
        }

        self.events
            .emit(&crate::events::CompilationEvent::BuildFinished { stats: &stats });

        Ok(results)
    }

    /// Executes compiled result via interpreter, VM, or LLVM JIT.
    pub fn execute(
        &self,
        result: &CompilationResult,
        opts: &PipelineOptions,
    ) -> anyhow::Result<RuntimeValue> {
        match opts.backend {
            ExecutionBackend::Vm => {
                let bytecode = result.bytecode.as_ref().ok_or_else(|| {
                    anyhow::anyhow!("Cannot execute compiled unit: Compilation failed.")
                })?;
                // Run using VM with active runtime capability policy
                let rt_cfg = self.runtime_config.clone().unwrap_or_default();
                techscript_vm::run_with_config_and_span(bytecode.clone(), rt_cfg).map_err(
                    |(e, span)| {
                        let code = match &e {
                            techscript_vm::VMError::DivisionByZero => {
                                techscript_errors::ErrorCode::E1010
                            }
                            techscript_vm::VMError::TypeError(_) => {
                                techscript_errors::ErrorCode::E1011
                            }
                            techscript_vm::VMError::StackOverflow(_) => {
                                techscript_errors::ErrorCode::E1020
                            }
                            _ => techscript_errors::ErrorCode::E1011,
                        };
                        let raw_msg = match &e {
                            techscript_vm::VMError::TypeError(msg) => msg.clone(),
                            _ => e.to_string(),
                        };
                        let diag = techscript_errors::Diagnostic::new(
                            techscript_errors::DiagnosticLevel::Error,
                            code,
                            raw_msg,
                            span.unwrap_or_else(techscript_common::Span::dummy),
                        );
                        let rich = RichDiagnostic::from_legacy(&diag, result.file_id);
                        let renderer = crate::diagnostics::DiagnosticRenderer::auto_detect(
                            &self.source_manager,
                        );
                        renderer.emit(&rich);
                        anyhow::anyhow!("VM Runtime Error: {}", e)
                    },
                )
            }
            ExecutionBackend::Interpreter => {
                // Bridge to tree-walking interpreter
                let content = std::fs::read_to_string(&result.path)?;
                let mut rep = techscript_errors::DiagnosticReporter::new();
                let tokens = techscript_lexer::lex(&content, &mut rep)
                    .map_err(|_| anyhow::anyhow!("Interpreter lexer error"))?;
                let mut program = techscript_parser::parse(&tokens, &mut rep)
                    .map_err(|_| anyhow::anyhow!("Interpreter parsing error"))?;
                if let Some(parent_dir) = result.path.parent() {
                    let mut visited = std::collections::HashSet::new();
                    resolve_local_imports(&mut program, parent_dir, &mut visited, &mut rep);
                }
                let checked = techscript_semantic::analyze(program, &mut rep)
                    .map_err(|_| anyhow::anyhow!("Interpreter semantic analysis error"))?;
                let rt_cfg = self.runtime_config.clone().unwrap_or_default();
                let debug_cfg = self.debug_config.clone();
                let interp_res = std::thread::Builder::new()
                    .stack_size(16 * 1024 * 1024)
                    .spawn(move || {
                        techscript_interpreter::interpret_with_debug(checked, rt_cfg, debug_cfg)
                            .map(|v| {
                                if v == RuntimeValue::Null {
                                    None
                                } else {
                                    Some(v.to_string())
                                }
                            })
                            .map_err(|e| {
                                let code = match e.kind {
                                    techscript_runtime::error::RuntimeErrorKind::DivisionByZero => {
                                        techscript_errors::ErrorCode::E1010
                                    }
                                    techscript_runtime::error::RuntimeErrorKind::TypeMismatch { .. } => {
                                        techscript_errors::ErrorCode::E1011
                                    }
                                    techscript_runtime::error::RuntimeErrorKind::StackOverflow => {
                                        techscript_errors::ErrorCode::E1020
                                    }
                                    techscript_runtime::error::RuntimeErrorKind::IndexOutOfBounds => {
                                        techscript_errors::ErrorCode::E1050
                                    }
                                    _ => techscript_errors::ErrorCode::E1011,
                                };
                                (code, e.message, e.span)
                            })
                    })
                    .map_err(|e| anyhow::anyhow!("Failed to spawn interpreter thread: {}", e))?
                    .join()
                    .map_err(|_| anyhow::anyhow!("Interpreter thread panicked"))?;

                match interp_res {
                    Ok(Some(s)) => Ok(RuntimeValue::Str(s)),
                    Ok(None) => Ok(RuntimeValue::Null),
                    Err((code, message, span)) => {
                        let diag = techscript_errors::Diagnostic::new(
                            techscript_errors::DiagnosticLevel::Error,
                            code,
                            message.clone(),
                            span.unwrap_or_else(techscript_common::Span::dummy),
                        );
                        let rich = RichDiagnostic::from_legacy(&diag, result.file_id);
                        let renderer = crate::diagnostics::DiagnosticRenderer::auto_detect(
                            &self.source_manager,
                        );
                        renderer.emit(&rich);
                        Err(anyhow::anyhow!("Interpreter Runtime Error: {}", message))
                    }
                }
            }
            ExecutionBackend::Native => {
                // Cranelift JIT over the retained IR module. Modules using
                // constructs the native backend does not implement yet fall
                // back to the VM as a whole (never a partial native run).
                let module = result.ir_module.as_ref().ok_or_else(|| {
                    anyhow::anyhow!("Cannot execute compiled unit: Compilation failed.")
                })?;
                let rt_cfg = self.runtime_config.clone().unwrap_or_default();
                match techscript_native_backend::execute_module(module, rt_cfg) {
                    Ok(v) => Ok(v),
                    Err(techscript_native_backend::NativeError::Unsupported(reasons)) => {
                        eprintln!(
                            "Note: native backend does not support this program yet ({}); running on the VM instead.",
                            reasons.join("; ")
                        );
                        let vm_opts = PipelineOptions {
                            backend: ExecutionBackend::Vm,
                            ..opts.clone()
                        };
                        self.execute(result, &vm_opts)
                    }
                    Err(techscript_native_backend::NativeError::Runtime(e)) => {
                        let code = match e.kind {
                            techscript_native_backend::NativeErrorKind::DivisionByZero => {
                                techscript_errors::ErrorCode::E1010
                            }
                            techscript_native_backend::NativeErrorKind::TypeError => {
                                techscript_errors::ErrorCode::E1011
                            }
                            techscript_native_backend::NativeErrorKind::StackOverflow => {
                                techscript_errors::ErrorCode::E1020
                            }
                            techscript_native_backend::NativeErrorKind::Runtime => {
                                techscript_errors::ErrorCode::E1011
                            }
                        };
                        let diag = techscript_errors::Diagnostic::new(
                            techscript_errors::DiagnosticLevel::Error,
                            code,
                            e.message.clone(),
                            techscript_common::Span::dummy(),
                        );
                        let rich = RichDiagnostic::from_legacy(&diag, result.file_id);
                        let renderer = crate::diagnostics::DiagnosticRenderer::auto_detect(
                            &self.source_manager,
                        );
                        renderer.emit(&rich);
                        Err(anyhow::anyhow!("Native Runtime Error: {}", e.message))
                    }
                    Err(techscript_native_backend::NativeError::Compile(m)) => {
                        Err(anyhow::anyhow!("Native compilation failed: {}", m))
                    }
                }
            }
        }
    }

    /// Fast semantic analysis only check.
    pub fn check_unit(&mut self, path: &Path) -> anyhow::Result<Vec<RichDiagnostic>> {
        let source = std::fs::read_to_string(path)?;
        let fid = self
            .source_manager
            .add_file(path.to_path_buf(), source.clone());
        let mut reporter = techscript_errors::DiagnosticReporter::new();

        let tokens = match techscript_lexer::lex(&source, &mut reporter) {
            Ok(t) => t,
            Err(diags) => {
                return Ok(diags
                    .iter()
                    .map(|d| RichDiagnostic::from_legacy(d, fid))
                    .collect())
            }
        };

        let mut program = match techscript_parser::parse(&tokens, &mut reporter) {
            Ok(p) => p,
            Err(diags) => {
                return Ok(diags
                    .iter()
                    .map(|d| RichDiagnostic::from_legacy(d, fid))
                    .collect())
            }
        };

        if let Some(parent_dir) = path.parent() {
            let mut visited = std::collections::HashSet::new();
            resolve_local_imports(&mut program, parent_dir, &mut visited, &mut reporter);
        }

        let _ = techscript_semantic::analyze(program, &mut reporter);

        let diags = reporter
            .get_diagnostics()
            .iter()
            .map(|d| RichDiagnostic::from_legacy(d, fid))
            .collect();
        Ok(diags)
    }
}

fn resolve_local_imports(
    program: &mut techscript_ast::Program,
    base_dir: &Path,
    visited: &mut std::collections::HashSet<std::path::PathBuf>,
    reporter: &mut techscript_errors::DiagnosticReporter,
) {
    use techscript_ast::{
        Expression, LiteralExpr, LiteralVal, MapExpr, Pattern, Statement, VarDecl,
    };
    use techscript_common::{Ident, NodeId, Span};

    let mut new_statements = Vec::new();
    let mut id_counter: u32 = 900_000;
    let mut next_id = || {
        id_counter += 1;
        NodeId(id_counter)
    };

    for stmt in std::mem::take(&mut program.statements) {
        if let Statement::Import(ref imp) = stmt {
            let mod_dot = imp
                .path
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>()
                .join(".");
            let is_stdlib = {
                let reg = techscript_stdlib::StdlibRegistry::new();
                reg.get_module(&format!("std.{}", mod_dot)).is_some()
                    || reg.get_module(&mod_dot).is_some()
            };
            if is_stdlib {
                new_statements.push(stmt);
                continue;
            }
            let rel = imp
                .path
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>()
                .join(std::path::MAIN_SEPARATOR_STR);
            let candidate = base_dir.join(format!("{}.txs", rel));
            if candidate.exists() {
                let canon = candidate
                    .canonicalize()
                    .unwrap_or_else(|_| candidate.clone());
                if visited.insert(canon.clone()) {
                    if let Ok(src) = std::fs::read_to_string(&candidate) {
                        if let Ok(toks) = techscript_lexer::lex(&src, reporter) {
                            if let Ok(mut sub_prog) = techscript_parser::parse(&toks, reporter) {
                                let sub_dir = candidate.parent().unwrap_or(base_dir);
                                resolve_local_imports(&mut sub_prog, sub_dir, visited, reporter);

                                let mod_name = imp
                                    .path
                                    .last()
                                    .map(|i| i.name.clone())
                                    .unwrap_or_else(|| "mod".to_string());
                                let bind_name = imp
                                    .symbols
                                    .as_ref()
                                    .and_then(|s| s.first())
                                    .map(|i| i.name.clone())
                                    .unwrap_or_else(|| mod_name.clone());

                                let mut map_entries = Vec::new();
                                for sub_stmt in sub_prog.statements {
                                    match sub_stmt {
                                        Statement::FuncDecl(mut f) => {
                                            let orig_name = f.name.name.clone();
                                            let prefixed =
                                                format!("__mod_{}_{}", mod_name, orig_name);
                                            f.name.name = prefixed.clone();
                                            new_statements.push(Statement::FuncDecl(f));
                                            map_entries.push((
                                                Expression::Literal(LiteralExpr::new(
                                                    next_id(),
                                                    LiteralVal::Str(orig_name),
                                                    imp.span,
                                                )),
                                                Expression::Identifier(Ident::new(
                                                    prefixed, imp.span,
                                                )),
                                            ));
                                        }
                                        other => new_statements.push(other),
                                    }
                                }
                                let mod_map =
                                    Expression::Map(MapExpr::new(next_id(), map_entries, imp.span));
                                let var_decl = VarDecl::new(
                                    next_id(),
                                    Pattern::Single(Ident::new(bind_name, imp.span)),
                                    None,
                                    mod_map,
                                    imp.span,
                                );
                                new_statements.push(Statement::VarDecl(var_decl));
                            }
                        }
                    }
                }
                continue;
            }
        }
        new_statements.push(stmt);
    }

    program.statements = new_statements;
}
