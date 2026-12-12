# Rust client core

This crate owns the semantic client session, confirmed mirror, reversible prediction, and complete presentation frames. It depends on `mornlea_domain`, `mornlea_protocol`, and `mornlea_engine`. Keep server, storage, and presentation host code outside this crate.

- Start at `ClientCore::new` and the `ClientEndpoint` trait in `src/contracts.rs`. `src/session/` owns login, the confirmed world and other mirrors, and session lifecycle. Numeric TCP and injected Memory use the same login and `mornlea_protocol` codec.
- `src/input.rs` translates bounded semantic input batches. Validate the whole batch before advancing the sequence or committing view tokens. `src/prediction.rs` replays pending inputs over confirmed data in the current epoch.
- `src/session/publication.rs` assembles a complete candidate before consuming source state or retiring resources. The validator in `src/presentation/frame.rs` checks matching epoch and revision, family records, and resource budgets before publication. A rejected frame leaves the last published frame intact.
- The confirmed mirror owns compact immutable columns and retires them on chunk forget or epoch replacement. `src/preparation/` owns bounded near and far terrain jobs, results, and their byte charges. Hold resource charges until their jobs are reclaimed and discard stale epoch completions.

From `packages/engine`, run `cargo test -p mornlea_client_core --locked`. The focused test targets are `session_replay`, `prediction_replay`, `presentation_contract`, and `lifecycle_contract`. See the [client core specification](../../../../openspec/changes/rust-client-core/specs/rust-client-core/spec.md).
