# TechScript v2.5.0 Verification Evidence Log

Running record of every failing reproduction, code fix, and passing verification across Parts A–F.

---

## Part A: Engine Parity & Correctness Debts

### Baseline (v2.4.0 / `main`)
- `python verify_all_examples.py --backend vm`: **62/66** passed. Failures:
  1. `examples/appforge/techscript-appforge/android/app/src/main/assets/txs/MainActivity.txs` — `Stack overflow: call stack exceeded limit of 1000 frames` at `main()`
  2. `examples/appforge/techscript-appforge/src/MainActivity.txs` — `Stack overflow: call stack exceeded limit of 1000 frames` at `main()`
  3. `examples/enums/enums.txs` — `TypeError[E1011]: cannot access field 'Red' on null`
  4. `examples/error_handling/errors.txs` — `TypeError[E1011]: cannot access field 'message' on string`
- `python verify_all_examples.py --backend interpreter`: **63/66** passed. Failures:
  1. `examples/collections/collections.txs` — map iteration order mismatch (`apple, banana, cherry` vs `banana, apple, cherry`)
  2. `examples/file_reader/reader.txs` — `Invalid operation: Cannot reassign constant variable 'content'`
  3. `examples/oop/oop.txs` — `Invalid operation: Cannot reassign constant variable 'circle'`

---
### Fixes & Passing Runs (Part A)
- **A1 (No content-based routing + VM/Interpreter 66/66):**
  - Removed keyword auto-routing (`["class", "struct", "enum"]`, DSL keywords) in `cli/src/commands/run.rs`.
  - Renamed synthetic top-level IR function from `"main"` to `"__entry__"` and lowered `ModelDecl` constructors/methods + `EnumDecl` variant maps in `compiler/ir/src/lowering.rs`, `compiler/bytecode/src/lowering.rs`, `runtime/vm/src/{vm.rs, executor.rs}`.
  - Unified `try/catch` error map `{message, kind}` in `runtime/vm/src/{executor.rs, error.rs}` and `runtime/interpreter/src/statements.rs`.
  - Set `is_constant: false` on global stdlib exports in `runtime/interpreter/src/interpreter.rs` so `file_reader/reader.txs` and `oop/oop.txs` pass on both engines.
  - **Passing run:** `python verify_all_examples.py --backend vm` → **66/66 passed**; `python verify_all_examples.py --backend interpreter` → **66/66 passed**.
- **A2 (Insertion-ordered maps & `json.encode`):**
  - Fixed `Opcode::MakeMap` in `runtime/vm/src/executor.rs` to reverse popped pairs before inserting into `IndexMap`; enabled `serde_json/preserve_order` in `stdlib/Cargo.toml` and proper JSON string escaping in `stdlib/src/json.rs`.
  - Updated `examples/collections/expected.txt` and `examples/json_parser/expected.txt` to true insertion order.
- **A3 (Interpreter hoisting & `env.args` parity):**
  - Hoisted top-level `FuncDecl`s in `runtime/interpreter/src/interpreter.rs` and fixed `collect.rs` to hoist full parameter arity (`vec![any(); decl.params.len()]`).
  - **Passing run:** `cargo test -p techscript_cli --test v250_parity_tests` → **3/3 passed**.
- **A4 (Extended differential fuzzer):**
  - Extended `cli/tests/diff_fuzzer_tests.rs` grammar to cover map literals, enums, `try/catch` error objects (`e.kind`), nested collections, interpolation expressions, and mixed numeric types; fixed `//` comment vs `DoubleSlash` disambiguation in `compiler/lexer/src/lib.rs`.
  - **Passing run:** `cargo test -p techscript_cli --test diff_fuzzer_tests` → **10,000 programs, 0 divergences**.

---
## Part B: Daily-Use Blockers

