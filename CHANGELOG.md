# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [2.2.0] — 2026-12-02 — **TechScript 2.2.0 — Correctness, Closures, Diagnostics & Sandboxing**

> **Release Tag:** `v2.2.0`  
> **Release Name:** `TechScript 2.2.0 — Correctness, Closures, Diagnostics & Sandboxing`  
> **License:** Apache License 2.0  

### Added

- **Lexical Closures & Nested Functions**: Added `AllocCell`, `LoadCell`, `StoreCell`, `LoadUpvalue`, `StoreUpvalue`, `Capture`, and `MakeClosure` across IR, bytecode, and VM so nested `to` functions and lambdas capture and mutate outer locals identically to the interpreter.
- **Option (B) Capability Sandboxing**: Standalone scripts default to read-only `FileSystem` confined to the script's canonicalized directory (`..` and symlinks resolved via nearest existing ancestor); writes (including SQLite files), `Network`, `Environment`, and `Process` are denied by default with actionable `--allow-*` / `techscript.toml` diagnostics, while `env.args` is always readable. Added `--allow-read`, `--allow-write`, `--allow-net`, `--allow-env`, `--allow-run`, and `--allow-all` flags to `tsc run`.
- **Local Modules & Aliases**: Added `use <mod> as <alias>` parsing, IR lowering, interpreter binding, and local `.txs` file module resolution.
- **Real Looping HTTP Server & Benchmarks**: `http.listen(port, handler)` now loops over incoming HTTP/1.1 connections and invokes TechScript functions/closures via `RuntimeContext::call_value`; `benchmark.run(fn, [iterations])` and `tsc benchmark "code" --iterations N` execute real timed iterations.
- **Stdlib & String Completeness**: Added `math.max` / `math.min`, `random.random()` (0-arg `[0.0, 1.0)`) and `random.range(min, max)`, `env.args` as a `List`, Unicode scalar indexing `s[i]` / `s[a..b]` and char-count `length(s)`, `\{` and `{{` string brace escapes with `E0021` help, and structural `==` / `!=` for collections in the VM.
- **Regression Suite**: Added `cli/tests/v220_regression_tests.rs` covering all Phase 1–4 fixes across both VM and interpreter.

### Fixed

- **Remainder (`%`) Operator**: Wired `Opcode::Mod` in the VM and `%` in the interpreter with Rust dividend-sign semantics and `DivisionByZero` on `0`/`0.0`.
- **Globals & Default Parameters in VM**: Fixed global variable reads/writes inside functions, user function precedence over stdlib aliases (e.g. `to get():`), and default parameter evaluation in IR lowering.
- **Short-Circuit Logical Operators**: Lowered `and`/`&&` and `or`/`||` via conditional-jump basic blocks in IR so RHS is not evaluated when short-circuited.
- **Integer Overflow & Hybrid Syntax**: Emitted `E0013` on 64-bit integer literal overflow and rejected hybrid `to foo(x) do:` syntax.
- **VM `try/catch` & Runtime Diagnostics**: Unified VM exception unwinding for `DivisionByZero`, `TypeError`, and `RuntimeException`, emitted `Op::EndTry` on `break`/`continue` exiting `try` blocks, attached source spans to `VMError`, unified `StackOverflow`, added `len` → `length` suggestion, and aliased `show <expr>` to `say` outside WebForge DSL blocks.
- **WebForge Minimal `dist/`**: Removed hardcoded TechScript-website routes and mock API endpoints from `tsc build` `dist/` output.

---

## [2.1.0] — 2026-12-02 — **TechScript 2.1.0 — Canonical Syntax & Compiler Reliability Release**

> **Release Tag:** `v2.1.0`  
> **Release Name:** `TechScript 2.1.0 — Canonical Syntax & Compiler Reliability Release`  
> **License:** Apache License 2.0  

### Added

