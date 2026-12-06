//! Phase 2 (v2.5.1) parity regressions.
//!
//! Bug 1: `env.args` had two registrations (a stdlib function export and an
//! engine-inserted list), so it surfaced as `<function args>` on one path
//! and made the function uncallable on another. Canonical behaviour, per
//! docs/TECHSCRIPT_LANGUAGE_REFERENCE.md: `env.args` is a List of CLI
//! arguments. The stdlib export is gone; both engines insert the list.
//!
//! Bug 2: direct map iteration (`for key in map`, promised by
//! docs/language/maps.md) errored E1011 in the interpreter and silently
//! yielded Null per entry in the VM. Both engines now iterate the keys in
//! insertion order.

use std::path::PathBuf;
use std::process::Command;

fn tsc_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tsc"))
}

fn run_one(backend: &str, code: &str, extra_args: &[&str]) -> (bool, String, String) {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "techscript_v251_regress_{}_{}_{}",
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

fn run_both(code: &str, extra_args: &[&str]) -> (String, String) {
    let run = |backend: &str| {
        let (ok, stdout, stderr) = run_one(backend, code, extra_args);
        assert!(
            ok,
            "Backend {} failed:\nstdout:\n{}\nstderr:\n{}",
            backend, stdout, stderr
        );
        stdout
    };
    (run("vm"), run("interpreter"))
}

#[test]
fn test_env_args_is_a_list_in_both_engines() {
    // env.args[0] is the script path (differs per temp dir), so the test
    // prints the length, the user arguments and the type instead.
    let src = r#"
use std.env
say length(env.args)
say env.args[1]
say env.args[2]
say type_of(env.args)
"#;
    let (vm_out, int_out) = run_both(src, &["--", "alpha", "beta"]);
    assert_eq!(vm_out, int_out);
    assert_eq!(vm_out, "3\nalpha\nbeta\nlist\n");
}

#[test]
fn test_env_args_is_iterable_in_both_engines() {
    let src = r#"
use std.env
total is 0
for a in env.args:
    total becomes total + 1
say total
"#;
    let (vm_out, int_out) = run_both(src, &["--", "x"]);
    assert_eq!(vm_out, int_out);
    assert_eq!(vm_out, "2\n");
}

#[test]
fn test_env_args_call_form_rejected_in_both_engines() {
    // The old stdlib function export is gone: calling the list must fail in
    // both engines (previously one path printed `<function args>` and the
    // other disagreed about what `env.args` even was).
    let src = "say env.args()\n";
    for backend in ["vm", "interpreter"] {
        let (ok, stdout, _stderr) = run_one(backend, src, &[]);
        assert!(
            !ok,
            "Backend {} unexpectedly accepted env.args(): {}",
            backend, stdout
        );
        assert!(
            !stdout.contains("<function args>"),
            "Backend {} surfaced the old function value: {}",
            backend,
            stdout
        );
    }
}

#[test]
fn test_direct_map_iteration_in_both_engines() {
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
user2 is {"a": 1, "b": 2, "c": 3}
for key in user2:
    if key == "b":
        break
    say "first {key}"
"#;
    let (vm_out, int_out) = run_both(src, &[]);
    assert_eq!(vm_out, int_out);
    assert_eq!(
        vm_out,
        "name is Asha\ncity is Kolkata\npin is 700001\nlang is Bangla\n\
         count done\nempty done\n10\n20\n30\nfirst a\n"
    );
}
