---
doc_id: continuous-integration
doc_revision: 2026-12-12.3
language: zh-CN
counterpart: continuous-integration.md
---
# 本地提交前检查

每次克隆仓库后，运行一次 `make install-hooks`。安装器将 `core.hooksPath=scripts/ci` 写入当前仓库的 Git 配置，遇到已有的自定义钩子会停止。可用 `git config --local --get core.hooksPath` 确认。需要撤销安装时，先确认配置仍指向 `scripts/ci`，再执行 `git config --local --unset core.hooksPath`。

[提交钩子](../scripts/ci/pre-commit)先检查空白字符、源码行数和模块存放位置，再根据 Git 暂存区生成独立的临时副本运行测试。部分提交只验证选中的改动。任一检查失败、检查期间暂存内容变化，或生成步骤改写已跟踪文件，都会阻止提交。钩子退出时清理临时副本，保留工作区中的未暂存修改。

运行 `scripts/ci/pre-commit` 可复现本次提交的检查。钩子将暂存快照与上一次提交比较，只运行[改动路径对应的检查](../scripts/ci/check-changed.py)。例如，只改文档就只跑文档测试，只改一个 pytest 测试文件就只跑该文件。

开发时用 `make check-changed` 检查工作区，包括已暂存、未暂存和 Git 未忽略的未跟踪文件。运行 `python3 scripts/ci/check-changed.py --dry-run` 可预览命令。跨组件改动时，对照清单补跑未覆盖的[调用方测试](notes/test-quickstart.zh.md)。

## 源码行数与模块存放位置

在仓库根目录运行 `python3 scripts/ci/check-source.py` 可单独校验暂存文件，不运行测试。[检查工具](../scripts/ci/check-source.py)覆盖 `apps/` 和 `packages/` 下的自有代码，跳过文档、测试夹具、生成目录、构建产物和第三方依赖。

- 新增、复制或改名的生产源码文件最多 **500 个物理行**，注释、空行和末尾没有换行符的最后一行都计入。原路径下已超限的文件仍可修改。文件缩减到上限以内后，后续提交就必须保持合规。
- 新增文件时，若本次提交的目录树中已有 `remote/`，请使用 `remote/transport.rs`。同级的 `remote_transport.rs` 和目录内的 `remote/remote_transport.rs` 都重复了模块名。允许基础文件 `remote.rs` 与同名目录并存。已有文件可保留原路径。
- 测试文件只检查存放位置。移动时保留测试发现标记，例如 `remote/transport_test.go`。

## 可选的全量检查

手动运行 `make local-check` 可在工作区启动[当前平台的全量检查](../scripts/ci/local-check.sh)。下载依赖可能需要联网。旧版服务端测试需要 Git 历史中有指定版本。所有 `ci-*` 目标都在本地运行。

- `make ci-preflight` 检查工具、格式、代理钩子测试、注释、包清单和静态审计。依赖原生库的资源生成测试在 Rust 构建后执行。
- `make ci-frontend` 根据锁文件安装 pnpm 依赖，检查类型、测试和已提交的构建产物。`make ci-rust-quality` 检查格式、Clippy、工作区测试和迁移样本。
- macOS 构建并验证动态库，打包桌面程序和许可声明，对五个 Go 模块执行 vet 和竞态测试，并验证服务端、Agent 和客户端集成。八人实测在竞态检测器外运行。
- Linux amd64 构建并验证服务端包，检查支持的 Go 包，运行服务端及其他 Linux 竞态测试，以及服务端和 Agent 集成测试。
- 所有主机都会检查 Godot 工程、生成资源和回滚边界。在 Apple 芯片的 Mac 上，改动涉及 Godot 输入路径时，还会验证固定版本的编辑器、内嵌 Python、原生构建、无窗口冒烟测试和离线导出运行时。其他主机会明确报告未验证该运行时。

原生产物清单绑定候选版本和本机平台。报告问题时请记录失败命令和运行平台。一次成功的检查仅覆盖实际运行的平台。
