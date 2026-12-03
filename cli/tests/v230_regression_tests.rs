use std::path::PathBuf;
use std::process::Command;

fn tsc_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tsc"))
}

fn run_txs_in_dir(
    dir: &std::path::Path,
    filename: &str,
    code: &str,
    backend: &str,
    extra_args: &[&str],
) -> (bool, String, String) {
    let _ = std::fs::create_dir_all(dir);
    let file = dir.join(filename);
    std::fs::write(&file, code).expect("write temp .txs");

    let mut cmd = Command::new(tsc_bin());
    cmd.current_dir(dir)
        .arg("run")
        .arg(&file)
        .arg("--backend")
        .arg(backend);
    for a in extra_args {
        cmd.arg(a);
    }
    let out = cmd.output().expect("run tsc");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

fn run_txs(code: &str, backend: &str, extra_args: &[&str]) -> (bool, String, String) {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "techscript_v230_test_{}_{}_{}",
        std::process::id(),
        seq,
        backend
    ));
    let res = run_txs_in_dir(&dir, "test.txs", code, backend, extra_args);
    let _ = std::fs::remove_dir_all(&dir);
    res
}

fn assert_diff_ok(code: &str, extra_args: &[&str], expected_stdout: &str) {
    let (vm_ok, vm_out, vm_err) = run_txs(code, "vm", extra_args);
    assert!(vm_ok, "VM failed:\nstdout:\n{}\nstderr:\n{}", vm_out, vm_err);
    let (int_ok, int_out, int_err) = run_txs(code, "interpreter", extra_args);
    assert!(
        int_ok,
        "Interpreter failed:\nstdout:\n{}\nstderr:\n{}",
        int_out, int_err
    );
    assert_eq!(vm_out, int_out, "VM vs Interpreter stdout divergence");
    assert_eq!(vm_out, expected_stdout);
}

fn assert_diff_err(code: &str, extra_args: &[&str], expected_err_substr: &str) {
    let (vm_ok, vm_out, vm_err) = run_txs(code, "vm", extra_args);
    assert!(
        !vm_ok,
        "VM unexpectedly succeeded:\nstdout:\n{}\nstderr:\n{}",
        vm_out, vm_err
    );
    let (int_ok, int_out, int_err) = run_txs(code, "interpreter", extra_args);
    assert!(
        !int_ok,
        "Interpreter unexpectedly succeeded:\nstdout:\n{}\nstderr:\n{}",
        int_out, int_err
    );
    assert!(
        vm_err.contains(expected_err_substr),
        "VM stderr missing '{}':\n{}",
        expected_err_substr,
        vm_err
    );
    assert!(
        int_err.contains(expected_err_substr),
        "Interpreter stderr missing '{}':\n{}",
        expected_err_substr,
        int_err
    );
}

#[test]
fn test_1a_coherent_numeric_model_and_indexing() {
    let src = r#"
say 7 / 2
say 7 // 2
say (6 / 3) == 2
say 7.0 + 2
say 1 < 1.5
say 9007199254740993 == 9007199254740992.0
say "1" == 1
"#;
    assert_diff_ok(
        src,
        &[],
        "3.5\n3\ntrue\n9\ntrue\nfalse\nfalse\n",
    );
    assert_diff_err("say 0.0 / 0.0\n", &[], "ivision by zero");

    assert_diff_err(
        "items is [10, 20, 30]\nsay items[1.5]\n",
        &[],
        "E1011",
    );
    assert_diff_err(
        "items is [10, 20, 30]\nitems[1.5] becomes 99\n",
        &[],
        "E1011",
    );
}

#[test]
fn test_1b_arity_and_unknown_module_fields() {
    assert_diff_err(
        "to add(a, b):\n    return a + b\nsay add(1)\n",
        &[],
        "Arity mismatch",
    );
    assert_diff_err("say math.does_not_exist\n", &[], "Available exports");
    assert_diff_ok("m is {\"a\": 1}\nsay m.missing\n", &[], "none\n");
}

#[test]
fn test_1c_thread_shared_state() {
    let src = r#"
counter is sync.shared(0)
to worker(c):
    c.add(1)

h1 is thread.spawn(worker, counter)
h2 is thread.spawn(worker, counter)
thread.join(h1)
thread.join(h2)
say counter.get()
"#;
    assert_diff_ok(src, &["--allow-run"], "2\n");
}

