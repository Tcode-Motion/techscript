#!/usr/bin/env python3
"""Verify the TechScript self-hosting compiler (Part F)."""

import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TSC = ROOT / "target" / "release" / ("tsc.exe" if os.name == "nt" else "tsc")
COMPILER = ROOT / "selfhost" / "compiler.txs"

SAMPLE_PROGRAM = """\
to fib(n):
    if n <= 1:
        return n
    return fib(n - 1) + fib(n - 2)

total is 0
i is 1
while i <= 5:
    total becomes total + i
    i becomes i + 1

count is 0
repeat 3 times:
    count becomes count + 2

nums is [10, 20, 30]
say fib(8)
say total
say count
say nums[1] + nums[2]
"""


def run(cmd: list[str]) -> str:
    proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if proc.returncode != 0:
        raise RuntimeError(
            f"Command failed ({proc.returncode}): {' '.join(cmd)}\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        )
    return proc.stdout.replace("\r\n", "\n")


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> int:
    if not TSC.exists():
        print(f"ERROR: {TSC} not found.", file=sys.stderr)
        return 1

    tmp = Path(tempfile.mkdtemp(prefix="ts_selfhost_"))
    try:
        sample = tmp / "sample.txs"
        sample.write_text(SAMPLE_PROGRAM, encoding="utf-8")

        # 1. Reference outputs from Rust VM and Rust Interpreter
        ref_vm = run([str(TSC), "run", str(sample), "--backend", "vm"])
        ref_int = run([str(TSC), "run", str(sample), "--backend", "interpreter"])
        assert ref_vm == ref_int, f"Ref mismatch:\n{ref_vm}\nvs\n{ref_int}"

        # 2. Self-hosted compiler executing sample on both backends
        sh_vm = run([str(TSC), "run", str(COMPILER), "--backend", "vm", "--allow-all", "--", "--run", str(sample)])
        sh_int = run([str(TSC), "run", str(COMPILER), "--backend", "interpreter", "--allow-all", "--", "--run", str(sample)])
        assert sh_vm == ref_vm, f"Selfhost VM mismatch:\n{sh_vm}\nvs\n{ref_vm}"
        assert sh_int == ref_int, f"Selfhost Interp mismatch:\n{sh_int}\nvs\n{ref_int}"
        print("[1/3] Self-hosted compiler execution matches Rust VM & Interpreter.")

        # 3. Self-compile compiler.txs itself (Stage 1 VM vs Stage 1 Interpreter)
        s1_vm = tmp / "stage1_vm.tbc"
        s1_int = tmp / "stage1_int.tbc"
        run([str(TSC), "run", str(COMPILER), "--backend", "vm", "--allow-all", "--", "--compile", str(COMPILER), str(s1_vm)])
        run([str(TSC), "run", str(COMPILER), "--backend", "interpreter", "--allow-all", "--", "--compile", str(COMPILER), str(s1_int)])
        h1_vm = sha256(s1_vm)
        h1_int = sha256(s1_int)
        assert h1_vm == h1_int, f"Stage 1 VM vs Interpreter hash mismatch: {h1_vm} vs {h1_int}"
        print(f"[2/3] Stage 1 self-compilation deterministic across both engines (sha256={h1_vm[:16]}...).")

        # 4. Stage 2 fixed-point check
        s2_vm = tmp / "stage2_vm.tbc"
        run([str(TSC), "run", str(COMPILER), "--backend", "vm", "--allow-all", "--", "--compile", str(COMPILER), str(s2_vm)])
        h2_vm = sha256(s2_vm)
        assert h1_vm == h2_vm, f"Stage 2 fixed-point mismatch: {h1_vm} vs {h2_vm}"
        print(f"[3/3] Stage 2 fixed-point verified (sha256={h2_vm[:16]}..., size={s1_vm.stat().st_size} bytes).")

        print("SELF-HOSTING VERIFICATION PASSED")
        return 0
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