- **Rust Architecture Lessons (`RUST_LESSONS.md`)**: Documented memory-model (`Rc<RefCell<...>>` vs `DummyGC`), compiler-layering, `rustc_errors`-style diagnostics, and CI gating rules from studying `rust-lang/rust`.
- **List Concatenation (`+`)**: Added `List + List` concatenation in the bytecode VM (`Opcode::Add`) and tree-walking interpreter.
- **Unified `length(x)` & `collections.length(x)`**: Implemented `length` once in `techscript_runtime::native_function::runtime_value_length` (plus `runtime/builtins` for the interpreter) for lists, strings, and maps; removed `len` alias.
- **Error & Warning Reference (`docs/errors.md`)**: Documented all compiler, semantic, DSL, and VM diagnostic codes (`E0001`–`E1050`, `W0001`–`W0015`, `TSW1001`–`TSI3001`).
- **Release CI Gate**: `.github/workflows/release.yml` now runs `cargo test --workspace` and `verify_all_examples.py` against the release binary before publishing.

### Fixed

- **Lexer String Interpolation Parity**: Unified `lex_recovered()` string-interpolation dispatch with `lex()` for plain `"..."` and `$"..."` strings.
- **Void Return Stack Balance**: Fixed `TerminatorKind::Return(None)` in `compiler/bytecode/src/lowering.rs` and `Opcode::Return` in `runtime/vm/src/executor.rs` so `Opcode::Return` never pops below `frame.base_pointer`.
- **Removed Misleading `TSW1007`/`TSW1008` Deprecations**: Retired `TSW1007` (`if` → `when`) and `TSW1008` (`while` → `repeat`) so the compiler never advises invalid syntax.
- **Descriptive `VMError::TypeError` Diagnostics**: Replaced bare `"mismatched"` and `"non-callable"` messages with explicit operation names and operand types (e.g., `cannot add list and int with '+'`).
- **WebForge & AppForge CLI**: Fixed WebForge build mode banner (`Development` vs `Production`), stripped literal quotes from `<title>`, labeled starter template pages in scaffold `README.md`, added `.tech` support to `tsc build`, and routed `tsc new app` to AppForge project scaffolding.
- **Documentation & URLs**: Updated `INSTALLATION.md` to `v2.1.0` and corrected `README.md` to reflect the stack-based VM, VM-only release status, and verified `66/66` example pass rate.

---

## [2.0.1] — 2026-10-27 — **TechScript 2.0.1 — Language Spec Lock & Mobile Release**

> **Release Tag:** `v2.0.1`  
> **Release Name:** `TechScript 2.0.1 — Language Spec Lock & Mobile Release`  
> **License:** Apache License 2.0  
> **Website:** https://techscript.is-a.dev/techscript/

### Added

- **Authoritative Canonical Language Syntax Lock**: Fully locked grammar across lexer, parser, semantic analyzer, interpreter, and VM:
  - Declarations with `is` (`x is 10`) and reassignments with `becomes` (`x becomes x + 1`).
  - Constants with `constant name is value`.
  - Functions with `to name(params):` and `return`.
  - Double-quoted native string interpolation `"Value: {val}"` without prefix.
  - Counted loops with `repeat N times:`, collection loops with `for item in col:`, and `while condition:`.
- **100/100 Official Examples Verification**: All 100 official TechScript examples verified and automated in CI (`scripts/verify_all_examples.py`).
- **AppForge Pure-TechScript Android Companion App**: Verified release APK `dist/TechScript-AppForge-v2.0.0-release.apk` with v2 scheme signing and hardware integration.
- **Structured Media Asset Storage**: Organized `docs/assets/` (`brand/`, `app/`, `website/`, `video/`) with screenshot workflow.

### Fixed

- **Parser Dedent & Block Consumption**: Parser now safely consumes trailing dedent tokens after delimited DSL blocks and at top-level program boundaries.
- **Lexer String Braces**: Escaped braces (`\{`, `\}`) and graceful fallback for raw JSON string literals without explicit f-string prefix.
- **CI/CD Host Compatibility**: Excluded `techscript_android_runtime` from host workspace builds/tests to prevent Android NDK build failures on standard runners.

---

## [2.0.0] — 2026-10-21 — **TechScript 2.0.0 — Stable Release**

> **Release Tag:** `v2.0.0`  
> **Release Name:** `TechScript 2.0.0 — Stable Release`  
> **License:** Apache License 2.0  
> **Website:** https://techscript.is-a.dev/techscript/

### Added

