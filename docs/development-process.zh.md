---
doc_id: development-process
doc_revision: 2026-12-12.1
language: zh-CN
counterpart: development-process.md
---
# Mornlea 开发流程

`docs/feature-backlog.md`、`docs/agents/` 中的角色卡与任务说明都引用本流程。代码、测试和 `openspec/specs/` 是权威来源。

## 流程政策

OpenAI 原生编排采用隔离优先策略。经验证的 OpenAI ChatGPT/Codex 控制器拥有选择直接、委派或混合执行的授权。对于有边界的仓库探索、多文件推理、专项评审，或会让主上下文长期保留大量过程信息的任务，若主上下文保留成本高于交接成本，应优先使用全新代理；只有微小、与控制器当前编辑紧密耦合，或完成成本低于描述和集成成本的工作才留在控制器中。不得仅为并行速度或填满空闲槽位而委派，最多同时运行三个子代理。每个代理只接收简洁任务 brief 和全新或最小上下文。非 OpenAI 或未知提供方必须严格使用 `subagent-driven-development`，包括独立实现和评审。所有模式都必须保留范围、所有权、测试优先、验证和授权边界。

每轮实现结束时复盘已验证的架构发现，将稳定、可跨任务复用的约定写入所属规格、架构文档或 `AGENTS.md`。已有指南覆盖这些发现时，在台账记录 `Architecture guidance: no change`。

## 主 Agent 负责设计与 worker 任务计划

新建或实质修订多步骤实施计划时，由主 Agent 在派发前确定架构与功能行为，包括模块归属、精确接口和字段类型、数据流、生命周期与状态转换、兼容性、失败策略、算法及资源上限。主 Agent 负责设计和集成，可委派事实收集和评审。迁移应保持可观察行为，由主 Agent 设计目标语言的数据归属与数据结构。

每个 worker 必须收到精确的可编辑/只读文件、前置接口、具体实现步骤及代码或算法示例、带预期结果的失败测试、验证命令、禁止范围，以及回滚和集成责任。主 Agent 检查需求覆盖、类型一致性和无环依赖图。宽泛里程碑必须拆成实际可独立验收的节点；缺少设计决策的任务不能标为可开工。worker 发现契约冲突时向主 Agent 提供证据，不自行发明策略。

设计写入活跃 OpenSpec 的 `design.md`，状态只保存在 `tasks.md`，详细任务说明链接到同一变更内。派发前依据 `openspec/config.yaml` 的任务规则核对任务说明。遵守已有用户授权和更高优先级运行规则。对外执行写入操作须有用户明确授权。

当独立任务共用新边界或实质变化的边界时，按照[接口先行的并行开发指南](interface-first-parallel-development.zh.md)先验收一份契约，再派发任务，并分别保留契约、真实提供者和真实集成的证据。

## 阶段

### 角色与认领纪律

控制会话负责协调和裁决；按提供方政策也可直接实现，但不得绕过必要评审。规划者维护规划材料，不认领任务或修改功能代码。评审者独立检查任务改动。只能认领一行 `ready`，改为 `claimed`，记录 `<agent> @ <branch>` 和独占文件集；转移认领须有控制会话裁决，`queued` 与 `design candidate` 不得认领。

0. 阅读 `docs/feature-backlog.md` 与 `openspec/config.yaml`，只认领 `ready` 行，记录所有权并保留无关脏改动。
1. 将工作分类为 `spike`、`bounded` 或 `architectural`。核对代码、测试、历史和任务来源，确定范围、成功标准与约束。需要批准设计时，在当前会话中向用户取得批准。需求变化时先更新 OpenSpec 产物。
2. 较大工作使用隔离 worktree/分支；复杂功能、跨包重构、存档/协议、并发或性能契约变化必须有 `proposal.md`、delta specs、`design.md`、`tasks.md`、`ledger.md`，并运行 `openspec validate --all --strict --no-interactive`。
3. 遵循 `tasks.md` 和 red → green → refactor；测试与代码同目录，一个测试文件一个主题，每包一个共享 helper 中心，跨语言常量在同一任务同步。委派时只提供简洁 brief，包含任务、必要证据和路径、基线 SHA、相关 change 产物、约束、所有权、集成点和精确验证命令，不复制整个控制会话。OpenAI ChatGPT/Codex 控制器自行判断是否需要单独评审者，不强制“一轮实现、一轮评审”；非 OpenAI 或未知提供方仍采用新的实现者和独立评审。在 `ledger.md` 记录进度、实际执行的评审、证据和 `Ruling: <决定> — <理由> — <修正的错误>`；未决项写入 proposal.md 的“延期与放弃”。仅在工作区未变化时按 SHA 复用验证证据；聚焦评审检查改动行为，全量 race 留给门禁。
4. 在每个克隆中运行 `make install-hooks`，安装 Git 提交前校验。可直接运行 `make local-check` 校验本地基线，无需提交。OpenSpec 收尾时运行下列适用的本地检查。

```bash
make rust
make local-check
make dev-check
make test-race
openspec validate --all --strict --no-interactive
```
   按需增加基准、模糊测试或基线、视觉及平台检查。基准结果仅供参考。溢出、数据丢失、报告标识无效和 I/O 错误会导致校验失败。修复失败的必需检查，并重新运行该检查及其依赖检查。必需检查失败时，任务保持未完成。
5. 拆分测试文件时确认 `go test -list` 集合。通过必需检查后同步规格增量并归档变更。在变更台账记录候选源码 SHA、校验证据及评审结论。依据已验证事实更新目录指南和进度，保留历史证据和未决项。

协议、存档 schema、engine/client ABI 和 benchmark scenario 升版互斥；版本化核心玩法串行，只有所有权和版本影响不重叠才可并行。

接口先行指南补充了并行任务开工所需的依赖与所有权检查；它不改变代理委派政策。
