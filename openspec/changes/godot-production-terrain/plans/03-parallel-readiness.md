# P8 dependencies

[Implementation status](../tasks.md) · [Design](../design.md) · [Technical details](04-refined-nodes.md)

| Node | Dependencies | Deliverable |
| --- | --- | --- |
| `1.1` | `F3:4.2` | Inventory every supported terrain/material/LOD case and freeze bounds. |
| `1.2` | `1.1` | Register nonempty Rust/Godot terrain harness and behavioral red. |
| `2.1` | `1.2` | Implement typed native bulk conversion. |
| `2.2` | `1.2` | Implement bounded Godot resource pool. |
| `2.3` | `1.2` | Implement stale-safe preparation completion. |
| `2.4` | `2.1,2.2,2.3` | Implement near-terrain Rust (`godot-rust`) scene consumer. |
| `2.5a` | `2.4` | Implement independent terrain LOD consumer. |
| `2.5b` | `2.4` | Implement material, light and fog shaders. |
| `3.1` | `2.5a,2.5b` | Assemble real F2/F3/G1 terrain replay and enable qualified profile. |
| `3.2` | `3.1,P12:2.4` | Capture untracked candidate visual evidence after P12 phase 2. |
| `4.1` | `3.2` | Reconcile coverage, guides and rollback. |
| `4.2` | `4.1` | Run complete implementation stage gates. |
