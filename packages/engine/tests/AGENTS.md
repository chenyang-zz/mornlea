# Rust migration test support

`runtime_corpus.rs` is a shared test-only loader for [the frozen migration corpus](../../../testdata/runtime-migration/contracts.json). [Storage](../crates/storage/AGENTS.md) tests generate current saves directly. Keep live transports, simulation, and production dependencies outside this directory.

- Bound manifest, case, and asset reads. Resolve the root once, reject noncanonical relative paths and symlinks on every path component, and require regular files contained under the root.
- Check the manifest schema, unique family and case IDs, supported versions, registered operations and consumers, and decimal checkpoints. Reject duplicate JSON keys and trailing content. Verify each input, expected result, and encoded asset digest before returning a case.
- Rust checks corpus integrity and executed results. Go's `ReconcileWorking` also checks current source provenance. Keep fixture changes in temporary storage or qualified external export paths.
- Consumers dispatch each case to its actual registered operation. The numerical consumer uses C ABI exports for binary cases and the public typed pathfinder for JSON cases. Preserve status, buffer digests, float bits, and waypoint order in comparisons with Go.

From `packages/engine`, run `cargo test -p domain --test corpus_loader --locked` or the consumer's focused corpus target. From the repository root, run `go test ./packages/tools/cmd/runtime-oracle -run '^TestContractInventoryReconcilesFrozenCorpus$' -count=1` for source reconciliation. See the [foundation spec](../../../openspec/specs/rust-runtime-foundation/spec.md).
