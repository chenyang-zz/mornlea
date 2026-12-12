# Build and runtime tools

[Local checks](ci/AGENTS.md) operate on the staged tree. `agents/gates.sh` runs a subset. The retired agent integrations remain testable via `node --test scripts/agent-hooks/guard.test.mjs`.

## Server activation and restore

- `rust-server-opt-in.sh prepare-previous` seals the tracked source, builds in the package-owned `native-target` directory and records the source, binaries and native libraries. It never opens the world. Keep the package separate from mutable run, world and backup trees.
- Activation and resume verify the previous manifest, hashes and oracle before stopping a writer. Rollback verifies all save families offline after quiescence, with a bounded report, a 60-second child timeout and before/after world hashes. Probe an already live previous writer without starting another.
- `rust-server-restore.py` holds the original lock through bounded copy, atomic exchange, no-replace retirement and durable checkpoints. A separately copied stage needs its own lock before deletion or rebinding. Directory identities distinguish roles even for identical content.
- Linux uses `renameat2` and Darwin uses `renamex_np`. Unsupported operations, ambiguous lock lineage or a live stage writer halt restore and retain diagnostics. The Go verifier and runtime acquire independent leases after the helper releases its guard. Fault callbacks are test-only.

`cargo test --manifest-path packages/engine/Cargo.toml -p mornlea_server --test persistence_failure --locked activation::activation_restore_lease::` exercises leases and crash recovery.

## Derived data

`go run scripts/client-native-data.go -check` verifies the tracked Rust mesh and collision tables. Omitting `-check` regenerates them using the pinned formatter. The client consumes the tracked constants without invoking Go.
