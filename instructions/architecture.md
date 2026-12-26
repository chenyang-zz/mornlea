# Architecture and ownership

## Project layout

Map each responsibility to its Mornlea owner. Trace which packages may depend on it and where its tests and tools belong. Prefer an existing module when it fits. Split a package or crate when it clarifies ownership or isolates a dependency. Verify changed boundaries with the relevant dependency audits or contract tests.

## Runtime boundaries

- The server owns world and player state. Clients mirror state, predict reversible actions and present confirmed results. Memory and TCP share login, validation and simulation.
- The five Go modules in [go.work](../go.work) are [legacy](../AGENTS.md#legacy-go-code) (see the historical [current runtime](../docs/architecture.md) note). Leave them untouched unless explicitly requested.
- The [target runtime](../docs/architecture-target.md) assigns authority, protocol, storage and client state to Rust. `engine` owns numerical kernels. Godot presentation runs in pure Rust (`godot-rust`), with GDScript restricted to missing-native bootstrap diagnostics and embedded Python forbidden. The independent companion Python Agent cannot bypass server validation.
- Preserve observable behavior across active [runtime interfaces](../docs/runtime-interface-architecture.md).
- A message and its slices are immutable after a successful cross-goroutine send. Bound work on tick, render and network paths. Keep blocking I/O off these paths.
- Preserve [compatibility](../docs/notes/compatibility.md) across wire, save, ABI and benchmark changes. Use only assets with redistribution rights and retain their notices.
