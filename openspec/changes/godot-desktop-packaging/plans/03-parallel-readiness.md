# P13 dependencies

[Implementation status](../tasks.md) · [Design](../design.md) · [Technical details](04-refined-nodes.md)

| Node | Dependencies | Deliverable |
| --- | --- | --- |
| `1.1` | `F2:4.2,F3:4.2` | Inventory exact release assets, dependencies, target and backup identities. |
| `1.2` | `1.1` | Register nonempty launcher/release harness with behavioral red. |
| `2.1a` | `1.2,F2:3.5` | Implement generic supervised loopback Rust-server launch and lease coordination. |
| `2.1b` | `1.2` | Implement Unix process-group teardown. |
| `2.1c` | `1.2` | Implement Windows Job Object teardown. |
| `2.2` | `1.2` | Implement typed Godot launch progress and cancellation. |
| `2.3` | `1.2` | Implement relocatable package asset/export resolver. |
| `2.3b1` | `1.2` | Verify and prepare pinned Windows Godot editor. |
| `2.3b2` | `2.3b1` | Build and verify relocatable Windows embedded Python payload. |
| `2.3b3` | `2.3b1` | Build and verify Windows native Rust/GDExtension payload. |
| `2.3c1` | `1.2` | Verify and prepare pinned Linux Godot editor. |
| `2.3c2` | `2.3c1` | Build and verify relocatable Linux embedded Python payload. |
| `2.3c3` | `2.3c1` | Build and verify Linux native Rust/GDExtension payload. |
| `2.4a` | `2.1b,2.1c,2.3b2,2.3b3,2.3c2,2.3c3` | Route shared build wrappers to accepted target-specific providers. |
| `2.4b` | `2.4a,2.1a,2.2` | Integrate the Rust desktop launcher with actual supervisor and readiness providers. |
| `2.4c` | `2.4b,2.3` | Integrate strict package closure and identity-complete release reports. |
| `3.1` | `2.4c` | Qualify macOS package on macOS. |
| `3.2` | `2.4c` | Qualify Windows package on Windows. |
| `3.3` | `2.4c` | Qualify Linux package on Linux. |
| `3.4` | `3.1,3.2,3.3` | Prove save failure/recovery and complete previous-release restore. |
| `3.5` | `3.4,P12:2.4,P8:4.2,P9:4.2,P10:4.2,P11:4.2` | Capture untracked candidate release evidence after P12 phase 2. |
| `4.1` | `3.5` | Reconcile supported target/package coverage, guides and rollback. |
| `4.2` | `4.1` | Run complete implementation stage gates. |
