use std::path::PathBuf;
use std::process::Command;

fn tsc_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tsc"))
}

fn run_txs(code: &str, backend: &str, extra_args: &[&str]) -> (bool, String, String) {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "techscript_v240_test_{}_{}_{}",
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

#[test]
fn test_a1_threads_share_passed_cell_200() {
    let src = r#"
counter is sync.shared(0)
to worker(c):
    repeat 100 times:
        c.add(1)

h1 is thread.spawn(worker, counter)
h2 is thread.spawn(worker, counter)
thread.join(h1)
thread.join(h2)
say counter.get()
"#;
    assert_diff_ok(src, &["--allow-run"], "200\n");
}

#[test]
fn test_a1_threads_share_global_cell_200() {
    let src = r#"
counter is sync.shared(0)
to worker():
    repeat 100 times:
        counter.add(1)

h1 is thread.spawn(worker)
h2 is thread.spawn(worker)
thread.join(h1)
thread.join(h2)
say counter.get()
"#;
    assert_diff_ok(src, &["--allow-run"], "200\n");
}

#[test]
fn test_a1_channel_producer_consumer_across_spawn() {
    let src = r#"
ch is make_channel()
to producer(c):
    send_channel(c, 42)
    send_channel(c, 58)

h is thread.spawn(producer, ch)
a is recv_channel(ch)
b is recv_channel(ch)
thread.join(h)
say a + b
"#;
    assert_diff_ok(src, &["--allow-run"], "100\n");
}

fn assert_diff_err(code: &str, extra_args: &[&str]) {
    let (vm_ok, vm_out, vm_err) = run_txs(code, "vm", extra_args);
    assert!(
        !vm_ok,
        "Expected VM to fail, but it succeeded:\nstdout:\n{}",
        vm_out
    );
    assert!(
        !vm_err.contains("panicked at"),
        "VM panicked:\n{}",
        vm_err
    );

    let (int_ok, int_out, int_err) = run_txs(code, "interpreter", extra_args);
    assert!(
        !int_ok,
        "Expected Interpreter to fail, but it succeeded:\nstdout:\n{}",
        int_out
    );
    assert!(
        !int_err.contains("panicked at"),
        "Interpreter panicked:\n{}",
        int_err
    );
}

#[test]
fn test_b2_numeric_edges() {
    let ok_src = r#"
use std.math
min_i is -9223372036854775807 - 1
say min_i % -1
nan_val is math.sqrt(-1.0)
say nan_val == nan_val
say nan_val != nan_val
say 9007199254740992 == 9007199254740992.0
say 9007199254740993 == 9007199254740992.0
"#;
    assert_diff_ok(ok_src, &[], "0\nfalse\ntrue\ntrue\nfalse\n");

    // -i64::MIN, i64::MIN // -1, and / 0 must error cleanly, never panic
    assert_diff_err("min_i is -9223372036854775807 - 1\nsay -min_i\n", &[]);
    assert_diff_err("min_i is -9223372036854775807 - 1\nsay min_i // -1\n", &[]);
    assert_diff_err("say 0.0 / 0.0\n", &[]);
    assert_diff_err("say 1 / 0\n", &[]);
    assert_diff_err("say 1 % 0\n", &[]);
}

#[test]
fn test_b3_unicode_scalar_indexing() {
    let src = r#"
s is "héllo"
say s[1]
say length("🚀")
e is "🚀abc"
say e[0]
say s[1..3]
"#;
    assert_diff_ok(src, &[], "é\n1\n🚀\néll\n");
}

#[test]
fn test_b4_cyclic_display_and_eq() {
    let src = r#"
use std.collections
xs is [1]
collections.push(xs, xs)
say xs
say xs == xs
"#;
    assert_diff_ok(src, &[], "[1, [...]]\ntrue\n");
}

#[test]
fn test_b5_control_flow_closures_recursion() {
    let src = r#"
to fact(n):
    if n <= 1:
        return 1
    return n * fact(n - 1)

say fact(6)

total is 0
for i in [1, 2, 3, 4]:
    if i == 2:
        continue
    if i == 4:
        break
    total becomes total + i
say total
"#;
    assert_diff_ok(src, &[], "720\n4\n");
}

#[test]
fn test_b6_error_paths_no_panic() {
    assert_diff_err("to add(a, b):\n    return a + b\nsay add(1)\n", &[]);
    assert_diff_err("xs is [1, 2]\nsay xs[99]\n", &[]);
    assert_diff_err("say undefined_var_xyz\n", &[]);
}

#[test]
fn test_b7_concurrency_100_threads_and_error_join() {
    let src_100 = r#"
use std.collections
counter is sync.shared(0)
to worker(c):
    c.add(1)

handles is []
repeat 100 times:
    collections.push(handles, thread.spawn(worker, counter))

for h in handles:
    thread.join(h)

say counter.get()
"#;
    assert_diff_ok(src_100, &["--allow-run"], "100\n");

    let src_err = r#"
to boom():
    x is 1 / 0

h is thread.spawn(boom)
thread.join(h)
"#;
    assert_diff_err(src_err, &["--allow-run"]);
}

#[test]
fn test_b8_sandbox_denies_without_grants() {
    assert_diff_err("use std.socket\nsocket.connect(\"127.0.0.1\", 80)\n", &[]);
    assert_diff_err("use std.parallel\nparallel.run(to (): return 1)\n", &[]);
    assert_diff_err("use std.scheduler\nscheduler.delay(1, to (): say 1)\n", &[]);
    assert_diff_err("use std.sqlite\nsqlite.open(\"blocked.db\")\n", &[]);
}

#[test]
fn test_b9_deep_nesting_bom_crlf_circular_import() {
    // 1000-level paren nesting must produce clean error, not stack overflow
    let deep_parens = format!("say {}1{}\n", "(".repeat(1000), ")".repeat(1000));
    assert_diff_err(&deep_parens, &[]);

    // UTF-8 BOM + CRLF must execute cleanly
    let bom_crlf = "\u{FEFF}x is 21\r\nsay x * 2\r\n";
    assert_diff_ok(bom_crlf, &[], "42\n");

    // Circular import must produce clean error
    let dir = std::env::temp_dir().join(format!("ts_circ_import_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("a.txs"), "use \"./b.txs\"\nsay 1\n").unwrap();
    std::fs::write(dir.join("b.txs"), "use \"./a.txs\"\nsay 2\n").unwrap();
    let out = Command::new(tsc_bin())
        .current_dir(&dir)
        .arg("run")
        .arg(dir.join("a.txs"))
        .output()
        .expect("run circular import");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked at"));
}

#[test]
fn test_b10_max_steps_and_fmt_idempotent() {
    // --max-steps halts infinite loop cleanly on both engines
    let inf_loop = "while true:\n    x is 1\n";
    assert_diff_err(inf_loop, &["--max-steps", "100"]);

    // Formatter idempotency + --check via CLI
    let dir = std::env::temp_dir().join(format!("ts_fmt_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("sample.txs");
    let messy = "\u{FEFF}to greet(name):   \r\n\t say \"Hello, {name}!\"\r\n\r\n\r\n\r\ngreet(\"TechScript\")   \r\n";
    std::fs::write(&file, messy).unwrap();

    // --check must fail before formatting
    let check1 = Command::new(tsc_bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .expect("fmt check 1");
    assert!(!check1.status.success());

    // Format in place
    let fmt1 = Command::new(tsc_bin())
        .arg("fmt")
        .arg(&file)
        .output()
        .expect("fmt 1");
    assert!(fmt1.status.success());

    let formatted1 = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted1,
        "to greet(name):\n    say \"Hello, {name}!\"\n\ngreet(\"TechScript\")\n"
    );

    // --check must pass after formatting
    let check2 = Command::new(tsc_bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .expect("fmt check 2");
    assert!(check2.status.success());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_b1_fuzz_seed_2001_truthiness_parity() {
    let src = r#"
if 0.0:
    say "t1"
else:
    say "f1"
if 0:
    say "t2"
else:
    say "f2"
if none:
    say "t3"
else:
    say "f3"
"#;
    assert_diff_ok(src, &[], "t1\nt2\nf3\n");
}
