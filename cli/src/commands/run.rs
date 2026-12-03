//! # tsc run Command
//!
//! Compiles and executes a source file or project.
//! Supports watch mode, timing/memory profiler, and backend selection.

use crate::artifacts::ArtifactManager;
use crate::cache::BuildCache;
use crate::config::{CliConfig, ConfigManager};
use crate::events::EventBus;
use crate::exit_code::ExitCode;
use crate::logging::{LogFormat, LogLevel, Logger};
use crate::pipeline::{BuildProfile, CompilationPipeline, ExecutionBackend, PipelineOptions};
use crate::profiler::TimingProfiler;
use crate::watch::FileWatcher;
use colored::Colorize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct RunPermissions {
    pub allow_read: bool,
    pub allow_read_path: Option<String>,
    pub allow_write: bool,
    pub allow_write_path: Option<String>,
    pub allow_net: bool,
    pub allow_env: bool,
    pub allow_run: bool,
    pub allow_all: bool,
    pub max_steps: Option<usize>,
    pub script_args: Vec<String>,
}

fn find_manifest_dir(start: &Path) -> Option<PathBuf> {
    let mut cur = if start.is_file() {
        start.parent()?
    } else {
        start
    };
    loop {
        if cur.join("techscript.toml").exists()
            || cur.join("tech.toml").exists()
            || cur.join("webforge.toml").exists()
            || cur.join("appforge.toml").exists()
        {
            return Some(cur.to_path_buf());
        }
        match cur.parent() {
            Some(p) => cur = p,
            None => return None,
        }
    }
}

