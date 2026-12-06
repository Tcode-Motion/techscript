#!/usr/bin/env python3
"""Run the 7-workload TechScript v2.3.0 vs CPython benchmark suite and write docs/Performance.md."""

import argparse
import os
import platform
import statistics
import subprocess
import sys
import time
from pathlib import Path

WORKLOADS = [
    "loop_1m",
    "fib_30",
    "string_build",
    "list_ops",
    "json_roundtrip",
    "sort_10k",
    "expense_tracker",
    "word_freq_36k",
    "log_parse_12k",
]


def measure(cmd, runs=3):
    times = []
    out = ""
    for _ in range(runs):
        t0 = time.perf_counter()
        proc = subprocess.run(cmd, capture_output=True, text=True)
        t1 = time.perf_counter()
        if proc.returncode != 0:
            raise RuntimeError(f"Command failed: {' '.join(cmd)}\n{proc.stderr}")
        times.append((t1 - t0) * 1000.0)
        out = proc.stdout.strip()
    return statistics.median(times), out


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", default="target/release/tsc.exe" if os.name == "nt" else "target/release/tsc")
    parser.add_argument("--runs", type=int, default=5)
    args = parser.parse_args()

    repo = Path(__file__).resolve().parent.parent
    suite_dir = repo / "benchmarks" / "suite"
    tsc_bin = Path(args.bin)
    if not tsc_bin.is_absolute():
        tsc_bin = repo / tsc_bin

    rows = []
    for name in WORKLOADS:
        txs_path = suite_dir / f"{name}.txs"
        py_path = suite_dir / f"{name}.py"
        ts_ms, ts_out = measure([str(tsc_bin), "run", str(txs_path), "--release"], runs=args.runs)
        py_ms, py_out = measure([sys.executable, str(py_path)], runs=args.runs)
        if ts_out != py_out:
            raise AssertionError(f"Output mismatch on {name}: tsc={ts_out!r} vs py={py_out!r}")
        ratio = ts_ms / py_ms if py_ms > 0 else 0.0
        rows.append((name, ts_ms, py_ms, ratio, ts_out))
        print(f"{name:16s} | TechScript: {ts_ms:8.2f} ms | CPython: {py_ms:8.2f} ms | Ratio: {ratio:5.2f}x")

    doc_path = repo / "docs" / "Performance.md"
    doc_path.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        "# TechScript v2.5.0 Performance Benchmarks",
        "",
        f"- **Machine:** {platform.system()} {platform.release()} ({platform.machine()})",
        f"- **Python:** {platform.python_version()}",
        f"- **Methodology:** Median wall-clock time (including process startup) over {args.runs} runs (`tsc run --release` vs `{Path(sys.executable).name}`).",
        "",
        "| Workload | TechScript VM (ms) | CPython (ms) | Ratio (TS / Py) | Verified Output |",
        "|---|---:|---:|---:|---|",
    ]
    for name, ts_ms, py_ms, ratio, out in rows:
        lines.append(f"| `{name}` | {ts_ms:.2f} | {py_ms:.2f} | {ratio:.2f}x | `{out}` |")
    lines.append("")
    doc_path.write_text("\n".join(lines), encoding="utf-8")
    print(f"Wrote {doc_path}")


if __name__ == "__main__":
    main()
