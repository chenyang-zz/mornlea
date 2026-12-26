# Repository audits

This standalone Python package reads source files, syntax trees and Go package metadata. Keep it independent of runtime imports and game state.

- `audit/dependencies.py`, `boundaries.py` and `workspace.py` define import, module and workspace checks. The runtime oracle uses only the standard library in production. Its tests can import the shared packages listed in `ORACLE_ALLOWED_TEST_IMPORTS`.
- `audit/documentation.py` checks the [manifest](../../docs/documentation-manifest.json), language pairs, links and compatibility data.
- `audit/comments.py` covers first-party sources, including project-owned addons. Embedded Python files and `addons/py4godot` under `apps/mornlea-godot` are forbidden by `audit/boundaries.py`.

Run a module with `uv run pytest packages/audit/tests/test_documentation.py` or the suite with `make archcheck`.
