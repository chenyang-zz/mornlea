use super::*;

/// 一个挂载在 winit 窗口上的菜单 WebView。生命周期由持有它的渲染器管理:
/// drop 时解除脚本 handler 注册并把自身移出视图树,不触碰窗口指针。
pub struct MenuWebview {
    /// 子类实例(`MornleaOverlayWebView`,见 [`crate::overlay`]):两态参与
    /// 模型要求 `hitTest:` 可被 GameOverlay 态改写,裸 WKWebView 分支已退役。
    /// 存储为父类句柄,既有生命周期逻辑(挂载、显隐、求值)不需要分支。
    webview: Retained<WKWebView>,
    /// 建立脚本 handler 注册的控制器;teardown 时据此解除注册。
    content_controller: Retained<WKUserContentController>,
    /// 共享桥状态(与回调对象同源);其中的 `overlay` 字段就是两态参与模式
    /// 运行态,与子类 ivar 同源(见 [`crate::overlay`]),不再单独持有一份,
    /// 相位切换与导航回调只读同一份 `Arc`。
    shared: Arc<HostShared>,
    /// spike 遗留强制档位(`MORNLEA_SPIKE_OVERLAY`,spike 验收后移除):
    /// `Some(mode)` 时参与模式被钉死,不再跟随下行相位;`None`(生产)时
    /// 模式完全由相位推导。只改「模式来源」,不新增动作语义。
    spike_forced: Option<OverlayMode>,
    /// winit 内容视图指针(游戏相位归还 firstResponder 的目标)。
    /// 与窗口同生命周期;只在窗口存续的正常运行路径上解引用。
    game_view: *mut AnyObject,
    /// 菜单参与意图:下行相位是否要求 WebView 全参与。GameOverlay 态下视图
    /// 仍可见,本字段只表示「以菜单形态参与」,真实显隐由动作表的
    /// `hide_view` 决定,两者只在强制 Menu 档的游戏相位出现分歧。
    ///
    /// 首次挂载必须应用状态；远程连接可直接从游戏相位开始。
    menu_participating: bool,
    /// 首份状态尚未应用时，不能以布尔同值去重跳过原生显隐和焦点。
    transition_applied: bool,
}

// 线程模型:全部方法都在创建窗口的 OS 主线程调用(FFI 层 thread-local
// 表约束),`game_view` 指向的 winit 视图与窗口同生命周期,解引用点(相位
// 切换)都在窗口存续期间;持有方 `ClientWindow` 存于 thread-local 表,
// 本类型天然不跨线程。

impl MenuWebview {
    /// 创建 WebView 并挂载到 `ns_window` 的 contentView 之上。
    ///
    /// `game_view` 是 winit 渲染视图(游戏相位归还 firstResponder 的目标)。
    ///
    /// 非主线程或挂载失败返回 None,上层按「无 WebView」降级运行,零参与
    /// 语义不破。
    ///
    /// # Safety
    ///
    /// `ns_window`/`game_view` 必须是当前主线程上存续的有效 NSWindow/NSView
    /// 指针,由调用方从活动窗口句柄取得;指针在窗口销毁后不得再传入。
    pub unsafe fn attach(ns_window: *mut AnyObject, game_view: *mut AnyObject) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        if ns_window.is_null() || game_view.is_null() {
            return None;
        }
        // 参与模式运行态在共享桥状态建立前构造:回调对象与子类 ivar 持有
        // 同一份 `Arc`,相位切换与页面重放因此读到同一份模式。
        let overlay_runtime = OverlayRuntime::new();
        // spike 遗留强制档位只在挂载时读取一次;生产路径(未设环境变量)为
        // None,参与模式由下行相位逐次推导。
        let spike_forced = crate::overlay_spike::forced_mode_from_env();
        let shared = Arc::new(HostShared {
            queue: crate::bridge::shared_queue().clone(),
            last_state: Mutex::new(None),
            last_evaluated: Mutex::new(None),
            overlay: overlay_runtime.clone(),
        });
        // mtm 同时约束本函数只在主线程调用;类与回调对象均为主线程构造。
        let delegate = BridgeDelegate::new(shared.clone(), mtm);
        let scheme_handler = SchemeHandler::new(mtm);

