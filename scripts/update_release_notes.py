#!/usr/bin/env python3
"""Standardize GitHub release notes (v2.0.0.2 - v2.5.0) into the canonical 7-section format."""

import argparse
import json
import subprocess
import sys

REPO = "Tcode-Motion/techscript"

RELEASES = {
    "v2.0.0.2": {
        "title": "TechScript v2.0.0.2",
        "summary": "Early TechScript 2.0 release packaging the unified compiler, bytecode VM, tree-walking interpreter, WebForge, and AppForge CLI in a single `tsc` binary. (Legacy 4-part tag predating strict `vX.Y.Z` tagging.)",
        "highlights": [
            "Unified `tsc` toolchain combining lexer, parser, semantic analyzer, IR, bytecode VM, and interpreter.",
            "Built-in WebForge web scaffolding (`tsc web`) and AppForge project tooling (`tsc app`).",
            "Cross-platform binary archives for Linux, macOS, and Windows.",
        ],
        "fixes": [
            "Bundled standard documentation, license, and manifest files inside release archives.",
        ],
        "performance": "Initial release baseline for the TechScript 2.0 VM and interpreter.",
        "upgrade": "Migrate to `v2.1.0` or later for `vX.Y.Z` tag parity and updated standard library modules.",
    },
    "v2.1.0": {
        "title": "TechScript v2.1.0",
        "summary": "Feature and stability release aligning the `vX.Y.Z` tag convention with workspace crate versions and expanding the verified example suite.",
        "highlights": [
            "Adopted strict `vX.Y.Z` release tags matching `Cargo.toml` workspace versions.",
            "Expanded standard library coverage across collections, JSON, files, math, and HTTP.",
            "Shipped verified release bundles with `SHA256SUMS.txt` manifests.",
        ],
        "fixes": [
            "Resolved packaging and entry-point path handling in release archives.",
            "Fixed example runner verification across core language and framework demos.",
        ],
        "performance": "Baseline VM and interpreter execution verified across the 66-file example suite.",
        "upgrade": "No breaking syntax changes from `v2.0.0.2`; use `tsc run <file.txs>`.",
    },
    "v2.2.0": {
        "title": "TechScript v2.2.0",
        "summary": "Compiler, numeric model, and capability sandbox hardening release.",
        "highlights": [
            "Coherent integer/float numeric semantics and checked arithmetic across VM and interpreter.",
            "Compile-time call-site arity and module export validation.",
            "Enforced capability sandbox for filesystem, network, process, and SQLite operations.",
        ],
        "fixes": [
            "Fixed CLI argument forwarding (`env.args`), regex handling, and diagnostic error codes.",
            "Eliminated silent runtime fallbacks on missing module exports.",
        ],
        "performance": "Added `benchmarks/run_suite.py` comparing TechScript VM against CPython across 7 workloads.",
        "upgrade": "Programs using privileged I/O or process spawning must declare or grant the corresponding capability flags (e.g. `--allow-run`).",
    },
    "v2.3.0": {
        "title": "TechScript v2.3.0",
        "summary": "Release-gate verified milestone achieving 66/66 example verification and beating CPython on 5 of 7 benchmark workloads.",
        "highlights": [
            "Independent verification across 66 example programs.",
            "7-workload benchmark suite published in `docs/Performance.md`.",
            "Structured `CHANGELOG.md` discipline with explicit `BREAKING` migration rules.",
        ],
        "fixes": [
            "Hardened parser/lexer error reporting so malformed inputs emit clean diagnostics instead of panicking.",
            "Tightened SQLite and project manifest capability checks.",
        ],
        "performance": "Outperformed CPython on 5 of 7 workloads in `benchmarks/run_suite.py`.",
        "upgrade": "Review `CHANGELOG.md` for capability flag requirements when upgrading from pre-2.2 releases.",
    },
    "v2.4.0": {
        "title": "TechScript v2.4.0 - Cross-Thread Sharing, Hidden-Flaw Hunt & VM Speed",
        "summary": "Introduced reference-shared `sync.shared` cells across `thread.spawn`, differential fuzzing between VM and interpreter, and initial VM hot-path optimizations.",
        "highlights": [
            "Cross-thread `SharedValue` (`Arc`) sharing across `thread.spawn` workers.",
            "Automated differential fuzzer comparing bytecode VM and tree-walking interpreter outputs.",
            "Expanded runtime safety and diagnostic coverage from the hidden-flaw audit.",
        ],
        "fixes": [
            "Fixed spawned threads cloning a copy of `Shared` cells instead of sharing the underlying `Arc`.",
            "Resolved edge-case panics uncovered during differential fuzzing.",
        ],
        "performance": "Reduced VM operand boxing overhead on inline integer and float arithmetic.",
        "upgrade": "Upgrade directly to `v2.4.1` or `v2.5.0` for clean release metadata and full dual-engine parity.",
    },
    "v2.4.1": {
        "title": "TechScript v2.4.1 - Cross-Thread Sharing, Hidden-Flaw Hunt & VM Speed",
        "summary": "Patch release on `main` consolidating the `v2.4.0` cross-thread sharing, differential fuzzer, and VM speed fixes with clean release tags and artifacts.",
        "highlights": [
            "Cleanly tagged and built from `main` with verified cross-platform archives.",
            "Full `v2.4.0` feature set: cross-thread `Shared` cells, differential fuzzer, and VM inline arithmetic.",
        ],
        "fixes": [
            "Fixed release metadata, tag alignment, and artifact bundling from `v2.4.0`.",
        ],
        "performance": "Matches `v2.4.0` VM speed improvements with verified release binaries.",
        "upgrade": "Drop-in replacement for `v2.4.0`; upgrade to `v2.5.0` for full 66/66 dual-backend parity and daily-driver stdlib.",
    },
    "v2.5.0": {
        "title": "TechScript v2.5.0 - Dual-Engine Parity, Daily-Use Stdlib, Build Truth & Self-Hosting",
        "summary": "Major quality, usability, and engineering release achieving 66/66 example parity on both `--backend vm` and `--backend interpreter`, real string escapes and RFC 4180 CSV, fail-loudly WebForge/AppForge builds, VM hot-path optimizations, and a self-hosted compiler milestone.",
        "highlights": [
            "Removed content-based engine routing; both `--backend vm` and `--backend interpreter` pass 66/66 examples and 10,000+ extended fuzzer programs with 0 divergences.",
            "Insertion-ordered maps and `json.encode`, interpreter function hoisting, `env.args` parity, and unified `{message, kind}` error objects.",
            "String escape decoding (`\\n`, `\\t`, `\\\\`, `\\\"`), single-quoted strings, strict `{...}` expression interpolation, RFC 4180 CSV, `in` membership, and daily-driver stdlib (`file.list_dir`, `file.stat`, `string.lines`, `string.starts_with`, `string.ends_with`, `string.index_of`, `string.format_number`, `collections.sort_by`, `collections.remove`).",
            "Fail-loudly WebForge (`tsc web build` / `dev`) and AppForge (`tsc app build` / `dev` / `test`) with route tables and end-to-end verification (`scripts/verify_webforge.py`).",
            "Self-hosting compiler (`selfhost/compiler.txs`) verified by `selfhost/verify_selfhost.py`.",
        ],
        "fixes": [
            "Fixed `Opcode::MakeMap` insertion reversal, `Opcode::MakeEnum`, `Opcode::In`, and `//` comment vs `DoubleSlash` lexer disambiguation.",
            "Fixed WebForge `start website` port hijacking during `tsc web build` and `tsc web dev --port <P>`.",
            "Unified numeric float display (`format_float`) across VM, interpreter, and JSON.",
        ],
        "performance": "Added `docs/Speed.md`, VM direct-heap fast paths for `Str` concatenation and `List` indexing, and 9-workload benchmarks (`word_freq_36k`, `log_parse_12k`) in `docs/Performance.md`.",
        "upgrade": "String literals now interpret `\\n`, `\\t`, `\\\\`, `\\\"`; escape literal braces as `\\{` when needed, and quote keys inside interpolation with `'...'` (e.g. `{m['a']}`).",
    },
    "v2.5.1": {
        "title": "TechScript v2.5.1 - Clean CI, Docs Gate & Release Build",
        "summary": "Patch release on `main` fixing the `v2.5.0` CI, clippy, formatting, lexer/IR unit tests, and Docs Gate checks so all multi-platform release builds and checks pass cleanly.",
        "highlights": [
            "Full `v2.5.0` feature set: 66/66 dual-engine parity, 10,000+ fuzzer, daily-driver stdlib, RFC 4180 CSV, WebForge/AppForge build truth, VM fast paths, and self-hosting compiler.",
            "Clean `cargo fmt --all -- --check`, `cargo clippy --workspace --exclude techscript_android_runtime -- -D warnings`, and Docs Gate markdown link verification.",
        ],
        "fixes": [
            "Updated `test_ir_empty` to expect `__entry__` and refined inline `//` comment vs `DoubleSlash` disambiguation in `techscript_lexer`.",
            "Fixed `clippy::unnecessary_map_or` and `clippy::never_loop` across `techscript_runtime`, `techscript_lexer`, `techscript_formatter`, and `techscript_vm`.",
            "Updated `README.md` standalone/VSIX/APK links to valid HTTPS release URLs.",
        ],
        "performance": "Matches `v2.5.0` VM speed improvements (beats CPython 3.13 on 7 of 9 workloads in `docs/Performance.md`).",
        "upgrade": "Recommended clean release over `v2.5.0`.",
    },
    "v2.6.0": {
        "title": "TechScript v2.6.0 - Native Speed, Interpreter Debugger & Real Self-Hosting",
        "summary": "The dual-engine release: a Cranelift JIT native backend makes compute-bound programs 20x+ faster than the VM, the interpreter gains a real debugger (trace, breakpoints, REPL inspection), the last two engine parity bugs are fixed, and self-hosting becomes a true fixed point whose compiled artifact executes.",
        "highlights": [
            "Cranelift native backend (`tsc run --backend native`): lowers the optimized IR to machine code; 50 of 66 examples run fully natively and the rest fall back to the VM with the reason printed; verifier passes 66/66 in native mode.",
            "Interpreter debugger (`tsc run --debug`, `--break <line>`, `--trace`, `--trace-range`): statement trace with source lines, line breakpoints, and a stdin REPL (`print`, `locals`, `globals`, `step`, `continue`, `quit`).",
            "Self-hosting fixed point: `selfhost/verify_selfhost.py` Stage 2 runs the Stage 1 compiled artifact itself as the compiler and reproduces it byte for byte; `tsc run file.tbc` executes compiled artifacts.",
            "Parity completed: `env.args` is canonically the List of CLI arguments on every path, and direct map iteration (`for key in map`) works identically in both engines, in insertion order.",
        ],
        "fixes": [
            "Removed the duplicate stdlib `args` function export that shadowed `env.args` (the `<function args>` bug).",
            "Added the missing Map arm to interpreter `for` loops and routed VM/IR loop lowering through a keys snapshot for maps.",
        ],
        "performance": "Native backend, median of 5 including startup and JIT compile: loop_1m 22.1x and fib 26.4x faster than the VM; native beats CPython 3.12 on all 9 benchmark workloads (0.09x-0.88x of Python's time).",
        "upgrade": "No language changes. `--debug` on `tsc run` now activates the interpreter debugger and runs on the interpreter backend; `--backend native` no longer requires the LLVM feature.",
    },
}


