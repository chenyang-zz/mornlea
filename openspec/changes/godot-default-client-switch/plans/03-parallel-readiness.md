# P14 dependencies

[Implementation status](../tasks.md) · [Design](../design.md) · [Technical details](04-refined-nodes.md)

| Node | Dependencies | Deliverable |
| --- | --- | --- |
| `1.1` | `F1-final:2.2,F2:4.2,F3:4.2,P8:4.2,P9:4.2,P10:4.2,P11:4.2,P12:4.2,P13:4.2` | Bind accepted F1–F3/P8–P13 and enumerate product/ABI consumers. |
| `1.2` | `1.1` | Land strict cycle-report contract and behavioral cutover harness. |
| `1.3` | `1.2` | Land red-first product audit replacements while preserving pilot checks. |
| `2.1` | `1.2` | Implement native source/export setup diagnostics. |
| `2.2` | `1.2` | Implement transitive product closure and mixed-runtime rejection. |
| `2.2b` | `2.1,2.2` | Integrate native diagnostic probe before feature activation in candidate launcher. |
| `2.3a` | `1.3,2.2b` | Build clean committed release candidate A. |
| `2.3b` | `2.3a` | Run complete cycle-one target, feature and hard-error tests. |
| `2.3c` | `2.3b` | Restore the previous release and seal cycle one. |
| `2.4a` | `2.3c` | Build distinct subsequent release candidate B. |
| `2.4b` | `2.4a` | Repeat complete cycle-two target, feature and hard-error tests. |
| `2.4c` | `2.4b` | Restore the previous release and seal cycle two. |
| `3.1` | `2.4c,explicit-cycle-bound-approval` | Apply explicitly approved default switch after both cycles. |
| `3.2` | `3.1` | Retire Bootstrap and pilot Go core from selected product closure. |
| `3.3` | `3.2` | Retire independently inventoried old renderer ABI consumers. |
| `3.4` | `3.3` | Retire independently inventoried Go real-time product edges. |
| `4.1` | `3.4` | Reconcile D0–T1 release, retirement, guide and rollback evidence. |
| `4.2` | `4.1` | Run final complete stage gates and restore verification. |
