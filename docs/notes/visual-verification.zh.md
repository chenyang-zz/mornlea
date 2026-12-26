---
doc_id: visual-verification-guide
doc_revision: 2026-12-26.1
language: zh-CN
counterpart: visual-verification.md
---
# 视觉验证

[English](visual-verification.md) · [基线清单](../../testdata/visual-golden/README.zh.md)

`testdata/visual-golden/` 下受跟踪的世界 PNG、界面 PNG 与动作 GIF 继续保留作为参考基线。历史 Go `captureScenes` 生成器与 `perfcheck` 视觉比对工具已随 Go 工作区退役。未经评审的生产者交接，请勿修改受跟踪基线。

## Godot CPU 像素检查

Godot 视觉场景映射记录在[视觉语义映射](../../testdata/godot-pilot/visual-semantics.json)。当前纯 CPU 运行阶段下，使用[专项测试](test-quickstart.zh.md)中的 Mesa `llvmpipe` 帧缓冲检查验证实际 HUD 绘制效果。

无窗口虚拟渲染器无法提供 GPU 像素证据。截图无法验证音频播放或服务端行为。
