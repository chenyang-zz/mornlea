---
doc_id: openspec-workflow
doc_revision: 2026-12-12.1
language: zh-CN
counterpart: openspec.md
---
# OpenSpec 工作流

Mornlea 使用 OpenSpec 定义变更范围、可观察需求、设计、实施任务和归档上下文。编码前先达成“做什么、如何验证”的共识，完成后将稳定行为沉淀到主规格。

## 初始化

仓库使用 `spec-driven` schema。项目上下文及产物规则在 `openspec/config.yaml`，仓库规则在 `AGENTS.md`。本地运行 `openspec validate --all --strict --no-interactive` 进行严格校验。

```bash
npm install -g @fission-ai/openspec@1.7.0
openspec --version
```

## 何时使用

新里程碑/系统、跨包功能或重构、协议/存档/并发/资源所有权变化、兼容性或性能边界变化，以及预计超过两天的工作都使用 OpenSpec。拼写、格式和一次性验证脚本可直接处理。

## 标准流程

提案须说明背景、目标、非目标、可观察结果、受影响的包与文档，以及兼容性、并发和性能影响。规格使用规范性的英文 `SHALL`/`MUST` 和可判定的 Given/When/Then 场景。设计说明所有权、依赖方向、边界、风险、回滚、否决方案及验证方式。任务须写明精确文件与命令，并可独立验证。

1. 现状或需求不清时，核对相关代码、测试和历史。
2. 运行 `openspec new change <change-name>`。使用 `openspec status --change <change-name> --json` 确认可编写的产物，再用 `openspec instructions <artifact> --change <change-name> --json` 查看说明。在变更目录内编写提案、规格增量、设计、任务和台账。
3. 运行 `openspec instructions apply --change <change-name> --json`，阅读返回的 `contextFiles` 及项目上下文。CLI 返回 `blocked` 时补齐缺失产物。返回 `ready` 时，按 `AGENTS.md` 的编排政策遵循 `tasks.md`，先写测试再实现。返回 `all_done` 时，先核对验收证据，再进入归档。
4. 确认实现符合规格且通过必需检查，再校验并归档变更。

```bash
openspec status --change <change-name>
openspec validate --all --strict --no-interactive
openspec archive <change-name>
```

如需在归档前发布规格增量，先阅读 `openspec instructions specs --change <change-name> --json`。将选定的增量合入主规格并运行严格校验。按照 `AGENTS.md` 在台账中记录本轮架构复盘结果。

归档会将 delta 合并到 `openspec/specs/<capability>/spec.md`，并把完整 change 移到 `openspec/changes/archive/`；不得批量改写历史 change 或计划。

## 在 OpenSpec 内规划

新建或实质修订多步骤计划时，架构与功能拆分由主 Agent 完整确定，worker 负责实现明确契约。设计、接口和取舍写入 `design.md`，任务状态只写入 `tasks.md`，可直接执行的详细任务说明链接到同一变更内。

任务说明须列出精确文件和依赖、输入和输出类型、算法、失败及资源边界、具体失败测试和预期输出、命令、禁止范围与回滚。派发前依据 `openspec/config.yaml` 核对需求覆盖、接口一致性和无环依赖。主 Agent 负责架构、测试判据和边界行为。遵守已有授权和已选执行方式，独立于计划就绪情况验证实现。

## 日常命令

```bash
openspec list
openspec list --specs
openspec status --change <change-name>
openspec show <change-name>
openspec validate --all --strict --no-interactive
openspec doctor
```

活跃及主规划产物使用英文；当前说明文档使用英文 `*.md` 和同步中文 `*.zh.md`。归档变更保留为历史证据。

## 本地校验

运行 `make install-hooks` 安装本地 Git 提交前校验。可运行 `make local-check` 校验本地基线，无需提交。
