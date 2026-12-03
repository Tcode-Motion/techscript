# TechScript v2.4.0 Performance Benchmarks

- **Machine:** Windows 11 (AMD64)
- **Python:** 3.13.15
- **Methodology:** Median wall-clock time (including process startup) over 3 runs (`tsc run --release` vs `python.exe`).

| Workload | TechScript VM (ms) | CPython (ms) | Ratio (TS / Py) | Verified Output |
|---|---:|---:|---:|---|
| `loop_1m` | 177.19 | 147.11 | 1.20x | `499999500000` |
| `fib_30` | 223.78 | 95.03 | 2.35x | `317811` |
| `string_build` | 27.53 | 49.79 | 0.55x | `5000` |
| `list_ops` | 23.26 | 49.94 | 0.47x | `49995000` |
| `json_roundtrip` | 17.19 | 60.43 | 0.28x | `3` |
| `sort_10k` | 20.00 | 52.31 | 0.38x | `1` |
| `expense_tracker` | 16.46 | 59.91 | 0.27x | `24500` |
