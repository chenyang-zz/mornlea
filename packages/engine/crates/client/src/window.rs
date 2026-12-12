//! winit 窗口封装:事件循环泵、事件到 [`InputState`] 的桥接与低频窗口操作。
//!
//! 控制权模型:Go 主线程每帧调用 [`ClientWindow::poll`],内部以零超时
//! `pump_app_events` 处理完积压事件后立即返回并编码快照;winit 从不拥有
//! 主循环。窗口相关逻辑依赖真实窗口系统,单元测试只覆盖纯尺寸与位置计算；
//! 事件桥接的可无头验证逻辑位于 [`crate::input`]。

use std::sync::Arc;
use std::time::Duration;

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, Ime, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::platform::pump_events::EventLoopExtPumpEvents;
use winit::window::{CursorGrabMode, Window, WindowId, WindowLevel};

use crate::input::InputState;
use crate::webview::MenuWebview;

/// 窗口创建失败的稳定原因,FFI 层统一转为错误状态码。
#[derive(Debug)]
pub enum CreateError {
    /// 事件循环创建失败(通常是非主线程或重复创建)。
    EventLoop,
    /// 泵完首轮事件后窗口仍未建立。
    Window,
}

/// WebView 挂载门:本次下行状态推送是否允许创建(或首次挂载)WebView。
///
/// 只有「已确认需要菜单参与」的状态才允许挂载;纯游戏相位推送不挂载——
/// 这是 benchmark/capture/`-connect` 零 WebView 参与的落点,三者的进程只
/// 收到游戏相位推送,WebView 因此全程不初始化。已挂载或已判失败的进程
/// 也不再重试(挂载失败不可自愈,重复尝试只会反复拉起 WebContent)。
fn should_mount(attached: bool, attach_failed: bool, wants_visible: bool) -> bool {
    !attached && !attach_failed && wants_visible
}

/// ApplicationHandler 实现:把 winit 事件写入输入状态机。
struct App {
    window: Option<Arc<Window>>,
    input: InputState,
    title: String,
    width: u32,
    height: u32,
    /// IME 组合是否激活;激活期间按键的 `text` 不直接入队,以 `Ime::Commit`
    /// 为准,避免组合过程中的重复字符。
    ime_active: bool,
}

impl App {
    fn new(width: u32, height: u32, title: String) -> Self {
        // spike 自驱动档只在开启时记录输入计数;生产与手工 spike 档零写入。
        let taps = crate::input::InputTaps {
            recording: crate::spike_auto::enabled(),
            ..crate::input::InputTaps::default()
        };
        Self {
            window: None,
            input: InputState::with_taps(taps),
            title,
            width,
            height,
            ime_active: false,
        }
    }

    /// 从窗口读取当前物理/逻辑尺寸并写入状态机。
    fn refresh_sizes(&mut self) {
        if let Some(window) = &self.window {
            let physical = window.inner_size();
            let logical: LogicalSize<u32> = physical.to_logical(window.scale_factor());
            self.input.set_sizes(
                physical.width,
                physical.height,
                logical.width,
                logical.height,
            );
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(LogicalSize::new(self.width, self.height))
            // 真实工作区可能小于最小产品预设。最小值只锁定 16:9 的一个比例
            // 单元，避免 winit 的 640×360 下限反过来阻止 AppKit 安全缩窗。
            .with_min_inner_size(LogicalSize::new(16.0, 9.0));
        match event_loop.create_window(attributes) {
            Ok(window) => {
                // 聊天需要 IME 提交的 Unicode 文本(GLFW char 回调的等价物)。
                window.set_ime_allowed(true);
                // 创建与运行期调整共用 AppKit outer-frame 路径：真实
                // visibleFrame、当前 style/chrome 与窗口位置一次处理。
                apply_content_size_to_work_area(&window, LogicalSize::new(self.width, self.height));
                // Arc 包装:渲染器 surface 需要共享窗口所有权(wgpu
                // create_surface 的 'static 约束)。
                self.window = Some(Arc::new(window));
                self.refresh_sizes();
            }
            Err(_) => {
                // 创建失败留给 create() 以 window 缺失判定,不在回调里 panic。
            }
        }
    }

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        // 菜单层输入已迁 WebView:菜单相位下 WebView 是 firstResponder,键盘
        // 与指针在本窗口路径天然静默,经桥上行;游戏相位 WebView 隐藏并把
        // firstResponder 归还 winit 视图,本路径恢复独占采集。
        match event {
            WindowEvent::CloseRequested => self.input.request_close(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.refresh_sizes();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.input.key_event(code, event.state.is_pressed());
                }
                // 非 IME 路径的字符输入:与 GLFW char 回调域一致,过滤控制字符。
                if !self.ime_active
                    && event.state.is_pressed()
                    && let Some(text) = event.text.as_ref()
                {
                    for ch in text.chars().filter(|ch| !ch.is_control()) {
                        self.input.push_text(ch);
                    }
                }
            }
            WindowEvent::Ime(ime) => match ime {
                Ime::Enabled => self.ime_active = true,
                Ime::Disabled => self.ime_active = false,
                Ime::Commit(text) => {
                    for ch in text.chars().filter(|ch| !ch.is_control()) {
                        self.input.push_text(ch);
                    }
                }
                Ime::Preedit(..) => {}
            },
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(window) = &self.window {
                    let logical = position.to_logical::<f64>(window.scale_factor());
                    self.input.cursor_moved(logical.x, logical.y);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                match button {
                    MouseButton::Left => self.input.mouse_button(true, pressed),
                    MouseButton::Right => self.input.mouse_button(false, pressed),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            self.input.mouse_delta(dx, dy);
        }
    }
}

/// 一个活动窗口:事件循环与状态机的组合,所有方法都必须在创建线程调用
/// (FFI 层以 thread-local 存储保证)。
pub struct ClientWindow {
    event_loop: EventLoop<()>,
    app: App,
    /// 菜单层 WebView;首个菜单状态推送时惰性挂载(基准/capture 等从不
    /// 推送的进程保持 None,零参与)。
    webview: Option<MenuWebview>,
    /// 挂载失败哨兵:非主线程或视图句柄缺失等失败不可自愈,置位后不再
    /// 重试——上层按「无 WebView」降级,菜单呈现在此类环境缺席。
    webview_attach_failed: bool,
}

impl ClientWindow {
    /// 创建窗口:建立事件循环并泵一轮事件以触发 `resumed` 中的窗口创建。
    pub fn create(width: u32, height: u32, title: String) -> Result<Self, CreateError> {
        let mut event_loop = EventLoop::new().map_err(|_| CreateError::EventLoop)?;
        let mut app = App::new(width, height, title);
        event_loop.pump_app_events(Some(Duration::ZERO), &mut app);
        if app.window.is_none() {
            return Err(CreateError::Window);
        }
        Ok(Self {
            event_loop,
            app,
            webview: None,
            webview_attach_failed: false,
        })
    }