- **B1 (String escapes & `string.lines`):** Decoded `\n`, `\t`, `\r`, `\\`, `\"`, `\'`, `\0`, `\{`, `\}` in `compiler/lexer/src/lib.rs` and `compiler/parser/src/expressions.rs`; added `string.lines(text)` in `stdlib/src/strings.rs` and registered `"string"` in `compiler/semantic/src/symbol_table.rs`.
- **B2 (RFC 4180 CSV):** Replaced naive `split(',')` in `stdlib/src/csv.rs` with `csv::ReaderBuilder` / `csv::WriterBuilder` supporting multi-row, quoted fields, escaped `""`, newlines inside quotes, and CRLF; added 240-row quoted-field test (`cargo test -p techscript_stdlib --lib csv::tests`).
- **B3 (Interpolation expressions & no silent fallback):** Added quote/escape-aware brace scanning + single-quoted strings `'...'` in `compiler/lexer/src/lib.rs`; removed silent literal fallback so malformed `{...}` fails at compile time with `E0021`.
- **B4 (Daily-driver stdlib & `in` operator):** Added `file.list_dir`, `file.stat` (`stdlib/src/file.rs`), `string.starts_with`, `string.ends_with`, `string.index_of`, `string.format_number` (`stdlib/src/strings.rs`), `collections.sort_by`, order-preserving `collections.remove` (`stdlib/src/collections.rs`), and `Opcode::In` (`compiler/ir/src/lowering.rs`, `compiler/bytecode`, `runtime/vm/src/executor.rs`).
- **B5 (Unified numeric display):** Created `runtime/runtime/src/format.rs` (`format_float`, `format_number`) and wired it into `runtime/runtime/src/value.rs` and `stdlib/src/json.rs`.
- **Passing run:** `cargo test -p techscript_cli --test v250_parity_tests` → **7/7 passed** across both VM and Interpreter.

---

## Part C: WebForge & AppForge Build Truth

- **C1. WebForge build fail-loudly & route table (`cli/src/commands/build.rs`, `cli/src/commands/dev.rs`, `stdlib/src/web/server.rs`)**
  - *Failing repro*: `tsc web build` swallowed entry-file `interpret` errors (`let _ = interpreter.interpret(&program)`), dropped `pages/`/`server/` lex errors, printed parse/interpret errors without returning non-zero exit code, omitted the route table, and ran `start website` on port 3000 during `build` and `dev --port <P>` (breaking `--port <P>`).
  - *Fix*: Added `SUPPRESS_AUTO_START` in `stdlib/src/web/server.rs`, propagated `read`/`lex`/`parse`/`interpret` errors with `anyhow::bail!` / non-zero `ExitCode` in `build.rs` and `dev.rs`, fixed `target_backend` in `BuildManifest`, and printed the discovered route table on build success.
  - *Passing run*: `python scripts/verify_webforge.py` passed (`[1/5]`–`[4/5]`).

- **C2. WebForge end-to-end starter & route verification (`scripts/verify_webforge.py`)**
  - *Passing run*: `python scripts/verify_webforge.py` created a fresh starter via `tsc web create`, built it via `tsc web build` (verifying `Routes (2): /`, `/about` and `dist/` outputs), verified non-zero exit on broken `pages/broken.txs`, launched `tsc web dev --port <free>`, and fetched `/` and `/about` over HTTP 200.

- **C3. AppForge build truth (`cli/src/commands/app/windows.rs`, `cli/src/commands/app/mod.rs`)**
  - *Failing repro*: `tsc app dev` and `tsc app test` (without `test/`) and `tsc app debug desktop` printed fake success messages and returned `ExitCode::Success`; `windows::build` never validated `manifest.app.entry` and wrote a fake `"MZ..."` stub if `current_exe()` failed.
  - *Fix*: `windows::build` now lexes, parses, and semantically checks `manifest.app.entry` before packaging and fails loudly if `current_exe()` fails; `AppCommands::{Dev, Test, Debug}` return non-zero exit codes when unsupported or missing `test/`.
  - *Passing run*: `python scripts/verify_webforge.py` (`[5/5]`) passed.

## Part D: Speed Study, VM Optimization & Benchmarks

