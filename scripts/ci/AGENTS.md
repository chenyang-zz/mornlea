# Local validation scripts

- [pre-commit](pre-commit) checks whitespace and runs [check-source.py](check-source.py) in an isolated checkout of the Git index. Git hooks must never launch tests. Run affected tests separately and use [check-changed.py](check-changed.py) with `--dry-run` to review the selection. [local-check.sh](local-check.sh) runs the optional [full host checks](../../docs/continuous-integration.md).
- [check-webview-dist.sh](check-webview-dist.sh) compares a fresh WebView build with the checked-in bundle using temporary output. WebView tests can change the generated stylesheet, so test edits also run the bundle comparison. Go dependency files select all workspace packages supported on the current host. Cargo dependency files select workspace validation.
- `package-native-artifact.sh` writes a deterministic manifest bound to the candidate commit and host. `verify-native-artifact.sh` verifies repository-relative paths, identities and required files before staging libraries in `deps`. Linux server and macOS client bundles are distinct.
- Bad arguments, missing tools, invalid manifests and I/O errors must fail the check. Caches cannot substitute for verification.
- `run-rust-quality.sh` prepares the locked companion service and sealed previous runtime in an owned temporary directory.

Regression tests cover [source checks](../../packages/audit/tests/test_source_gate.py) and [local validation](../../packages/audit/tests/test_local_validation.py).