    /// 交互窗口下行状态：首次推送挂载前端，包含直接进入游戏的远程连接。
    /// 无头 renderer 没有 `ClientWindow`，不会经过本入口。焦点换手清理
    /// 原生键鼠残留；挂载失败保持既有失败标志，不绘制 GPU 面板回退。
    pub fn push_ui_state(&mut self, json: &[u8]) -> bool {
        let wants_visible = match crate::webview::state_wants_visible(json) {
            Ok(wants_visible) => wants_visible,
            Err(_) => return false,
        };
        // spike 自驱动档把下行相位作为断言信号(世界装配/暂停开合都以
        // 「是否要求 WebView 全参与」呈现),在任何早退路径之前记录。
        crate::spike_auto::note_phase(wants_visible);
        if should_mount(self.webview.is_some(), self.webview_attach_failed, true) {
            let (ns_window, ns_view) = match (self.ns_window(), self.ns_view()) {
                (Some(ns_window), Some(ns_view)) => (ns_window, ns_view),
                // 句柄未注册(窗口已销毁或非本线程表)视为无窗口降级:推送
                // 被接受但不挂载,不向 FFI 层报参数错误。
                _ => {
                    self.webview_attach_failed = true;
                    return true;
                }
            };
            // SAFETY: 两个指针来自活动窗口句柄,本方法与窗口创建同线程
            // (FFI thread-local 约束),attach 内部再验主线程。
            match unsafe {
                MenuWebview::attach(
                    ns_window as *mut objc2::runtime::AnyObject,
                    ns_view as *mut objc2::runtime::AnyObject,
                )
            } {
                Some(webview) => self.webview = Some(webview),
                None => self.webview_attach_failed = true,
            }
        }
        let focus_handoff = match &mut self.webview {
            Some(webview) => match webview.push_state(json) {
                Ok(handoff) => handoff,
                Err(_) => return false,
            },
            // 挂载失败后的降级路径:推送被接受但不产生任何呈现。
            None => false,
        };
        // 焦点换手时清空 winit 侧键鼠状态:菜单族相位下 WebView 是
        // firstResponder,期间发生的 keyUp/mouseUp 事件不会到达 winit 视图,
        // 残留按下态会在交还焦点后被快照持续误报(幽灵 Esc 边沿、粘滞 WASD、
        // 两次按键才生效等)。清空后物理仍按住的键需重按,与窗口失焦语义一致。
        if focus_handoff {
            self.app.input.clear_button_state();
        }
        true
    }

    /// 每帧一次:泵完积压事件并把输入快照编码进 `out`
    /// (长度必须为 [`crate::input::SNAPSHOT_BYTES`],由 FFI 层校验)。
    pub fn poll(&mut self, out: &mut [u8]) {
        self.event_loop
            .pump_app_events(Some(Duration::ZERO), &mut self.app);
        self.app.input.encode_snapshot(out);
        // spike 自驱动档在事件泵之后运行:本帧投递的合成事件要等下一次
        // pump 才被 AppKit 分发,驱动器按帧间等待推进,不与输入采集竞争。
        if crate::spike_auto::enabled() {
            let taps = self.app.input.taps;
            let (content_width, content_height) = self.app.input.content_size();
            let (content_width, content_height) =
                (f64::from(content_width), f64::from(content_height));
            let context = crate::spike_auto::FrameContext {
                webview: self.webview.as_ref(),
                window_number: self.window_number().unwrap_or(0),
                content_width,
                content_height,
                taps,
            };
            crate::spike_auto::on_frame(&context);
        }
    }

