# Performance Benchmarks

TechScript is designed for clear, predictable execution in a portable Rust bytecode VM and tree-walking interpreter.

---

## Execution Benchmarks (Measured on v2.2.0)

Measured on Windows x86_64 (wall-clock including process startup, compilation, and execution) for a 1,000,000-iteration integer accumulation loop (`while i < 1000000:`):

| Runtime | 1M Loop Wall Time |
| :--- | :--- |
| **TechScript 2.2.0 (Bytecode VM)** | **701.26 ms** |
| **CPython 3** | **204.68 ms** |

Inline micro-benchmarks can be run directly with:
```bash
tsc benchmark "x is 1 + 2" --iterations 1000
```
or inside TechScript via `benchmark.run(fn, iterations)`.

---

## Value Representation

TechScript represents runtime values as a tagged `RuntimeValue` enum (`Int(i64)`, `Float(f64)`, `Bool(bool)`, `Str(String)`, `List`, `Map`, `Closure`, etc.) with `Rc<RefCell<...>>` for shared mutable collections and lexical upvalue cells.
