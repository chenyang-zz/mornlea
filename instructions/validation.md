# Local checks

- [Git pre-commit checks](../docs/continuous-integration.md) validate the staged tree on the local host. `make install-hooks` installs the hook per clone. `scripts/ci/pre-commit` checks the index. `make local-check` checks the working tree.
- [Focused checks](../docs/notes/test-quickstart.md) cover individual packages. The Go bridges need native libraries from `make rust` on a clean checkout.
- Keep automated checks headless. [Visual baselines](../docs/notes/visual-verification.md) belong to their designated producers. Update them only for reviewed, intentional changes.
- Timing measurements are informational. Missing samples, real overflow, lost data and I/O failures remain errors. Report only the platforms and checks actually verified.
