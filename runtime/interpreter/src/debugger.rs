//! # Interpreter debugger (Phase 5, Part A)
//!
//! The interpreter is TechScript's debugging engine (the Cranelift native
//! backend is the speed engine). This module adds, using only `std`:
//!
//! - an execution trace: one line per executed statement, with the source
//!   line number and the source text of that line, optionally restricted
//!   to a line range;
//! - breakpoints by source line number, which drop into a minimal stdin
//!   REPL supporting `print <name>`, `locals`, `globals`, `continue`,
//!   `step`, `quit` and `help`;
//! - variable inspection at any pause: locals are the bindings visible in
//!   the current scope chain (excluding the global frame), globals are the
//!   user bindings of the global frame.
//!
//! Design notes:
//! - The session lives in a thread-local. Function calls in this
//!   interpreter construct fresh sub-`Interpreter` values on the same
//!   thread (see `functions.rs`), so a thread-local session is observed by
//!   every sub-interpreter without changing the `Interpreter` struct or
//!   the `RuntimeContext`. The CLI pipeline runs the interpreter on a
//!   dedicated thread and installs the session on that thread via
//!   `interpret_with_debug`. Programs that spawn TechScript threads run
//!   those threads without a session (the debugger follows the main
//!   thread only).
//! - The hook is `on_statement`, called once per statement from
//!   `execute_statement`. `Statement::Block` containers are skipped: their
//!   child statements are hooked individually, which keeps traces and
//!   breakpoints free of duplicate container lines.
//! - The REPL keeps a persistent buffered stdin reader inside the session
//!   so piped command scripts survive across multiple pauses. EOF on
//!   stdin is treated as `continue`, so a debug run with closed stdin
//!   never hangs.

use crate::interpreter::Interpreter;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Stdin, Write};
use std::rc::Rc;
use techscript_ast::Statement;
use techscript_runtime::{RuntimeError, RuntimeErrorKind, RuntimeValue};

/// Static configuration for one debug session, supplied by the CLI (or by
/// tests). Cheap to clone; the pipeline passes it into the interpreter
/// thread.
#[derive(Debug, Clone, Default)]
pub struct DebugConfig {
    /// Print one `[trace]` line per executed statement.
    pub trace: bool,
    /// Optional inclusive `(first, last)` source-line range for the trace.
    /// `None` traces every line. Breakpoints are not range-filtered.
    pub trace_range: Option<(usize, usize)>,
    /// Source line numbers (1-based) at which to pause into the REPL.
    pub breakpoints: Vec<usize>,
    /// Full source text of the main file, used to map byte-offset spans to
    /// line numbers and to show the source line at a pause. Without it,
    /// line-based features are disabled (the session stays inert).
    pub source: Option<String>,
}

