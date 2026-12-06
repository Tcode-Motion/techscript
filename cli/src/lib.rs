#![allow(warnings, clippy::all)]

//! # TechScript CLI Library
//!
//! Exposes command-line parsing structures for testing and integration.

pub mod artifacts;
pub mod cache;
pub mod commands;
pub mod compile_db;
pub mod config;
pub mod crash;
pub mod diagnostics;
pub mod entrypoint;
pub mod events;
pub mod exit_code;
pub mod logging;
pub mod pipeline;
pub mod plugin;
pub mod profiler;
pub mod progress;
pub mod project;
pub mod scheduler;
pub mod selfhost_tbc;
pub mod templates;
pub mod theme;
pub mod watch;

use clap::{Parser as ClapParser, Subcommand};

#[derive(ClapParser, Debug)]
#[command(name = "tsc")]
#[command(about = "TechScript 2.0 compiler driver", long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,

    /// Set verbosity to quiet (errors only)
    #[arg(short, long, global = true)]
    pub quiet: bool,

    /// Set verbosity to verbose
    #[arg(short, long, global = true)]
    pub verbose: bool,

    /// Set verbosity to trace
    #[arg(long, global = true)]
    pub trace: bool,

    /// Set log format to JSON
    #[arg(long, global = true)]
    pub json: bool,

    /// Set parallel compilation jobs
    #[arg(short, long, global = true)]
    pub jobs: Option<usize>,
}

