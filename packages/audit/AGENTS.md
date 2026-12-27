# Repository audits

This standalone Python package reads source files, syntax trees and repository manifests. Keep it independent of runtime imports and game state.

- `audit/boundaries.py` checks Godot script and addon discipline. Embedded Python files and `addons/py4godot` under `apps/mornlea-godot` are forbidden.
- `audit/documentation.py` checks the [manifest](../../docs/documentation-manifest.json), language pairs, links and compatibility data.
- `audit/comments.py` covers first-party sources, including project-owned addons.

Run a module with `uv run pytest packages/audit/tests/test_documentation.py` or the suite with `make archcheck`.
