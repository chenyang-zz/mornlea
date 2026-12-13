---
doc_id: continuous-integration
doc_revision: 2026-12-13.2
language: zh-CN
counterpart: continuous-integration.md
---
# 本地提交前检查

每次克隆仓库后，运行一次 `make install-hooks`。安装器将 `core.hooksPath=scripts/ci` 写入当前仓库的 Git 配置，遇到已有的自定义钩子会停止。可用 `git config --local --get core.hooksPath` 确认。需要撤销安装时，先确认配置仍指向 `scripts/ci`，再执行 `git config --local --unset core.hooksPath`。

[提交钩子](../scripts/ci/pre-commit)在 Git 暂存区的临时副本中格式化本次改动的文件。`rustfmt` 处理已暂存的 `.rs` 文件，`ruff format` 处理已暂存的 `.py` 和 `.pyi` 文件，并遵守项目的排除规则。Rust 使用引擎工具链。Godot 工程及其脚本使用 Godot 锁定的 Ruff 版本，其他 Python 文件使用 Agent 锁定的版本。

钩子只做格式化和暂存区空白检查，不运行构建或测试。格式化失败、空白检查失败或格式化期间暂存内容变化都会阻止提交。直接运行 `scripts/ci/pre-commit` 也会应用格式化结果。

钩子只同步工作区里没有未暂存改动的文件。如果执行 `git commit` 时指定了文件路径，且格式化产生了改动，钩子会更新这些文件并暂停提交。再次执行原命令即可提交。

遵守[仓库测试范围规定](../AGENTS.md#never-run-full-test-suites)，只运行与本次改动有关的[专项测试](notes/test-quickstart.zh.md)。禁止运行全量测试。 运行 `python3 scripts/ci/check-changed.py --dry-run` 预览受影响的测试，跨组件改动时还需检查调用方。

## 源码行数与模块存放位置

在仓库根目录运行 `python3 scripts/ci/check-source.py` 可单独校验暂存文件，不运行测试。[检查工具](../scripts/ci/check-source.py)覆盖 `apps/` 和 `packages/` 下的自有代码，跳过文档、测试夹具、生成目录、构建产物和第三方依赖。

- 新增、复制或改名的生产源码文件最多 **500 个物理行**，注释、空行和末尾没有换行符的最后一行都计入。原路径下已超限的文件仍可修改。文件缩减到上限以内后，后续提交就必须保持合规。
- 新增文件时，若本次提交的目录树中已有 `remote/`，请使用 `remote/transport.rs`。同级的 `remote_transport.rs` 和目录内的 `remote/remote_transport.rs` 都重复了模块名。允许基础文件 `remote.rs` 与同名目录并存。已有文件可保留原路径。
- 测试文件只检查存放位置。移动时保留测试发现标记，例如 `remote/transport_test.go`。
