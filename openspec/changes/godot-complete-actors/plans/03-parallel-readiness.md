# P9 dependencies

[Implementation status](../tasks.md) · [Design](../design.md) · [Technical details](04-refined-nodes.md)

| Node | Dependencies | Deliverable |
| --- | --- | --- |
| `1.1` | `F3:4.2` | Inventory all supported actor kinds, effects and motion cases. |
| `1.2` | `1.1` | Register nonempty actor contract/harness with behavioral red. |
| `2.1a` | `1.2` | Implement remote-player scene presentation. |
| `2.1b` | `1.2` | Implement local player-view and camera presentation. |
| `2.2` | `1.2` | Implement companion presentation. |
| `2.3` | `1.2` | Implement hostile presentation. |
| `2.4` | `1.2` | Implement passive presentation. |
| `2.5a` | `1.2` | Implement projectile presentation. |
| `2.5b` | `1.2` | Implement drop presentation. |
| `2.6a` | `1.2` | Implement viewmodel presentation. |
| `2.6b` | `1.2` | Implement name-tag presentation. |
| `2.6c` | `1.2` | Implement confirmed effects presentation. |
| `3.1` | `2.1a,2.1b,2.2,2.3,2.4,2.5a,2.5b,2.6a,2.6b,2.6c` | Assemble actor catalog and real F2/F3/G1 parity. |
| `3.2` | `3.1,P12:2.4` | Capture untracked visual and motion candidates after P12 phase 2. |
| `4.1` | `3.2` | Reconcile per-kind coverage, guides and rollback. |
| `4.2` | `4.1` | Run complete implementation stage gates. |