def get_release_assets(tag: str) -> list[dict]:
    proc = subprocess.run(
        ["gh", "release", "view", tag, "--repo", REPO, "--json", "assets"],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        return []
    return json.loads(proc.stdout).get("assets", [])


def render_notes(tag: str, meta: dict, assets: list[dict]) -> str:
    lines = [
        "## Summary",
        meta["summary"],
        "",
        "## Highlights",
        *[f"- {h}" for h in meta["highlights"]],
        "",
        "## Fixes",
        *[f"- {f}" for f in meta["fixes"]],
        "",
        "## Performance",
        meta["performance"],
        "",
        "## Downloads",
    ]
    if assets:
        for a in assets:
            name = a["name"]
            url = f"https://github.com/{REPO}/releases/download/{tag}/{name}"
            lines.append(f"- [{name}]({url})")
    else:
        lines.append(f"- Release assets for `{tag}` are attached on the GitHub release page.")

    lines.extend([
        "",
        "## Checksums",
        f"- Verify archive integrity against `SHA256SUMS.txt` attached to `{tag}` (if present in Downloads above).",
        "",
        "## Upgrade notes",
        meta["upgrade"],
        "",
    ])
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--dry-run", action="store_true", help="Print notes without updating GitHub")
    parser.add_argument("--tag", help="Only process a single tag (e.g. v2.5.0)")
    args = parser.parse_args()

    tags = [args.tag] if args.tag else list(RELEASES.keys())
    for tag in tags:
        if tag not in RELEASES:
            print(f"Unknown tag: {tag}", file=sys.stderr)
            return 1
        meta = RELEASES[tag]
        assets = get_release_assets(tag)
        body = render_notes(tag, meta, assets)
        if args.dry_run:
            print(f"=== {tag}: {meta['title']} ===")
            print(body)
        else:
            proc = subprocess.run(
                [
                    "gh", "release", "edit", tag,
                    "--repo", REPO,
                    "--title", meta["title"],
                    "--notes", body,
                ],
                capture_output=True,
                text=True,
            )
            if proc.returncode != 0:
                print(f"Failed updating {tag}: {proc.stderr}", file=sys.stderr)
                return 1
            print(f"Updated {tag} ({len(assets)} assets)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
