---
doc_id: visual-verification-guide
doc_revision: 2026-12-12.2
language: zh-CN
counterpart: visual-verification.md
---
# 视觉验证

[English](visual-verification.md) · [基线清单](../../testdata/visual-golden/README.zh.md)

| 证据 | 生成方 | 比对 | 替换已确认的基线 |
| --- | --- | --- | --- |
| 世界 PNG | 无窗口 `captureScenes` | `make visual-check` | `make visual-update` |
| 窗口和 WebView PNG | 本机 Chrome 与 `fixtureNames` | `make frontend-visual-check` | `make frontend-visual-update` |
| 动作 GIF | 逐 tick 抓帧 | `make visual-check GIFS=1` 供人工查看 | `make visual-update` |

世界画面同时比较通道最大差值和变化像素比例。基线缺失时比对失败。可在 `VISUAL_OUT` 指定的输出目录查看 `*-actual.png` 与 `*-diff.png`。

`make visual-check SCENES=mining-crack-early,mining-crack-heavy` 通过 `--capture-scenes` 按注册顺序选择场景。空名、重名和未知名称都会报错。局部更新仍检查近环 LOD 并重新生成全部动作 GIF。

## Godot 试验版

试验版使用[独立映射](../../testdata/godot-pilot/visual-semantics.json)。用 `scripts/godot/visual-compare.sh --run-dir <run-directory>` 比对已有结果。报告只分类已映射的场景，身份信息需单独验证。无窗口虚拟渲染器无法提供 GPU 像素证据。截图无法验证音频播放或服务端行为。
