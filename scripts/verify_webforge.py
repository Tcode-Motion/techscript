#!/usr/bin/env python3
"""End-to-end WebForge & AppForge build-truth verification script (Part C)."""

import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TSC = ROOT / "target" / "release" / ("tsc.exe" if os.name == "nt" else "tsc")


def find_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def run(cmd: list[str], cwd: Path | None = None, check: bool = True) -> subprocess.CompletedProcess:
    proc = subprocess.run(
        cmd,
        cwd=str(cwd) if cwd else None,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    if check and proc.returncode != 0:
        raise RuntimeError(
            f"Command failed ({proc.returncode}): {' '.join(cmd)}\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        )
    return proc


def main() -> int:
    if not TSC.exists():
        print(f"ERROR: {TSC} not found. Build release binary first.", file=sys.stderr)
        return 1

    tmp = Path(tempfile.mkdtemp(prefix="wf_verify_"))
    proj = tmp / "my_site"
    server = None
    try:
        # 1. Create starter website
        print("[1/5] Scaffolding WebForge website...")
        run([str(TSC), "web", "create", str(proj)])
        assert (proj / "app.txs").exists(), "app.txs missing"
        assert (proj / "pages" / "home.txs").exists(), "pages/home.txs missing"
        assert (proj / "pages" / "about.txs").exists(), "pages/about.txs missing"

        # 2. Build starter website and check route table + dist artifacts
        print("[2/5] Running `tsc web build`...")
        build_res = run([str(TSC), "web", "build"], cwd=proj)
        out = build_res.stdout
        assert "Routes (" in out, f"Expected route table in build output:\n{out}"
        assert "- /" in out and "- /about" in out, f"Missing routes in output:\n{out}"
        assert (proj / "dist" / "index.html").exists(), "dist/index.html missing"
        assert (proj / "dist" / "styles.css").exists(), "dist/styles.css missing"
        assert (proj / "dist" / "app.js").exists(), "dist/app.js missing"
        assert (proj / "dist" / "about" / "index.html").exists(), "dist/about/index.html missing"

        # 3. Verify fail-loudly on broken modular page
        print("[3/5] Verifying fail-loudly on broken page...")
        broken = proj / "pages" / "broken.txs"
        broken.write_text("to broken(:\n    invalid == ==\n", encoding="utf-8")
        bad_build = run([str(TSC), "web", "build"], cwd=proj, check=False)
        assert bad_build.returncode != 0, "Expected non-zero exit code on broken page!"
        broken.unlink()

        # 4. Start `tsc web dev` and HTTP-fetch routes
        print("[4/5] Starting `tsc web dev` and fetching routes...")
        port = find_free_port()
        server = subprocess.Popen(
            [str(TSC), "web", "dev", "--port", str(port)],
            cwd=str(proj),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        base = f"http://127.0.0.1:{port}"
        body = ""
        for _ in range(40):
            try:
                with urllib.request.urlopen(f"{base}/", timeout=1.0) as resp:
                    if resp.status == 200:
                        body = resp.read().decode("utf-8", errors="replace")
                        break
            except Exception:
                time.sleep(0.25)
        assert body, f"Dev server did not respond on {base}/"
        assert "Welcome to my_site" in body, "Home page content missing from served HTML"
        with urllib.request.urlopen(f"{base}/about", timeout=2.0) as resp:
            assert resp.status == 200, f"Unexpected status for /about: {resp.status}"
            about_body = resp.read().decode("utf-8", errors="replace")
            assert "About my_site" in about_body, "About page content missing"

        # 5. Verify AppForge `dev` / `test` do not fake success
        print("[5/5] Verifying AppForge fail-loudly stubs...")
        app_dev = run([str(TSC), "app", "dev"], cwd=tmp, check=False)
        assert app_dev.returncode != 0, "Expected `tsc app dev` to fail loudly instead of faking success"
        app_test = run([str(TSC), "app", "test"], cwd=tmp, check=False)
        assert app_test.returncode != 0, "Expected `tsc app test` without test/ dir to fail loudly"

        print("ALL WEBFORGE & APPFORGE VERIFICATIONS PASSED")
        return 0
    finally:
        if server is not None:
            server.terminate()
            try:
                server.wait(timeout=3)
            except subprocess.TimeoutExpired:
                server.kill()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
