use super::*;

// ---------------------------------------------------------------------------
// 合成事件:构造 NSEvent 并投递到 NSApp 事件队列
// ---------------------------------------------------------------------------

// NSEventType 枚举值(AppKit 头文件)。objc2 面板未提供 NSEvent 构造器绑定,
// 经 `msg_send!` 走 `+keyEventWithType:`/`+mouseEventWithType:` 类方法,
// 参数类型与 objc2-app-kit 0.3 生成的同一选择器签名逐项对齐。
pub(super) const EVENT_LEFT_MOUSE_DOWN: usize = 1;

pub(super) const EVENT_LEFT_MOUSE_UP: usize = 2;

pub(super) const EVENT_RIGHT_MOUSE_DOWN: usize = 3;

pub(super) const EVENT_RIGHT_MOUSE_UP: usize = 4;

pub(super) const EVENT_MOUSE_MOVED: usize = 5;

pub(super) const EVENT_LEFT_MOUSE_DRAGGED: usize = 6;

const EVENT_KEY_DOWN: usize = 10;

const EVENT_KEY_UP: usize = 11;

/// 返回共享 `NSApplication`;AppKit 尚未初始化时为空。
fn ns_app() -> *mut AnyObject {
    // SAFETY: sharedApplication 在主线程调用(与全部 FFI 窗口出口一致)。
    let app: *mut AnyObject = unsafe { msg_send![class!(NSApplication), sharedApplication] };
    app
}

/// 构造一个键盘事件并投递到 NSApp 事件队列。
///
/// `vk` 是 macOS 虚拟键码(winit 以它还原 `PhysicalKey::Code`),`text` 是
/// 事件携带的字符(winit 侧 `event.text` 的来源,即聊天文本路径)。投递后
/// 事件在下一次 `pump_app_events` 中经 `sendEvent:` 进入 key window →
/// firstResponder(winit 视图)的 responder 链。
///
/// # Safety
///
/// 只能在主线程调用;事件对象在本调用栈内交给 NSApp 队列,不跨调用栈持有。
pub(super) unsafe fn post_key_event(vk: u16, text: &str, down: bool, window_number: i64) -> bool {
    let app = ns_app();
    if app.is_null() {
        return false;
    }
    let chars = NSString::from_str(text);
    // SAFETY: 类方法构造 autoreleased NSEvent;参数类型与 AppKit 头文件 ABI
    // 一致(NSEventType/modifierFlags 为 NSUInteger、timestamp 为 f64、
    // windowNumber/eventNumber 为 NSInteger、isARepeat 为 BOOL、keyCode 为
    // c_ushort),receiver 是本进程唯一 NSApplication。
    let event: *mut AnyObject = unsafe {
        msg_send![
            class!(NSEvent),
            keyEventWithType: if down { EVENT_KEY_DOWN } else { EVENT_KEY_UP },
            location: NSPoint::new(0.0, 0.0),
            modifierFlags: 0usize,
            timestamp: 0.0f64,
            windowNumber: window_number,
            context: std::ptr::null_mut::<AnyObject>(),
            characters: &*chars,
            charactersIgnoringModifiers: &*chars,
            isARepeat: false,
            keyCode: vk,
        ]
    };
    if event.is_null() {
        return false;
    }
    // SAFETY: event 非空且在本调用栈内投递;NSApp 队列自行持有事件。
    let _: () = unsafe { msg_send![app, postEvent: event, atStart: false] };
    true
}

/// 构造一个鼠标事件并投递到 NSApp 事件队列。
///
/// `location` 是窗口坐标系(原点在 content 左下角,x 向右、y 向上)内的
/// 位置;`event_type` 由调用方按「是否有键按住」选择移动/拖拽类型,与真实
/// 硬件产生的事件类型保持一致,覆盖 winit 同一条分发分支。
///
/// # Safety
///
/// 只能在主线程调用;事件对象在本调用栈内交给 NSApp 队列,不跨调用栈持有。
pub(super) unsafe fn post_mouse_event(
    event_type: usize,
    location: NSPoint,
    click_count: isize,
    window_number: i64,
) -> bool {
    let app = ns_app();
    if app.is_null() {
        return false;
    }
    // 按下事件必须带 1.0 压力:0 压力会被 AppKit 当作抬笔吞掉,实测右键
    // down 因此不进 responder 链;只有抬起事件才取 0。
    let pressure = if matches!(event_type, EVENT_LEFT_MOUSE_DOWN | EVENT_RIGHT_MOUSE_DOWN) {
        1.0f32
    } else {
        0.0f32
    };
    // SAFETY: 同 post_key_event。
    let event: *mut AnyObject = unsafe {
        msg_send![
            class!(NSEvent),
            mouseEventWithType: event_type,
            location: location,
            modifierFlags: 0usize,
            timestamp: 0.0f64,
            windowNumber: window_number,
            context: std::ptr::null_mut::<AnyObject>(),
            eventNumber: 0isize,
            clickCount: click_count,
            pressure: pressure,
        ]
    };
    if event.is_null() {
        return false;
    }
    // SAFETY: event 非空且在本调用栈内投递。
    let _: () = unsafe { msg_send![app, postEvent: event, atStart: false] };
    true
}

