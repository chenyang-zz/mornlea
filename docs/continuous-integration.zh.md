---
doc_id: continuous-integration
doc_revision: 2026-12-12.1
language: zh-CN
counterpart: continuous-integration.md
---
# 本地提交前检查

每次克隆仓库后，运行一次 `make install-hooks`。安装器将 `core.hooksPath=scripts/ci` 写入当前仓库的 Git 配置，遇到已有的自定义钩子会停止。可用 `git config --local --get core.hooksPath` 确认。需要撤销安装时，先确认配置仍指向 `scripts/ci`，再执行 `git config --local --unset core.hooksPath`。

[提交钩子](../scripts/ci/pre-commit)先检查空白字符，再根据 Git 暂存区生成独立的临时副本。部分提交只验证选中的改动。任一检查失败、检查期间暂存内容变化，或生成步骤改写已跟踪文件，都会阻止提交。钩子退出时清理临时副本，保留工作区中的未暂存修改。

在当前工作区执行 `make local-check` 可以运行[同一组检查](../scripts/ci/local-check.sh)。要准确复现部分提交的检查，请运行 `scripts/ci/pre-commit`。仓库已移除 GitHub Actions 工作流，保留的 `ci-*` 目标都是本地命令。下载依赖可能需要联网。旧版服务端兼容测试需要完整的 Git 历史。

## 检查范围

- `make ci-preflight` 检查工具、格式、OpenSpec、代理钩子测试、注释、包清单和静态审计。依赖原生库的资源生成测试在 Rust 构建后执行。
- `make ci-frontend` 根据锁文件安装 pnpm 依赖，检查类型、测试和已提交的构建产物。`make ci-rust-quality` 检查格式、Clippy、工作区测试和迁移样本。
- macOS 构建并验证动态库，打包桌面程序和许可声明，对五个 Go 模块执行 vet 和竞态测试，并验证服务端、Agent 和客户端集成。八人实测在竞态检测器外运行。
- Linux amd64 构建并验证服务端包，检查支持的 Go 包，运行服务端及其他 Linux 竞态测试，以及服务端和 Agent 集成测试。
- 所有主机都会检查 Godot 工程、生成资源和回滚边界。在 Apple 芯片的 Mac 上，改动涉及 Godot 输入路径时，还会验证固定版本的编辑器、内嵌 Python、原生构建、无窗口冒烟测试和离线导出运行时。其他主机会明确报告未验证该运行时。

原生产物清单绑定临时提交和本机平台。报告问题时请记录失败命令和运行平台。一次成功的检查仅覆盖实际运行的平台。