- **WebForge Full-Stack Framework**: Complete declarative web development in native TechScript (`.txs`). Multi-page routing with client SPA navigation, direct deep URL route handling, and automatic 404 fallback.
- **Embedded WebGL 3D Studio & CSG**: Zero-external-dependency procedural 3D viewport and Three.js r128 integration with Binary Space Partitioning (CSG boolean operations: union, subtract, intersect) and browser-side geometry exports (GLTF, OBJ, STL).
- **SQLite Database Persistence**: Built-in declarative `database` and `table` schema generation with live REST API backend endpoints (`/api/<table_name>`) and client-side reactive dynamic loading.
- **Modern Web UI Components**: Native DSL support for responsive cards, stat grids, interactive timelines, accordions, animated tabs, alert banners, and form validations.
- **Full Conformance Test Suite**: 12 comprehensive end-to-end tests validating multi-page layout, responsive CSS animations, interactive button state, form validation, reusable components, API data fetching, real backend JSON endpoints, SQLite persistence, 3D CSG modeling, 3rd-party JS interop, deep URL routing, and production build generation.
- **Cross-Platform Release Automation**: Automated CI/CD workflows building Windows (`x86_64`), Linux (`x86_64`, `aarch64`), macOS (`x86_64`, `aarch64`), and Android Termux (`aarch64-linux-android`) with SHA-256 checksums and automated GitHub Pages deployment for `is-a.dev/techscript/`.

### Fixed

- Block parsing: container boundary termination for nested blocks (`stats`, `timeline`, `accordion`, `tabs`, `item`, `step`, `milestone`, `tab`, `alert`) without premature loop exits.
- Semantic symbol hoisting for DSL element handles (`called <Name>`, `as <Name>`, `id is "..."`) and registration of built-in web APIs and event tokens.
- SQLite query identifier sanitization preserving uppercase/lowercase alphanumeric characters while stripping non-alphanumeric punctuation.
- Direct URL SPA routing on local servers (`stdlib/src/web/server.rs`) and client router popstate handling.

---

### Added

- Release revision documentation in `docs/ReleaseNotes.md`, covering the complete change set since `v2.0.0`.
- `tsc lint --fix` support for applying safe linter fixes from the command line.
- Additional stdlib registration and behavior tests across database, CSV, JWT, PDF, FTP, math, media, and notification modules.
- Additional AST, parser, runtime, web, and package-manager coverage for previously untested paths.

### Fixed

- Reduced formatter, VM debugger, bytecode disassembler, LSP, IR, package-manager, and stdlib allocation overhead on hot paths.
- Closed missing capability checks in web, notification, canvas, and related privileged operations.
- Fixed command-injection risks in the doctor command and Windows notification handling.
- Corrected the loopback IP safety validation and several documentation links.

### Changed

- Optimized IR predecessor mapping, diagnostic quick-fix lookup, LSP character lookup, SQLite query preparation, and capability validation.
- Refactored large stdlib, DSL, semantic-analysis, resolver, packager, and CLI functions into smaller units without changing public behavior.
- Added release guidance for the `vMAJOR.MINOR.PATCH.REVISION` tag convention. Cargo packages remain at SemVer `2.0.0` for this revision release.

---

## [2.0.0] — 2026-07-26 — **Syntax Freeze**

> _No breaking syntax changes will be made after this release in the 2.x series._

### Language Freeze Decisions

Five language design questions were locked permanently on 2026-07-26:

| Decision | Resolution |
|---|---|
| `compat/` handling | `examples/compat/` kept permanently; each file gets `# LEGACY COMPAT TEST` header |
| Stdlib call style | Qualified (`math.abs()`, `json.parse()`); implicit only for true built-ins (`say`, `ask`, `env`, `file`) |
| Null literal | `null` is canonical; `none` is deprecated alias → TSW1011 |
| Loop semantics | `loop N` = counted (runs exactly N times); `repeat cond` = while (runs while condition is true) |
| String interpolation | `$"..."` is canonical; `f"..."` is deprecated alias → TSW1012 |

### Added

