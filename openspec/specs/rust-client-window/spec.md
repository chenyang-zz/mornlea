# rust-client-window Specification

## Purpose

The Rust `client` cdylib owns windowing and input capture through winit. Go keeps the `Window` API and caches one input snapshot per frame from a single FFI call. This removes GLFW.

## Requirements

### Requirement: 窗口与输入采集由 Rust client 库独占生产

On macOS `client` MUST own window creation and destruction, event processing, keyboard and mouse state, cursor position, resize and close events, and the text input queue. Production Go MUST NOT depend on GLFW or any other window library. Its `go.mod` MUST NOT contain `go-gl/glfw`.

#### Scenario: 客户端经 Rust 窗口完成输入驱动

- GIVEN darwin 客户端以 Rust client 库创建的窗口运行
- WHEN 主循环每帧调用 Poll
- THEN 移动/快捷栏/调试面板按键、鼠标按键、光标位置、framebuffer 与 content
  尺寸、关闭请求全部来自该次快照,行为与迁移前 GLFW 实现等价

#### Scenario: 生产代码不再引用 GLFW

- GIVEN 迁移完成后的仓库
- WHEN 检查 Go module 依赖与生产源码
- THEN 不存在对 `go-gl/glfw` 的 import 或 module 依赖

### Requirement: 每帧输入采集为单次 FFI 快照

`Window.Poll` MUST 恰好触发一次 client 库 FFI 调用,取回固定布局的输入快照;
同一帧内的 KeyDown/PrimaryButtonDown/SecondaryButtonDown/CursorPos/
FramebufferSize/ContentSize/ShouldClose 读取 MUST 来自该快照缓存,MUST NOT
产生额外窗口 FFI 调用。

#### Scenario: 同帧输入读取自洽且零额外调用

- GIVEN 一次 Poll 之后、下一次 Poll 之前
- WHEN 多次读取任意组合的按键/鼠标/光标/尺寸状态
- THEN 所有读取返回同一快照的值,窗口 FFI 调用计数保持为该帧 1 次

### Requirement: 有界文本输入语义保持

文本输入 MUST 保持既有有界语义:每帧随快照排空自上次 Poll 以来的 Unicode
字符,队列上限 1024 字符,溢出时 MUST 置 overflow 标志且丢弃超出部分;
DrainTextInput 的追加返回与清空语义 MUST 与迁移前一致。IME 组合提交的文本
MUST 进入同一队列。

#### Scenario: 队列溢出置标志且不越界

- GIVEN 两次 Poll 之间产生超过 1024 个字符输入
- WHEN 调用 DrainTextInput
- THEN 返回前 1024 个字符与 overflow=true,后续帧队列从空开始

#### Scenario: IME 提交文本进入聊天队列

- GIVEN 用户通过输入法提交一段 Unicode 文本
- WHEN 下一次 Poll 后调用 DrainTextInput
- THEN 提交的字符按顺序出现在返回中

### Requirement: 光标捕获保持连续视角语义

SetCursorCaptured(true) 之后 MUST 隐藏并锁定光标,视角输入 MUST 使用连续的
相对位移(不受屏幕边界钳制);SetCursorCaptured(false) 之后 MUST 恢复可见
光标与绝对位置读取。捕获状态切换 MUST 幂等。

#### Scenario: 捕获期间视角连续

- GIVEN 光标已捕获
- WHEN 鼠标持续向同一方向移动越过屏幕边界距离
- THEN CursorPos 报告的位置持续单调变化,不发生跳变或钳制

### Requirement: client ABI 输入校验拒绝

The `client` entry points MUST return an error on an ABI mismatch, null pointer, incorrect buffer length or invalid window handle. They MUST leave caller buffers intact. Go MUST report the failure with stable Chinese wording and MUST NOT continue with a partial snapshot.

#### Scenario: 非法调用被拒绝且缓冲不变

- GIVEN 构造的非法 client 请求(如快照缓冲长度不符或已销毁的窗口句柄)
- WHEN 调用 client 库入口
- THEN 返回错误状态,调用方缓冲保持调用前内容,Go 报告稳定中文错误

### Requirement: 固定窗口预设决定初始与设置后尺寸

Darwin 图形客户端 SHALL 只接受 `640x360`、`960x540`、`1280x720` 三个逻辑内容尺寸预设，缺省为 `1280x720`。交互启动 SHALL 以已保存预设创建窗口；设置保存成功后 SHALL 立即请求新预设。创建与运行期调整 MUST 读取当前 NSWindow 所在 NSScreen 的 `visibleFrame`（逻辑 point），按当前窗口 style/chrome 从 outer frame 预算中扣除非内容区域后保持 16:9、只缩不放大；调整后的 outer frame MUST 重定位到 `visibleFrame` 内。物理帧缓冲仍 MUST 独立受 `2560x1440` 上限约束，不得把 Retina 物理像素与 AppKit 逻辑 point 混算。

#### Scenario: 已保存预设用于创建窗口

- **GIVEN** 配置的 `windowSize` 为 `960x540`
- **WHEN** 图形客户端创建交互窗口
- **THEN** 初始逻辑内容尺寸请求 MUST 为 `960x540`
- **AND** 物理帧缓冲超过上限或显示器工作区不足时 MUST 等比缩小而不放大

#### Scenario: 保存后运行期调整仍受上限约束

- **GIVEN** 当前窗口与保存后的新预设不同
- **WHEN** 设置保存成功并请求调整窗口内容尺寸
- **THEN** 窗口 MUST 请求新预设并刷新尺寸快照
- **AND** 最终尺寸 MUST 保持 16:9、位于显示器工作区内且物理帧缓冲不超过 `2560x1440`

#### Scenario: 标题栏和窗口位置计入工作区约束

- **GIVEN** 当前 NSScreen 的 `visibleFrame` 恰与请求 content 同为 16:9，但 NSWindow 具有标题栏，且窗口位于工作区右下边缘
- **WHEN** 创建窗口或运行期应用该预设
- **THEN** content MUST 为 outer-frame chrome 留出空间并等比缩小
- **AND** outer frame MUST 平移回真实 `visibleFrame`，包括该 frame 使用非零或负 origin 的多显示器布局

#### Scenario: 自动化路径不创建前台窗口

- **GIVEN** benchmark 或 capture 模式运行
- **WHEN** 配置或场景包含窗口预设
- **THEN** 自动化 MUST 继续使用既有离屏尺寸规则
- **AND** MUST NOT 创建、聚焦或调整前台窗口
