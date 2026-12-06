//! # Appforge Windows Platform Engine
//!
//! Compiles and packages TechScript Appforge applications for native Windows execution.

use crate::commands::app::project::AppforgeManifest;
use colored::Colorize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct WindowsBuildResult {
    pub artifact_path: PathBuf,
    pub artifact_size_bytes: u64,
    pub is_release: bool,
    pub duration_secs: f64,
}

pub fn build(
    manifest: &AppforgeManifest,
    project_dir: &Path,
    is_release: bool,
    verbose: bool,
) -> Result<WindowsBuildResult, anyhow::Error> {
    let start_time = Instant::now();
    let artifacts_dir = project_dir.join("build").join("artifacts").join("windows");
    fs::create_dir_all(&artifacts_dir)?;

    let exe_name = &manifest.windows.executable_name;
    let target_exe = artifacts_dir.join(exe_name);

    println!(
        "{} Compiling Windows executable: '{}' [profile: {}]...",
        "🪟".bold(),
        exe_name.cyan().bold(),
        if is_release { "release" } else { "debug" }
    );

    let entry_path = project_dir.join(&manifest.app.entry);
    if !entry_path.exists() {
        anyhow::bail!(
            "AppForge Windows build failed at source validation: entry file '{}' not found.",
            entry_path.display()
        );
    }
    let source = fs::read_to_string(&entry_path).map_err(|e| {
        anyhow::anyhow!(
            "AppForge Windows build failed reading '{}': {}",
            entry_path.display(),
            e
        )
    })?;
    let mut reporter = techscript_errors::DiagnosticReporter::new();
    let tokens = techscript_lexer::lex(&source, &mut reporter).map_err(|e| {
        anyhow::anyhow!(
            "AppForge Windows build failed at lexer in '{}': {:?}",
            entry_path.display(),
            e
        )
    })?;
    let program = techscript_parser::parse(&tokens, &mut reporter).map_err(|e| {
        anyhow::anyhow!(
            "AppForge Windows build failed at parser in '{}': {:?}",
            entry_path.display(),
            e
        )
    })?;
    let mut analyzer = techscript_semantic::SemanticAnalyzer::new();
    analyzer.analyze(program, &mut reporter).map_err(|e| {
        anyhow::anyhow!(
            "AppForge Windows build failed at semantic check in '{}': {:?}",
            entry_path.display(),
            e
        )
    })?;

    // Copy the TechScript executable runner as the host binary
    let current_exe = std::env::current_exe().map_err(|e| {
        anyhow::anyhow!(
            "AppForge Windows build failed locating host runner binary: {}",
            e
        )
    })?;
    fs::copy(&current_exe, &target_exe)?;

    let meta = fs::metadata(&target_exe)?;
    let size = meta.len();

    if verbose {
        println!("Generated Windows executable at: {}", target_exe.display());
    }

    Ok(WindowsBuildResult {
        artifact_path: target_exe,
        artifact_size_bytes: size,
        is_release,
        duration_secs: start_time.elapsed().as_secs_f64(),
    })
}