// ---------------------------------------------------------------------------
// 脚本:操作序列与断言
// ---------------------------------------------------------------------------

// 本脚本用到的 macOS 虚拟键码;[`go_bit`] 给出它们在 Go `client.Key` 位掩码
// 中的位序,位序与 [`crate::input::key_bit`] 的映射由测试互钉,断言用的位
// 掩码因此就是 Go 侧真实键位。
pub(super) const VK_A: u16 = 0x00;

pub(super) const VK_S: u16 = 0x01;

pub(super) const VK_D: u16 = 0x02;

pub(super) const VK_W: u16 = 0x0D;

pub(super) const VK_E: u16 = 0x0E;

const VK_1: u16 = 0x12;

const VK_2: u16 = 0x13;

const VK_3: u16 = 0x14;

const VK_4: u16 = 0x15;

const VK_6: u16 = 0x16;

const VK_5: u16 = 0x17;

const VK_9: u16 = 0x19;

const VK_7: u16 = 0x1A;

const VK_8: u16 = 0x1C;

pub(super) const VK_RETURN: u16 = 0x24;

pub(super) const VK_ESCAPE: u16 = 0x35;

/// 数字键 1..9 的虚拟键码(macOS 键盘扫描码在中段不单调,需逐键枚举)。
pub(super) const DIGIT_KEYS: [u16; 9] = [VK_1, VK_2, VK_3, VK_4, VK_5, VK_6, VK_7, VK_8, VK_9];

/// WASD 四向;`text` 与键位一致,让聊天文本路径同时被覆盖。
pub(super) const WASD_KEYS: [(u16, &str); 4] = [(VK_W, "w"), (VK_A, "a"), (VK_S, "s"), (VK_D, "d")];

/// 聊天步注入的 ASCII 文本(纯 ASCII,IME 提交路径由既有测试覆盖)。
pub(super) const CHAT_TEXT: &str = "spike-auto";

/// 虚拟键码 → Go `client.Key` 位序;与 [`crate::input::key_bit`] 的映射由
/// 测试互钉。
pub(super) fn go_bit(vk: u16) -> Option<u32> {
    Some(match vk {
        VK_A => 1,
        VK_S => 2,
        VK_D => 3,
        VK_W => 0,
        VK_E => 17,
        VK_1 => 8,
        VK_2 => 9,
        VK_3 => 10,
        VK_4 => 11,
        VK_5 => 12,
        VK_6 => 13,
        VK_7 => 14,
        VK_8 => 15,
        VK_9 => 16,
        VK_RETURN => 26,
        VK_ESCAPE => 7,
        _ => return None,
    })
}

/// 数字键对应的 ASCII 字符。
pub(super) fn digit_text(vk: u16) -> &'static str {
    match vk {
        VK_1 => "1",
        VK_2 => "2",
        VK_3 => "3",
        VK_4 => "4",
        VK_5 => "5",
        VK_6 => "6",
        VK_7 => "7",
        VK_8 => "8",
        VK_9 => "9",
        _ => "",
    }
}

/// ASCII 小写字母/连字符的虚拟键码;只覆盖脚本实际用到的字符,未知字符
/// 返回 `None`——`ascii_vk` 的完备性由测试钉住,脚本不会静默注入空文本。
pub(super) fn ascii_vk(ch: char) -> Option<u16> {
    Some(match ch {
        'a' => 0x00,
        's' => 0x01,
        'd' => 0x02,
        'f' => 0x03,
        'h' => 0x04,
        'g' => 0x05,
        'z' => 0x06,
        'x' => 0x07,
        'c' => 0x08,
        'v' => 0x09,
        'b' => 0x0B,
        'q' => 0x0C,
        'w' => 0x0D,
        'e' => 0x0E,
        'r' => 0x0F,
        'y' => 0x10,
        't' => 0x11,
        'u' => 0x20,
        'i' => 0x22,
        'o' => 0x1F,
        'p' => 0x23,
        'l' => 0x25,
        'j' => 0x26,
        'k' => 0x28,
        'n' => 0x2D,
        'm' => 0x2E,
        '-' => 0x1B,
        _ => return None,
    })
}
