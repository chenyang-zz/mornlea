# Local validation scripts

- [pre-commit](pre-commit) only formats staged Rust and Python files and checks staged whitespace. Follow the [test scope](../../AGENTS.md#never-run-full-test-suites) when changing hooks. Run [check-source.py](check-source.py) separately for source length and module placement. Preview affected checks with [check-changed.py](check-changed.py) and `--dry-run`.
- Cargo dependency files select workspace validation.
- Bad arguments, missing tools and I/O errors must fail the check. Caches cannot substitute for verification.
- `run-rust-quality.sh` prepares the locked companion service. `--persistence` runs the Rust persistence target directly.

Regression tests cover [source checks](../../packages/audit/tests/test_source_gate.py), [local validation](../../packages/audit/tests/test_local_validation.py) and [commit formatting](../../packages/audit/tests/test_commit_formatting.py).
