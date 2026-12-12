# Rust authoritative server

This crate owns Rust session admission, authoritative simulation, routed publication, and the lifetime of save and Agent providers. It uses domain, protocol, storage, and numerical contracts. Keep rendering, Godot, and the independent Python process outside the server runtime.

## Entry points and ownership

- `src/bin/mornlea-server.rs` routes `--serve` to `runtime::serve::run` for loopback gameplay. Activation-manifest mode reserves the game port and serves only the ownership control plane. Both require an exclusive world lease.
- `src/runtime/` reads and freezes process configuration, assembles providers, and paces the host. Pass checked values to `core`, `rules`, `store`, `transport`, and `agent`. Those modules must stay independent of `runtime`.
- `src/core/contracts.rs` declares checked core contracts. `AuthorityState` owns resident world and actor state. `core/step.rs` owns ordered tick reduction. `src/rules/` settles gameplay through checked core transactions.
- `src/transport/` supplies Memory and TCP adapters with shared protocol decoding and login admission. Install, activate, and retire sessions between ticks. Keep admission receipts separate from authoritative command outcomes. The optional trusted observer uses its own slot and publication filter and never enters the player roster.
- [Persistence workers](src/store/AGENTS.md) own off-tick codec and filesystem work. [Agent adapters](src/agent/AGENTS.md) own loopback services and read-only snapshot tools. Candidates must pass core validation before any world effect.

## Tick, publication, and shutdown

- The tick applies ordered, bounded work without blocking on transport, disk, CPU workers, or Agent requests. Trusted invariant failures fence the authority. Ordinary invalid input returns a typed refusal.
- `core/acquisition.rs` owns live chunk reservations and keeps load and generation capacity separate. `core/source_acquisition.rs` drives bounded goals using the existing scheduler and generation pool. Preserve request identity through completion, cancellation, and resource retirement.
- `core/publication*.rs` owns per-recipient ordering and prepared output. Publish a valid prefix to its matching recipient before settling observation books. A malformed network snapshot or saturated queue closes that recipient. Trusted consistency errors fence the authority. Publish entity departures before arrivals and survivor updates.
- `core/actor_save.rs` retains exact save targets through admission and retry. A durable acknowledgment clears only its matching flight. Newer dirty state remains pending.
- Stop admission and retire sessions before the final reduction. `core/shutdown.rs` flushes players before that reduction, then companions, hostiles, passives, world chunks, and metadata. Stop at the failed barrier and keep resources needed for a retry. Release the world lock only after provider close succeeds.

From `packages/engine`, run the focused target for the boundary, such as `cargo test -p mornlea_server --test server_contract --locked` or `cargo test -p mornlea_server --test local_remote_parity --locked`. See the [server spec](../../../../openspec/changes/rust-authoritative-server/specs/rust-authoritative-server/spec.md).
