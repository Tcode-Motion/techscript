use std::sync::{Arc, Mutex};
use techscript_errors::DiagnosticReporter;
use techscript_runtime::context::RuntimeConfig;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn range(&mut self, n: usize) -> usize {
        (self.next_u64() as usize) % n
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.range(items.len())]
    }
}

fn gen_expr(rng: &mut Rng, vars: &[&str], depth: usize) -> String {
    if depth >= 3 {
        return match rng.range(6) {
            0 => format!("{}", *rng.pick(&[-5, -1, 0, 1, 2, 3, 7, 10, 42])),
            1 => format!("{}", *rng.pick(&["0.5", "1.5", "2.0", "-3.5"])),
            2 => (*rng.pick(&["true", "false"])).to_string(),
            3 => format!("\"{}\"", *rng.pick(&["hi", "abc", "x", ""])),
            4 if !vars.is_empty() => (*rng.pick(vars)).to_string(),
            _ => "[1, 2, 3]".to_string(),
        };
    }

    match rng.range(10) {
        0 => format!("{}", *rng.pick(&[0, 1, 2, 3, 5, 10, -2])),
        1 => format!("{}", *rng.pick(&["1.5", "2.0", "0.0"])),
        2 => (*rng.pick(&["true", "false"])).to_string(),
        3 => format!("\"{}\"", *rng.pick(&["hello", "world", "a", "bc"])),
        4 if !vars.is_empty() => (*rng.pick(vars)).to_string(),
        5 => {
            let l = gen_expr(rng, vars, depth + 1);
            let r = gen_expr(rng, vars, depth + 1);
            let op = *rng.pick(&["+", "-", "*", "/", "//", "%"]);
            format!("({} {} {})", l, op, r)
        }
        6 => {
            let l = gen_expr(rng, vars, depth + 1);
            let r = gen_expr(rng, vars, depth + 1);
            let op = *rng.pick(&["==", "!=", "<", "<=", ">", ">="]);
            format!("({} {} {})", l, op, r)
        }
        7 => {
            let l = gen_expr(rng, vars, depth + 1);
            let r = gen_expr(rng, vars, depth + 1);
            let op = *rng.pick(&["and", "or"]);
            format!("({} {} {})", l, op, r)
        }
        8 => {
            let a = gen_expr(rng, vars, depth + 1);
            let b = gen_expr(rng, vars, depth + 1);
            format!("[{}, {}]", a, b)
        }
        _ => {
            let v = if vars.is_empty() {
                "a"
            } else {
                *rng.pick(vars)
            };
            format!("\"val={{{}}}\"", v)
        }
    }
}

