//! # tsc doc Command
//!
//! Generates HTML and Markdown documentation by extracting triple-slash comments.

use crate::artifacts::ArtifactManager;
use crate::exit_code::ExitCode;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use techscript_package_manager::DocExtractor;

pub fn execute(path_str: Option<&str>) -> ExitCode {
    execute_with_options(path_str, false)
}

pub fn execute_with_options(path_str: Option<&str>, stdlib: bool) -> ExitCode {
    let current_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    if stdlib {
        return generate_stdlib_reference(&current_dir, path_str);
    }

    let path = if let Some(p) = path_str {
        PathBuf::from(p)
    } else {
        // Look for manifest entry file
        let manifest_path = current_dir.join("tech.toml");
        if manifest_path.exists() {
            if let Ok(content) = std::fs::read_to_string(&manifest_path) {
                if let Ok(manifest) =
                    toml::from_str::<techscript_package_manager::Manifest>(&content)
                {
                    current_dir.join(&manifest.package.entry)
                } else {
                    current_dir.join("src/main.txs")
                }
            } else {
                current_dir.join("src/main.txs")
            }
        } else {
            current_dir.join("src/main.txs")
        }
    };

    if !path.exists() {
        eprintln!("Error: Path does not exist: {:?}", path);
        return ExitCode::IoError;
    }

    println!("Generating API documentation for: {:?}", path);

    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error reading file: {}", e);
            return ExitCode::IoError;
        }
    };

    let doc_items = DocExtractor::extract_comments(&content);
    if doc_items.is_empty() {
        println!("No triple-slash (///) comments found.");
        return ExitCode::Success;
    }

    // Build structured output
    let mut md_content = String::new();
    let _ = write!(
        md_content,
        "# API Documentation — {}\n\n",
        path.file_name().unwrap_or_default().to_string_lossy()
    );

    for item in &doc_items {
        let _ = write!(md_content, "## {}\n\n", item.name);
        let _ = write!(md_content, "{}\n\n", item.doc);
        md_content.push_str("---\n\n");
    }

    let artifacts = ArtifactManager::new(&current_dir);
    if let Err(e) = artifacts.prepare() {
        eprintln!("Error preparing build directory: {}", e);
        return ExitCode::IoError;
    }

    let name = path.file_stem().unwrap_or_default().to_string_lossy();

    // Save Markdown doc file
    let md_path = artifacts
        .build_dir
        .join("docs")
        .join(format!("{}.md", name));
    if let Err(e) = std::fs::write(&md_path, &md_content) {
        eprintln!("Error writing documentation file: {}", e);
        return ExitCode::IoError;
    }

    // Save HTML doc file
    let html_content = format!(
        "<!DOCTYPE html><html><head><title>API Docs</title><style>body{{font-family:sans-serif;margin:40px;}}code{{background:#f4f4f4;padding:2px 4px;}}</style></head><body>{}</body></html>",
        md_content.replace("\n", "<br>")
    );
    if let Err(e) = artifacts.write_docs(&name, &html_content) {
        eprintln!("Error writing documentation file: {}", e);
        return ExitCode::IoError;
    }

    println!("Documentation generated successfully in build/docs/");
    ExitCode::Success
}

fn generate_stdlib_reference(current_dir: &Path, out_override: Option<&str>) -> ExitCode {
    let registry = techscript_stdlib::StdlibRegistry::new();
    let mut names: Vec<&String> = registry.modules.keys().collect();
    names.sort();

    let mut md = String::from("# TechScript Standard Library Reference\n\n");
    md.push_str("Generated directly from `StdlibRegistry::new()`.\n\n");

    let stub_modules = [
        "std.ai",
        "std.audio",
        "std.barcode",
        "std.binary",
        "std.charts",
        "std.config",
        "std.debug",
        "std.dns",
        "std.docs",
        "std.email",
        "std.excel",
        "std.ftp",
        "std.gui",
        "std.localization",
        "std.mock",
        "std.mongodb",
        "std.mysql",
        "std.notification",
        "std.oauth",
        "std.pdf",
        "std.postgres",
        "std.powerpoint",
        "std.profiler",
        "std.qrcode",
        "std.report",
        "std.scheduler",
        "std.security",
        "std.settings",
        "std.svg",
        "std.task",
        "std.terminal",
        "std.theme",
        "std.video",
        "std.websocket",
        "std.word",
    ];
    let beta_modules = [
        "std.async",
        "std.cache",
        "std.canvas",
        "std.compress",
        "std.crypto",
        "std.database",
        "std.graphics",
        "std.http",
        "std.image",
        "std.ini",
        "std.jwt",
        "std.net",
        "std.parallel",
        "std.redis",
        "std.socket",
        "std.sqlite",
        "std.sync",
        "std.thread",
        "std.toml",
        "std.url",
        "std.web",
        "std.xml",
        "std.yaml",
    ];

    for name in names {
        let module = &registry.modules[name];
        let tier = if stub_modules.contains(&name.as_str()) {
            "Stub"
        } else if beta_modules.contains(&name.as_str()) {
            "Beta"
        } else {
            "Stable"
        };
        let _ = writeln!(md, "## `{}` ({})\n", name, tier);
        if !module.constants.is_empty() {
            let mut consts: Vec<&String> = module.constants.keys().collect();
            consts.sort();
            md.push_str("**Constants:** ");
            let list: Vec<String> = consts.iter().map(|c| format!("`{}`", c)).collect();
            md.push_str(&list.join(", "));
            md.push_str("\n\n");
        }
        if !module.exports.is_empty() {
            let mut funcs: Vec<(&String, usize)> = module
                .exports
                .iter()
                .map(|(k, v)| (k, v.arity()))
                .collect();
            funcs.sort_by(|a, b| a.0.cmp(b.0));
            md.push_str("**Exports:** ");
            let list: Vec<String> = funcs
                .iter()
                .map(|(f, arity)| format!("`{}(arity={})`", f, arity))
                .collect();
            md.push_str(&list.join(", "));
            md.push_str("\n\n");
        }
    }

    let out_path = match out_override {
        Some(p) => PathBuf::from(p),
        None => current_dir.join("docs").join("StdlibReference.md"),
    };
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = std::fs::write(&out_path, md) {
        eprintln!("Error writing {}: {}", out_path.display(), e);
        return ExitCode::IoError;
    }
    println!("Generated stdlib reference: {}", out_path.display());
    ExitCode::Success
}
