# GitHub metadata

This directory owns the pull request template. Keep the English summary and validation sections in `PULL_REQUEST_TEMPLATE.md` and report actual local results with the platform used.

Keep GitHub Actions workflows out of this tree. The repository installs local checks with `make install-hooks`. See [local validation](../docs/continuous-integration.md) for platform coverage and [the script guide](../scripts/ci/AGENTS.md) for ownership.

Run `uv run pytest packages/audit/tests/test_local_validation.py` after changing this boundary.
