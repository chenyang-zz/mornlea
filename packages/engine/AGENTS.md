# Rust workspace

`packages/engine` is the Rust workspace. `rust-toolchain.toml` pins Rust 1.97.1. Each crate guide records its local ownership and contracts.

## Ownership

- `world` converts domain values into common world generation and collision inputs. Keep sessions, persistence and protocol out of this crate.
- `engine` owns windowless numerical kernels and the engine ABI in `include/mornlea_engine.h`.
- `client` owns the Darwin window, events, GPU backend and separate client ABI in `include/mornlea_client.h`.
- `client_core` owns client session, mirror, prediction and typed presentation data. `godot` adapts those contracts to Godot and Python.
- `server` owns Rust server authority. `domain` owns shared values, `protocol` owns framing and packets, and `storage` owns current save records and version admission.
- Domain, protocol and storage contracts must not depend on runtime hosts or online authority. The Rust runtime contracts enforce allowed crate edges.

## ABI boundary

- C entry points must contain panics and validate ABI version, pointers, lengths, alignment, overlap and output capacity before dereferencing or writing.
- A failed call must not leave partial output. Fixed capacities and overflow statuses are cross-language contracts.
- ABI changes update the Rust export, its public header, the Go bridge, the version and the boundary tests together.

## Local entry points

- `make rust` builds the native libraries.
- Run a focused crate suite with `cd packages/engine && cargo test -p engine --locked` or replace the package name with the affected crate.
- Run foundation contracts with `rustup run 1.97.1 cargo test --manifest-path packages/engine/Cargo.toml -p domain -p protocol -p storage --test runtime_contract --locked`.
- See [the runtime target](../../docs/architecture-target.md) for ownership direction and [engineering standards](../../instructions/engineering.md) for tests.
