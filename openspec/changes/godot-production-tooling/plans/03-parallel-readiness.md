# P12 dependencies

[Implementation status](../tasks.md) · [Design](../design.md) · [Technical details](04-refined-nodes.md)

| Node | Dependencies | Deliverable |
| --- | --- | --- |
| `1.1` | `F3:3.1b` | Inventory canonical producers and release exclusions. |
| `1.2` | `1.1` | Land the tooling-only strict run/report schema and behavioral double. |
| `2.1` | `1.2` | Implement producer registry and required-case validation. |
| `2.2a` | `1.2,F2:4.2` | Implement source-bound semantic replay adapter. |
| `2.2b1` | `1.2` | Implement qualified no-focus UI/world still-frame capture. |
| `2.2b2` | `1.2` | Implement bounded no-focus motion timing and capture. |
| `2.2c` | `2.1,2.2a,2.2b1,2.2b2,2.3` | Integrate atomic candidate run orchestration. |
| `2.3` | `1.2` | Implement strict artifact/report comparison. |
| `2.4` | `2.2c` | Integrate ownership-aware visual-regression dispatcher; accept phase-2 contract. |
| `3.1` | `2.4` | Implement transactional per-case reviewed handoff. |
| `3.2` | `3.1,P8:3.2,P9:3.2,P10:3.2,P11:3.3` | Transfer only explicitly approved cases and prove rollback. |
| `3.3` | `1.2` | Implement informational benchmark report collector. |
| `3.4a` | `2.4` | Implement import resource checks. |
| `3.4b` | `2.4` | Implement developer capture checks. |
| `3.4c` | `3.4a,3.4b` | Exercise both tools through local checks while the pilot remains optional. |
| `4.1` | `3.2,3.3,3.4c` | Reconcile producer/adapter coverage, guides and rollback. |
| `4.2` | `4.1` | Run complete implementation stage gates. |
