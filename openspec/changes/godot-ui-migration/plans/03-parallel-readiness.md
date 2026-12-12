# P10 dependencies

[Implementation status](../tasks.md) · [Design](../design.md) · [Technical details](04-refined-nodes.md)

| Node | Dependencies | Deliverable |
| --- | --- | --- |
| `1.1` | `F3:4.2` | Inventory all supported UI surfaces, intents and states. |
| `1.2` | `1.1` | Register nonempty Rust/Godot UI harness with behavioral red. |
| `2.1` | `1.2` | Adapt UI Controls to accepted F3 typed input and token validation. |
| `2.2` | `2.1` | Implement menus, focus and loading Controls. |
| `2.3` | `1.2` | Implement HUD and survival Controls. |
| `2.4a` | `2.1` | Implement inventory Control. |
| `2.4b` | `2.1` | Implement chest Control. |
| `2.4c` | `2.1` | Implement workbench Control. |
| `2.4d` | `2.1` | Implement furnace Control. |
| `2.4e` | `2.4a,2.4b,2.4c,2.4d` | Assemble container Controls. |
| `2.5a` | `2.1` | Implement chat/task Controls. |
| `2.5b1` | `1.2` | Implement validated local presentation settings Controls. |
| `2.5b2` | `1.2` | Implement read-only diagnostics/debug Controls. |
| `3.1` | `2.2,2.3,2.4e,2.5a,2.5b1,2.5b2` | Assemble UI root and real F2/F3/G1 intent/view parity. |
| `3.2` | `3.1,P12:2.4` | Capture untracked candidate UI evidence after P12 phase 2. |
| `4.1` | `3.2` | Reconcile UI action coverage, guides and rollback. |
| `4.2` | `4.1` | Run complete implementation stage gates. |
