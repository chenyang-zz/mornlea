# Local checks

- Follow the [repository test scope](../AGENTS.md#never-run-full-test-suites). Run `make install-hooks` once per clone. The [pre-commit hook](../docs/continuous-integration.md) formats staged Rust and Python files and checks staged whitespace.
- [Focused checks](../docs/notes/test-quickstart.md) cover individual packages. The Go bridges need native libraries from `make rust` on a clean checkout.
- Keep automated checks headless. [Visual baselines](../docs/notes/visual-verification.md) belong to their designated producers. Update them only for reviewed, intentional changes.
- Timing measurements are informational. Missing samples, real overflow, lost data and I/O failures remain errors. Report only the platforms and checks actually verified.