fn gen_block(rng: &mut Rng, vars: &mut Vec<&'static str>, indent: usize, depth: usize) -> String {
    let pad = "    ".repeat(indent);
    let mut out = String::new();
    let count = 1 + rng.range(3);
    let pool = ["a", "b", "c", "d", "n", "s", "xs"];

    for _ in 0..count {
        let choice = if depth >= 2 {
            rng.range(4)
        } else {
            rng.range(8)
        };
        match choice {
            0 => {
                // Declare or reassign
                if vars.len() < 4 && rng.range(2) == 0 {
                    let name = pool[vars.len()];
                    let expr = gen_expr(rng, vars, 1);
                    out.push_str(&format!("{}{} is {}\n", pad, name, expr));
                    vars.push(name);
                } else if !vars.is_empty() {
                    let name = *rng.pick(vars);
                    let expr = gen_expr(rng, vars, 1);
                    out.push_str(&format!("{}{} becomes {}\n", pad, name, expr));
                }
            }
            1 | 2 => {
                let expr = gen_expr(rng, vars, 1);
                out.push_str(&format!("{}say {}\n", pad, expr));
            }
            3 => {
                // try/catch
                out.push_str(&format!("{}try:\n", pad));
                out.push_str(&format!("{}    say {}\n", pad, gen_expr(rng, vars, 1)));
                out.push_str(&format!("{}catch err:\n", pad));
                out.push_str(&format!("{}    say \"caught\"\n", pad));
            }
            4 => {
                // if / else
                let cond = gen_expr(rng, vars, 2);
                out.push_str(&format!("{}if {}:\n", pad, cond));
                let mut then_vars = vars.clone();
                out.push_str(&gen_block(rng, &mut then_vars, indent + 1, depth + 1));
                if rng.range(2) == 0 {
                    out.push_str(&format!("{}else:\n", pad));
                    let mut else_vars = vars.clone();
                    out.push_str(&gen_block(rng, &mut else_vars, indent + 1, depth + 1));
                }
            }
            5 => {
                // repeat N times
                let n = 1 + rng.range(4);
                out.push_str(&format!("{}repeat {} times:\n", pad, n));
                let mut loop_vars = vars.clone();
                out.push_str(&gen_block(rng, &mut loop_vars, indent + 1, depth + 1));
            }
            6 => {
                // for loop over small list
                out.push_str(&format!("{}for item in [10, 20, 30]:\n", pad));
                let mut loop_vars = vars.clone();
                loop_vars.push("item");
                out.push_str(&gen_block(rng, &mut loop_vars, indent + 1, depth + 1));
            }
            _ => {
                // bounded while loop
                out.push_str(&format!("{}w_cnt is 0\n", pad));
                out.push_str(&format!("{}while w_cnt < 3:\n", pad));
                out.push_str(&format!("{}    w_cnt becomes w_cnt + 1\n", pad));
                out.push_str(&format!("{}    say w_cnt\n", pad));
            }
        }
    }
    out
}

fn generate_program(seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let mut src = String::new();
    let mut vars: Vec<&'static str> = vec!["a", "b", "m"];
    src.push_str(&format!("a is {}\n", *rng.pick(&[-3, 0, 1, 2, 5, 7])));
    src.push_str(&format!(
        "b is {}\n",
        *rng.pick(&["0", "1", "2", "1.5", "\"hi\""])
    ));
    src.push_str("m is {\"k1\": 10, \"k2\": \"v2\"}\n");

    if rng.range(3) == 0 {
        src.push_str("enum Mode\n    Fast\n    Safe\nend\n");
        src.push_str("say Mode.Fast == Mode.Safe\n");
    }

    if rng.range(3) == 0 {
        src.push_str("to helper(x, y):\n");
        src.push_str("    try:\n");
        src.push_str(&format!(
            "        return {}\n",
            gen_expr(&mut rng, &["x", "y"], 1)
        ));
        src.push_str("    catch e:\n");
        src.push_str("        return e.kind\n");
        src.push_str("say helper(a, b)\n");
    }

    if rng.range(4) == 0 {
        src.push_str("say \"k1={m} sum={1 + 2}\"\n");
        src.push_str("xs is [[1, 2], [3, 4]]\n");
        src.push_str("say xs[1][0]\n");
    }

    src.push_str(&gen_block(&mut rng, &mut vars, 0, 0));
    if !src.contains("say ") {
        src.push_str("say a\n");
    }
    src
}

fn classify_err(msg: &str) -> &'static str {
    let lower = msg.to_lowercase();
    if lower.contains("division by zero")
        || lower.contains("divide by zero")
        || lower.contains("modulo by zero")
    {
        "DivZero"
    } else if lower.contains("step limit")
        || lower.contains("max steps")
        || lower.contains("execution limit")
    {
        "StepLimit"
    } else if lower.contains("type")
        || lower.contains("cannot")
        || lower.contains("expected")
        || lower.contains("invalid operand")
    {
        "TypeError"
    } else if lower.contains("index") || lower.contains("out of bounds") {
        "IndexError"
    } else if lower.contains("undefined") || lower.contains("not found") {
        "NameError"
    } else {
        "RuntimeError"
    }
}

