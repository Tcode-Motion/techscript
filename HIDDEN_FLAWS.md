# TechScript v2.4.0 Hidden-Flaw Hunt Log

All flaws discovered during the Part A and Part B (`B1`–`B10`) hunt, along with minimal repros, fixes, and regression tests.  
**Status:** **0 open items**.

---

## Resolved Items

### 1. Cross-thread `Shared` cell, channel, mutex, and SQLite handle isolation (`A1`)
- **Repro:** Two `thread.spawn` workers incrementing the same `sync.shared(0)` cell 100 times each left it at `0`; `send_channel`/`recv_channel` and `std.sqlite` handles were not shareable or could deadlock while holding `ctx.resources.lock()`.
- **Fix:**
  - `runtime/runtime/src/value.rs`: Cycle-safe `SharedValue::from_runtime` and `Arc` sharing across threads.
  - `runtime/runtime/src/environment.rs` & `context.rs`: `Environment::snapshot_sendable()`, `shared_user_globals: Arc<Mutex<HashMap<String, SharedValue>>>`, `ThreadSpawner` returning `JoinHandle<Result<(), String>>`.
  - `runtime/vm/src/{executor.rs, vm.rs}` & `runtime/interpreter/src/{interpreter.rs, statements.rs}`: Propagated sendable globals and `thread_spawner` across `thread.spawn` and nested spawns.
  - `stdlib/src/{async_mod.rs, net_handler.rs, sqlite.rs, cache.rs}`: Wrapped `mpsc::Receiver`, `TcpStream`, and `rusqlite::Connection` in `Arc<Mutex<...>>`, dropped `ctx.resources.lock()` before blocking, and removed `Box::into_raw` UB in `spawn_async`.
- **Regression Test:** `test_a1_threads_share_passed_cell_200`, `test_a1_threads_share_global_cell_200`, `test_a1_channel_producer_consumer_across_spawn` in `cli/tests/v240_regression_tests.rs`.

### 2. Unchecked integer negation overflow (`-i64::MIN`) (`B2`)
- **Repro:** `min_i is -9223372036854775807 - 1; say -min_i` panicked in Rust debug builds (`attempt to negate with overflow`).
- **Fix:** Replaced `-n` / `-i` with `checked_neg()` returning a clean `Integer overflow in unary '-'` runtime error in `runtime/vm/src/executor.rs` and `runtime/interpreter/src/operations.rs`.
- **Regression Test:** `test_b2_numeric_edges` in `cli/tests/v240_regression_tests.rs`.

### 3. Self-referential list/map `Display` and `PartialEq` stack overflow (`B4`)
- **Repro:** `xs is [1]; collections.push(xs, xs); say xs; say xs == xs` caused infinite recursion / stack overflow.
- **Fix:** Implemented cycle-tracking `eq_with_visited` and `fmt_with_visited` in `runtime/runtime/src/value.rs` (renders `[...]` / `{...}` on back-edges and uses coinductive pair tracking for `PartialEq`).
- **Regression Test:** `test_b4_cyclic_display_and_eq` in `cli/tests/v240_regression_tests.rs`.

### 4. Missing capability checks on `std.socket`, `std.parallel`, and `std.scheduler` (`B8`)
- **Repro:** Calling `socket.connect`, `parallel.run`, or `scheduler.delay` without `--allow-net` / `--allow-run` bypassed the capability sandbox.
- **Fix:** Added `ctx.check_net()` to `stdlib/src/socket.rs` and `ctx.check_process()` to `stdlib/src/{parallel.rs, scheduler.rs}`.
- **Regression Test:** `test_b8_sandbox_denies_without_grants` in `cli/tests/v240_regression_tests.rs`.

### 5. Unbounded parser statement recursion on deeply nested blocks (`B9`)
- **Repro:** Deeply nested statements could overflow the Rust call stack during parsing.
- **Fix:** Added `stmt_depth >= 256` recursion limit in `compiler/parser/src/{parser.rs, statements.rs}` alongside `expr_depth`.
- **Regression Test:** `test_b9_deep_nesting_bom_crlf_circular_import` in `cli/tests/v240_regression_tests.rs`.

### 6. Broken legacy AST formatter emitting `make`, `const`, `f"`, and `<stmt>` (`B10`)
- **Repro:** `DocumentFormatter::format_source` emitted invalid pre-v2.0 syntax (`make x = ...`, `<stmt>`).
- **Fix:** Rewrote `tools/formatter/src/lib.rs` with a deterministic, lossless, idempotent formatter (strips BOM, normalizes CRLF->LF, normalizes 4-space indentation, collapses extra blank lines) and added `tsc fmt --check` in `cli/src/commands/fmt.rs`.
- **Regression Test:** `test_b10_max_steps_and_fmt_idempotent` in `cli/tests/v240_regression_tests.rs`.

### 7. No execution step budget for untrusted/runaway loops (`B10`)
- **Repro:** Infinite `while true:` loops hung indefinitely without a clean termination mechanism.
- **Fix:** Added `max_steps: Option<usize>` and `tick_step()` in `runtime/runtime/src/context.rs`, checked in VM `execute_loop` and Interpreter `execute_statement`, plus `--max-steps <N>` CLI flag.
- **Regression Test:** `test_b10_max_steps_and_fmt_idempotent` in `cli/tests/v240_regression_tests.rs`.

### 8. `VMValue::is_truthy` divergence on `0` / `0.0` (`B1` seed 2001)
- **Repro:** `if 0.0:` took the `else` branch in the NaN-boxed VM while taking the `if` branch in the Interpreter (`RuntimeValue::is_truthy` treats only `none` and `false` as falsy).
- **Fix:** Aligned `VMValue::is_truthy` in `runtime/vm/src/value.rs` to `self.0 != Self::FALSE.0 && self.0 != Self::NULL.0`.
- **Regression Test:** `test_b1_fuzz_seed_2001_truthiness_parity` in `cli/tests/v240_regression_tests.rs`.