- **D1. Speed Study (`docs/Speed.md`)**
  - *Deliverable*: Documented C/C++/Rust native speed techniques (unboxed slots, arenas, direct dispatch, SSO/interning, FxHash/SwissTable, LLVM SROA/LICM/vectorization, zero-cost FFI), measured v2.4.x VM & LLVM bottlenecks, and the staged optimization plan.
- **D2. VM Hot-Path Optimization (`runtime/vm/src/executor.rs`)**
  - *Fix*: Added direct `VMHeap` fast paths in `Opcode::Add` (string concatenation without cloning input strings), `Opcode::IndexLoad` (list indexing without `pop_rt`/`push_rt` heap round-trips), and `Opcode::IndexStore` (in-place list element mutation).
  - *Parity verification*: `cargo test -p techscript_cli --test v250_parity_tests` -> 7/7 passed; `cargo test -p techscript_cli --test diff_fuzzer_tests` -> 10,000 programs, 0 divergences.
- **D3. LLVM Native Backend (`compiler/llvm_backend/`)**
  - *Inspection & Gap*: Identified `LLVMAddGlobal` missing `LLVMSetInitializer` and `LLVMBuildCall2` receiving `LLVMTypeOf(fn_val)` (`ptr`) instead of `LLVMFunctionType`. `llvm-config` (LLVM 23 for `llvm-sys = "231"`) is not installed on this host, so `--features llvm` native binaries were not compiled or measured locally.
- **D4–D5. 9-Workload Benchmark Suite (`benchmarks/run_suite.py`, `docs/Performance.md`)**
  - *Added workloads*: `benchmarks/suite/word_freq_36k.{txs,py}` and `benchmarks/suite/log_parse_12k.{txs,py}`.
  - *Measured results (median of 5 runs on Windows, Python 3.13)*: TechScript VM beats CPython on **7 of 9 workloads** (`string_build` 0.56x, `list_ops` 0.44x, `json_roundtrip` 0.34x, `sort_10k` 0.43x, `expense_tracker` 0.35x, `word_freq_36k` 0.77x, `log_parse_12k` 0.65x) and trails on `loop_1m` (1.26x) and `fib_30` (2.48x). Reference `rustc -O` runs `loop_1m` in 6.35 ms and `fib_30` in 9.43 ms.

## Part E: Standardized Release Notes

- **E1–E2. Release Notes Standardization (`scripts/update_release_notes.py`)**
  - *Action*: Created `scripts/update_release_notes.py` with the canonical 7-section format (`Summary`, `Highlights`, `Fixes`, `Performance`, `Downloads`, `Checksums`, `Upgrade notes`) and clean English (noting `v2.0.0.2` as legacy pre-`vX.Y.Z` tag).
  - *Passing run*: Updated GitHub releases `v2.0.0.2`, `v2.1.0`, `v2.2.0`, `v2.3.0`, `v2.4.0`, and `v2.4.1` via `gh release edit` (`7 assets` each); `v2.5.0` entry is ready to apply upon tagging.

## Part F: Self-Hosting Compiler & Fixed Point

- **F1–F4. Self-Hosting Compiler (`selfhost/compiler.txs`, `selfhost/verify_selfhost.py`)**
  - *Implementation*: Built a complete self-hosted TechScript compiler and stack VM in pure canonical `.txs` (indentation-aware lexer, recursive-descent/precedence parser, bytecode emitter, and stack VM supporting functions, recursion, `if`/`else if`/`else`, `while`, `repeat N times:`, lists, indexing, and `say`).
  - *Passing run*: `python selfhost/verify_selfhost.py` passed (`[1/3]` self-hosted execution matches Rust VM & Interpreter on `fib(8)`, `while`, `repeat`, and list indexing; `[2/3]` Stage 1 self-compilation of `selfhost/compiler.txs` produces identical `sha256=7f0bd4455d4e0cb8...` across both `--backend vm` and `--backend interpreter`; `[3/3]` Stage 2 fixed-point verified at `102,254` bytes).
