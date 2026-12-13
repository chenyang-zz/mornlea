# Local validation scripts

- [pre-commit](pre-commit) only formats staged Rust and Python files and checks staged whitespace. Follow the [test scope](../../AGENTS.md#never-run-full-test-suites) when changing hooks. Run [check-source.py](check-source.py) separately for source length and module placement. Preview affected checks with [check-changed.py](check-changed.py) and `--dry-run`.
- [check-webview-dist.sh](check-webview-dist.sh) compares a fresh WebView build with the checked-in bundle using temporary output. WebView tests can change the generated stylesheet, so test edits also run the bundle comparison. Go dependency files select all workspace packages supported on the current host. Cargo dependency files select workspace validation.
- `package-native-artifact.sh` writes a deterministic manifest bound to the candidate commit and host. `verify-native-artifact.sh` verifies repository-relative paths, identities and required files before staging libraries in `deps`. Linux server and macOS client bundles are distinct.
- Bad arguments, missing tools, invalid manifests and I/O errors must fail the check. Caches cannot substitute for verification.
- `run-rust-quality.sh` prepares the locked companion service. `--persistence` runs the Rust persistence target directly.

Regression tests cover [source checks](../../packages/audit/tests/test_source_gate.py), [local validation](../../packages/audit/tests/test_local_validation.py) and [commit formatting](../../packages/audit/tests/test_commit_formatting.py).
