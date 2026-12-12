# godot-complete-actors implementation tasks

[Implementation details](plans/worker-packets.md)

[Dependencies](plans/03-parallel-readiness.md) · [Migration map](../godot-default-client-switch/plans/00-cross-change-dispatch.md)

## 1. Prerequisite and contract gate

- [ ] 1.1 Inventory all supported actor kinds, effects and motion cases.
- [ ] 1.2 Register nonempty actor contract/harness with behavioral red.
## 2. Parallel capability slices

- [ ] 2.1a Implement remote-player scene presentation.
- [ ] 2.1b Implement local player-view and camera presentation.
- [ ] 2.2 Implement companion presentation.
- [ ] 2.3 Implement hostile presentation.
- [ ] 2.4 Implement passive presentation.
- [ ] 2.5a Implement projectile presentation.
- [ ] 2.5b Implement drop presentation.
- [ ] 2.6a Implement viewmodel presentation.
- [ ] 2.6b Implement name-tag presentation.
- [ ] 2.6c Implement confirmed effects presentation.
## 3. Serial assembly and evidence

- [ ] 3.1 Assemble actor catalog and real F2/F3/G1 parity.
- [ ] 3.2 Capture untracked visual and motion candidates after P12 phase 2.
## 4. Closeout

- [ ] 4.1 Reconcile per-kind coverage, guides and rollback.
- [ ] 4.2 Verify integrated behavior and rollback.
