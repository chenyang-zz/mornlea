# Rust workspace

`packages/engine` is the Rust workspace. `rust-toolchain.toml` pins Rust 1.97.1. Each crate guide records its local ownership and contracts.

## Ownership

- `mornlea_engine` owns windowless numerical kernels and the engine ABI in `include/mornlea_engine.h`.
- `mornlea_client` owns the Darwin window, events, GPU backend and separate client ABI in `include/mornlea_client.h`.
- `mornlea_client_core` owns client session, mirror, prediction and typed presentation data. `mornlea_godot` adapts those contracts to Godot and Python.
- `mornlea_server` owns Rust server authority. `mornlea_domain` owns shared values, `mornlea_protocol` owns framing and packets, and `mornlea_storage` owns save records and migrations.
- Domain, protocol and storage contracts must not depend on runtime hosts or online authority. The Rust runtime contracts enforce allowed crate edges.

## ABI boundary

- C entry points must contain panics and validate ABI version, pointers, lengths, alignment, overlap and output capacity before dereferencing or writing.
- A failed call must not leave partial output. Fixed capacities and overflow statuses are cross-language contracts.
- ABI changes update the Rust export, its public header, the Go bridge, the version and the boundary tests together.

## Local entry points

- `make rust` builds the native libraries. `make rust-check` checks the workspace.
- Run a focused crate suite with `cd packages/engine && cargo test -p mornlea_engine --locked` or replace the package name with the affected crate.
- Run foundation contracts with `rustup run 1.97.1 cargo test --manifest-path packages/engine/Cargo.toml -p mornlea_domain -p mornlea_protocol -p mornlea_storage --test runtime_contract --locked`.
- See [the runtime target](../../docs/architecture-target.md) for ownership direction and [engineering standards](../../instructions/engineering.md) for tests.
