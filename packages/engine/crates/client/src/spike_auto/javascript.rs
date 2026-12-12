use super::*;

/// JavaScript 求值回执的收件箱:完成回调(主线程)写入,驱动帧读走。
static JS_INBOX: Mutex<Vec<JsReply>> = Mutex::new(Vec::new());

/// 完成回调写入回执。
fn push_js_reply(reply: JsReply) {
    JS_INBOX.lock().expect("spike 自驱动回执锁中毒").push(reply);
}

/// 取走最早的一条回执。
///
/// 驱动脚本严格串行,同一时刻至多一条求值在途,完成回调无法回填请求号
/// (WebKit 只回传结果对象),请求号由页面脚本在回执正文里回显,驱动侧据此
/// 校验回执归属。
pub(super) fn take_js_reply() -> Option<JsReply> {
    let mut guard = JS_INBOX.lock().expect("spike 自驱动回执锁中毒");
    if guard.is_empty() {
        None
    } else {
        Some(guard.remove(0))
    }
}

/// 供 `webview` 侧构造 `evaluateJavaScript` 完成回调:把页面回执转写进
/// [`JS_INBOX`],由驱动帧消费。
pub(crate) fn js_completion_block() -> RcBlock<dyn Fn(*mut AnyObject, *mut NSError)> {
    RcBlock::new(move |result: *mut AnyObject, error: *mut NSError| {
        if !error.is_null() {
            // SAFETY: error 是 WebKit 传入的存活 NSError;localizedDescription
            // 返回 autoreleased NSString,本调用栈内立即拷贝为 String。
            let text = unsafe { read_error_description(error) };
            push_js_reply(JsReply {
                ok: false,
                body: format!("error: {text}"),
            });
            return;
        }
        if result.is_null() {
            push_js_reply(JsReply {
                ok: false,
                body: "nil".to_string(),
            });
            return;
        }
        // SAFETY: result 是 WebKit 传入的存活 NSString(脚本约定返回字符串)。
        let body = unsafe { read_utf8_string(result) };
        push_js_reply(JsReply { ok: true, body });
    })
}

/// 从 ObjC 字符串对象读 UTF-8 文本。
///
/// # Safety
///
/// `object` 必须是主线程上存续的有效对象;非 `NSString` 时退回
/// `description`,返回值在调用栈内立即拷贝,不持有 ObjC 借用。
unsafe fn read_utf8_string(object: *mut AnyObject) -> String {
    // SAFETY: isKindOfClass 只读消息,任意对象安全。
    let is_string: bool = unsafe { msg_send![object, isKindOfClass: class!(NSString)] };
    let value = if is_string {
        object
    } else {
        // 非字符串(脚本约定外)按 description 兜底,宁可留痕也不误判成功。
        // SAFETY: description 返回 autoreleased NSString,立即拷贝。
        let description: *mut AnyObject = unsafe { msg_send![object, description] };
        if description.is_null() {
            return String::new();
        }
        description
    };
    // SAFETY: value 是存活 NSString,UTF8String 指针在当前 autorelease pool
    // 内有效,立即拷贝。
    let bytes: *const std::ffi::c_char = unsafe { msg_send![value, UTF8String] };
    if bytes.is_null() {
        return String::new();
    }
    // SAFETY: 同上,指针非空且在 pool 生命周期内。
    unsafe { CStr::from_ptr(bytes) }
        .to_string_lossy()
        .into_owned()
}

/// 从 `NSError` 读 `localizedDescription`。
///
/// # Safety
///
/// `error` 必须是主线程上存续的有效 `NSError`。
unsafe fn read_error_description(error: *mut NSError) -> String {
    // SAFETY: localizedDescription 返回 autoreleased NSString,立即拷贝。
    let text: *mut AnyObject = unsafe { msg_send![error, localizedDescription] };
    if text.is_null() {
        return String::new();
    }
    // SAFETY: text 是存活 NSString。
    unsafe { read_utf8_string(text) }
}

/// 完成回调的 error 形参类型;objc2 绑定里为 `NSError`。
type NSError = objc2_foundation::NSError;
