use std::path::PathBuf;
use std::process::Command;

fn tsc_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tsc"))
}

fn run_both(code: &str, extra_args: &[&str]) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let run_one = |backend: &str| {
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "techscript_v250_parity_{}_{}_{}",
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
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        assert!(
            out.status.success(),
            "Backend {} failed:\nstdout:\n{}\nstderr:\n{}",
            backend,
            stdout,
            stderr
        );
        stdout
    };

    (run_one("vm"), run_one("interpreter"))
}

#[test]
fn test_a2_map_insertion_order_and_json_encode() {
    let src = r#"
use std.collections
use std.json
m is {"z": 1, "a": 2, "m": 3}
m["b"] is 4
for k in collections.keys(m):
    say "{k}:{m[k]}"
say json.stringify(m)
"#;
    let (vm_out, int_out) = run_both(src, &[]);
    assert_eq!(vm_out, int_out);
    assert_eq!(
        vm_out,
        "z:1\na:2\nm:3\nb:4\n{\"z\":1,\"a\":2,\"m\":3,\"b\":4}\n"
    );
}

#[test]
fn test_a3_interpreter_function_hoisting_and_env_args() {
    let src = r#"
use std.env
say greet("TechScript")
say length(env.args) >= 1

to greet(name):
    return "Hello, {name}!"
"#;
    let (vm_out, int_out) = run_both(src, &["--", "arg1", "arg2"]);
    assert_eq!(vm_out, int_out);
    assert_eq!(vm_out, "Hello, TechScript!\ntrue\n");
}

#[test]
fn test_a1_enum_and_error_object_parity() {
    let src = r#"
enum Color
    Red
    Green
end

say Color.Red == Color.Red
say Color.Red == Color.Green

try:
    x is 1 / 0
catch err:
    say err.message
    say err.kind
"#;
    let (vm_out, int_out) = run_both(src, &[]);
    assert_eq!(vm_out, int_out);
    assert!(vm_out.starts_with("true\nfalse\n"));
}

#[test]
fn test_b1_string_escapes_and_lines() {
    let src = r#"
use std.string
s is "x\ny\tz\\q\"r"
say length("x\ny")
say s
lines is string.lines("a\r\nb\nc")
say length(lines)
say lines[0]
say lines[1]
say lines[2]
"#;
    let (vm_out, int_out) = run_both(src, &[]);
    assert_eq!(vm_out, int_out);
    assert_eq!(vm_out, "3\nx\ny\tz\\q\"r\n3\na\nb\nc\n");
}

#[test]
fn test_b2_csv_rfc4180_parity() {
    let src = r#"
use std.csv
rows is csv.parse("name,note\r\n\"Alice, B\",\"hi \"\"there\"\"\"\r\nBob,\"line1\nline2\"")
say length(rows)
say rows[1][0]
say rows[1][1]
say rows[2][1]
"#;
    let (vm_out, int_out) = run_both(src, &[]);
    assert_eq!(vm_out, int_out);
    assert_eq!(vm_out, "3\nAlice, B\nhi \"there\"\nline1\nline2\n");
}

#[test]
fn test_b3_interpolation_expressions_and_error() {
    let src = r#"
to add(x, y):
    return x + y

m is {"a": 42, "b": "ok"}
say "key={m['a']} sum={1 + 2 * 3} fn={add(10, 5)}"
"#;
    let (vm_out, int_out) = run_both(src, &[]);
    assert_eq!(vm_out, int_out);
    assert_eq!(vm_out, "key=42 sum=7 fn=15\n");

    // Malformed interpolation must fail at compile time, never print raw `{...}`
    let bad = "say \"bad={1 + }\"\n";
    let mut cmd = Command::new(tsc_bin());
    let dir = std::env::temp_dir().join(format!("ts_bad_interp_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("bad.txs");
    std::fs::write(&file, bad).unwrap();
    let out = cmd.arg("run").arg(&file).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success());
}

#[test]
fn test_b4_b5_stdlib_membership_and_numeric_display() {
    let src = r#"
use std.file
use std.string
use std.collections

say "ell" in "hello"
say 2 in [1, 2, 3]
say "k" in {"k": 1}
say string.starts_with("hello", "he")
say string.ends_with("hello", "lo")
say string.index_of("héllo", "l")
say to_int(3.9)
say string.format_number(17832.620000000006, 2, ",")
say 0.1 + 0.2
say 6.0 / 3.0

rows is [{"name": "b", "age": 30}, {"name": "a", "age": 20}]
collections.sort_by(rows, "age")
say rows[0]["name"]

xs is [10, 20, 30]
removed is collections.remove(xs, 1)
say removed
say length(xs)

entries is file.list_dir(".")
say "test.txs" in entries
st is file.stat("test.txs")
say st["is_file"]
say st["size"] > 0
"#;
    let (vm_out, int_out) = run_both(src, &[]);
    assert_eq!(vm_out, int_out);
    assert_eq!(
        vm_out,
        "true\ntrue\ntrue\ntrue\ntrue\n2\n3\n17,832.62\n0.3\n2\na\n20\n2\ntrue\ntrue\ntrue\n"
    );
}
