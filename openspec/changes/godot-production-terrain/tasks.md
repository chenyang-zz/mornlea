# godot-production-terrain implementation tasks

[Implementation details](plans/worker-packets.md)

[Dependencies](plans/03-parallel-readiness.md) · [Migration map](../godot-default-client-switch/plans/00-cross-change-dispatch.md)

## 1. Prerequisite and contract gate

- [ ] 1.1 Inventory every supported terrain/material/LOD case and freeze bounds.
- [ ] 1.2 Register nonempty Rust/Godot terrain harness and behavioral red.
## 2. Parallel capability slices

- [ ] 2.1 Implement typed native bulk conversion.
- [ ] 2.2 Implement bounded Godot resource pool.
- [ ] 2.3 Implement stale-safe preparation completion.
- [ ] 2.4 Implement near-terrain Rust (`godot-rust`) scene consumer.
- [ ] 2.5a Implement independent terrain LOD consumer.
- [ ] 2.5b Implement material, light and fog shaders.
## 3. Serial assembly and evidence

- [ ] 3.1 Assemble real F2/F3/G1 terrain replay and enable qualified profile.
- [ ] 3.2 Capture untracked candidate visual evidence after P12 phase 2.
## 4. Closeout

- [ ] 4.1 Reconcile coverage, guides and rollback.
- [ ] 4.2 Verify integrated behavior and rollback.
