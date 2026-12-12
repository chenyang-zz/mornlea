//! 菜单层进程内 WKWebView 集成(darwin 专属)。
//!
//! 按 design D2 的裁决:用 `objc2-web-kit` 手写集成,把一个透明 WKWebView
//! 以 subview 形式挂在 winit NSWindow 的 contentView 之上,不引入 wry/tao、
//! 不建第二窗口栈。关键设计:
//!
//! - **透明**:`setDrawsBackground: NO` 让 wgpu 画面从 WebView 下层透出
//!   (该属性为半文档特性,由首日 spike 实证)。
//! - **资产离线供给**:`WKURLSchemeHandler` 从二进制内嵌字节供给
//!   `mornlea://` 资产——零磁盘写入、零网络、零 CDN。
//! - **下行**:Go 推送状态 JSON,Rust 浅校验后缓存,并经
//!   `evaluateJavaScript` 调 `window.mornlea.onState(<json>)`(JSON 即合法
//!   JS 表达式;Go 侧 encoding/json 恒转义 U+2028/U+2029,注入安全)。
//!   仅在状态文本变化时求值——同一份状态重复推送是幂等空操作。
//! - **上行**:`WKScriptMessageHandler` 收页面信封,经 `NSJSONSerialization`
//!   还原为 JSON 字节交 [`crate::bridge`] 校验入队。
//! - **相位路由(两态参与模型)**:下行状态的相位字段是参与模式的唯一驱动
//!   源(`crate::overlay`)。菜单相位(以及叠加可见调试面板的游戏相位)为
//!   `Menu` 态:视图可见并夺取 firstResponder,键盘/指针交给页面,winit 不
//!   再收到按键,游戏输入天然静默。无 chrome 的游戏相位为 `GameOverlay`
//!   态:视图**保持可见**(透明合成于 wgpu 画面之上,承载常显 HUD),
//!   `hitTest:` 返回 nil 让事件穿透,firstResponder 归还 winit 内容视图
//!   (键盘不双投、不丢)。视图被隐藏时(Spike 对照臂强制 Menu 态的游戏
//!   相位)不做任何求值,页面 DOM 状态在隐藏期间保持,重新显示无需重置。
//! - **页面就绪重推**:WebView 是异步加载的,加载完成前的求值会丢失;
//!   `didFinishNavigation` 后把缓存的最近状态重推给新文档,保证首屏有状态,
//!   并按当前参与模式重放 GameOverlay 态的页面透明。同一回调也是渲染进程
//!   崩溃(`webViewWebContentProcessDidTerminate`)后的自愈通道:崩溃即重载
//!   页面,重载完成走既有的就绪重推,菜单呈现自行恢复。
//!
//! 线程约束:全部方法必须在创建窗口的 OS 主线程调用(与 `ClientWindow`
//! 的 FFI 线程约束一致);WebKit 对象都要求主线程。

use std::sync::{Arc, Mutex};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, extern_conformance, msg_send,
};
use objc2_foundation::{
    NSJSONSerialization, NSJSONWritingOptions, NSPoint, NSRect, NSSize, NSString, NSURL,
    NSURLRequest,
};
use objc2_web_kit::{
    WKNavigation, WKNavigationDelegate, WKScriptMessage, WKScriptMessageHandler,
    WKUserContentController, WKWebView, WKWebViewConfiguration,
};

mod menu;
mod page;
mod scheme;
pub use menu::MenuWebview;
#[cfg(test)]
use page::evaluate_state_script;
pub(crate) use page::{StateError, state_wants_visible};
use page::{
    apply_transparent_background, draws_background, evaluate_state, state_wants_visible_parsed,
};
use scheme::{ENTRY_URL, SchemeHandler};

use crate::bridge::SharedUiEventQueue;
use crate::overlay::{OverlayMode, OverlayRuntime, OverlayWebView, apply_page_phase};

/// 跨回调对象与宿主共享的桥状态:上行事件队列、最近下行状态缓存与幂等
/// 求值基准。回调对象持有本结构的 `Arc`;全部字段只存可跨线程类型,导航
/// 完成回调所需的宿主 WebView 由 WKNavigationDelegate 的消息参数直接给出,
/// 不经字段中转(避免「delegate 持有 WebView → WebView 持有 delegate」的环)。
///
/// 事件队列用 [`SharedUiEventQueue`](crate::bridge::SharedUiEventQueue) 克隆自
/// 进程级单例:上行事件的排空出口在渲染器(`drain_ui_events`)上,而 WebView
/// 挂在窗口侧,两侧经同一单例交汇。类型整体 Send+Sync,但按线程模型只在
/// 主线程访问。
struct HostShared {
    queue: SharedUiEventQueue,
    /// 最近一次 `push_state` 收到的状态 JSON 原文(浅校验过)。
    last_state: Mutex<Option<String>>,
    /// 最近一次实际求值到**当前文档**的状态文本;幂等转发的判定基准。
    last_evaluated: Mutex<Option<String>>,
    /// 两态参与模式运行态:与子类 ivar 同源。导航完成回调据此重放
    /// GameOverlay 态的页面透明——页面重载会丢失注入的相位样式,重放必须
    /// 与相位切换读到同一份模式。
    overlay: Arc<OverlayRuntime>,
}

