# Architecture and ownership

## Project layout

Map each responsibility to its Mornlea owner. Trace which packages may depend on it and where its tests and tools belong. Prefer an existing module when it fits. Split a package or crate when it clarifies ownership or isolates a dependency. Verify changed boundaries with the relevant dependency audits or contract tests.

## Runtime boundaries

- The server owns world and player state. Clients mirror state, predict reversible actions and present confirmed results. Memory and TCP share login, validation and simulation.
- The [current runtime](../docs/architecture.md) uses five Go modules in [go.work](../go.work). The root is a workspace. The server must stay independent of client packages.
- Go calls Rust through the existing ABI bridges. `mornlea_engine` owns numerical kernels. `mornlea_client` owns GPU rendering. Keep WebGPU bindings out of Go.
- The Go server communicates with the independent Python companion service over loopback HTTP and MCP. Keep the service out of the server process.
- The [target runtime](../docs/architecture-target.md) assigns authority, protocol, storage and client state to Rust. Godot uses isolated embedded Python for presentation. Neither Python environment can bypass server validation.
- Keep the Go and Rust implementations consistent while both support the same gameplay rules. Preserve observable behavior across [runtime interfaces](../docs/runtime-interface-architecture.md).
- A message and its slices are immutable after a successful cross-goroutine send. Bound work on tick, render and network paths. Keep blocking I/O off these paths.
- Preserve [compatibility](../docs/notes/compatibility.md) across wire, save, ABI and benchmark changes. Use only assets with redistribution rights and retain their notices.
