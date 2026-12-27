---
doc_id: visual-verification-guide
doc_revision: 2026-12-26.1
language: en
counterpart: visual-verification.zh.md
---
# Visual verification

[简体中文](visual-verification.zh.md) · [Evidence index](../../testdata/visual-golden/README.md)

Tracked world PNGs, UI PNGs, and motion GIFs remain preserved under `testdata/visual-golden/` as reference baselines. The legacy Go `captureScenes` producer and `perfcheck` visual comparator have been retired with the Go workspace. Do not edit tracked baselines without a reviewed producer handoff.

## Godot CPU pixel checks

Godot visual mappings are recorded in [visual semantics](../../testdata/godot-pilot/visual-semantics.json). For the current CPU-only runtime phase, verify rendered HUD output using the Mesa `llvmpipe` framebuffer check documented in [focused tests](test-quickstart.md).

The dummy headless renderer provides no GPU pixel evidence. Pixel captures cannot establish audio playback or server correctness.
