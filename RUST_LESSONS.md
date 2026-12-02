# Rust Lessons Applied to TechScript 2.0

*Derived from direct study of `rust-lang/rust` (`compiler/rustc_*`, `library/alloc/src/rcs/rc.rs`, `tests/`) and comparison with the TechScript workspace.*

---

## 1. Memory Management: Ownership, `Rc<RefCell<T>>`, and `runtime/gc`

### What Rust Does
- Rust's standard library (`alloc::rc::Rc`, `alloc::sync::Arc`) manages heap memory without a tracing GC via deterministic ownership and reference counting.
- As documented in `library/alloc/src/rcs/rc.rs`:
  - `Rc<T>` provides single-threaded shared ownership with low overhead, disallowing cross-thread sharing (`!Send`).
  - Interior mutability requires `RefCell<T>` inside `Rc<T>`.
  - **Cycle limitation**: Cycles of strong `Rc` pointers are never deallocated; `Weak<T>` is required to break reference cycles.

### Evaluation of TechScript's `runtime/gc` and VM Value Model
- **Current state in TechScript**:
  - `runtime/gc/src/lib.rs` defines a 37-line `DummyGC` stub whose `collect()` is a `// No-op in v2.0` and is coupled to `techscript_interpreter::Value`.
  - Meanwhile, `runtime/vm` and `stdlib` already store mutable aggregate values (`List`, `Map`) using `Rc<RefCell<...>>` (`RuntimeValue::List { items: Rc<RefCell<Vec<RuntimeValue>>>, is_const: bool }`).
- **Verdict & Decision**:
  - `DummyGC` is **not** a sound GC—it is an unused placeholder.
  - For TechScript v2.1.x, **keep `Rc<RefCell<...>>` as the VM's primary value/memory model** (it is deterministic, fast for single-threaded VM execution, and already wired across `runtime/vm` and `stdlib`), rather than bolting on an incomplete tracing GC mid-release.
  - Document explicitly that `runtime/gc` is a future v2.x generational collector interface, and avoid introducing reference-counted cycles in VM frames or stdlib closures.

---

## 2. Compiler Architecture & Layering

### What `rustc` Does (`rustc_interface/src/passes.rs`)
`rustc` enforces strict, unidirectional stage boundaries:
1. `rustc_lexer` → raw tokens (no keyword deprecation policy).
2. `rustc_parse` → `rustc_ast::Crate` (syntax only).
3. `rustc_resolve` → name resolution (`ResolverOutputs`).
4. `rustc_ast_lowering` → `rustc_hir` (desugared IR).
5. `rustc_hir_typeck` / `rustc_hir_analysis` → type checking & semantic checks.
6. `rustc_mir_build` / `rustc_mir_transform` → CFG-based MIR (stack/control-flow invariants verified before codegen).
7. `rustc_codegen_ssa` → backend-agnostic codegen trait (`CodegenBackend`, e.g., LLVM/Cranelift).

### Where TechScript Leaks or Skips Stages
1. **Syntax crate holds lint/deprecation policy**: `compiler/syntax/src/token_kind.rs` embeds parser deprecation warnings (`TSW1007` on `if`, `TSW1008` on `while`). *Fix*: Keep `compiler/syntax` purely lexical/syntactic; move or remove stale deprecation warnings so the compiler never advises syntax it cannot parse.
2. **Duplicate lexing paths**: `compiler/lexer/src/lib.rs` has `lex()` and `lex_recovered()` with divergent string-interpolation dispatch. *Fix*: Unify string/indentation scanning so both paths behave identically.
3. **Missing type-check pass in `compiler/semantic`**: `SemanticAnalyzer::analyze` (`compiler/semantic/src/lib.rs`) runs `CollectDecls`, `ResolveSymbols`, and `ValidateDSL`, skipping static type checks and deferring type mismatches to `runtime/vm` / `runtime/interpreter`. *Fix*: Ensure semantic/IR lowering validates known operations (e.g., list concatenation, `const` immutability) and VM errors carry full type/operation context.
4. **Dual execution engines (`runtime/vm` vs `runtime/interpreter`)**: `runtime/interpreter/src/operations.rs` and `runtime/vm/src/executor.rs` duplicate operator semantics (e.g., `Add` on `List`, `TypeError` messages). *Fix*: Keep both engines aligned on semantics and diagnostics whenever changing operators or builtins.
5. **Unchecked stack balance in `compiler/bytecode/src/lowering.rs`**: Unlike MIR, bytecode lowering does not enforce stack-depth invariants across `if`-without-`else` and `TerminatorKind::Return(None)` vs `Opcode::Return`. *Fix*: Enforce stack-balance invariants in bytecode lowering/validation.

---

## 3. Diagnostics (`rustc_errors` Standard)

### What `rustc_errors` Does (`compiler/rustc_errors/src/diagnostic.rs`)
- `DiagInner` separates `level`, `code` (`ErrCode`), `messages`, `span` (`MultiSpan` with primary/secondary spans), `children` (`note:` / `help:` subdiagnostics), and `suggestions`.
- `ErrorGuaranteed` prevents aborting compilation silently without emitting a diagnostic.

### Rules Applied to TechScript (Phases 1–2)
1. **No silent failures**: Every non-zero exit in `cli/`, `compiler/`, and `runtime/` must print a diagnostic to `stderr` with an error code (`TSExxxx`), file/line/column span (when available), and a plain-English explanation.
2. **Fix `DiagnosticReporter::print_diagnostics`** (`compiler/errors/src/lib.rs`): Stop ignoring `_source` and `_file_name`, print to `stderr` (`eprintln!`) with `file:line:col` and `help:` lines when present.
3. **Actionable `VMError::TypeError`**: Ban bare `"mismatched"` and `"non-callable"` messages. Every type error must name the attempted operation and both actual operand types (e.g., `cannot add List and Int with '+'`).
4. **Never advise unparseable syntax**: Remove `TSW1007` (`if` → `when`) and `TSW1008` (`while` → `repeat`) so diagnostics never suggest invalid syntax.

---

## 4. Test & Release Gating Discipline

### What `rust-lang/rust` Does (`tests/ui`, `tests/run-make`)
- Separates unit tests, UI diagnostic tests, and end-to-end toolchain (`run-make`) tests, gating every merge/release on green suites.

### Rules Applied to TechScript (Phases 1–5)
1. **Every fix gets a regression test** in the corresponding crate (`compiler/lexer`, `compiler/parser`, `compiler/bytecode`, `runtime/vm`, `stdlib`, `cli`).
2. **Release CI Gate (Phase 5)**: `.github/workflows/release.yml` must run `cargo test --workspace` AND `python verify_all_examples.py` against the compiled release binary, failing the release if any example fails.
