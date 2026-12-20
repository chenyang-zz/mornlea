use objc2::msg_send;
use objc2_foundation::{NSObjectProtocol, NSString};
use objc2_web_kit::WKWebView;

/// 构造状态求值脚本(纯函数,便于测试钉值);形态见 [`evaluate_state`]。
pub(super) fn evaluate_state_script(state: &str) -> String {
    format!(
        "(function(){{var s={state};function d(){{if(window.mornlea&&window.mornlea.onState){{window.mornlea.onState(s);return true;}}return false;}}if(!d()){{var t=setInterval(function(){{if(d())clearInterval(t);}},16);setTimeout(function(){{clearInterval(t);}},10000);}}}})()"
    )
}

/// 把状态 JSON 以 `window.mornlea.onState(<json>)` 表达式求值。
///
/// JSON 是合法 JS 表达式(现代 JS 字符串允许 U+2028/U+2029,且 Go
/// encoding/json 恒转义它们),无需再转义;求值是异步 fire-and-forget,
/// 失败路径由下一次状态推送或导航完成重推自愈。
pub(super) fn evaluate_state(webview: &WKWebView, state: &str) {
    // 自投递脚本:导航完成回调先于 ES 模块执行(探针实证 readyState=interactive
    // 时 `window.mornlea` 尚未定义),立即求值会静默丢失。脚本因此自带重试:
    // 桥全局就绪前每 16ms 重投一次,10 秒后放弃——WebContent 不响应时不给
    // 页面留下常驻定时器。投递是幂等的:同一份状态重复 onState 只会让 React
    // 收敛到同一渲染。
    let script = NSString::from_str(&evaluate_state_script(state));
    // SAFETY: 主线程;完成回调为 None(投递重试在脚本内自愈)。
    unsafe { webview.evaluateJavaScript_completionHandler(&script, None) };
}

/// 把 WebView 背景设为透明:`setDrawsBackground:` 选择器存在(macOS 26 起
/// 公开)时直接调用;更早系统仅当 `drawsBackground` getter 存在(属性可经
/// KVC 写)时走 KVC 半文档路径,否则保持不透明——功能降级为菜单自绘
/// 背景,绝不因未知选择器或缺失键崩溃( spike 假设 (a) 的守卫实现)。
///
/// SAFETY: receiver 是主线程上存续的 WKWebView;所有消息都先经
/// respondsToSelector 守卫。
pub(super) unsafe fn apply_transparent_background(webview: &WKWebView) {
    let setter = objc2::sel!(setDrawsBackground:);
    // SAFETY: respondsToSelector 只读消息,任意对象安全。
    let has_public_setter: bool = webview.respondsToSelector(setter);
    if has_public_setter {
        let _: () = unsafe { msg_send![webview, setDrawsBackground: false] };
        return;
    }
    // 无公开选择器的系统走 wry 同款 KVC 半文档路径(WebKit 内部长期实现
    // `drawsBackground` 键,只是未入公开头文件);键缺失时 NSUndefinedKeyException
    // 被 objc2::exception::catch 折叠为「不透明」降级——绝不让 ObjC 异常穿透
    // FFI(FFI 层的 catch_unwind 拦不住 foreign exception)。
    let key = NSString::from_str("drawsBackground");
    let value = objc2_foundation::NSNumber::new_bool(false);
    // SAFETY: KVC 消息只触达主线程上的存活 WebView;消息参数均为本次调用
    // 栈内存续的局部对象。
    // SAFETY: WebView 引用经 AssertUnwindSafe 跨 catch 边界——消息本身
    // 不会重入 Rust 状态,异常路径不产生部分写入。
    let outcome = unsafe {
        objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
            let _: () = msg_send![webview, setValue: &*value, forKey: &*key];
        }))
    };
    if outcome.is_err() {
        eprintln!("mornlea webview: KVC 透明背景不可用,菜单退化为不透明自绘背景");
    }
}

/// 回读 `drawsBackground` 生效值;仅公开 getter 存在时可信,否则返回 None
/// (调用方按未知记录,不伪造证据)。
///
/// SAFETY: 消息先经 respondsToSelector 守卫,receiver 在主线程存活。
pub(super) unsafe fn draws_background(webview: &WKWebView) -> Option<bool> {
    let getter = objc2::sel!(drawsBackground);
    // SAFETY: 同上。
    let has_getter: bool = webview.respondsToSelector(getter);
    if !has_getter {
        return None;
    }
    // SAFETY: getter 存在,BOOL 返回按 objc2 ABI 转换。
    let value: bool = unsafe { msg_send![webview, drawsBackground] };
    Some(value)
}

/// 下行状态被拒绝的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateError {
    /// 不是合法 UTF-8、不是 JSON 对象,或缺 `phase` 字符串字段。
    Malformed,
}

/// 浅校验一份状态并报告它是否要求 WebView 以菜单形态全参与:非 game 相位恒
/// 要求;game 相位叠加可见的 debug 面板(`debug.visible`)同样要求——面板
/// 需要键盘与指针。返回 `false` 即游戏相位,参与模式进入 GameOverlay。
/// 校验失败(非 UTF-8/非对象/缺 phase)返回 [`StateError::Malformed`]。
pub(crate) fn state_wants_visible(json: &[u8]) -> Result<bool, StateError> {
    let text = std::str::from_utf8(json).map_err(|_| StateError::Malformed)?;
    let value: serde_json::Value = serde_json::from_str(text).map_err(|_| StateError::Malformed)?;
    let phase = value
        .get("phase")
        .and_then(|phase| phase.as_str())
        .ok_or(StateError::Malformed)?;
    Ok(state_wants_visible_parsed(phase, &value))
}

/// 对已解析状态计算菜单参与意图;与 [`MenuWebview::push_state`] 共用判定,
/// 也是参与模式推导([`crate::overlay::mode_for_phase`])的输入。
pub(super) fn state_wants_visible_parsed(phase: &str, value: &serde_json::Value) -> bool {
    // debug.visible 可叠加在任意相位(含 game):面板可见时 WebView 全参与。
    let debug_visible = value.pointer("/debug/visible").and_then(|v| v.as_bool()) == Some(true);
    phase != "game"
        || debug_visible
        || value.pointer("/game/cursorFree").and_then(|v| v.as_bool()) == Some(true)
}
