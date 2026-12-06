//! # Appforge Command Dispatcher
//!
//! Handles `tsc app <subcommand>` invocations including creation, building,
//! device execution, diagnostics, cleaning, and Webforge wrapping.

pub mod android;
pub mod build;
pub mod create;
pub mod doctor;
pub mod project;
pub mod run;
pub mod windows;
pub mod wrap;

use crate::exit_code::ExitCode;
use crate::AppCommands;

pub fn execute(command: &AppCommands, verbose: bool) -> ExitCode {
    match command {
        AppCommands::Create { name, template } => {
            create::execute(name, template.as_deref(), verbose)
        }
        AppCommands::Build {
            platform,
            release,
            debug,
            aab,
        } => {
            let is_release = *release || (!*debug && *release);
            build::execute(platform, is_release, *aab, verbose)
        }
        AppCommands::Run {
            platform,
            device,
            release,
        } => run::execute(platform, device.as_deref(), *release, verbose),
        AppCommands::Dev => {
            eprintln!("Error: AppForge live dev server is not available in this build. Use `tsc app run` to launch the app.");
            ExitCode::Failure
        }
        AppCommands::Test => {
            let test_dir = std::path::Path::new("test");
            if test_dir.exists() {
                crate::commands::test::execute(Some("test"), None, false, false)
            } else {
                eprintln!("Error: No test/ directory found in the AppForge project.");
                ExitCode::IoError
            }
        }
        AppCommands::Debug { platform } => {
            let p = platform.as_deref().unwrap_or("android");
            if p == "android" {
                android::debug_session()
            } else {
                eprintln!(
                    "Error: AppForge debugger is only supported for 'android' (requested '{}').",
                    p
                );
                ExitCode::Failure
            }
        }
        AppCommands::Doctor { fix } => doctor::execute(*fix),
        AppCommands::Clean => {
            println!(
                "Cleaning Appforge build cache, intermediate outputs, and Gradle build folders..."
            );
            let _ = std::fs::remove_dir_all("build");
            let _ = std::fs::remove_dir_all("android/app/build");
            let _ = std::fs::remove_dir_all("android/.gradle");
            let _ = std::fs::remove_dir_all(".appforge");
            println!("Clean completed successfully.");
            ExitCode::Success
        }
        AppCommands::Wrap {
            target,
            platform,
            release,
        } => wrap::execute(target, platform, *release, verbose),
        AppCommands::Install { platform, device } => {
            run::install(platform, device.as_deref(), verbose)
        }
    }
}