#[test]
fn test_1d_sqlite_capability_and_memory() {
    assert_diff_ok(
        "db is sqlite.open(\":memory:\")\nsay db > 0\n",
        &[],
        "true\n",
    );
    assert_diff_err(
        "db is sqlite.open(\"evil.db\")\n",
        &[],
        "Permission denied",
    );
}

#[test]
fn test_1e_trailing_cli_args() {
    let src = r#"
say length(env.args) >= 3
say env.args[1]
say env.args[2]
"#;
    assert_diff_ok(src, &["--", "alpha", "beta"], "true\nalpha\nbeta\n");
}

#[test]
fn test_1f_real_regex_module() {
    let src = r##"
say regex.matches("[0-9]+", "abc123")
say regex.full_match("[0-9]+", "abc123")
say regex.full_match("[0-9]+", "123")
say regex.find("[0-9]+", "a12b34")
say regex.find_all("[0-9]+", "a12b34")
say regex.captures("([a-z]+)([0-9]+)", "item42")
say regex.replace("[0-9]+", "a12b34", "#")
"##;
    assert_diff_ok(
        src,
        &[],
        "true\nfalse\ntrue\n12\n[12, 34]\n[item42, item, 42]\na#b#\n",
    );
    assert_diff_err(
        "say regex.matches(\"[unclosed\", \"abc\")\n",
        &[],
        "Invalid regex",
    );
}

#[test]
fn test_1g_manifest_fail_closed_and_allow() {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("techscript_1g_{}_{}", std::process::id(), seq));
    let _ = std::fs::create_dir_all(&dir);

    // 1. Manifest without capabilities -> fail-closed (FileSystem write denied)
    std::fs::write(dir.join("techscript.toml"), "[package]\nname = \"demo\"\n").unwrap();
    let (ok, _, err) = run_txs_in_dir(
        &dir,
        "app.txs",
        "file.write(\"out.txt\", \"hi\")\n",
        "vm",
        &[],
    );
    assert!(!ok, "Expected write denial with empty manifest");
    assert!(err.contains("Permission denied"), "stderr:\n{}", err);

    // 2. Manifest with capabilities = ["FileSystem"] -> write inside project allowed
    std::fs::write(
        dir.join("techscript.toml"),
        "[package]\nname = \"demo\"\ncapabilities = [\"FileSystem\"]\n",
    )
    .unwrap();
    let (ok2, _, err2) = run_txs_in_dir(
        &dir,
        "app.txs",
        "file.write(\"out.txt\", \"hi\")\nsay file.read(\"out.txt\")\n",
        "vm",
        &[],
    );
    assert!(ok2, "Expected write allowed with manifest:\n{}", err2);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_1h_map_keys_and_is_index_assign() {
    let src = r#"
m is {}
m["k"] is "v"
m[1] is "one"
m[true] is "yes"
say m["k"]
say m[1]
say m[true]
"#;
    assert_diff_ok(src, &[], "v\none\nyes\n");
    assert_diff_err(
        "m is {}\nm[[1, 2]] is 3\n",
        &[],
        "map keys must be strings, ints, or bools",
    );
}

#[test]
fn test_1i_stdlib_completeness() {
    let src = r#"
say math.pi > 3.14
say math.e > 2.71
xs is [3, 1, 2]
collections.sort(xs)
say xs
collections.reverse(xs)
say xs
say length(datetime.now()) > 10
say length(uuid.v4()) > 10
enc is encoding.to_base64("hello")
say enc
say encoding.from_base64(enc)
say csv.encode([["a", "b"], ["1", "2"]])
"#;
    assert_diff_ok(
        src,
        &[],
        "true\ntrue\n[1, 2, 3]\n[3, 2, 1]\ntrue\ntrue\naGVsbG8=\nhello\na,b\n1,2\n",
    );
    assert_diff_err(
        "xs is [1, \"a\"]\ncollections.sort(xs)\n",
        &[],
        "Type mismatch",
    );
}

#[test]
fn test_1j_block_scoped_is_benchmark_and_flags() {
    let src = r#"
x is 10
if true:
    x is 20
    say x
say x

to work():
    return 1 + 1

r1 is benchmark.run(work, 5)
r2 is benchmark.run("work", 5, work)
say r1.iterations
say r2.iterations
say r2.name
"#;
    assert_diff_ok(src, &["--allow-read"], "20\n10\n5\n5\nwork\n");

    let (_, _, vm_err) = run_txs("say 1 + \"a\"\n", "vm", &[]);
    assert!(
        !vm_err.contains("TypeError[E1011]: TypeError[E1011]:"),
        "Doubled prefix found:\n{}",
        vm_err
    );
}
