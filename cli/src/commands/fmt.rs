//! # tsc fmt Command
//!
//! Formats TechScript source code files recursively in the specified path.

use crate::exit_code::ExitCode;
use std::path::PathBuf;

pub fn execute(path_str: Option<&str>, check: bool) -> ExitCode {
    let current_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let target_path = path_str.map(PathBuf::from).unwrap_or(current_dir);

    if !target_path.exists() {
        eprintln!("Error: Path does not exist: {:?}", target_path);
        return ExitCode::IoError;
    }

    let mut files_to_format = Vec::new();
    if target_path.is_dir() {
        let mut dirs = vec![target_path.clone()];
        while let Some(dir) = dirs.pop() {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        if name != "build" && name != ".git" && name != "target" {
                            dirs.push(path);
                        }
                    } else if techscript_common::is_supported_source_file(&path) {
                        files_to_format.push(path);
                    }
                }
            }
        }
    } else {
        files_to_format.push(target_path);
    }

    let formatter = techscript_formatter::DocumentFormatter::new(4);
    let mut formatted_count = 0usize;
    let mut needs_format = false;

    for file in files_to_format {
        match std::fs::read_to_string(&file) {
            Ok(content) => {
                let formatted = formatter.format_source(&content);
                if formatted != content {
                    if check {
                        eprintln!("Needs formatting: {:?}", file);
                        needs_format = true;
                    } else if let Err(e) = std::fs::write(&file, formatted) {
                        eprintln!("Error writing formatted file {:?}: {}", file, e);
                        return ExitCode::IoError;
                    } else {
                        println!("Formatted: {:?}", file);
                        formatted_count += 1;
                    }
                }
            }
            Err(e) => {
                eprintln!("Error reading file {:?}: {}", file, e);
                return ExitCode::IoError;
            }
        }
    }

    if check {
        if needs_format {
            ExitCode::Failure
        } else {
            println!("All checked files are properly formatted.");
            ExitCode::Success
        }
    } else {
        println!("Formatted {} files.", formatted_count);
        ExitCode::Success
    }
}
