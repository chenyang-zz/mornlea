# Local checks

- During development and before a commit, run only the [tests affected by the change](../docs/notes/test-quickstart.md). Select pytest files or node IDs. Include relevant consumers when a shared contract changes.
- `make check-changed` selects checks for the working tree. The [pre-commit hook](../docs/continuous-integration.md) applies the same selection to the index. Use `make local-check` only for an explicit full host run.
- Keep automated checks headless. [Visual baselines](../docs/notes/visual-verification.md) belong to their designated producers. Update them only for reviewed, intentional changes.
- Timing measurements are informational. Missing samples, real overflow, lost data and I/O failures remain errors. Report only the platforms and checks actually verified.
