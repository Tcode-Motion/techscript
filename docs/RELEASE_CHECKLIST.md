# TechScript Release Checklist

Every release must satisfy all items below before tagging:

1. **Clean Baseline**: `git pull --ff-only` on `main`, work on a dedicated release branch.
2. **Differential Parity**:
   - `cargo test --workspace` passes with zero failures.
   - `cargo test -p techscript_cli --test v240_regression_tests` passes on both `--backend vm` and `--backend interpreter`.
   - `cargo test -p techscript_cli --test diff_fuzzer_tests` executes 10,000+ generated programs with zero divergences.
   - `python verify_all_examples.py --backend vm` and `python verify_all_examples.py --backend interpreter` both pass 100%.
3. **Hidden-Flaw Gate**: `HIDDEN_FLAWS.md` has **0 open items**.
4. **Documentation & Changelog**:
   - `CHANGELOG.md` includes all breaking changes marked `BREAKING` with one-line migration rules.
   - `docs/Performance.md` contains measured results from `benchmarks/run_suite.py` on a named machine.
5. **Release Artifacts & Verification**:
   - Version bumped consistently across workspace `Cargo.toml` / crates and `.github/workflows/release.yml`.
   - `SHA256SUMS.txt` generated and verified for every archive.
   - Linux `x86_64` tarball downloaded and smoke-tested after GitHub Actions completes.