- **`Loop` token variant** — new canonical keyword `loop` for counted loops (`loop N`)
- **`Parallel` token variant** — new canonical keyword `parallel` for parallel blocks
- **`Default` token variant** — new canonical keyword `default` for match default arms
- **Full TSW error code namespace** — TSW1001–TSW1014, TSW2001–TSW2002, TSI3001 all defined
- **`docs/engineering/LANGUAGE_FREEZE_2.0.md`** — permanent freeze declaration document
- **Expanded semantic analysis** — 10 canonical rules now formally documented in `10_semantic_analysis.md`
- **Full grammar expansion** — `03_grammar_ebnf.md` updated with lambda, bitwise ops, DSL, parallel, `$"..."`, `loop`, and complete operator precedence

### Changed (Compiler)

- **`token_kind.rs`** — inverted canonical/deprecated classification:
  - **Canonical 2.0** (no warning): `do`, `send`, `when`, `loop`, `repeat`, `for`, `in`, `match`, `case`, `default`, `try`, `catch`, `throw`, `use`, `class`, `struct`, `enum`, `trait`, `interface`, `const`, `null`, `say`, `ask`, `break`, `continue`, `else`, `async`, `await`, `parallel`, `end`, `export`, `new`, `self`, `true`, `false`, `typeof`, `with`
  - **Deprecated Alias** (emit TSW): `build`, `make`, `return`, `model`, `if`, `elif`, `while`, `import`, `from`, `let`, `var`, `fun`, `function`, `attempt`, `none`, `keep`, `give`, `stop`, `skip`, `each`, `switch`, `be`, `equals`, `then`
- **`errors/src/lib.rs`** — E0104 description updated to "Expected `end` to close block"
- **`to_canonical()`** — inverted: now maps `Build→Do`, `Return→Send`, `If→When`, `While→Repeat`, `Model→Class`, `Import/From→Use`, etc.
- **`is_canonical_keyword()`** — updated to reflect 2.0 canonical set
- **`is_alias_keyword()`** — updated to reflect 2.0 deprecated set
- **`is_future_reserved_keyword()`** — narrowed to only `Type`, `Yield`, `Spawn`, `Pub`, `Mut`
- **`FStringStart.static_lexeme()`** — changed from `f"` to `$"` (canonical)

### Changed (Docs)

- `docs/engineering/01_language_spec_v1.md` — full rewrite; all canonical keywords correct
- `docs/engineering/03_grammar_ebnf.md` — expanded with all missing grammar rules
- `docs/engineering/10_semantic_analysis.md` — expanded with 10 canonical semantic rules
- `docs/engineering/14_error_codes.md` — full TSW namespace documented
- `docs/StyleGuide.md` — full rewrite with `tsc fmt` specification
- `docs/MigrationGuide.md` — rewritten as 1.0.8 → 2.0 guide
- `docs/LanguageGuide.md` — updated with `$"..."`, `loop`, `parallel`, `null` examples
- `README.md` — hero example updated to canonical 2.0 syntax

### Changed (Examples)

- `examples/compat/` files — added `# LEGACY COMPAT TEST` header to each file

### Deprecated (Keyword Reclassification)

The following keywords, previously documented as canonical in some docs,
are now officially deprecated and will emit warnings:

`build`, `make`, `let`, `var`, `return`, `give`, `if`, `elif`, `while`,
`import`, `from`, `each`, `attempt`, `model`, `none`, `f"..."`, `keep`,
`stop`, `skip`, `switch`, `then`, `be`, `equals`

**These keywords continue to compile** in the 2.x series. They are never removed —
only deprecated. Run `tsc migrate .` to auto-convert.

---

## [1.0.8] — 2026-06-01

### Added
- Created 17 Cargo workspace member crates, covering the entire compiler, runtime, and tools stack.
- Unified common types (`Span`, `NodeId`, `Ident`) inside the `techscript_common` crate.
- Unified syntax constants, keyword lists, tokens, and operator precedence levels inside the `techscript_syntax` crate.
- Scaffolding skeleton for all remaining modules: AST, Lexer, Parser, Errors, Semantic Analyzer, Interpreter, VM, GC, Builtins, Stdlib, CLI, LSP, Formatter, Linter, and Package Manager.
- Established default placeholder unit tests and example entry points.
- Configured CI/CD workflows and GitHub templates.
