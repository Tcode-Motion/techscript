# TechScript v2.3.0 Performance Benchmarks

- **Machine:** Windows 11 (AMD64)
- **Python:** 3.13.15
- **Methodology:** Median wall-clock time (including process startup) over 3 runs (`tsc run --release` vs `python.exe`).

| Workload | TechScript VM (ms) | CPython (ms) | Ratio (TS / Py) | Verified Output |
|---|---:|---:|---:|---|
| `loop_1m` | 848.56 | 207.19 | 4.10x | `499999500000` |
| `fib_30` | 790.78 | 178.76 | 4.42x | `317811` |
| `string_build` | 55.97 | 138.41 | 0.40x | `5000` |
| `list_ops` | 47.96 | 82.12 | 0.58x | `49995000` |
| `json_roundtrip` | 28.95 | 107.46 | 0.27x | `3` |
| `sort_10k` | 52.79 | 132.77 | 0.40x | `1` |
| `expense_tracker` | 43.32 | 110.91 | 0.39x | `24500` |