#[derive(Subcommand, Debug, Clone)]
pub enum Commands {
    /// Executes a TechScript source file (.txs)
    #[command(alias = "r")]
    Run {
        /// Source file path ending in .txs or .ts
        file: String,

        /// Run in release mode
        #[arg(long)]
        release: bool,

        /// Profile to use: debug, release, release-fast, release-small
        #[arg(short, long)]
        profile: Option<String>,

        /// Execution backend to use: vm, interpreter
        #[arg(short, long)]
        backend: Option<String>,

        /// Run in watch mode, re-executing on change
        #[arg(short, long)]
        watch: bool,

        /// Enable timing and memory profiling outputs
        #[arg(long)]
        time: bool,

        /// Verbose execution details
        #[arg(short, long)]
        verbose: bool,

        /// Run native compiled version (via JIT)
        #[arg(long)]
        native: bool,

        /// Show program return value even if Null
        #[arg(long = "show-return")]
        show_return: bool,

        /// Show debug execution steps
        #[arg(long)]
        debug: bool,

        /// Debugger: pause at this source line (repeatable; interpreter backend)
        #[arg(long = "break", value_name = "LINE")]
        break_at: Vec<usize>,

        /// Debugger: trace every executed statement (interpreter backend)
        #[arg(long)]
        trace: bool,

        /// Debugger: restrict the trace to a source line range, e.g. 3-9
        #[arg(long = "trace-range", value_name = "START-END")]
        trace_range: Option<String>,

        /// Flag to indicate double-click execution from file manager
        #[arg(long = "double-click")]
        double_click: bool,

        /// Allow unrestricted FileSystem read access
        #[arg(long = "allow-read")]
        allow_read: bool,

        /// Allow FileSystem read access confined to a specific path
        #[arg(long = "allow-read-path", value_name = "PATH")]
        allow_read_path: Option<String>,

        /// Allow unrestricted FileSystem write access
        #[arg(long = "allow-write")]
        allow_write: bool,

        /// Allow FileSystem write access confined to a specific path
        #[arg(long = "allow-write-path", value_name = "PATH")]
        allow_write_path: Option<String>,

        /// Allow Network access
        #[arg(long = "allow-net")]
        allow_net: bool,

        /// Allow Environment variable access
        #[arg(long = "allow-env")]
        allow_env: bool,

        /// Allow Process execution
        #[arg(long = "allow-run")]
        allow_run: bool,

        /// Grant all capabilities for this run only
        #[arg(long = "allow-all")]
        allow_all: bool,

        /// Maximum execution steps before aborting (infinite-loop guard)
        #[arg(long = "max-steps", value_name = "N")]
        max_steps: Option<usize>,

        /// Trailing arguments passed to the script (`env.args`)
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    /// Compiles project sources to a bytecode bundle
    #[command(alias = "b")]
    Build {
        /// Optional input file path (defaults to project entry file)
        file: Option<String>,

        /// Profile to use: debug, release, release-fast, release-small
        #[arg(short, long)]
        profile: Option<String>,

        /// Build in release mode
        #[arg(long)]
        release: bool,

        /// Run in watch mode, rebuilding on change
        #[arg(short, long)]
        watch: bool,

        /// Enable timing profiling outputs
        #[arg(long)]
        time: bool,

        /// Target compilation backend: vm, native
        #[arg(long, default_value = "vm")]
        target: String,
    },

    /// Runs semantic analysis checks without compiling or executing
    #[command(alias = "c")]
    Check {
        /// Optional input file path
        file: Option<String>,

        /// Run in watch mode, checking on change
        #[arg(short, long)]
        watch: bool,
    },

    /// Formats .txs source files in-place
    Fmt {
        /// Optional file or directory path (defaults to current directory)
        path: Option<String>,

        /// Check if files are formatted without modifying them (exits non-zero if changes needed)
        #[arg(long)]
        check: bool,
    },

    /// Lints source files and optionally fixes deprecated keywords
    Lint {
        /// Optional file or directory path
        path: Option<String>,

        /// Attempt to automatically fix lint issues
        #[arg(long)]
        fix: bool,
    },

    /// Migrates legacy TechScript 1.0.8 code to TechScript 2.0 canonical syntax
    Migrate {
        /// Optional file or directory path
        path: Option<String>,
    },

    /// Cleans build outputs and incremental caches
    Clean {
        /// Remove all caches, log files, and build folders
        #[arg(long)]
        all: bool,
    },

    /// Initializes a new project in the current directory
    Init {
        /// Project template: console, library, package, workspace, empty
        #[arg(short, long)]
        template: Option<String>,
    },

    /// Scaffolds a new project structure in a new directory
    New {
        /// Name of the new project directory or template name
        name: Option<String>,

        /// Optional project name when first argument is template type (e.g. 'tsc new website MyWebsite')
        second_name: Option<String>,

        /// Project template: console, library, package, workspace, website, empty
        #[arg(short, long)]
        template: Option<String>,
    },

    /// Starts the WebForge development server with live reload
    Dev {
        /// Source file path (defaults to project entry file)
        file: Option<String>,

        /// Port to bind the server to (defaults to 3000)
        #[arg(short, long)]
        port: Option<u16>,
    },

    /// Lists registered WebForge routes, REST endpoints, and client actions
    Routes {
        /// Source file path (defaults to project entry file)
        file: Option<String>,
    },

    /// Deploys a WebForge application or guides production deployment
    Deploy {
        /// Target provider: static, vercel, netlify, docker, server
        #[arg(short, long)]
        target: Option<String>,
    },

    /// Generates documentation from triple-slash (///) comments or stdlib registry
    Doc {
        /// Optional path to extract docs from
        path: Option<String>,

        /// Generate docs/StdlibReference.md directly from the stdlib registry
        #[arg(long)]
        stdlib: bool,
    },

    /// Discovers and runs integration tests (*_test.txs)
    #[command(alias = "t")]
    Test {
        /// Directory containing tests (defaults to current directory)
        dir: Option<String>,

        /// Filter test names containing the pattern
        #[arg(short, long)]
        filter: Option<String>,

        /// Run tests in parallel
        #[arg(short, long)]
        parallel: bool,

        /// Run ignored tests as well
        #[arg(long)]
        ignored: bool,
    },

    /// Starts the interactive REPL shell
    Repl,

    /// Packages and publishes package to the registry
    Publish,

    /// Installs packages or registers a new package
    #[command(alias = "i", alias = "add")]
    Install {
        /// Package name to install (leave empty to install all manifest dependencies)
        #[arg(default_value = "")]
        package: String,
    },

    /// Uninstalls a package and updates manifest
    #[command(alias = "remove", alias = "rm")]
    Uninstall {
        /// Package name to uninstall
        package: String,
    },

    /// Lists all declared dependencies in the project manifest
    #[command(alias = "ls")]
    List,

    /// Searches packages in the official TechScript registry
    Search {
        /// Query term to search
        query: String,
    },

    /// Updates declared dependencies in manifest
    #[command(alias = "u")]
    Update,

    /// Evaluates toolchain installation and environment health
    #[command(alias = "dr")]
    Doctor {
        /// Automatically repair common installation and environment issues
        #[arg(long)]
        fix: bool,
    },

    /// Prints detailed version and environment information
    #[command(alias = "v")]
    Version,

    /// Parses file and dumps AST representation
    DumpAst {
        file: String,

        /// Format output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Parses file and dumps lowered IR representation
    DumpIr {
        file: String,

        /// Format output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Compiles file and dumps disassembled bytecode
    DumpBytecode {
        file: String,

        /// Format output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Emit lowered IR representation (.ir)
    EmitIr { file: String },

    /// Emit LLVM IR representation (.ll)
    EmitLlvm { file: String },

    /// Emit assembly representation (.s)
    EmitAsm { file: String },

    /// Emit object file representation (.o or .obj)
    EmitObj { file: String },

    /// Runs benchmark suite comparing VM, native, and JIT
    Benchmark {
        /// Optional inline TechScript code or file path to benchmark
        code: Option<String>,
        /// Number of iterations to execute when benchmarking inline code or a file
        #[arg(short, long, default_value_t = 1000)]
        iterations: u64,
    },

    /// Generates shell completion scripts
    Completion {
        /// The shell to generate completions for: bash, elvish, fish, powershell, zsh
        shell: String,
    },

    /// Lists all installed language examples
    Examples,

    /// Opens offline language documentation in the browser
    Docs {
        /// Section to open: std, compiler, guide
        section: Option<String>,
    },

    /// Displays or edits project configurations
    Config {
        /// Config subcommand: show, edit, reset
        subcommand: Option<String>,
    },

    /// Controls self-update, uninstall, and repairs
    SelfCmd {
        /// Self-management subcommand: update, uninstall, repair
        subcommand: Option<String>,
    },

    /// Appforge cross-platform mobile and desktop application framework commands
    App {
        #[command(subcommand)]
        subcommand: AppCommands,
    },

    /// Webforge web application framework commands
    Web {
        #[command(subcommand)]
        subcommand: WebCommands,
    },

    /// Adds native language bindings to project (kotlin, swift, rust, cpp, c, java)
    Native {
        #[command(subcommand)]
        subcommand: NativeCommands,
    },

    /// Inspects centralized compiler and build logs
    Logs {
        /// Filter by minimum log level: trace, debug, info, warn, error
        #[arg(short, long)]
        level: Option<String>,

        /// Follow log stream in real time
        #[arg(short, long)]
        follow: bool,
    },

    /// Generates diagnostic system and build report
    Report,
}

#[derive(Subcommand, Debug, Clone)]
pub enum AppCommands {
    /// Creates a new Appforge cross-platform application project
    Create {
        /// Name of the new application project
        name: String,

        /// Application template
        #[arg(short, long)]
        template: Option<String>,
    },

    /// Compiles application for the target platform (android, windows, linux, etc.)
    Build {
        /// Target platform: android, windows, linux, macos, ios
        platform: String,

        /// Build in release mode
        #[arg(long)]
        release: bool,

        /// Build in debug mode
        #[arg(long)]
        debug: bool,

        /// Build Android App Bundle (.aab) instead of APK
        #[arg(long)]
        aab: bool,
    },

    /// Builds and runs application on connected device or emulator
    Run {
        /// Target platform: android, windows, linux
        platform: String,

        /// Specific device identifier (e.g. adb device ID)
        #[arg(short, long)]
        device: Option<String>,

        /// Build in release mode before running
        #[arg(long)]
        release: bool,
    },

    /// Starts live development mode for Appforge
    Dev,

    /// Runs Appforge test suites
    Test,

    /// Debugs application on connected device
    Debug {
        /// Target platform: android, windows
        platform: Option<String>,
    },

    /// Evaluates mobile and desktop toolchain installation health
    Doctor {
        /// Automatically repair detected issues where possible
        #[arg(long)]
        fix: bool,
    },

    /// Cleans application build artifacts and caches
    Clean,

    /// Wraps Webforge web application as a native mobile or desktop app
    Wrap {
        /// Source type: web
        target: String,

        /// Target platform: android, windows, linux, ios
        #[arg(short, long, default_value = "android")]
        platform: String,

        /// Build release package
        #[arg(long)]
        release: bool,
    },

    /// Installs application APK onto connected device
    Install {
        /// Target platform: android
        #[arg(default_value = "android")]
        platform: String,

        /// Specific device identifier
        #[arg(short, long)]
        device: Option<String>,
    },
}

#[derive(Subcommand, Debug, Clone)]
pub enum WebCommands {
    /// Scaffolds a new Webforge website project
    Create { name: String },

    /// Starts live development server
    Dev {
        /// Source file path
        file: Option<String>,

        /// Port to bind
        #[arg(short, long)]
        port: Option<u16>,
    },

    /// Compiles Webforge website into production static dist/
    Build {
        /// Source file path
        file: Option<String>,

        /// Build in release mode
        #[arg(long)]
        release: bool,
    },

    /// Runs Webforge test suites
    Test,
}

#[derive(Subcommand, Debug, Clone)]
pub enum NativeCommands {
    /// Adds a native language module (kotlin, swift, rust, cpp, c, java)
    Add {
        /// Language to add
        language: String,
    },
}
