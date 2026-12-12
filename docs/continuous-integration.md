---
doc_id: continuous-integration
doc_revision: 2026-12-12.1
language: en
counterpart: continuous-integration.zh.md
---
# Local checks before committing

Run `make install-hooks` once in each clone. Git stores `core.hooksPath=scripts/ci` in that repository. The installer refuses to replace custom hooks. Check the result with `git config --local --get core.hooksPath`. To undo this installation, unset that value with `git config --local --unset core.hooksPath` while it still points to `scripts/ci`.

The [pre-commit hook](../scripts/ci/pre-commit) checks whitespace and builds a temporary checkout from the Git index. Partial commits include only the selected changes. A failed check, changed index or generated change to a tracked file stops the commit. The hook removes its checkout on exit. Unstaged edits stay in place.

Run `make local-check` to exercise the same [commands](../scripts/ci/local-check.sh) in your current checkout. For an exact rehearsal of a partial commit, run `scripts/ci/pre-commit`. There are no GitHub Actions workflows. The existing `ci-*` targets are local commands. Dependency downloads may require a network connection. Keep a full Git history for the pinned previous-server compatibility tests.

## Coverage

- `make ci-preflight` checks tools, formatting, OpenSpec, agent-hook tests, comments, package inventory and static audits. The native asset generator runs after the Rust libraries are available.
- `make ci-frontend` installs locked pnpm dependencies and checks types, tests and the committed build. `make ci-rust-quality` checks formatting, Clippy, workspace tests and migration fixtures.
- macOS builds and verifies the native libraries, packages the desktop binaries and notices, runs vet and race tests across all five Go modules, and exercises the server, Agent and client integrations. The live eight-session probe runs outside the race detector.
- Linux amd64 builds and verifies the server bundle, checks the supported Go packages, runs the server and remaining Linux race suites and exercises the server and Agent integrations.
- Every host checks the Godot project, generated assets and rollback boundaries. Changes to the Godot input paths on Apple Silicon also exercise the pinned editor, embedded Python, native build, headless smoke test and offline exported runtime. Other hosts report that runtime as unverified.

Native manifests identify the temporary commit and host platform. Save the failed command and platform when reporting a problem. A successful run covers only the platform that ran it.
