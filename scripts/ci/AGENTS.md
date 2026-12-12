# Local validation scripts

- [pre-commit](pre-commit) checks staged blobs and module paths with [check-source.py](check-source.py), then runs [check-changed.py](check-changed.py) on an isolated snapshot of the Git index. `MORNLEA_VALIDATION_BASE` identifies the original parent. [local-check.sh](local-check.sh) runs the optional [full host checks](../../docs/continuous-integration.md).
- `package-native-artifact.sh` writes a deterministic manifest bound to the candidate commit and host. `verify-native-artifact.sh` verifies repository-relative paths, identities and required files before staging libraries in `deps`. Linux server and macOS client bundles are distinct.
- Bad arguments, missing tools, invalid manifests and I/O errors must fail the check. Caches cannot substitute for verification.
- `run-rust-quality.sh` prepares the locked companion service and sealed previous runtime in an owned temporary directory.

Regression tests cover [source checks](../../packages/audit/tests/test_source_gate.py) and [local validation](../../packages/audit/tests/test_local_validation.py).