struct Session {
    config: DebugConfig,
    /// Byte offset of the start of each source line (index 0 = line 1).
    line_starts: Vec<usize>,
    /// Source lines for snippet display.
    lines: Vec<String>,
    /// When true, the next hooked statement pauses regardless of
    /// breakpoints (set by the REPL `step` command).
    step_into: bool,
    /// Persistent stdin reader so piped REPL commands are not lost
    /// between pauses.
    reader: BufReader<Stdin>,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// Installs a debug session on the current thread. Replaces any existing
/// session. Sessions without source text are inert (no line mapping is
/// possible), which keeps library use without a CLI harmless.
pub fn install(config: DebugConfig) {
    let (line_starts, lines) = match &config.source {
        Some(src) => {
            let mut starts = vec![0usize];
            for (idx, ch) in src.char_indices() {
                if ch == '\n' {
                    starts.push(idx + 1);
                }
            }
            let lines = src.lines().map(|l| l.to_string()).collect::<Vec<_>>();
            (starts, lines)
        }
        None => (Vec::new(), Vec::new()),
    };
    SESSION.with(|slot| {
        *slot.borrow_mut() = Some(Session {
            config,
            line_starts,
            lines,
            step_into: false,
            reader: BufReader::new(std::io::stdin()),
        });
    });
}

/// Removes the current thread's debug session, if any.
pub fn uninstall() {
    SESSION.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

/// Whether a debug session is installed on this thread.
pub fn is_active() -> bool {
    SESSION.with(|slot| slot.borrow().is_some())
}

fn line_of(line_starts: &[usize], byte_offset: usize) -> usize {
    // Number of line starts <= byte_offset is the 1-based line number.
    match line_starts.binary_search(&byte_offset) {
        Ok(idx) => idx + 1,
        Err(idx) => idx,
    }
}

fn statement_kind(stmt: &Statement) -> &'static str {
    match stmt {
        Statement::VarDecl(_) => "VarDecl",
        Statement::ConstDecl(_) => "ConstDecl",
        Statement::FuncDecl(_) => "FuncDecl",
        Statement::StructDecl(_) => "StructDecl",
        Statement::EnumDecl(_) => "EnumDecl",
        Statement::ModelDecl(_) => "ModelDecl",
        Statement::ExportDecl(_) => "ExportDecl",
        Statement::If(_) => "If",
        Statement::For(_) => "For",
        Statement::Repeat(_) => "Repeat",
        Statement::While(_) => "While",
        Statement::Try(_) => "Try",
        Statement::Say(_) => "Say",
        Statement::Return(_) => "Return",
        Statement::Throw(_) => "Throw",
        Statement::Break(_) => "Break",
        Statement::Continue(_) => "Continue",
        Statement::Import(_) => "Import",
        Statement::Expression(_) => "Expression",
        Statement::Block(_) => "Block",
        Statement::DSL(_) => "DSL",
    }
}

fn format_value(value: &RuntimeValue) -> String {
    let text = value.to_string();
    const MAX: usize = 120;
    if text.chars().count() > MAX {
        let truncated: String = text.chars().take(MAX).collect();
        format!("{}...", truncated)
    } else {
        text
    }
}

fn is_module_map(value: &RuntimeValue) -> bool {
    matches!(
        value,
        RuntimeValue::Map {
            module_name: Some(_),
            ..
        }
    )
}

/// Statement hook, called at the top of `Interpreter::execute_statement`.
/// Returns `Err` only when the REPL `quit` command aborts the run.
pub fn on_statement(interp: &Interpreter, stmt: &Statement) -> Result<(), RuntimeError> {
    // Cheap early-out for the overwhelmingly common no-debugger case.
    if !is_active() {
        return Ok(());
    }
    if matches!(stmt, Statement::Block(_)) {
        return Ok(());
    }
    SESSION.with(|slot| {
        let mut guard = slot.borrow_mut();
        let session = match guard.as_mut() {
            Some(s) => s,
            None => return Ok(()),
        };
        if session.line_starts.is_empty() {
            return Ok(());
        }
        let line = line_of(&session.line_starts, stmt.span().start);
        let snippet = session
            .lines
            .get(line - 1)
            .map(|l| l.trim().to_string())
            .unwrap_or_default();

        if session.config.trace {
            let in_range = match session.config.trace_range {
                Some((first, last)) => line >= first && line <= last,
                None => true,
            };
            if in_range {
                println!("[trace] line {}: {}", line, snippet);
            }
        }

        let pause = session.step_into || session.config.breakpoints.contains(&line);
        if !pause {
            return Ok(());
        }
        session.step_into = false;
        println!("[debug] Paused at line {}: {}", line, snippet);
        run_repl(session, interp, line)
    })
}

enum ReplFlow {
    Continue,
    Step,
    Quit,
    /// Inspection command handled; stay in the REPL loop.
    Stay,
}

fn run_repl(
    session: &mut Session,
    interp: &Interpreter,
    line: usize,
) -> Result<(), RuntimeError> {
    loop {
        print!("(tsdb) ");
        let _ = std::io::stdout().flush();
        let mut input = String::new();
        let read = session.reader.read_line(&mut input);
        let flow = match read {
            Ok(0) | Err(_) => ReplFlow::Continue, // EOF: never hang a run.
            Ok(_) => handle_command(session, interp, input.trim()),
        };
        match flow {
            ReplFlow::Stay => continue,
            ReplFlow::Continue => return Ok(()),
            ReplFlow::Step => {
                session.step_into = true;
                return Ok(());
            }
            ReplFlow::Quit => {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidOperation(format!(
                        "Debugger quit at line {}",
                        line
                    )),
                    None,
                    None,
                ));
            }
        }
    }
}

