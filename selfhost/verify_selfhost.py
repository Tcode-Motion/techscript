#!/usr/bin/env python3
"""Verify the TechScript self-hosting compiler: a real bootstrap fixed point.

History (why this script was rewritten in Phase 4):
  The previous version's step 4 ("Stage 2 fixed-point check") re-ran the
  *identical* Stage 1 command (the Rust tsc running compiler.txs to compile
  compiler.txs) and asserted the output hash matched Stage 1. That proved
  only that the compiler is deterministic when run twice by the same host;
  the compiled artifact was never executed, and nothing could execute it
  (`tsc run` rejected the `.tbc` extension and the format was not the VM
  bytecode format). The self-compile output was also silently lossy: the
  subset compiler could not parse map literals, `for` statements, index
  assignment, string interpolation, the `in` operator, or dotted stdlib
  calls, all of which compiler.txs itself uses.

What this script verifies now:
  Stage 0  Reference outputs for a corpus of programs from the Rust VM and
           the Rust interpreter (they must agree).
  Stage 1a The TechScript compiler, hosted on each Rust engine, interprets
           the corpus (`--run` mode, its own stack VM) with output identical
           to the references.
  Stage 1b The TechScript compiler compiles the corpus to `.tbc` artifacts,
           and `tsc run <file>.tbc` (the Rust .tbc executor) executes them
           with output identical to the references.
  Stage 1  The TechScript compiler compiles its own source
           (compiler.txs -> stage1.tbc) on both Rust engines; the two
           artifacts must be byte-identical (cross-engine determinism).
  Stage 2  TRUE FIXED POINT: the Stage 1 artifact itself is executed
           (`tsc run stage1.tbc`) and used as the compiler to compile
           compiler.txs again (stage2.tbc). Stage 2's compiler is a
           different program from Stage 1's (the compiled artifact, not the
           source hosted on Rust), and the artifacts must be byte-identical:
           sha256(stage2.tbc) == sha256(stage1.tbc).
  Stage 2b The Stage 1 artifact also works as a compiler/interpreter for
           the corpus: it compiles the sample program to a `.tbc` that the
           Rust executor runs with reference output, and it interprets the
           largest chain-compatible example with reference output.
"""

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
EXAMPLE = ROOT / "examples" / "canonical_syntax" / "canonical_syntax.txs"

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


def run(cmd: list[str], timeout: int = 600) -> str:
    proc = subprocess.run(
        cmd,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        timeout=timeout,
    )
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
        corpus = [sample, EXAMPLE]

        # Stage 0: reference outputs from the Rust engines.
        refs: dict[Path, str] = {}
        for prog in corpus:
            ref_vm = run([str(TSC), "run", str(prog), "--backend", "vm"])
            ref_int = run([str(TSC), "run", str(prog), "--backend", "interpreter"])
            assert ref_vm == ref_int, f"Reference mismatch for {prog}:\n{ref_vm}\nvs\n{ref_int}"
            refs[prog] = ref_vm
        print("[0] Reference outputs: Rust VM and Rust interpreter agree on the corpus.")

        # Stage 1a: the TechScript compiler interprets the corpus on both hosts.
        for prog in corpus:
            for backend in ("vm", "interpreter"):
                out = run([str(TSC), "run", str(COMPILER), "--backend", backend,
                           "--allow-all", "--", "--run", str(prog)])
                assert out == refs[prog], (
                    f"Self-hosted --run mismatch ({backend}) for {prog}:\n{out}\nvs\n{refs[prog]}"
                )
        print("[1a] Self-hosted compiler interpreting the corpus matches the Rust engines.")

        # Stage 1b: compiled .tbc artifacts execute identically under `tsc run`.
        for prog in corpus:
            tbc = tmp / (prog.stem + ".tbc")
            run([str(TSC), "run", str(COMPILER), "--backend", "vm",
                 "--allow-all", "--", "--compile", str(prog), str(tbc)])
            out = run([str(TSC), "run", str(tbc)])
            assert out == refs[prog], (
                f"Compiled artifact output mismatch for {prog}:\n{out}\nvs\n{refs[prog]}"
            )
        print("[1b] Compiled .tbc artifacts execute with reference output under `tsc run`.")

        # Stage 1: self-compilation on both Rust engines must agree byte for byte.
        s1_vm = tmp / "stage1_vm.tbc"
        s1_int = tmp / "stage1_int.tbc"
        run([str(TSC), "run", str(COMPILER), "--backend", "vm",
             "--allow-all", "--", "--compile", str(COMPILER), str(s1_vm)])
        run([str(TSC), "run", str(COMPILER), "--backend", "interpreter",
             "--allow-all", "--", "--compile", str(COMPILER), str(s1_int)])
        h1_vm = sha256(s1_vm)
        h1_int = sha256(s1_int)
        assert h1_vm == h1_int, f"Stage 1 VM vs interpreter hash mismatch: {h1_vm} vs {h1_int}"
        print(f"[1] Stage 1 self-compilation byte-identical across both engines (sha256={h1_vm[:16]}...).")

        # Stage 2: the Stage 1 artifact, executed by `tsc run`, compiles the
        # compiler source again. This is the genuine fixed point: a different
        # compiler binary (the artifact) than Stage 1's (source on Rust).
        s2 = tmp / "stage2.tbc"
        run([str(TSC), "run", str(s1_vm), "--allow-all", "--",
             "--compile", str(COMPILER), str(s2)])
        h2 = sha256(s2)
        assert h1_vm == h2, f"Stage 2 fixed-point mismatch: {h1_vm} vs {h2}"
        print(f"[2] Stage 2 fixed point verified: the compiled compiler reproduces itself "
              f"byte for byte (sha256={h2[:16]}..., size={s1_vm.stat().st_size} bytes).")

        # Stage 2b: the compiled compiler also compiles and interprets the corpus.
        sample2 = tmp / "sample_stage2.tbc"
        run([str(TSC), "run", str(s1_vm), "--allow-all", "--",
             "--compile", str(sample), str(sample2)])
        out = run([str(TSC), "run", str(sample2)])
        assert out == refs[sample], (
            f"Stage 2 compiled sample output mismatch:\n{out}\nvs\n{refs[sample]}"
        )
        out = run([str(TSC), "run", str(s1_vm), "--allow-all", "--",
                   "--run", str(EXAMPLE)])
        assert out == refs[EXAMPLE], (
            f"Stage 2 interpreted example output mismatch:\n{out}\nvs\n{refs[EXAMPLE]}"
        )
        print("[2b] The compiled compiler compiles and interprets the corpus correctly.")

        print("SELF-HOSTING VERIFICATION PASSED")
        return 0
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
