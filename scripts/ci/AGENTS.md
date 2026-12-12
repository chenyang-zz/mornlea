# Local validation scripts

- [pre-commit](pre-commit) only formats staged Rust and Python files and checks staged whitespace. Follow the [test scope](../../AGENTS.md#never-run-full-test-suites) when changing hooks.
- `package-native-artifact.sh` writes a deterministic manifest bound to the candidate commit and host. `verify-native-artifact.sh` verifies repository-relative paths, identities and required files before staging libraries in `deps`. Linux server and macOS client bundles are distinct.
- Bad arguments, missing tools, invalid manifests and I/O errors must fail the check. Caches cannot substitute for verification.
- `run-rust-quality.sh` prepares the locked companion service and sealed previous runtime in an owned temporary directory.

See the [local validation tests](../../packages/audit/tests/test_local_validation.py) and [commit formatting tests](../../packages/audit/tests/test_commit_formatting.py).
