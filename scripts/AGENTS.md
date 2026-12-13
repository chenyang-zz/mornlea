# Build and runtime tools

[Commit checks](ci/AGENTS.md) format staged sources and check whitespace. Run affected tests separately. `agents/gates.sh` checks the working tree. Test the agent hooks with `node --test scripts/agent-hooks/guard.test.mjs`.

## Server activation and restore

- [Activation and restore](../docs/notes/compatibility.md#backup-and-restore) operate on disposable worlds. Serialize mutations under the run directory lock. Verify the named backup and content digest before stopping the Rust writer.
- `rust-server-restore.py` holds the original world lease through bounded copy, atomic exchange, no-replace retirement and durable checkpoints. A separately copied stage needs its own lock before deletion or rebinding. Directory identities distinguish roles even for identical content.
- Linux uses `renameat2` and Darwin uses `renamex_np`. Unsupported operations, ambiguous lock lineage or a live stage writer halt restore and retain diagnostics. Keep fault callbacks test-only.

`cargo test --manifest-path packages/engine/Cargo.toml -p server --test persistence_failure --locked activation::activation_restore_lease::` exercises leases and crash recovery.

## Derived data

`go run scripts/client-native-data.go -check` verifies the tracked Rust mesh and collision tables. Omitting `-check` regenerates them using the pinned formatter. The client consumes the tracked constants without invoking Go.
