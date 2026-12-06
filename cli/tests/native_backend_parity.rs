//! Phase 3 (native backend) parity tests.
//!
//! Every program here is run under BOTH the bytecode VM and the Cranelift
//! native backend (`--backend native`) through the real `tsc` binary, and
//! the native run must succeed with byte-identical stdout. Programs using
//! constructs the native backend does not implement yet must still succeed
//! via the documented whole-module VM fallback.

use std::path::PathBuf;
use std::process::Command;

fn tsc_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tsc"))
}

fn run_one(backend: &str, code: &str, extra_args: &[&str]) -> (bool, String, String) {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "techscript_native_parity_{}_{}_{}",
        std::process::id(),
        seq,
        backend
    ));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("test.txs");
    std::fs::write(&file, code).expect("write temp .txs");

    let mut cmd = Command::new(tsc_bin());
    cmd.current_dir(&dir)
        .arg("run")
        .arg(&file)
        .arg("--backend")
        .arg(backend);
    for a in extra_args {
        cmd.arg(a);
    }
    let out = cmd.output().expect("run tsc");
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

/// Runs a program under VM and native; asserts both succeed with identical
/// stdout, and returns the shared output.
fn run_native_vs_vm(code: &str, extra_args: &[&str]) -> String {
    let (vm_ok, vm_out, vm_err) = run_one("vm", code, extra_args);
    assert!(vm_ok, "VM run failed:\nstdout:\n{}\nstderr:\n{}", vm_out, vm_err);
    let (nt_ok, nt_out, nt_err) = run_one("native", code, extra_args);
    assert!(
        nt_ok,
        "Native run failed:\nstdout:\n{}\nstderr:\n{}",
        nt_out, nt_err
    );
    assert_eq!(
        vm_out, nt_out,
        "Native stdout differs from VM stdout\nVM:\n{}\nNative:\n{}",
        vm_out, nt_out
    );
    nt_out
}

#[test]
fn test_phase2_env_args_repro_native() {
    // Same program as the Phase 2 regression (never prints env.args[0],
    // which is the per-run script path).
    let src = r#"
use std.env
say length(env.args)
say env.args[1]
say env.args[2]
say type_of(env.args)
"#;
    let out = run_native_vs_vm(src, &["--", "alpha", "beta"]);
    assert_eq!(out, "3\nalpha\nbeta\nlist\n");
}

#[test]
fn test_phase2_map_iteration_repro_native() {
    let src = r#"
user is {"name": "Asha", "city": "Kolkata", "pin": 700001}
user["lang"] is "Bangla"
for key in user:
    say "{key} is {user[key]}"
say "count done"
empty is {}
for key in empty:
    say "never {key}"
say "empty done"
for n in [10, 20, 30]:
    say n
"#;
    let out = run_native_vs_vm(src, &[]);
    assert_eq!(
        out,
        "name is Asha\ncity is Kolkata\npin is 700001\nlang is Bangla\ncount done\nempty done\n10\n20\n30\n"
    );
}

#[test]
fn test_benchmark_programs_native_parity() {
    let suite = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../benchmarks/suite");
    for name in [
        "loop_1m",
        "fib_30",
        "string_build",
        "list_ops",
        "json_roundtrip",
        "sort_10k",
        "expense_tracker",
        "word_freq_36k",
        "log_parse_12k",
    ] {
        let path = suite.join(format!("{}.txs", name));
        let src = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {}", path.display(), e));
        let out = run_native_vs_vm(&src, &[]);
        assert!(!out.is_empty(), "benchmark {} produced no output", name);
    }
}

#[test]
fn test_native_recursion_defaults_and_floats() {
    let src = r#"
to fib(n):
    if n <= 1:
        return n
    return fib(n - 1) + fib(n - 2)
say fib(15)
to greet(name, punct is "!"):
    return "hi " + name + punct
say greet("bob")
say greet("bob", "?")
x is 7
y is 2
say x / y
say x // y
say x % y
say x ** y
say -x
say 1.5 + 2.25
say 10 - 4.5
"#;
    let out = run_native_vs_vm(src, &[]);
    assert_eq!(
        out,
        "610\nhi bob!\nhi bob?\n3.5\n3\n1\n49\n-7\n3.75\n5.5\n"
    );
}

#[test]
fn test_native_collections_and_control_flow() {
    let src = r#"
xs is [3, 1, 4, 1, 5, 9, 2, 6]
total is 0
for v in xs:
    if v % 2 == 0:
        continue
    total becomes total + v
say total
say xs[-1]
say length(xs)
m is {"a": 1}
m["b"] is 2
say m.a + m["b"]
say "a" in m
say 5 in xs
i is 0
while true:
    i becomes i + 1
    if i >= 3:
        break
say i
say true and false
say true or false
say not true
"#;
    let out = run_native_vs_vm(src, &[]);
    assert_eq!(out, "19\n6\n8\n3\ntrue\ntrue\n3\nfalse\ntrue\nfalse\n");
}

#[test]
fn test_native_unsupported_construct_falls_back_to_vm() {
    // Nine parameters exceed the native calling convention (max 8), so the
    // whole module must fall back to the VM and still produce the VM result.
    let src = r#"
to f(a, b, c, d, e, f, g, h, i):
    return a + i
say f(1, 2, 3, 4, 5, 6, 7, 8, 9)
"#;
    let out = run_native_vs_vm(src, &[]);
    assert_eq!(out, "10\n");
}

#[test]
fn test_native_error_parity_division_by_zero() {
    for src in ["say 1 / 0\n", "say 1 % 0\n", "say 1 // 0\n"] {
        let (vm_ok, _, _) = run_one("vm", src, &[]);
        let (nt_ok, _, _) = run_one("native", src, &[]);
        assert!(!vm_ok, "VM unexpectedly accepted: {}", src);
        assert!(!nt_ok, "Native unexpectedly accepted: {}", src);
    }
}
