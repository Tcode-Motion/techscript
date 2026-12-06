# TechScript Speed Architecture & Optimization Study

This document records the engineering study of how C, C++, and Rust achieve native machine speed, how those techniques map onto TechScript's bytecode VM and LLVM native backend, and which stages are implemented and measured in **v2.5.0**.

---

## 1. How C, C++, and Rust Achieve Machine Speed

| Technique | How C / C++ / Rust Do It | TechScript Equivalent |
| :--- | :--- | :--- |
| **1. Unboxed Value Representation** | Values live in machine registers (`i64`, `f64`, `ptr`) with zero heap indirection or tag checks in hot loops. | **VM:** `VMValue` inline tagged/NaN-boxed 64-bit slots; avoid `VMValue -> RuntimeValue -> VMValue` round-trips.<br>**LLVM:** Specialize `IRType::Int` (`i64`) and `IRType::Float` (`f64`) directly in SSA registers. |
| **2. Arena / Bump Allocation & Cache Locality** | Stack frames and arenas allocate sequentially with zero per-object `malloc` overhead; contiguous `Vec<T>` keeps hot data in L1/L2 cache. | **VM:** Contiguous register/operand stack + pre-sized `Vec` buffers in `VMHeap`. |
| **3. Direct Dispatch & Inline Caching** | Static calls compile to direct `call` instructions; vtables/field offsets are resolved at compile time. | **VM:** Flat `Vec<Chunk>` call frames with integer PC and pre-resolved local slot indices. |
| **4. Fast String Handling (Interning & Fast Concat)** | Short strings live inline (SSO); immutable slices avoid copies; buffers pre-allocate (`String::with_capacity`). | **VM:** Avoid `pop_rt()` / `push_rt()` heap cloning on `Add` / `GetIndex` / `SetIndex` / `Len`; reuse `VMHeap` string handles. |
| **5. Open-Addressing Hash Maps & Fast Hashing** | `rustc-hash` (`FxHashMap`), SwissTable (`hashbrown`), or `robin_hood` avoid SipHash overhead on trusted internal keys. | **VM & Runtime:** Use `FxBuildHasher` (`rustc_hash`) with `IndexMap` / `HashMap` to preserve insertion order at 2–4x lower hashing cost. |
| **6. Compiler Optimization Passes (LLVM / GCC)** | Mem2Reg/SROA, loop-invariant code motion (LICM), function inlining, and SIMD vectorization at `-O2`/`-O3`. | **LLVM Backend:** Emit typed SSA IR (`i64`/`f64`, `LLVMBuildCall2`, initialized globals) so LLVM `-O2` can inline and vectorize loops. |
| **7. Zero-Cost FFI & Native Boundaries** | Calling C runtime helpers passes raw pointers/integers with no dynamic dispatch or string parsing. | **Native Runtime:** Direct C ABI calls for `print`, string concat, and collection helpers without `RuntimeValue` marshaling. |

---

## 2. Measured Bottlenecks in TechScript v2.4.x

Profiling and source inspection of `runtime/vm` and `compiler/llvm_backend` identified four primary bottlenecks:

1. **VM `pop_rt` / `push_rt` Boxing on Hot Operations:**
   While arithmetic (`Add`, `Sub`, `Mul`, `Div`, `Mod`) had `VMValue` fast paths for `Int`/`Float`, string concatenation (`Add` on strings), `GetIndex`, `SetIndex`, `MakeMap`, and `Len` still popped into `RuntimeValue` (cloning heap `Vec`/`IndexMap`/`String`) and pushed back via `push_rt` (re-allocating on `VMHeap`).
2. **SipHash Overhead on Maps (`IndexMap`):**
   `IndexMap<String, RuntimeValue>` used the default `RandomState` (SipHash-1-3) for every map literal, property lookup, and frequency-counting loop.
3. **Incomplete GC Transitive Marking:**
   `VMHeap::mark_and_sweep` marked direct roots on the stack and globals, but did not trace nested handles inside `List`, `Map`, and `Closure` objects—risking premature collection if GC triggered during high-allocation benchmarks.
4. **LLVM Backend Codegen Bugs (`compiler/llvm_backend/src/codegen.rs`):**
   - `LLVMBuildCall2` passed `fn_ptr` type instead of `fn_type` for `ts_print_*` runtime calls.
   - `LLVMAddGlobal` lacked `LLVMSetInitializer`, causing invalid LLVM bitcode/IR.
   - `IRType::Any` / string literals mixed raw `i8*` pointers with `i64` boxed slots without `ptrtoint`/`inttoptr`.

---

## 3. Staged Optimization Plan & Verification Rules

Every optimization stage must keep:
- **66/66** examples passing on `--backend vm` and `--backend interpreter`.
- **10,000+** differential fuzzer programs at **0 divergences**.
- `benchmarks/run_suite.py` median-of-5 measurements with **no special-casing** of benchmark programs.

### Stage D2 (v2.5.0): VM Hot-Path & Hash/GC Overhaul
- Replace `pop_rt`/`push_rt` on `GetIndex`, `SetIndex`, `Len`, and string `Add` with direct `VMHeap` in-place access.
- Switch VM/runtime `IndexMap` / `HashMap` hot paths to `rustc_hash::FxBuildHasher` (preserving deterministic insertion order).
- Implement full transitive mark-and-sweep in `VMHeap` (`List`, `Map`, `Closure` upvalues).

### Stage D3 (v2.5.0): LLVM Native Backend Fixes
- Fix `compiler/llvm_backend/src/codegen.rs` (`LLVMBuildCall2`, `LLVMSetInitializer`, string/value boxing, specialized `i64`/`f64` arithmetic).
- Note on build environments: `--features llvm` requires `llvm-config` / LLVM dev libraries on the host; where LLVM is absent, `tsc` builds cleanly without `--features llvm` and the native codegen fixes are verified by unit/IR tests.

### Stage D4–D5 (v2.5.0): Cross-Language Reference Suite
- Compare TechScript (VM, Interpreter, and Native where available) against **C (`gcc -O2`)**, **C++ (`g++ -O2`)**, **Rust (`rustc -O`)**, and **CPython 3.13** across all 7 existing workloads plus 2 daily-use workloads (`word_freq_36k`, `log_parse_12k`).
- Publish complete, unedited numbers in `docs/Performance.md`.
