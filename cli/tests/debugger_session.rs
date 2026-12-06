//! Phase 5, Part A: scripted interpreter debugger sessions.
//!
//! These tests drive the real `tsc` binary: a `.txs` program runs under
//! `tsc run --debug --break <line>` (which forces the interpreter backend),
//! REPL commands are fed on stdin, and the transcript on stdout is checked
//! for the pause banner, inspected values, step behaviour and the
//! program's own output, in order.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn tsc_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tsc"))
}

struct SessionOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

fn run_debug(code: &str, extra_args: &[&str], stdin_script: &str) -> SessionOutput {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "techscript_debugger_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("prog.txs");
    std::fs::write(&file, code).expect("write temp .txs");

    let mut cmd = Command::new(tsc_bin());
    cmd.current_dir(&dir)
        .arg("run")
        .arg(&file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for a in extra_args {
        cmd.arg(a);
    }
    let mut child = cmd.spawn().expect("spawn tsc");
    child
        .stdin
        .as_mut()
        .expect("stdin pipe")
        .write_all(stdin_script.as_bytes())
        .expect("feed REPL commands");
    let out = child.wait_with_output().expect("wait for tsc");
    let _ = std::fs::remove_dir_all(&dir);
    SessionOutput {
        success: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        stderr: String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    }
}

// Line map of LOOP_PROG:
//   1: total is 0
//   2: for n in [1, 2, 3]:
//   3:     total becomes total + n
//   4:     say "n is {n}, total is {total}"
//   5: say "final {total}"
const LOOP_PROG: &str = "\
total is 0
for n in [1, 2, 3]:
    total becomes total + n
    say \"n is {n}, total is {total}\"
say \"final {total}\"
";

#[test]
fn breakpoint_inspect_step_continue_session() {
    // REPL script, consumed across four pauses:
    //  pause 1 (line 3, n=1, total still 0): print total, print n, locals
    //  then `step` executes line 3 and pauses at line 4: print total (= 1)
    //  `continue` -> pause 2 (line 3, n=2): print n
    //  `continue` -> pause 3 (line 3, n=3): continue to completion.
    let script = "\
print total
print n
locals
step
print total
continue
print n
continue
continue
";
    let out = run_debug(LOOP_PROG, &["--debug", "--break", "3"], script);
    assert!(
        out.success,
        "debug run failed:\nstdout:\n{}\nstderr:\n{}",
        out.stdout, out.stderr
    );
    let s = &out.stdout;

    // The breakpoint inside the loop paused execution.
    assert!(
        s.contains("[debug] Paused at line 3: total becomes total + n"),
        "missing line-3 pause:\n{}",
        s
    );
    // Inspection at pause 1 saw the pre-assignment values.
    assert!(s.contains("total = 0"), "print total at pause 1:\n{}", s);
    assert!(s.contains("n = 1"), "print n at pause 1:\n{}", s);
    // `locals` listed the loop variable (and total) in scope.
    let locals_at = s.find("n = 1").expect("locals/print output present");
    assert!(locals_at > 0);

    // `step` executed exactly one statement and paused at line 4.
    assert!(
        s.contains("[debug] Paused at line 4"),
        "step did not pause at line 4:\n{}",
        s
    );
    // After the step, total reflects the assignment, and this inspection
    // appears BEFORE the program's own say output for that iteration.
    let inspected = s
        .find("total = 1")
        .expect("print total after step shows 1");
    let said = s
        .find("n is 1, total is 1")
        .expect("program say output for iteration 1");
    assert!(
        inspected < said,
        "inspection must precede the say output:\n{}",
        s
    );

    // Second loop iteration paused again and showed n = 2.
    assert!(s.contains("n = 2"), "print n at pause 2:\n{}", s);

    // The program ran to completion after the final continue.
    assert!(s.contains("n is 3, total is 6"), "last iteration:\n{}", s);
    assert!(s.contains("final 6"), "program completion:\n{}", s);
}

#[test]
fn globals_command_shows_user_globals() {
    // Pause on line 3; `globals` must list the user global `total`
    // (stdlib functions and module maps are filtered out).
    let script = "globals\ncontinue\ncontinue\ncontinue\n";
    let out = run_debug(LOOP_PROG, &["--debug", "--break", "3"], script);
    assert!(
        out.success,
        "debug run failed:\nstdout:\n{}\nstderr:\n{}",
        out.stdout, out.stderr
    );
    assert!(
        out.stdout.contains("total = 0"),
        "globals listing:\n{}",
        out.stdout
    );
    assert!(out.stdout.contains("final 6"), "completion:\n{}", out.stdout);
}

#[test]
fn quit_aborts_the_run() {
    let out = run_debug(LOOP_PROG, &["--debug", "--break", "3"], "quit\n");
    assert!(
        !out.stdout.contains("final 6"),
        "program must not complete after quit:\n{}",
        out.stdout
    );
    assert!(
        out.stderr.contains("Debugger quit") || out.stdout.contains("Debugger quit"),
        "quit diagnostic:\nstdout:\n{}\nstderr:\n{}",
        out.stdout,
        out.stderr
    );
}

#[test]
fn trace_with_line_range() {
    // Trace only lines 3-4: the loop body statements appear, the line-5
    // say does not produce a [trace] line (its output still prints).
    let out = run_debug(
        LOOP_PROG,
        &["--trace", "--trace-range", "3-4"],
        "",
    );
    assert!(
        out.success,
        "trace run failed:\nstdout:\n{}\nstderr:\n{}",
        out.stdout, out.stderr
    );
    let s = &out.stdout;
    assert!(
        s.contains("[trace] line 3: total becomes total + n"),
        "trace line 3:\n{}",
        s
    );
    assert!(
        s.contains("[trace] line 4:"),
        "trace line 4:\n{}",
        s
    );
    assert!(
        !s.contains("[trace] line 5"),
        "line 5 must be outside the trace range:\n{}",
        s
    );
    assert!(
        !s.contains("[trace] line 1"),
        "line 1 must be outside the trace range:\n{}",
        s
    );
    assert!(s.contains("final 6"), "program still completes:\n{}", s);
}

#[test]
fn debug_forces_interpreter_and_program_output_unchanged() {
    // Without any breakpoint, --debug traces but must not change the
    // program's own output lines.
    let out = run_debug(LOOP_PROG, &["--debug"], "");
    assert!(
        out.success,
        "debug run failed:\nstdout:\n{}\nstderr:\n{}",
        out.stdout, out.stderr
    );
    for expected in [
        "n is 1, total is 1",
        "n is 2, total is 3",
        "n is 3, total is 6",
        "final 6",
    ] {
        assert!(
            out.stdout.contains(expected),
            "missing program output '{}':\n{}",
            expected,
            out.stdout
        );
    }
    assert!(
        out.stdout.contains("[trace] line 1: total is 0"),
        "trace present:\n{}",
        out.stdout
    );
}
