# Local validation scripts

- [pre-commit](pre-commit) checks an isolated snapshot of the Git index. [local-check.sh](local-check.sh) selects host checks via `platform-id.sh` and detects Godot inputs. See [platform coverage](../../docs/continuous-integration.md).
- `package-native-artifact.sh` writes a deterministic manifest bound to the candidate commit and host. `verify-native-artifact.sh` verifies repository-relative paths, identities and required files before staging libraries in `deps`. Linux server and macOS client bundles are distinct.
- Bad arguments, missing tools, invalid manifests and I/O errors must fail the check. Caches cannot substitute for verification.
- `run-rust-quality.sh` prepares the locked companion service and sealed previous runtime in an owned temporary directory.

Regression tests live in [test_local_validation.py](../../packages/audit/tests/test_local_validation.py).
