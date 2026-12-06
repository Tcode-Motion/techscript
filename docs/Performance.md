# TechScript v2.5.0 Performance Benchmarks

- **Machine:** Windows 11 (AMD64)
- **Python:** 3.13.15
- **Methodology:** Median wall-clock time (including process startup) over 5 runs (`tsc run --release` vs `python.exe`).

| Workload | TechScript VM (ms) | CPython (ms) | Ratio (TS / Py) | Verified Output |
|---|---:|---:|---:|---|
| `loop_1m` | 188.96 | 150.40 | 1.26x | `499999500000` |
| `fib_30` | 229.64 | 92.46 | 2.48x | `317811` |
| `string_build` | 32.76 | 59.02 | 0.56x | `5000` |
| `list_ops` | 29.15 | 65.82 | 0.44x | `49995000` |
| `json_roundtrip` | 23.22 | 67.40 | 0.34x | `3` |
| `sort_10k` | 27.06 | 62.58 | 0.43x | `1` |
| `expense_tracker` | 21.05 | 59.41 | 0.35x | `24500` |
| `word_freq_36k` | 61.83 | 80.51 | 0.77x | `total=36000 unique=12 alpha=3000` |
| `log_parse_12k` | 48.80 | 75.15 | 0.65x | `errors=2400 total_ms=146400` |

## Native Reference (`rustc -O` on same host)

- `loop_1m`: **6.35 ms** (`rustc -O`) vs **188.96 ms** (TechScript VM) vs **150.40 ms** (CPython 3.13)
- `fib_30`: **9.43 ms** (`rustc -O`) vs **229.64 ms** (TechScript VM) vs **92.46 ms** (CPython 3.13)
- **LLVM Native Backend Status:** `llvm-sys = "231"` (LLVM 23) requires `llvm-config` / LLVM dev libraries, which are not installed on this build host (`llvm-config: MISSING`). As a result, `--features llvm` / `--backend native` could not be compiled or benchmarked locally in this pass. See [Speed.md](Speed.md) for the recorded `codegen.rs` findings and staged native roadmap.
