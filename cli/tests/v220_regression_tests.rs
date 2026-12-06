use std::path::PathBuf;
use std::process::Command;

fn tsc_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tsc"))
}

fn run_txs(code: &str, backend: &str, extra_args: &[&str]) -> (bool, String, String) {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "techscript_v220_test_{}_{}_{}",
        std::process::id(),
        seq,
        backend
    ));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("test.txs");
    std::fs::write(&file, code).expect("write temp .txs");

    let mut cmd = Command::new(tsc_bin());
    cmd.arg("run").arg(&file).arg("--backend").arg(backend);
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

#[test]
fn test_v220_phase1_modulo_globals_defaults_short_circuit_closures() {
    let src = r#"
say 7 % 3
say 10 % 3
say 7.5 % 2
say -7 % 3
say 7 % -3

STORE is "x.json"
to get():
    send STORE
say get()

count is 0
to bump():
    count becomes count + 1
bump()
bump()
say count

to greet(name, greeting is "Hello"):
    send "{greeting}, {name}"
say greet("Tanmoy")
say greet("Tanmoy", "Hi")

to bad():
    say "BOOM"
    send 1 / 0
say false and bad()
say true or bad()

to make_adder(n):
    to add(x):
        send n + x
    send add
add5 is make_adder(5)
say add5(10)

to make_counter():
    c is 0
    to inc():
        c becomes c + 1
        send c
    send inc
cnt is make_counter()
say cnt()
say cnt()
"#;
    let expected =
        "1\n1\n1.5\n-1\n1\nx.json\n2\nHello, Tanmoy\nHi, Tanmoy\nfalse\ntrue\n15\n1\n2\n";
    for backend in ["vm", "interpreter"] {
        let (ok, stdout, stderr) = run_txs(src, backend, &[]);
        assert!(ok, "backend {} failed: {}", backend, stderr);
        assert_eq!(stdout, expected, "backend {} stdout mismatch", backend);
    }
}

#[test]
fn test_v220_phase1_int_overflow_and_hybrid_syntax_rejected() {
    for backend in ["vm", "interpreter"] {
        let (ok, _, stderr) = run_txs("big is 99999999999999999999\nsay big\n", backend, &[]);
        assert!(!ok, "expected overflow error on {}", backend);
        assert!(
            stderr.contains("E0013"),
            "expected E0013 on {}: {}",
            backend,
            stderr
        );

        let (ok2, _, _) = run_txs("to foo(x) do:\n    send x + 1\n", backend, &[]);
        assert!(!ok2, "expected hybrid syntax rejection on {}", backend);
    }
}

#[test]
fn test_v220_phase2_try_catch_suggestions_and_show() {
    let src = r#"
try:
    x is 1 / 0
catch err:
    say "caught"
show "hello"
"#;
    for backend in ["vm", "interpreter"] {
        let (ok, stdout, stderr) = run_txs(src, backend, &[]);
        assert!(ok, "backend {} failed: {}", backend, stderr);
        assert_eq!(stdout, "caught\nhello\n");
    }

    for backend in ["vm", "interpreter"] {
        let (ok, _, stderr) = run_txs("say len([1, 2, 3])\n", backend, &[]);
        assert!(!ok);
        assert!(
            stderr.contains("length"),
            "expected 'length' suggestion on {}: {}",
            backend,
            stderr
        );
    }
}

#[test]
fn test_v220_phase3_unicode_equality_escapes_math_random_args_and_depth() {
    let src = r#"
s is "héllo"
say length(s)
say s[1]
say s[0..2]
say [1, 2, 3] == [1, 2, 3]
say [1, 2] != [1, 3]
say {"a": 1} == {"a": 1}
say "\{literal\}"
say "{{braces}}"
say math.max(3, 9)
say math.min(3, 9)
say type_of(env.args)
r is random.random()
say r >= 0.0 and r < 1.0
n is random.range(1, 5)
say n >= 1 and n <= 5
"#;
    let expected = "5\né\nhél\ntrue\ntrue\ntrue\n{literal}\n{braces}\n9\n3\nlist\ntrue\ntrue\n";
    for backend in ["vm", "interpreter"] {
        let (ok, stdout, stderr) = run_txs(src, backend, &[]);
        assert!(ok, "backend {} failed: {}", backend, stderr);
        assert_eq!(stdout, expected, "backend {} stdout mismatch", backend);
    }

    // Deeply nested list literal (>256) fails cleanly instead of overflowing Rust stack
    let deep = format!("x is {}\n", "[".repeat(300) + &"]".repeat(300));
    let (ok, _, stderr) = run_txs(&deep, "vm", &[]);
    assert!(!ok);
    assert!(stderr.contains("nesting depth"), "stderr: {}", stderr);
}

#[test]
fn test_v220_phase3_local_modules_and_alias() {
    let dir = std::env::temp_dir().join(format!("techscript_v220_mods_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("mymath.txs"), "to add(a, b):\n    send a + b\n").unwrap();
    let main_file = dir.join("main.txs");
    std::fs::write(
        &main_file,
        "use mymath as m\nuse math as stdm\nsay m.add(20, 22)\nsay stdm.max(4, 7)\n",
    )
    .unwrap();

    for backend in ["vm", "interpreter"] {
        let out = Command::new(tsc_bin())
            .arg("run")
            .arg(&main_file)
            .arg("--backend")
            .arg(backend)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "backend {} failed: {}",
            backend,
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
            "42\n7\n"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_v220_phase4_capability_sandboxing_option_b() {
    let dir = std::env::temp_dir().join(format!("techscript_v220_sec_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("local.txt"), "ok").unwrap();
    let read_local = dir.join("read_local.txs");
    std::fs::write(
        &read_local,
        format!(
            "say file.read(\"{}\")\n",
            dir.join("local.txt")
                .display()
                .to_string()
                .replace('\\', "/")
        ),
    )
    .unwrap();
    let write_local = dir.join("write_local.txs");
    std::fs::write(
        &write_local,
        format!(
            "file.write(\"{}\", \"hi\")\nsay \"wrote\"\n",
            dir.join("out.txt").display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();

    // Default allows reading local directory
    let out = Command::new(tsc_bin())
        .arg("run")
        .arg(&read_local)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok");

    // Default denies write and names --allow-write
    let out_deny = Command::new(tsc_bin())
        .arg("run")
        .arg(&write_local)
        .output()
        .unwrap();
    assert!(!out_deny.status.success());
    assert!(String::from_utf8_lossy(&out_deny.stderr).contains("--allow-write"));

    // --allow-write grants write
    let out_allow = Command::new(tsc_bin())
        .arg("run")
        .arg(&write_local)
        .arg("--allow-write")
        .output()
        .unwrap();
    assert!(out_allow.status.success());
    assert_eq!(String::from_utf8_lossy(&out_allow.stdout).trim(), "wrote");

    let _ = std::fs::remove_dir_all(&dir);
}
