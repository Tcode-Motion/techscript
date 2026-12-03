#!/usr/bin/env python3
"""
Differential fuzzer for TechScript (VM vs Interpreter).
Supports fixed reproducible seed mode (default) and --nightly random-seed mode.
"""

import argparse
import os
import random
import subprocess
import sys
import tempfile
import time

FIXED_SEEDS = [
    1001, 1002, 1003, 1004, 1005, 2001, 2002, 2003, 3001, 4001,
    5001, 6001, 7001, 8001, 9001, 10001, 12345, 54321, 99999, 24001,
]


def gen_expr(rng: random.Random, vars_list: list[str], depth: int = 0) -> str:
    if depth >= 3:
        choice = rng.randrange(6)
        if choice == 0:
            return str(rng.choice([-5, -1, 0, 1, 2, 3, 7, 10, 42]))
        if choice == 1:
            return rng.choice(["0.5", "1.5", "2.0", "-3.5"])
        if choice == 2:
            return rng.choice(["true", "false"])
        if choice == 3:
            return f'"{rng.choice(["hi", "abc", "x", ""])}"'
        if choice == 4 and vars_list:
            return rng.choice(vars_list)
        return "[1, 2, 3]"

    choice = rng.randrange(10)
    if choice == 0:
        return str(rng.choice([0, 1, 2, 3, 5, 10, -2]))
    if choice == 1:
        return rng.choice(["1.5", "2.0", "0.0"])
    if choice == 2:
        return rng.choice(["true", "false"])
    if choice == 3:
        return f'"{rng.choice(["hello", "world", "a", "bc"])}"'
    if choice == 4 and vars_list:
        return rng.choice(vars_list)
    if choice == 5:
        op = rng.choice(["+", "-", "*", "/", "//", "%"])
        return f"({gen_expr(rng, vars_list, depth + 1)} {op} {gen_expr(rng, vars_list, depth + 1)})"
    if choice == 6:
        op = rng.choice(["==", "!=", "<", "<=", ">", ">="])
        return f"({gen_expr(rng, vars_list, depth + 1)} {op} {gen_expr(rng, vars_list, depth + 1)})"
    if choice == 7:
        op = rng.choice(["and", "or"])
        return f"({gen_expr(rng, vars_list, depth + 1)} {op} {gen_expr(rng, vars_list, depth + 1)})"
    if choice == 8:
        return f"[{gen_expr(rng, vars_list, depth + 1)}, {gen_expr(rng, vars_list, depth + 1)}]"
    v = rng.choice(vars_list) if vars_list else "a"
    return f'"val={{{v}}}"'


def gen_program(seed: int) -> str:
    rng = random.Random(seed)
    lines = [
        f"a is {rng.choice([-3, 0, 1, 2, 5, 7])}",
        f'b is {rng.choice(["0", "1", "2", "1.5", "\"hi\""])}',
        "to helper(x, y):",
        "    try:",
        f"        return {gen_expr(rng, ['x', 'y'], 1)}",
        "    catch e:",
        "        return 0",
        "say helper(a, b)",
    ]
    vars_list = ["a", "b"]
    for _ in range(rng.randint(2, 5)):
        kind = rng.randrange(4)
        if kind == 0:
            lines.append(f"say {gen_expr(rng, vars_list, 1)}")
        elif kind == 1:
            lines.append(f"if {gen_expr(rng, vars_list, 2)}:")
            lines.append(f"    say {gen_expr(rng, vars_list, 2)}")
            lines.append("else:")
            lines.append(f"    say {gen_expr(rng, vars_list, 2)}")
        elif kind == 2:
            lines.append(f"repeat {rng.randint(1, 3)} times:")
            lines.append(f"    say {gen_expr(rng, vars_list, 2)}")
        else:
            lines.append("for item in [10, 20]:")
            lines.append(f"    say {gen_expr(rng, vars_list + ['item'], 2)}")
    return "\n".join(lines) + "\n"


def run_tsc(tsc_bin: str, path: str, backend: str) -> tuple[int, str, str]:
    proc = subprocess.run(
        [tsc_bin, "run", path, "--backend", backend, "--max-steps", "50000"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=15,
    )
    return proc.returncode, proc.stdout.replace("\r\n", "\n"), proc.stderr.replace("\r\n", "\n")


def main() -> int:
    parser = argparse.ArgumentParser(description="TechScript differential fuzzer (VM vs Interpreter)")
    parser.add_argument("--tsc", default="target/release/tsc.exe" if os.name == "nt" else "target/release/tsc")
    parser.add_argument("--count", type=int, default=200, help="Programs to run in --nightly mode")
    parser.add_argument("--nightly", action="store_true", help="Use random seeds instead of fixed seed list")
    args = parser.parse_args()

    if not os.path.exists(args.tsc):
        print(f"ERROR: tsc binary not found at {args.tsc}", file=sys.stderr)
        return 2

    seeds = [random.randrange(1, 10_000_000) for _ in range(args.count)] if args.nightly else FIXED_SEEDS
    divergences = 0
    start = time.time()

    with tempfile.TemporaryDirectory(prefix="ts_fuzz_") as tmp:
        for idx, seed in enumerate(seeds):
            src = gen_program(seed)
            path = os.path.join(tmp, f"fuzz_{idx}.txs")
            with open(path, "w", encoding="utf-8") as f:
                f.write(src)

            vm_rc, vm_out, vm_err = run_tsc(args.tsc, path, "vm")
            int_rc, int_out, int_err = run_tsc(args.tsc, path, "interpreter")

            if (vm_rc == 0) != (int_rc == 0) or (vm_rc == 0 and vm_out != int_out):
                divergences += 1
                print(f"DIVERGENCE seed={seed} vm_rc={vm_rc} int_rc={int_rc}")
                print(f"  VM out:  {vm_out!r}")
                print(f"  INT out: {int_out!r}")
                if vm_err:
                    print(f"  VM err:  {vm_err.strip()}")
                if int_err:
                    print(f"  INT err: {int_err.strip()}")

    elapsed = time.time() - start
    print(f"Fuzzed {len(seeds)} programs in {elapsed:.2f}s; divergences={divergences}")
    return 1 if divergences > 0 else 0


if __name__ == "__main__":
    sys.exit(main())
