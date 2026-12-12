---
doc_id: continuous-integration
doc_revision: 2026-12-12.2
language: zh-CN
counterpart: continuous-integration.md
---
# 本地提交前检查

每次克隆仓库后，运行一次 `make install-hooks`。安装器将 `core.hooksPath=scripts/ci` 写入当前仓库的 Git 配置，遇到已有的自定义钩子会停止。可用 `git config --local --get core.hooksPath` 确认。需要撤销安装时，先确认配置仍指向 `scripts/ci`，再执行 `git config --local --unset core.hooksPath`。

[提交钩子](../scripts/ci/pre-commit)在 Git 暂存区的临时副本中格式化本次改动的文件。`rustfmt` 处理已暂存的 `.rs` 文件，`ruff format` 处理已暂存的 `.py` 和 `.pyi` 文件，并遵守项目的排除规则。Rust 使用引擎工具链。Godot 工程及其脚本使用 Godot 锁定的 Ruff 版本，其他 Python 文件使用 Agent 锁定的版本。

钩子只做格式化和暂存区空白检查，不运行构建或测试。格式化失败、空白检查失败或格式化期间暂存内容变化都会阻止提交。直接运行 `scripts/ci/pre-commit` 也会应用格式化结果。

钩子只同步工作区里没有未暂存改动的文件。如果执行 `git commit` 时指定了文件路径，且格式化产生了改动，钩子会更新这些文件并暂停提交。再次执行原命令即可提交。

遵守[仓库测试范围规定](../AGENTS.md#never-run-full-test-suites)，只运行与本次改动有关的[专项测试](notes/test-quickstart.zh.md)。禁止运行全量测试。