// 桥回调对象:同时实现 `WKScriptMessageHandler`(上行信封)与
// `WKNavigationDelegate`(页面就绪重推)。单对象双协议,避免两份共享状态。
define_class!(
    // 两个协议都要求主线程实现,类本身声明为 MainThreadOnly。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Arc<HostShared>]
    #[name = "MornleaBridgeDelegate"]
    struct BridgeDelegate;

    unsafe impl WKScriptMessageHandler for BridgeDelegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        unsafe fn user_content_controller_did_receive_script_message(
            &self,
            _user_content_controller: &WKUserContentController,
            message: &WKScriptMessage,
        ) {
            self.receive_script_message(message);
        }
    }

    unsafe impl WKNavigationDelegate for BridgeDelegate {
        #[unsafe(method(webView:didFinishNavigation:))]
        unsafe fn web_view_did_finish_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
        ) {
            self.did_finish_navigation(web_view);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        unsafe fn web_view_did_fail_provisional_navigation_with_error(
            &self,
            _web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &objc2_foundation::NSError,
        ) {
            // 内嵌资产供给失败属部署级故障(缺资产/注册错误),宁可显式
            // 打到 stderr 也不能让菜单无声消失。
            let detail = error.localizedDescription();
            eprintln!("mornlea webview: 页面加载失败: {detail}");
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        unsafe fn web_view_did_fail_navigation_with_error(
            &self,
            _web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &objc2_foundation::NSError,
        ) {
            let detail = error.localizedDescription();
            eprintln!("mornlea webview: 导航失败: {detail}");
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        unsafe fn web_view_web_content_process_did_terminate(&self, web_view: &WKWebView) {
            self.web_content_process_did_terminate(web_view);
        }
    }
);

extern_conformance!(
    unsafe impl NSObjectProtocol for BridgeDelegate {}
);

impl BridgeDelegate {
    fn new(shared: Arc<HostShared>, mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: 仅在主线程创建(mtm 证明);ivars 随 MainThreadOnly 的回调
        // 对象只在主线程访问,不承担任何跨线程语义。
        let this = mtm.alloc().set_ivars(shared);
        // SAFETY: 调用 NSObject 的指定初始化器;ivars 已在 alloc 后、init 前写入。
        unsafe { msg_send![super(this), init] }
    }

    /// 上行信封入口:页面 postMessage 的对象被 WebKit 装箱为
    /// NSDictionary/NSArray 等容器,这里统一经 `NSJSONSerialization` 还原为
    /// JSON 字节再交桥队列浅校验入队。序列化失败(非容器)的载荷被静默
    /// 丢弃——协议的显式拒绝语义由 [`UiEventQueue::enqueue_envelope`] 的
    /// 校验结果与 Go 消费侧承担,回调路径没有可上报的错误通道。
    fn receive_script_message(&self, message: &WKScriptMessage) {
        // SAFETY: body 消息只读,WebKit 保证回调期间对象有效。
        let body = unsafe { message.body() };
        // SAFETY: body 是任意 JS 装箱值;非容器时返回 Err,不触碰队列。
        let data = match unsafe {
            NSJSONSerialization::dataWithJSONObject_options_error(
                &body,
                NSJSONWritingOptions::empty(),
            )
        } {
            Ok(data) => data,
            Err(_) => return,
        };
        let bytes = data.to_vec();
        // spike 自驱动档把上行事件数作为 GameOverlay 穿透断言的输入;关闭时
        // 零解析。信封是否被接受由 enqueue 的返回值决定,这里只统计到达数。
        crate::spike_auto::note_uplink_envelope(&bytes);
        let shared = self.ivars();
        // 容量护栏兜底:页面事件洪泛时整信封拒绝,不阻塞主线程。
        let _ = shared.queue.enqueue_envelope(&bytes);
    }

    /// 页面导航完成:新文档没有任何状态,把缓存的最近状态重推一次。
    /// 重推同时刷新幂等基准(`last_evaluated`),保证缓存真正落到新文档。
    /// GameOverlay 态下还要重放页面透明注入(新文档不携带任何样式),否则
    /// 菜单页的不透明背景会盖住 wgpu 画面。宿主 WebView 由 delegate 消息
    /// 参数给出,不经共享状态中转。
    fn did_finish_navigation(&self, webview: &WKWebView) {
        let shared = self.ivars();
        if shared.overlay.mode() == OverlayMode::GameOverlay {
            // SAFETY: 主线程回调;webview 由 WebKit 保证在回调期间存活。
            unsafe { apply_page_phase(webview, true) };
        }
        let state = shared.last_state.lock().expect("桥状态缓存锁中毒").clone();
        let Some(state) = state else { return };
        evaluate_state(webview, &state);
        *shared.last_evaluated.lock().expect("桥幂等基准锁中毒") = Some(state);
    }

    /// 渲染进程(WebContent)崩溃兜底:进程终止时页面失去全部脚本状态,菜单
    /// 会无声消失。这里立即重载页面;重载完成后的 [`Self::did_finish_navigation`]
    /// 把缓存的最近状态重推给新文档,Go 侧无需感知崩溃——下次状态变化前菜单
    /// 就已按崩溃前内容恢复。
    fn web_content_process_did_terminate(&self, webview: &WKWebView) {
        eprintln!("mornlea webview: WebContent 进程终止,重载菜单页面自愈");
        // SAFETY: 主线程回调;返回的导航对象无需保留(完成回调经
        // didFinishNavigation 送达同一 delegate)。
        let _ = unsafe { webview.reload() };
    }
}

#[cfg(test)]
#[path = "webview/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "webview/game_input_tests.rs"]
mod game_input_tests;
