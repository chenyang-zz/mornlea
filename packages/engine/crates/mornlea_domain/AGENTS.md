# Shared Rust domain contracts

This crate owns checked identifiers, text, item and location rules, compact sections, and semantic commands and events. It has no production dependencies. Codecs reuse these values. Session lifecycle, gameplay policy, packet layouts, and persistence live with their respective callers.

- `src/identity.rs` owns checked identities and `Identities::current`. Keep the version values aligned with the [frozen inventory](../../../../testdata/runtime-migration/contracts.json). Player and companion IDs are distinct UUIDv4 values. Wire sentinels stay in codecs.
- `src/text.rs` owns the pinned whitespace and control rules. Admission uses `trim_pinned_whitespace` before canonical construction when trimming is required. Preserve saved instruction bytes through `CommandText::try_from_persisted`. Human chat still requires canonical input.
- `src/input/` carries intent. Keep chat unsequenced. Server ingress attaches tick, session, sequence, and arrival index in `CommandEnvelope`. `TakeCraftingOutput` requires a nonzero sequence. `order_commands` validates duplicate arrivals and scratch capacity before reordering by tick, session, sequence, and arrival index.
- `src/event/` carries checked semantic publications. Routing is explicit in `RoutedEvent`. Keep handshake, wire IDs, and worker lifecycle outside `Event`.
- Enforce `MAX_SEMANTIC_BATCH_RECORDS` before scanning, copying, or sorting records. Preserve event-specific record order and error precedence. Protocol applies its separate wire limits. Keep section storage compact when converting to or from packet records.

From `packages/engine`, run `cargo test -p mornlea_domain --locked`. `corpus_domain` compares checked Rust values and rejections with independent Go results. See the [foundation spec](../../../../openspec/specs/rust-runtime-foundation/spec.md).