fn run_both_in_process(src: &str) -> Result<(bool, String, String, bool, String, String), String> {
    let mut reporter = DiagnosticReporter::new();
    let tokens =
        techscript_lexer::lex(src, &mut reporter).map_err(|d| format!("lex error: {:?}", d))?;
    let program = techscript_parser::parse(&tokens, &mut reporter)
        .map_err(|d| format!("parse error: {:?}", d))?;
    let checked = techscript_semantic::analyze(program, &mut reporter)
        .map_err(|d| format!("semantic error: {:?}", d))?;

    let lowered = techscript_ir::lower(&checked.program, "main");
    let bytecode = techscript_bytecode::compile(&lowered.module);

    let vm_buf = Arc::new(Mutex::new(String::new()));
    let mut vm_cfg = RuntimeConfig::default();
    vm_cfg.max_steps = Some(50_000);
    vm_cfg.output_buffer = Some(Arc::clone(&vm_buf));

    let vm_res = techscript_vm::run_with_config_and_span(bytecode, vm_cfg);
    let vm_out = vm_buf.lock().unwrap().replace("\r\n", "\n");
    let (vm_ok, vm_err) = match vm_res {
        Ok(_) => (true, String::new()),
        Err((e, _)) => (false, e.to_string()),
    };

    let int_buf = Arc::new(Mutex::new(String::new()));
    let mut int_cfg = RuntimeConfig::default();
    int_cfg.max_steps = Some(50_000);
    int_cfg.output_buffer = Some(Arc::clone(&int_buf));

    let int_res = techscript_interpreter::interpret_with_config(checked, int_cfg);
    let int_out = int_buf.lock().unwrap().replace("\r\n", "\n");
    let (int_ok, int_err) = match int_res {
        Ok(_) => (true, String::new()),
        Err(e) => (false, e.to_string()),
    };

    Ok((vm_ok, vm_out, vm_err, int_ok, int_out, int_err))
}

#[test]
fn test_b1_differential_fuzz_10000_programs() {
    let total: u64 = std::env::var("TECHSCRIPT_FUZZ_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);
    let mut executed = 0u64;
    let _shown_errs = 0u64;
    let mut divergences = Vec::new();

    for i in 0..total {
        let seed = 0x5EED_2400_0000_0001u64.wrapping_add(i);
        let src = generate_program(seed);
        let res = std::panic::catch_unwind(|| run_both_in_process(&src));
        match res {
            Err(_) => {
                divergences.push(format!("PANIC on seed {}:\n{}", seed, src));
                if divergences.len() >= 10 {
                    break;
                }
            }
            Ok(Err(_compile_err)) => {}
            Ok(Ok((vm_ok, vm_out, vm_err, int_ok, int_out, int_err))) => {
                executed += 1;
                if vm_ok != int_ok {
                    divergences.push(format!(
                        "STATUS DIVERGENCE seed {}:\n{}\nVM ok={} err={}\nINT ok={} err={}\nVM out={:?}\nINT out={:?}",
                        seed, src, vm_ok, vm_err, int_ok, int_err, vm_out, int_out
                    ));
                } else if vm_ok && vm_out != int_out {
                    divergences.push(format!(
                        "STDOUT DIVERGENCE seed {}:\n{}\nVM out={:?}\nINT out={:?}",
                        seed, src, vm_out, int_out
                    ));
                } else if !vm_ok && classify_err(&vm_err) != classify_err(&int_err) {
                    divergences.push(format!(
                        "ERROR CLASS DIVERGENCE seed {}:\n{}\nVM err={} ({})\nINT err={} ({})",
                        seed,
                        src,
                        vm_err,
                        classify_err(&vm_err),
                        int_err,
                        classify_err(&int_err)
                    ));
                }
                if divergences.len() >= 10 {
                    break;
                }
            }
        }
    }

    assert!(
        divergences.is_empty(),
        "Found {} differential fuzz divergences (executed {}):\n\n{}",
        divergences.len(),
        executed,
        divergences.join("\n---\n")
    );
    assert!(
        executed >= 5_000,
        "Expected at least 5,000 executed fuzz programs, got {}",
        executed
    );
}
