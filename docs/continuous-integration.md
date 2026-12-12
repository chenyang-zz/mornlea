---
doc_id: continuous-integration
doc_revision: 2026-12-12.3
language: en
counterpart: continuous-integration.zh.md
---
# Local checks before committing

Run `make install-hooks` once in each clone. Git stores `core.hooksPath=scripts/ci` in that repository. The installer refuses to replace custom hooks. Check the result with `git config --local --get core.hooksPath`. To undo this installation, unset that value with `git config --local --unset core.hooksPath` while it still points to `scripts/ci`.

The [pre-commit hook](../scripts/ci/pre-commit) checks whitespace, source length and module placement before running tests in a temporary checkout of the Git index. Partial commits include only the selected changes. A failed check, changed index or generated change to a tracked file stops the commit. The hook removes its checkout on exit. Unstaged edits stay in place.

Run `scripts/ci/pre-commit` to check exactly what you staged. The hook compares the snapshot with the previous commit. It runs only the [checks selected by the changed paths](../scripts/ci/check-changed.py). For example, a documentation edit selects documentation tests. A change to one pytest file selects that file.

Use `make check-changed` during development. It includes staged, unstaged and untracked files that Git does not ignore. Preview the commands with `python3 scripts/ci/check-changed.py --dry-run`. For changes that span components, check the list and run any missing [consumer tests](notes/test-quickstart.md) directly.

## Source length and module placement

Run `python3 scripts/ci/check-source.py` from the repository root to check staged files without running tests. The [checker](../scripts/ci/check-source.py) covers first-party code under `apps/` and `packages/`. It skips documentation, fixtures, generated directories, build output and vendored dependencies.

- New, copied and renamed production files may contain up to **500 physical lines**, including comments, blank lines and a final line without a newline. A file that already exceeds the limit at the same path can still be edited. Once it fits, subsequent commits must keep it within the limit.
- For new paths, use `remote/transport.rs` when a `remote/` directory exists in the proposed commit. Both `remote_transport.rs` beside that directory and `remote/remote_transport.rs` repeat the module name. The base file `remote.rs` can stay beside the directory. Existing paths can stay in place.
- Tests follow the placement rule only. Keep discovery markers when moving them, for example `remote/transport_test.go`.

## Optional full host checks

Run `make local-check` to start the [full host checks](../scripts/ci/local-check.sh) in your working tree. These checks may download dependencies. Previous-server tests need the pinned revision in your Git history. All `ci-*` targets run locally.

- `make ci-preflight` checks tools, formatting, agent-hook tests, comments, package inventory and static audits. The native asset generator runs after the Rust libraries are available.
- `make ci-frontend` installs locked pnpm dependencies and checks types, tests and the committed build. `make ci-rust-quality` checks formatting, Clippy, workspace tests and migration fixtures.
- macOS builds and verifies the native libraries, packages the desktop binaries and notices, runs vet and race tests across all five Go modules, and exercises the server, Agent and client integrations. The live eight-session probe runs outside the race detector.
- Linux amd64 builds and verifies the server bundle, checks the supported Go packages, runs the server and remaining Linux race suites and exercises the server and Agent integrations.
- Every host checks the Godot project, generated assets and rollback boundaries. Changes to the Godot input paths on Apple Silicon also exercise the pinned editor, embedded Python, native build, headless smoke test and offline exported runtime. Other hosts report that runtime as unverified.

Native manifests identify the candidate revision and host platform. Save the failed command and platform when reporting a problem. A successful run covers only the platform that ran it.
