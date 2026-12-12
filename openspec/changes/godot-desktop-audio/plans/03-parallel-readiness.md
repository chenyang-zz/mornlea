# P11 dependencies

[Implementation status](../tasks.md) · [Design](../design.md) · [Technical details](04-refined-nodes.md)

| Node | Dependencies | Deliverable |
| --- | --- | --- |
| `1.1` | `F3:4.2` | Inventory cue, device, focus and asset cases per target. |
| `1.2` | `1.1` | Register nonempty desktop harness with behavioral red. |
| `2.1` | `1.2` | Implement hashed cue-to-resource mapping. |
| `2.2` | `2.1` | Implement deterministic fake/no-device audio adapter. |
| `2.3` | `1.2` | Implement typed desktop input and focus release. |
| `2.4` | `1.2` | Implement device generation and teardown lifecycle. |
| `3.1` | `2.2,2.3,2.4` | Assemble real F2/F3/G1 cue/input transcript parity. |
| `3.2a` | `3.1,P13:2.4a` | Qualify fake/no-device cue and input cases on macOS. |
| `3.2b` | `3.1,P13:2.4a` | Qualify fake/no-device cue and input cases on Windows. |
| `3.2c` | `3.1,P13:2.4a` | Qualify fake/no-device cue and input cases on Linux. |
| `3.3` | `3.1,P12:2.4` | Capture untracked candidate desktop evidence after P12 phase 2. |
| `4.1` | `3.2a,3.2b,3.2c,3.3` | Reconcile cue/device coverage, guides and rollback. |
| `4.2` | `4.1` | Run complete implementation stage gates. |
