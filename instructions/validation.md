# Local checks

- During development and before a commit, run only the [tests affected by the change](../docs/notes/test-quickstart.md). Select pytest files or node IDs. Include relevant consumers when a shared contract changes.
- Follow the [repository test scope](../AGENTS.md#never-run-full-test-suites). Run `make install-hooks` once per clone. The [pre-commit hook](../docs/continuous-integration.md) formats staged Rust and Python files and checks staged whitespace.
- Preview affected checks with `python3 scripts/ci/check-changed.py --dry-run`. Run only the affected packages, files or cases separately. Never run repository-wide or workspace-wide test suites, including through wrappers.
- Keep automated checks headless. [Visual baselines](../docs/notes/visual-verification.md) belong to their designated producers. Update them only for reviewed, intentional changes.
- Timing measurements are informational. Missing samples, real overflow, lost data and I/O failures remain errors. Report only the platforms and checks actually verified.
