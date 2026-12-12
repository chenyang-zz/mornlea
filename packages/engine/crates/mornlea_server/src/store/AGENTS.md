# Authoritative persistence workers

This directory owns off-tick save and load queues, the filesystem provider, and durable acknowledgments. [Storage codecs](../../../mornlea_storage/AGENTS.md) own record bytes and schema validation.

- `mailbox.rs`, `loads.rs`, `scheduler.rs`, and `background.rs` transfer bounded immutable requests to one backend owner. Tick admission and polls are nonblocking. Load and save capacity are independent. Started cancellations stay charged until their replies drain. Retry the same snapshot and revision.
- Submit each save cohort whole. Only a typed capacity refusal permits ordered prefix halving. Preserve the original correlation for an admitted retry prefix, and give the untouched tail a unique child ID. A later disk error must preserve earlier durable acknowledgments.
- `disk.rs` owns the codec, bounded region cache, and exact request and completion identity. Only load `NotFound` represents absence. Preserve rewrite and recovery facts. A failed eviction close consumes the descriptor, so evict the entry and retain the lease.
- `region_io.rs` commits the dual-bank region. Refresh its selected bank and cached extents after an uncertain write before allocating again. `atomic_file.rs` owns standalone same-directory replacement. Finish durability after bank publication or rename begins. Acknowledge only after required file and directory syncs and fallible close succeed.
- `lease.rs` acquires `world.lock` before metadata or save access. `recovery.rs` preserves backup identity and rejects symlinks. `io.rs` contains native fallible-close handling for uniquely owned descriptors. Keep injection hooks behind explicit test construction.
- `shutdown.rs` adapts one scheduler to core store and actor flush ports. Drain the requested family against the authority before advancing. Freeze new requests first. Hold the world lease until backend durability and file close succeed. Join the background worker before reporting the mailbox closed.

From `packages/engine`, run `cargo test -p mornlea_server --test persistence_failure --locked region_io::` for region faults, or select the worker, load, or shutdown topic. Activation tests also require the sealed `MORNLEA_PREVIOUS_PACKAGE` and its `MORNLEA_PREVIOUS_SERVER_BIN`.
