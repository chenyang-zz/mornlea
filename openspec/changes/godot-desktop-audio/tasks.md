# godot-desktop-audio implementation tasks

[Implementation details](plans/worker-packets.md)

[Dependencies](plans/03-parallel-readiness.md) · [Migration map](../godot-default-client-switch/plans/00-cross-change-dispatch.md)

## 1. Prerequisite and contract gate

- [ ] 1.1 Inventory cue, device, focus and asset cases per target.
- [ ] 1.2 Register nonempty desktop harness with behavioral red.
## 2. Parallel capability slices

- [ ] 2.1 Implement hashed cue-to-resource mapping.
- [ ] 2.2 Implement deterministic fake/no-device audio adapter.
- [ ] 2.3 Implement typed desktop input and focus release.
- [ ] 2.4 Implement device generation and teardown lifecycle.
## 3. Serial assembly and evidence

- [ ] 3.1 Assemble real F2/F3/G1 cue/input transcript parity.
- [ ] 3.2a Qualify fake/no-device cue and input cases on macOS.
- [ ] 3.2b Qualify fake/no-device cue and input cases on Windows.
- [ ] 3.2c Qualify fake/no-device cue and input cases on Linux.
- [ ] 3.3 Capture untracked candidate desktop evidence after P12 phase 2.
## 4. Closeout

- [ ] 4.1 Reconcile cue/device coverage, guides and rollback.
- [ ] 4.2 Verify integrated behavior and rollback.