fn handle_command(session: &mut Session, interp: &Interpreter, cmd: &str) -> ReplFlow {
    let mut parts = cmd.splitn(2, char::is_whitespace);
    let verb = parts.next().unwrap_or("");
    let arg = parts.next().map(|s| s.trim()).unwrap_or("");
    match verb {
        "" => ReplFlow::Continue,
        "c" | "continue" => ReplFlow::Continue,
        "s" | "step" => ReplFlow::Step,
        "q" | "quit" => ReplFlow::Quit,
        "p" | "print" => {
            if arg.is_empty() {
                println!("Usage: print <name>");
            } else {
                match interp.env.borrow().lookup(arg) {
                    Ok(value) => println!("{} = {}", arg, format_value(&value)),
                    Err(_) => println!("'{}' is not defined in the current scope", arg),
                }
            }
            // Stay in the REPL after inspection commands.
            repl_again(session, interp)
        }
        "locals" => {
            print_locals(interp);
            repl_again(session, interp)
        }
        "globals" => {
            print_globals(interp);
            repl_again(session, interp)
        }
        "b" | "break" => {
            match arg.parse::<usize>() {
                Ok(n) if n >= 1 => {
                    if !session.config.breakpoints.contains(&n) {
                        session.config.breakpoints.push(n);
                    }
                    println!("Breakpoint set at line {}", n);
                }
                _ => println!("Usage: break <line number>"),
            }
            repl_again(session, interp)
        }
        "help" => {
            println!("Commands: print <name> | locals | globals | break <line> | step | continue | quit");
            repl_again(session, interp)
        }
        other => {
            println!(
                "Unknown command '{}'. Type 'help' for the command list.",
                other
            );
            repl_again(session, interp)
        }
    }
}

/// Inspection commands do not resume execution: they signal `Stay` so the
/// REPL loop prompts again instead of returning to the program.
fn repl_again(_session: &mut Session, _interp: &Interpreter) -> ReplFlow {
    ReplFlow::Stay
}

fn collect_visible(
    interp: &Interpreter,
    include_globals: bool,
) -> BTreeMap<String, RuntimeValue> {
    let mut out: BTreeMap<String, RuntimeValue> = BTreeMap::new();
    let global_ptr = Rc::as_ptr(&interp.ctx.global_env);
    let mut current = Some(interp.env.clone());
    while let Some(env_rc) = current {
        let is_global = Rc::as_ptr(&env_rc) == global_ptr;
        if is_global && !include_globals {
            break;
        }
        let parent = {
            let env = env_rc.borrow();
            for (name, value, _is_const) in env.local_bindings() {
                // Innermost binding wins: insert only if not already seen.
                out.entry(name).or_insert(value);
            }
            env.parent()
        };
        if is_global {
            break;
        }
        current = parent;
    }
    out
}

fn print_locals(interp: &Interpreter) {
    let locals = collect_visible(interp, false);
    if locals.is_empty() {
        println!("(no locals in scope)");
        return;
    }
    for (name, value) in &locals {
        println!("{} = {}", name, format_value(value));
    }
}

fn print_globals(interp: &Interpreter) {
    let global_env = interp.ctx.global_env.borrow();
    let mut shown = 0usize;
    for (name, value, _is_const) in global_env.local_bindings() {
        // Skip the stdlib surface (functions and module maps); the user
        // globals are the data bindings a program defines at top level.
        if matches!(value, RuntimeValue::Function(_)) || is_module_map(&value) {
            continue;
        }
        println!("{} = {}", name, format_value(&value));
        shown += 1;
    }
    if shown == 0 {
        println!("(no user globals)");
    }
}
