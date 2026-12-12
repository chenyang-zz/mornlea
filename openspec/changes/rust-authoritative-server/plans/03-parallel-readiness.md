# F2 dependencies

[Implementation status](../tasks.md) · [Design](../design.md) · [Technical details](04-refined-nodes.md)

| Node | Dependencies | Deliverable |
| --- | --- | --- |
| `1.1a` | `F1-final:2.2` | Verify the sealed complete F1 prerequisite and enumerate server capabilities. |
| `1.1b` | `1.1a` | Record command, chunk-result and persistence high-water from every supported server replay. |
| `1.1c` | `1.1b` | Freeze S1 bounds and source-bound capability-to-test mappings before the contract landing. |
| `1.2` | `1.1c` | Land compiling S1 contract, bounded types and executing consumer double; freeze its SHA. |
| `1.3` | `1.2` | Implement session admission, sequenced intake and control-plane separation. |
| `1.4` | `1.2` | Implement bounded tick/chunk mailboxes and cancellation. |
| `1.5a` | `1.2` | Implement owned tick publication and bounded slow-receiver outboxes. |
| `1.5b` | `1.5a` | Implement one final unpublished tick and retryable shutdown phases. |
| `1.6` | `1.2` | Implement authority-resolved atomic placement/mining transaction and failure invariants. |
| `2.1a` | `1.2,1.4` | Implement chunk acquisition and stale-generation rejection. |
| `2.1b` | `1.6,2.1a,2.6a` | Implement world placement/internal interaction geometry through the atomic transaction. |
| `2.1c` | `1.6,2.1b,2.5a,2.6a` | Implement continuous mining progress, tool reset and atomic completion. |
| `2.2` | `1.2` | Implement time, season, weather and environment transition replay. |
| `2.3` | `1.2,1.6,2.1a` | Implement bounded fluid rescan and update scheduling. |
| `2.4a` | `2.3` | Implement bounded farmland moisture. |
| `2.4b` | `2.4a,2.5a,2.8a` | Implement actor trample and snow footprints. |
| `2.4d0` | `1.2,1.6` | Complete indexed Ready world reads, height cache and compact replay snapshots. |
| `2.4d` | `2.4b,2.1b,2.4d0` | Implement deterministic crop, dry farmland, tree, grass and snow random rules. |
| `2.4c` | `2.4d,2.1b` | Implement ordered block-support sweeps. |
| `2.5a` | `1.3,2.1a` | Implement authoritative player control and movement. |
| `2.5b` | `2.5a` | Implement survival transitions and correction observations. |
| `2.5c` | `2.5b,2.6a` | Implement atomic eating inventory and hunger settlement. |
| `2.6a` | `1.2` | Implement inventory authority and item conservation. |
| `2.6b` | `2.6a` | Implement containers and generation/view validation. |
| `2.6c` | `2.6b` | Implement atomic workbench crafting. |
| `2.6d` | `2.6b` | Implement tick-driven furnaces. |
| `2.6e0` | `2.1c` | Add bounded tick-local suppression and receipt preflight. |
| `2.6e` | `1.6,2.1b,2.6a,2.4a,2.6e0` | Implement farming tools, bone meal and atomic buckets. |
| `2.7a` | `1.2,2.1a` | Implement hostile lifecycle and targeting. |
| `2.7b0` | `1.2` | Complete projectile read, compare-and-replace staging and replay initialization. |
| `2.7b` | `2.7a,2.6a,2.7b0` | Implement projectiles and hit validation. |
| `2.7c` | `2.7b,2.5a,2.6a,2.8a` | Implement one-time hostile death and combat outcomes. |
| `2.8a` | `1.2,1.6,2.1a` | Implement passive lifecycle. |
| `2.8b` | `2.6a,2.7c,2.8a` | Implement item drops and pickup. |
| `2.8c` | `2.5b,2.2,2.8a` | Implement sleeping and time transition. |
| `2.9a` | `1.2` | Implement sessionless companion candidate provenance and admission. |
| `2.9b` | `2.9a,1.6,2.1a,2.6a,2.1b,2.1c` | Revalidate and execute companion actions through the shared mutation pipeline. |
| `3.1` | `1.3,1.4,1.5b,1.6,2.1c,2.2,2.3,2.4c,2.5c,2.6c,2.6d,2.6e,2.7c,2.8b,2.8c,2.9b` | Integrate the one authoritative tick reducer after all rule providers. |
| `3.2` | `1.2,1.3` | Land the common protocol/login/validation transport path. |
| `3.3a` | `3.2` | Implement the Memory adapter over common admission. |
| `3.3b` | `3.2` | Implement the TCP adapter over common admission. |
| `3.4a` | `1.2` | Implement bounded durable store mailbox. |
| `3.4b` | `3.4a` | Implement autosave, retry, backpressure and flush scheduling. |
| `3.4c0` | `3.4a,3.4b` | Complete decoded loads, partial outcomes and fault/cancellation seam. |
| `3.4c` | `1.2,3.4c0` | Implement real region commit, crash boundaries and compaction. |
| `3.4d` | `1.2,3.4c0` | Implement standalone atomic file persistence. |
| `3.5` | `3.4b,3.4c,3.4d` | Implement exclusive world lease, recovery and named-backup rollback. |
| `3.6a` | `1.2` | Implement Agent HTTP wire and lease provider. |
| `3.6b` | `1.2` | Implement frozen snapshot registry and MCP provider. |
| `3.6c` | `3.6a,3.6b,2.9a` | Implement Agent task, dialogue and memory ownership. |
| `3.6d` | `3.6c,2.9b,3.1,3.5` | Execute Rust integration with the actual Python Agent and MCP. |
| `3.7` | `3.1,3.3a,3.3b,3.5,3.6d` | Prove real local/remote, save/restart and Agent integration against the full inventory. |
| `3.8` | `3.7` | Qualify explicit opt-in activation and rollback without changing default startup. |
| `4.1` | `3.8` | Reconcile zero-gap inventory, real-provider/integration evidence and guides. |
| `4.2` | `4.1` | Run complete Rust, Go, audit and OpenSpec stage gates on the recorded SHA. |