pub fn execute(
    file_path: &str,
    profile_str: Option<&str>,
    backend_str: Option<&str>,
    watch: bool,
    time: bool,
    verbose: bool,
    native: bool,
    show_return: bool,
    debug: bool,
    double_click: bool,
) -> ExitCode {
    execute_with_perms(
        file_path,
        profile_str,
        backend_str,
        watch,
        time,
        verbose,
        native,
        show_return,
        debug,
        double_click,
        RunPermissions::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn execute_with_perms(
    file_path: &str,
    profile_str: Option<&str>,
    backend_str: Option<&str>,
    watch: bool,
    time: bool,
    verbose: bool,
    native: bool,
    show_return: bool,
    debug: bool,
    double_click: bool,
    perms: RunPermissions,
) -> ExitCode {
    let path = PathBuf::from(file_path);
    if !path.exists() {
        eprintln!("Error: Source file does not exist: {}", file_path);
        if double_click {
            println!("\n[Process completed. Press Enter to exit...]");
            let mut buffer = String::new();
            let _ = std::io::stdin().read_line(&mut buffer);
        }
        return ExitCode::IoError;
    }

    // Validate source file extension and extract descriptor
    let desc = match techscript_common::validate_source_file(&path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Error: {}", e);
            if double_click {
                println!("\n[Process completed. Press Enter to exit...]");
                let mut buffer = String::new();
                let _ = std::io::stdin().read_line(&mut buffer);
            }
            return ExitCode::IoError;
        }
    };

    if desc.extension.is_legacy() {
        eprintln!(
            "{}",
            "Notice: '.tech' is a legacy extension. TechScript official source files use '.txs'. You can migrate via 'tsc migrate'."
                .yellow()
        );
    } else if let Some(hint) = desc.extension.migration_hint() {
        if desc.role == techscript_common::SourceRole::Web {
            println!("{}", format!("ℹ️  {}", hint).cyan());
        }
    }

    let current_dir = path.parent().unwrap_or(&path).to_path_buf();

    // Resolve build profile
    let profile = match profile_str.unwrap_or("debug").to_lowercase().as_str() {
        "release" => BuildProfile::Release,
        "release-fast" => BuildProfile::ReleaseFast,
        "release-small" => BuildProfile::ReleaseSmall,
        _ => BuildProfile::Debug,
    };

    // Resolve execution backend
    let backend = if native {
        ExecutionBackend::Native
    } else {
        let mut default_backend = "vm";
        if desc.role == techscript_common::SourceRole::Web
            || desc.role == techscript_common::SourceRole::Scene3D
        {
            default_backend = "interpreter";
        } else if let Ok(content) = std::fs::read_to_string(file_path) {
            let dsl_keywords = [
                "website",
                "canvas",
                "logo",
                "window",
                "dialog",
                "menu",
                "make a website",
                "page",
                "database",
                "when",
            ];
            let mut use_interpreter = false;
            for line in content.lines() {
                let trimmed = line.trim();
                if dsl_keywords.iter().any(|&kw| trimmed.starts_with(kw)) {
                    use_interpreter = true;
                    break;
                }
            }

            if !use_interpreter {
                let interpreter_keywords = ["class", "struct", "enum"];
                let words: std::collections::HashSet<&str> = content
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .collect();
                if interpreter_keywords.iter().any(|kw| words.contains(kw)) {
                    use_interpreter = true;
                }
            }

            if use_interpreter {
                default_backend = "interpreter";
            }
        }
        match backend_str
            .unwrap_or(default_backend)
            .to_lowercase()
            .as_str()
        {
            "interpreter" | "interp" => ExecutionBackend::Interpreter,
            "native" => ExecutionBackend::Native,
            _ => ExecutionBackend::Vm,
        }
    };

    if watch {
        // Watch mode
        let watcher = FileWatcher::new(&current_dir, 500);
        let _ = watcher.watch(|changed| {
            println!(
                "\n[tsc watch] Change detected in: {:?}. Re-running...",
                changed
            );
            if let Err(e) = run_once(
                &path,
                &current_dir,
                profile,
                backend,
                time,
                verbose,
                show_return,
                debug,
                &perms,
            ) {
                eprintln!("Run failed: {}", e);
            }
        });
        ExitCode::Success
    } else {
        let res = run_once(
            &path,
            &current_dir,
            profile,
            backend,
            time,
            verbose,
            show_return,
            debug,
            &perms,
        );
        if double_click {
            println!("\n[Process completed. Press Enter to exit...]");
            let mut buffer = String::new();
            let _ = std::io::stdin().read_line(&mut buffer);
        }
        match res {
            Ok(_) => ExitCode::Success,
            Err(e) => {
                eprintln!("Run failed: {}", e);
                ExitCode::CompilationError
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_once(
    path: &Path,
    current_dir: &Path,
    profile: BuildProfile,
    backend: ExecutionBackend,
    time: bool,
    verbose: bool,
    show_return: bool,
    debug: bool,
    perms: &RunPermissions,
) -> Result<(), anyhow::Error> {
    let cli_cfg = CliConfig {
        log_level: Some(if debug {
            LogLevel::Trace
        } else if verbose {
            LogLevel::Verbose
        } else {
            LogLevel::Normal
        }),
        ..Default::default()
    };
    let proj_root = find_manifest_dir(path);
    let config_mgr = ConfigManager::load(proj_root.as_deref(), None, &cli_cfg)?;
    let cache = BuildCache::load(&current_dir.join("build").join(".tsc-cache"))?;
    let artifacts = ArtifactManager::new(current_dir);
    let events = EventBus::new();
    let logger = Logger::new(config_mgr.effective.log_level, LogFormat::Human);
    let profiler = TimingProfiler::new(time);

    let mut pipeline = CompilationPipeline::new(
        techscript_common::SourceManager::new(),
        config_mgr.effective.clone(),
        cache,
        artifacts,
        events,
        logger,
        profiler,
    );

    // Build Option (B) capability policy:
    // - Project with manifest: follow manifest `capabilities` confined to project root.
    // - Standalone script: read-only FileSystem confined to script's directory; writes/Net/Env/Process denied unless granted.
    let script_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(current_dir)
        .to_path_buf();
    let mut policy = if let Some(proj_root) = proj_root {
        techscript_runtime::context::CapabilityPolicy::from_manifest(
            proj_root,
            &config_mgr.effective.capabilities,
        )
    } else {
        techscript_runtime::context::CapabilityPolicy::standalone_default(script_dir)
    };
    if perms.allow_all {
        policy.allow_all_read = true;
        policy.allow_all_write = true;
        policy.allow_net = true;
        policy.allow_env = true;
        policy.allow_process = true;
    } else {
        if perms.allow_read {
            policy.allow_all_read = true;
        }
        if let Some(ref p) = perms.allow_read_path {
            if p == "*" {
                policy.allow_all_read = true;
            } else {
                policy.read_roots.push(PathBuf::from(p));
            }
        }
        if perms.allow_write {
            policy.allow_all_write = true;
        }
        if let Some(ref p) = perms.allow_write_path {
            if p == "*" {
                policy.allow_all_write = true;
            } else {
                policy.write_roots.push(PathBuf::from(p));
            }
        }
        if perms.allow_net {
            policy.allow_net = true;
        }
        if perms.allow_env {
            policy.allow_env = true;
        }
        if perms.allow_run {
            policy.allow_process = true;
        }
    }
    let mut rt_caps = std::collections::HashSet::new();
    if policy.allow_all_read || policy.allow_all_write || !policy.read_roots.is_empty() || !policy.write_roots.is_empty() {
        rt_caps.insert(techscript_runtime::context::Capability::FileSystem);
    }
    if policy.allow_net {
        rt_caps.insert(techscript_runtime::context::Capability::Network);
    }
    if policy.allow_env {
        rt_caps.insert(techscript_runtime::context::Capability::Environment);
    }
    if policy.allow_process {
        rt_caps.insert(techscript_runtime::context::Capability::Process);
    }
    let script_args = if perms.script_args.is_empty() {
        vec![path.to_string_lossy().to_string()]
    } else {
        perms.script_args.clone()
    };
    pipeline.runtime_config = Some(techscript_runtime::context::RuntimeConfig {
        capabilities: rt_caps,
        policy: Some(policy),
        script_args: Some(script_args),
        max_steps: perms.max_steps,
        ..Default::default()
    });

    let opts = PipelineOptions {
        profile,
        backend,
        emit_source_map: true,
        emit_debug_symbols: true,
        emit_compile_db: true,
        emit_build_manifest: true,
    };

    // Compile
    let res = pipeline.compile_unit(path, &opts)?;

    // Report diagnostics
    let renderer = crate::diagnostics::DiagnosticRenderer::auto_detect(&pipeline.source_manager);
    for diag in &res.diagnostics {
        renderer.emit(diag);
    }

    if res.bytecode.is_none()
        && opts.backend != ExecutionBackend::Native
        && opts.backend != ExecutionBackend::Interpreter
    {
        return Err(anyhow::anyhow!("Compilation failed"));
    }

    // Execute
    let start_time = std::time::Instant::now();
    let eval_val = pipeline.execute(&res, &opts)?;
    let run_duration = start_time.elapsed();

    // If timing profiler is requested, print table
    if time {
        println!("{}", pipeline.profiler.render());
    }

    // Print final return value
    let is_null = eval_val == techscript_runtime::RuntimeValue::Null;
    if show_return || verbose || debug || !is_null {
        if verbose || debug {
            println!("\n✓ Program completed successfully");
            println!("Time: {:.1?}", run_duration);
            println!("Return value: {:?}", eval_val);
        } else {
            println!("Execution finished with value: {:?}", eval_val);
        }
    }

    Ok(())
}