    /// 切换光标捕获:捕获时隐藏并锁定光标(失败降级 Confined),
    /// 释放时恢复;状态机同步切换虚拟/绝对坐标来源。
    pub fn set_cursor_captured(&mut self, captured: bool) {
        if captured == self.app.input.captured() {
            return;
        }
        if let Some(window) = &self.app.window {
            if captured {
                window.set_cursor_visible(false);
                if window.set_cursor_grab(CursorGrabMode::Locked).is_err() {
                    // macOS 正常支持 Locked;降级 Confined 仍保证不逃出窗口。
                    let _ = window.set_cursor_grab(CursorGrabMode::Confined);
                }
            } else {
                let _ = window.set_cursor_grab(CursorGrabMode::None);
                window.set_cursor_visible(true);
            }
        }
        self.app.input.set_captured(captured);
    }

    /// 请求修改 content 尺寸(逻辑点);实际生效经 Resized 事件回写快照。
    pub fn set_content_size(&mut self, width: u32, height: u32) {
        if let Some(window) = &self.app.window {
            // 设置页传入逻辑 point。AppKit 成功时直接调整 outer frame 并重定位；
            // `request_inner_size` 仅用于无法取得 Cocoa 句柄时的有界 fallback。
            // Retina 物理上限仍由 Go `fitFramebuffer` 独立负责。
            apply_content_size_to_work_area(window, LogicalSize::new(width, height));
        }
        self.app.refresh_sizes();
    }

    /// 设置窗口置顶(Go `SetFloating` 语义)。
    pub fn set_floating(&mut self, floating: bool) {
        if let Some(window) = &self.app.window {
            let level = if floating {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            };
            window.set_window_level(level);
        }
    }

    /// 请求聚焦窗口。
    pub fn focus(&mut self) {
        if let Some(window) = &self.app.window {
            window.focus_window();
        }
    }

    /// 撤销关闭请求。
    pub fn cancel_close(&mut self) {
        self.app.input.cancel_close();
    }

    /// 返回窗口的共享引用,供 windowed 渲染器创建 wgpu surface。
    pub fn shared_window(&self) -> Option<Arc<Window>> {
        self.app.window.clone()
    }

    /// 返回本窗口的 NSView(winit 渲染视图)指针,供 WebView 挂载与游戏
    /// 相位归还 firstResponder。
    pub fn ns_view(&self) -> Option<usize> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let window = self.app.window.as_ref()?;
        let handle = window.window_handle().ok()?.as_raw();
        let RawWindowHandle::AppKit(appkit) = handle else {
            return None;
        };
        let ns_view = appkit.ns_view.as_ptr().cast::<objc2::runtime::AnyObject>();
        if ns_view.is_null() {
            return None;
        }
        Some(ns_view as usize)
    }

    /// 返回 NSWindow 指针供 gfx 创建 Metal surface。
    ///
    /// winit 的 raw-window-handle 只暴露 NSView;此处经 objc `[view window]`
    /// 取回 NSWindow,与旧 GLFW `GetCocoaWindow` 语义一致,gfx 零改动。
    pub fn ns_window(&self) -> Option<usize> {
        let ns_view = self.ns_view()? as *mut objc2::runtime::AnyObject;
        // SAFETY: ns_view 来自活动窗口的有效句柄,`window` 消息在主线程发送。
        let ns_window: *mut objc2::runtime::AnyObject =
            unsafe { objc2::msg_send![ns_view, window] };
        if ns_window.is_null() {
            return None;
        }
        Some(ns_window as usize)
    }

    /// 返回本窗口的 `NSWindow windowNumber`(即窗口服务器侧的 CGWindowID),
    /// 供窗口合成捕获定位窗口。
    ///
    /// `windowNumber` 为 0 表示窗口未在任何 screen 上注册,窗口服务器无法
    /// 按号寻址,与句柄缺失一样返回 `None`,由上层按「捕获不可用」降级。
    pub fn window_number(&self) -> Option<i64> {
        let ns_window = self.ns_window()? as *mut objc2::runtime::AnyObject;
        // SAFETY: ns_window 来自活动窗口的有效句柄,`windowNumber` 消息与
        // 窗口创建同线程(FFI thread-local 约束)发出;NSInteger 按 isize
        // 接收,与 64 位 AppKit ABI 对齐。
        let number: isize = unsafe { objc2::msg_send![ns_window, windowNumber] };
        if number == 0 {
            return None;
        }
        Some(number as i64)
    }
}

mod geometry;
use geometry::*;

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
