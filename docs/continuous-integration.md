---
doc_id: continuous-integration
doc_revision: 2026-12-12.2
language: en
counterpart: continuous-integration.zh.md
---
# Local checks before committing

Run `make install-hooks` once in each clone. Git stores `core.hooksPath=scripts/ci` in that repository. The installer refuses to replace custom hooks. Check the result with `git config --local --get core.hooksPath`. To undo this installation, unset that value with `git config --local --unset core.hooksPath` while it still points to `scripts/ci`.

The [pre-commit hook](../scripts/ci/pre-commit) formats changed files in a temporary checkout of the Git index. It runs `rustfmt` on staged `.rs` files and `ruff format` on staged `.py` and `.pyi` files, respecting project exclusions. Rust uses the engine toolchain. Godot and its scripts use the Godot Ruff lock. Other Python files use the Agent Ruff lock.

The hook only formats files and checks staged whitespace. It runs no builds or tests. Formatting errors, whitespace errors, or concurrent changes to the index block the commit. Running `scripts/ci/pre-commit` directly also applies formatting.

The hook updates the working copy only for files without unstaged edits. If you pass paths to `git commit` and formatting changes them, the hook updates those files and stops. Repeat the same command to commit them.

Follow the [repository test policy](../AGENTS.md#never-run-full-test-suites). Run only [focused tests](notes/test-quickstart.md) for the affected code. Never run full test suites.
