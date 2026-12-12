---
doc_id: visual-verification-guide
doc_revision: 2026-12-12.2
language: en
counterpart: visual-verification.zh.md
---
# Visual verification

[简体中文](visual-verification.zh.md) · [Evidence index](../../testdata/visual-golden/README.md)

| Evidence | Producer | Comparison | Replace reviewed baselines |
| --- | --- | --- | --- |
| World PNGs | Headless `captureScenes` | `make visual-check` | `make visual-update` |
| Window and WebView PNGs | Local Chrome and `fixtureNames` | `make frontend-visual-check` | `make frontend-visual-update` |
| Motion GIFs | Tick-by-tick captures | `make visual-check GIFS=1` for human review | `make visual-update` |

World comparisons check peak channel difference and the proportion of changed pixels. Missing images fail comparison. Inspect `*-actual.png` and `*-diff.png` in the output directory selected by `VISUAL_OUT`.

`make visual-check SCENES=mining-crack-early,mining-crack-heavy` selects a subset in registry order via `--capture-scenes`. Empty, duplicate and unknown names fail. Subset updates keep the near-ring LOD control and regenerate all motion GIFs.

## Godot pilot

The pilot has [separate mappings](../../testdata/godot-pilot/visual-semantics.json). Compare an existing run with `scripts/godot/visual-compare.sh --run-dir <run-directory>`. The report classifies mapped cases only. Identity validation is separate. The dummy headless renderer provides no GPU pixel evidence. Pixel captures cannot establish audio playback or server correctness.
