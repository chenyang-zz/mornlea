# F3 dependencies

[Implementation status](../tasks.md) · [Design](../design.md) · [Technical details](04-refined-nodes.md)

| Node | Dependencies | Deliverable |
| --- | --- | --- |
| `1.1` | `F1-final:2.2,F2:S2-accepted` | Bind F1/F2 accepted prerequisites and enumerate all client semantic families. |
| `1.2` | `1.1` | Land compiling C1/C2 contract, typed family schema, frame validator and executing consumer double. |
| `1.3` | `1.2` | Implement login/session observation state machine. |
| `1.4` | `1.2` | Implement confirmed mirror and atomic observation order. |
| `1.5` | `1.2` | Implement bounded shared Memory/TCP I/O queues. |
| `2.1` | `1.2` | Implement semantic typed input, UI token and local sequence validation. |
| `2.2` | `1.4,2.1` | Implement reversible prediction and authoritative correction replay. |
| `2.3` | `1.4` | Implement bounded preparation scheduling and stale-result rejection. |
| `2.3b` | `1.2,1.4,1.5` | Prepare bounded far-tile LOD resources through accepted numerical facade. |
| `2.4` | `1.3,1.5,2.5,2.6g,2.6b,2.7a5,2.7b6,2.8,2.9` | Assemble and atomically publish validated immutable frames. |
| `2.5` | `2.3,2.3b` | Publish `terrain@1` semantics. |
| `2.6a` | `1.4` | Project remote players into `actors@1`. |
| `2.6c` | `1.4` | Project hostiles into `actors@1`. |
| `2.6d` | `1.4` | Project passives into `actors@1`. |
| `2.6e` | `1.4` | Project projectiles into `actors@1`. |
| `2.6f1` | `1.4` | Project companions into `actors@1`. |
| `2.6f2` | `1.4` | Project item drops into `actors@1`. |
| `2.6g` | `2.6a,2.6c,2.6d,2.6e,2.6f1,2.6f2` | Assemble the complete `actors@1` family. |
| `2.6b` | `2.2` | Publish `player-view@1` semantics. |
| `2.7a1` | `1.4` | Project inventory and hotbar state. |
| `2.7a2` | `1.4` | Project containers and chest revision. |
| `2.7a3` | `1.4` | Project crafting state. |
| `2.7a4` | `1.4` | Project furnace state. |
| `2.7a5` | `2.7a1,2.7a2,2.7a3,2.7a4` | Assemble `inventory-ui@1`. |
| `2.7b1` | `1.4` | Project environment state. |
| `2.7b2` | `1.4` | Project survival state. |
| `2.7b3` | `1.4` | Project chat state. |
| `2.7b4` | `1.4` | Project task state. |
| `2.7b5` | `1.4,2.2` | Project prompts. |
| `2.7b6` | `2.7b1,2.7b2,2.7b3,2.7b4,2.7b5` | Assemble `world-ui@1`. |
| `2.8` | `1.4,2.1,2.2` | Publish provenance-aware `audio-cues@1` semantics. |
| `2.9` | `1.2` | Publish `diagnostics@1` semantics. |
| `3.1a` | `2.4` | Assign and validate G1 logical-to-numeric descriptors without enabling features. |
| `3.1b` | `3.1a,3.3a` | Connect the safe Rust core adapter and migrate Godot-callable methods serially. |
| `3.2` | `3.1b` | Implement symbolic family negotiation and one-session feature host activation. |
| `3.3a` | `2.4` | Implement core reset, reconnect and close with queued-work invalidation. |
| `3.3b` | `3.3a,3.2` | Implement native bridge/host release ordering and boundary panic containment (historically Godot/Python at pre-cutover F3 completion; now pure-Rust `godot-rust` host/feature nodes in `packages/engine/crates/godot`). |
| `3.3c` | `3.3b` | Qualify rebuilt Rust producer artifacts through 100 real headless session cycles. |
| `3.4` | `3.3c,F2:4.2` | Integrate real F2 Memory/TCP server, C1/C2 and G1 against all accepted families. |
| `4.1` | `3.4` | Reconcile zero-gap inventory, real provider/integration cases and guides. |
| `4.2` | `4.1` | Run complete Rust, Go, audit and OpenSpec stage gates on the recorded SHA. |
