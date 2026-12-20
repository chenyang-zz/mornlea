# Mornlea

## Check Horizon first

Before every feature or architecture change, inspect the relevant source and tests in [Horizon](https://github.com/horizon-rust/horizon), a Rust implementation of Minecraft Java Edition. Cite the paths and revision you checked in your plan or summary.

Study both the implementation and where it belongs. Use Horizon's [workspace](https://github.com/horizon-rust/horizon/blob/main/Cargo.toml) and [layer rules](https://github.com/horizon-rust/horizon/blob/main/tools/layers.json) to compare directory layout, package responsibilities, dependency direction, and where tests and tools live.

- If Horizon's approach meets the request and fits Mornlea's architecture and [compatibility contracts](docs/notes/compatibility.md), adapt it directly.
- If the request goes further or the design conflicts with Mornlea's constraints, compare extending Horizon's approach with at least one alternative. Choose the best fit for correctness, performance, and maintenance. Explain the tradeoff.
- If you find no equivalent or cannot access the source, say what you checked and proceed from Mornlea's requirements.

Check the applicable license and preserve required notices before reusing code. Keep Mornlea's assets independent.

For the Godot HUD, compare `crates/horizon-client-render/src/hud_layout.rs` and `crates/horizon-client/src/game.rs` at [5c0aadc](https://github.com/horizon-rust/horizon/tree/5c0aadc25eb9ee84298178141739fe4a4227a1d6). Bind confirmed Rust state to the UI and test unavailable capabilities with standalone presentation fixtures.

## Godot runtime target

Follow the [CPU-only runtime target](apps/mornlea-godot/README.md#cpu-only-runtime) for the current Godot and Rust application. Use software rendering for pixel checks. GPU adaptation and hardware GPU benchmarks are outside this phase.

## Legacy Go code

Work in the active Rust, Godot, and Python packages (`packages/engine`, `apps/mornlea-godot`, `packages/agent`, `packages/audit`). The Go workspace in [go.work](go.work) (`packages/client`, `packages/contracts`, `packages/server`, `packages/shared`, `packages/tools`) is legacy: do not read, edit, keep parity with, or run tests on Go code unless the user explicitly asks to work on Go.

## Never run full test suites

Run only the tests that cover the change. This rule applies throughout the repository, including hooks, scripts, and delegated work. Never run repository-wide or workspace-wide tests, directly or through wrappers such as `make local-check`, `scripts/ci/local-check.sh`, `make test`, `make test-race`, `make dev-check`, or `make rust-check`. Do not run `go test ./...`, `cargo test --workspace`, or unscoped `pytest`.

Select the affected package, crate, test file, or test case explicitly. Git hooks must never launch tests.

## Shared instructions

- [Project layout, architecture and ownership](instructions/architecture.md)
- [Code and tests](instructions/engineering.md)
- [Documentation](instructions/documentation.md)
- [Local checks](instructions/validation.md)