        // SAFETY: WKWebViewConfiguration::new 要求主线程,mtm 已证明。
        let config = unsafe { WKWebViewConfiguration::new(mtm) };
        // 资产 scheme:页面内全部请求都从内嵌字节供给。
        unsafe {
            config.setURLSchemeHandler_forURLScheme(
                Some(ProtocolObject::from_ref(&*scheme_handler)),
                &NSString::from_str("mornlea"),
            );
        }
        // SAFETY: getter 只读且要求主线程。
        let controller = unsafe { config.userContentController() };
        unsafe {
            controller.addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*delegate),
                &NSString::from_str("mornlea"),
            );
        }

        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
        // 子类是唯一构造路径:两态参与模型要求 `hitTest:` 在 GameOverlay 态
        // 返回 nil,裸 WKWebView 无法承担;`Menu` 态的命中行为与父类实现
        // 逐项一致(穿透标志关闭即走 super),子类化因此对菜单相位零副作用。
        // SAFETY: 主线程(mtm 证明);frame/config 均为本函数栈上或本线程
        // 存续的有效值。
        let webview = unsafe { OverlayWebView::new(frame, &config, overlay_runtime.clone(), mtm) }
            // 上转到父类句柄:后续既有生命周期逻辑(挂载、显隐、求值)对
            // 子类实例同样成立,不需要分支。
            .into_super();
        // 透明背景:setDrawsBackground 为半文档属性(首日 spike 实证)。
        // macOS 26 起 WKWebView 公开 drawsBackground 属性;更早系统上经
        // KVC `setValue:forKey:` 写同名的半文档属性。两条路都先经
        // respondsToSelector/验证器守卫,不支持的系统上保持不透明——
        // 功能降级为菜单自绘背景,绝不崩溃。
        unsafe { apply_transparent_background(&webview) };
        // 回读生效值并留痕:透明失败时菜单背景退化为页面自绘,这里给出
        // 一眼可判的部署证据(每次进程至多一行)。
        let effective = unsafe { draws_background(&webview) };
        eprintln!("mornlea webview: 挂载完成 drawsBackground={effective:?}");

        // 挂到 winit contentView 之上,frame 跟随窗口(autoresizing 双轴)。
        let content_view: *mut AnyObject = unsafe { msg_send![ns_window, contentView] };
        if content_view.is_null() {
            return None;
        }
        // SAFETY: contentView 判空后取 bounds;NSRect 按值返回不借用 ObjC 内存。
        let bounds: NSRect = unsafe { msg_send![content_view, bounds] };
        let _: () = unsafe { msg_send![&webview, setFrame: bounds] };
        // NSViewWidthSizable(2) | NSViewHeightSizable(16):窗口 resize 时
        // WebView 跟随,无需手工同步。
        let _: () = unsafe { msg_send![&webview, setAutoresizingMask: 18usize] };
        let _: () = unsafe { msg_send![content_view, addSubview: &*webview] };

        // 初始隐藏:游戏相位/离屏构造不参与,首个菜单状态推送时才显示。
        let _: () = unsafe { msg_send![&webview, setHidden: true] };

        unsafe {
            webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }

        // 加载页面;资产由 scheme handler 供给。
        let entry = NSURL::URLWithString(&NSString::from_str(ENTRY_URL))?;
        let request = NSURLRequest::requestWithURL(&entry);
        unsafe { webview.loadRequest(&request) };

        // spike 挂载留痕放在这里:视图已入树、页面已开始加载,与 Drop 侧的
        // 卸载留痕严格成对;生产路径(未设环境变量)静默。
        crate::overlay_spike::log_mount(spike_forced);
        Some(Self {
            webview,
            content_controller: controller,
            shared,
            spike_forced,
            game_view,
            menu_participating: false,
            transition_applied: false,
        })
    }

    /// 下行状态推送:浅校验 → 相位推导参与模式 → 缓存 → 相位路由 → 幂等求值。
    ///
    /// 浅校验只做「可解析 + phase 字段存在」(相位决定参与模式,必须认识);
    /// schema 深校验(枚举、上界、未知字段)由 Go 组装侧与前端解析侧承担。
    /// 参与模式由相位推导(`crate::overlay::mode_for_phase`),spike 遗留
    /// 强制档位存在时被钉死。求值只在视图实际可见时发起:GameOverlay 态视图
    /// 常驻可见,游戏相位的 HUD 状态因此持续下行;视图真被隐藏时只更新缓存
    /// (零参与:无求值、无消息)。
    ///
    /// 返回值在 `Ok` 里携带「本次推送是否发生参与模式翻转」:翻转即
    /// firstResponder 在 WebView 与 winit 视图之间换手,调用方
    /// ([`crate::window::ClientWindow::push_ui_state`])据此清空 winit 侧
    /// 键鼠状态——失焦侧收不到后续抬起事件,残留按下态会被快照误报。
    pub fn push_state(&mut self, json: &[u8]) -> Result<bool, StateError> {
        let text = std::str::from_utf8(json).map_err(|_| StateError::Malformed)?;
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|_| StateError::Malformed)?;
        let phase = value
            .get("phase")
            .and_then(|phase| phase.as_str())
            .ok_or(StateError::Malformed)?;
        let wants_visible = state_wants_visible_parsed(phase, &value);
        let mode = self.spike_forced.unwrap_or_else(|| {
            crate::overlay::mode_for_phase(
                phase != "game"
                    || value.pointer("/debug/visible").and_then(|v| v.as_bool()) == Some(true),
            )
        });
        let transition = crate::overlay::plan_transition(mode, wants_visible);
        *self.shared.last_state.lock().expect("桥状态缓存锁中毒") = Some(text.to_owned());
        let mut handoff = false;
        if !self.transition_applied
            || wants_visible != self.menu_participating
            || mode != self.shared.overlay.mode()
        {
            self.transition_applied = true;
            self.menu_participating = wants_visible;
            self.apply_transition(mode, transition);
            handoff = true;
        }
        if !transition.hide_view {
            self.evaluate_if_changed();
        }
        Ok(handoff)
    }

    /// 幂等求值:仅当缓存状态与本文档已求值文本不同时才发起。
    fn evaluate_if_changed(&mut self) {
        let state = self
            .shared
            .last_state
            .lock()
            .expect("桥状态缓存锁中毒")
            .clone();
        let Some(state) = state else { return };
        if self
            .shared
            .last_evaluated
            .lock()
            .expect("桥幂等基准锁中毒")
            .as_deref()
            == Some(state.as_str())
        {
            return;
        }
        evaluate_state(&self.webview, &state);
        *self.shared.last_evaluated.lock().expect("桥幂等基准锁中毒") = Some(state);
    }

    /// 向页面求值一段脚本,结果经 `spike_auto` 的完成回调写回收件箱。
    ///
    /// 只被 spike 自驱动档调用(自动进入游戏的按钮查找与 `.click()`);
    /// 生产路径的下行状态推送仍走 [`evaluate_state`],不携带完成回调。
    ///
    /// # Safety
    ///
    /// 主线程方法(`MenuWebview` 的既有线程约束);完成回调由 WebKit 在主
    /// 线程投递,`RcBlock` 在调用返回后仍被 WebKit 持有,闭包只触碰进程级
    /// 单例,不借用本对象。
    pub(crate) fn spike_evaluate(&self, script: &str) {
        let js = NSString::from_str(script);
        let handler = crate::spike_auto::js_completion_block();
        // SAFETY: 主线程;handler 由 RcBlock 保活到调用结束,WebKit 侧按
        // Block 语义自行复制持有。
        unsafe {
            self.webview
                .evaluateJavaScript_completionHandler(&js, Some(&*handler))
        };
    }

    /// 应用一次参与模式切换:动作表落到 AppKit(视图显隐、`hitTest:` 穿透、
    /// firstResponder 归属)并把页面切到对应相位呈现。
    ///
    /// 动作表由 [`crate::overlay::plan_transition`] 推导,是参与语义的唯一
    /// 真相:`Menu` 态复现既有行为——隐藏即归还焦点、显示即夺取焦点;
    /// `GameOverlay` 态在游戏相位改为「保持可见 + `hitTest:` 穿透」,焦点仍
    /// 归还 winit,合成与响应链参与就此解耦。GameOverlay 态同时注入页面
    /// 相位透明(菜单页的不透明背景会盖住 wgpu 画面),菜单相位撤除注入。
    /// 调用点只在相位翻转处,重复推送不重放 AppKit 动作。
    fn apply_transition(
        &mut self,
        mode: OverlayMode,
        transition: crate::overlay::OverlayTransition,
    ) {
        self.shared.overlay.set_mode(mode);
        self.shared.overlay.apply(transition);
        crate::overlay_spike::log_phase_transition(mode, self.menu_participating);
        // SAFETY: 主线程(与全部 FFI 窗口出口一致的线程约束);webview 存续。
        unsafe { apply_page_phase(&self.webview, mode == OverlayMode::GameOverlay) };
        let _: () = unsafe { msg_send![&self.webview, setHidden: transition.hide_view] };
        // NSView.window:从自身视图取回宿主窗口,避免跨调用持有窗口指针。
        let window: *mut AnyObject = unsafe { msg_send![&self.webview, window] };
        if transition.focus_game_view {
            // 游戏相位:焦点归还 winit 视图,键盘恢复 winit 独占。
            let _: () = unsafe { msg_send![window, makeFirstResponder: self.game_view] };
        } else {
            // 菜单相位:WebView 夺取焦点消费键盘/指针,winit 侧静默。
            let _: () = unsafe { msg_send![window, makeFirstResponder: &*self.webview] };
        }
    }
}

impl Drop for MenuWebview {
    fn drop(&mut self) {
        // spike 卸载留痕:与挂载留痕成对,验证臂多记一行,生产路径静默。
        crate::overlay_spike::log_unmount(self.spike_forced);
        // 解除脚本 handler 注册(userContentController 强持有回调对象,
        // 必须先断开,避免 WebKit 卸载顺序上向失效对象投递)。
        unsafe {
            self.content_controller
                .removeScriptMessageHandlerForName(&NSString::from_str("mornlea"));
        }
        // 只操作自身视图,不触碰窗口指针:窗口可能已被先行销毁。
        let _: () = unsafe { msg_send![&self.webview, removeFromSuperview] };
    }
}
