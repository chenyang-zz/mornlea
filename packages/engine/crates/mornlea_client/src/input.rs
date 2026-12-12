//! 输入状态机与快照编码:本模块是纯状态逻辑,不创建真实窗口,可无头单测。
//!
//! ## 快照布局(layout v1,小端,固定 4160 字节)
//!
//! | 偏移 | 内容 |
//! |------|------|
//! | 0    | layout version u32(=1) |
//! | 4    | flags u32:bit0 should_close、bit1 text_overflow |
//! | 8    | 键位 bitmask u64(位序 = Go `client.Key` 的 iota 值) |
//! | 16   | 鼠标键位 u32:bit0 主键、bit1 副键 |
//! | 20   | 文本字符数 u32 |
//! | 24   | cursor_x f64(逻辑坐标,GLFW GetCursorPos 语义) |
//! | 32   | cursor_y f64 |
//! | 40   | framebuffer 宽/高 u32×2(物理像素) |
//! | 48   | content 宽/高 u32×2(逻辑点) |
//! | 56   | reserved 8 字节(必须为零) |
//! | 64   | 文本段:1024 × u32 Unicode code point |
//!
//! 文本队列语义与旧 GLFW 实现一致:上限 1024,溢出置标志并丢弃超出部分;
//! 每次快照编码后队列清空(drain 语义在 Rust 侧完成,Go 只读快照)。

use winit::keyboard::KeyCode;

/// 快照固定头部字节数。
pub const SNAPSHOT_HEADER_BYTES: usize = 64;
/// 文本队列上限(字符数),与旧 Go 实现的 `[1024]rune` 一致。
pub const TEXT_CAPACITY: usize = 1024;
/// 快照总字节数:头部 + 1024×u32 文本段。
pub const SNAPSHOT_BYTES: usize = SNAPSHOT_HEADER_BYTES + TEXT_CAPACITY * 4;
/// 快照布局版本。
pub const SNAPSHOT_LAYOUT_VERSION: u32 = 1;

/// 把 winit 物理键码映射为键位 bitmask 的位序。
///
/// 位序必须与 Go `internal/client.Key` 常量的 iota 值逐一对应;新增按键只能
/// 追加更高位,不得改变既有位序(与旧实现"追加保持 iota"的约束同源)。
pub fn key_bit(code: KeyCode) -> Option<u32> {
    Some(match code {
        KeyCode::KeyW => 0,
        KeyCode::KeyA => 1,
        KeyCode::KeyS => 2,
        KeyCode::KeyD => 3,
        KeyCode::Space => 4,
        KeyCode::ShiftLeft => 5,
        KeyCode::ControlLeft => 6,
        KeyCode::Escape => 7,
        KeyCode::Digit1 => 8,
        KeyCode::Digit2 => 9,
        KeyCode::Digit3 => 10,
        KeyCode::Digit4 => 11,
        KeyCode::Digit5 => 12,
        KeyCode::Digit6 => 13,
        KeyCode::Digit7 => 14,
        KeyCode::Digit8 => 15,
        KeyCode::Digit9 => 16,
        KeyCode::KeyE => 17,
        KeyCode::KeyQ => 18,
        KeyCode::F3 => 19,
        KeyCode::F5 => 20,
        KeyCode::F6 => 21,
        KeyCode::ArrowUp => 22,
        KeyCode::ArrowDown => 23,
        KeyCode::ArrowLeft => 24,
        KeyCode::ArrowRight => 25,
        KeyCode::Enter => 26,
        KeyCode::AltLeft => 27,
        KeyCode::Backspace => 28,
        KeyCode::Tab => 29,
        _ => return None,
    })
}

/// spike 自驱动档的输入计数探针(由 [`crate::spike_auto`] 读取)。
///
/// 字段全部是普通计数与末值:`InputState` 只在创建窗口的 OS 主线程被访问,
/// 不需要原子量;`recording` 为 false(生产与手工 spike 档)时所有计数点
/// 直接跳过,生产路径零写入。掩码位序与 [`key_bit`] 一致,因此 spike 侧的
/// 断言掩码就是 Go `client.Key` 的真实键位。
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct InputTaps {
    /// 是否记录;由窗口创建时的 spike 档位决定。
    pub recording: bool,
    /// 观察到按下事件的键位掩码。
    pub key_down_mask: u64,
    /// 观察到抬起事件的键位掩码。
    pub key_up_mask: u64,
    /// 键盘事件总数(按下 + 抬起)。
    pub key_down_events: u64,
    pub key_up_events: u64,
    /// 文本字符入队总数(`push_text`,含 IME 提交)。
    pub chars: u64,
    /// 鼠标主/副键按下与抬起次数。
    pub primary_press: u64,
    pub primary_release: u64,
    pub secondary_press: u64,
    pub secondary_release: u64,
    /// 合成位移事件数与累计量(验证 DeviceEvent 分发路径)。
    pub mouse_delta_events: u64,
    pub mouse_delta_x: f64,
    pub mouse_delta_y: f64,
}

impl InputTaps {
    /// 以 `self` 为基准的增量;浮点字段做普通减法(累计量单调递增)。
    pub(crate) fn delta_since(&self, base: Self) -> Self {
        let mut delta = *self;
        delta.key_down_mask &= base.key_down_mask ^ u64::MAX;
        delta.key_up_mask &= base.key_up_mask ^ u64::MAX;
        delta.key_down_events -= base.key_down_events;
        delta.key_up_events -= base.key_up_events;
        delta.chars -= base.chars;
        delta.primary_press -= base.primary_press;
        delta.primary_release -= base.primary_release;
        delta.secondary_press -= base.secondary_press;
        delta.secondary_release -= base.secondary_release;
        delta.mouse_delta_events -= base.mouse_delta_events;
        delta.mouse_delta_x -= base.mouse_delta_x;
        delta.mouse_delta_y -= base.mouse_delta_y;
        delta
    }
}

/// 输入状态机:事件在此累积,`encode_snapshot` 输出并排空文本队列。
///
/// 光标语义:未捕获时报告窗口绝对逻辑坐标;捕获期间改由 MouseMotion delta
/// 在虚拟坐标上累计合成,保证越过屏幕边界后仍连续单调(GLFW
/// `CursorDisabled` 的等价语义)。
pub struct InputState {
    keys: u64,
    mouse: u32,
    /// 绝对光标位置(逻辑坐标),未捕获时的报告来源。
    cursor_x: f64,
    cursor_y: f64,
    /// 捕获期间的虚拟光标位置,由相对位移累计。
    virtual_x: f64,
    virtual_y: f64,
    captured: bool,
    framebuffer_width: u32,
    framebuffer_height: u32,
    content_width: u32,
    content_height: u32,
    should_close: bool,
    text: [u32; TEXT_CAPACITY],
    text_len: usize,
    text_overflow: bool,
    /// spike 自驱动档的计数探针;生产路径不记录。
    pub(crate) taps: InputTaps,
}

impl Default for InputState {
    fn default() -> Self {
        Self::new()
    }
}

impl InputState {
    /// 新建空状态;尺寸由窗口创建/Resized 事件填充。
    pub fn new() -> Self {
        Self::with_taps(InputTaps::default())
    }

    /// 新建空状态并指定是否记录 spike 计数;由窗口创建按 spike 档位调用。
    pub(crate) fn with_taps(taps: InputTaps) -> Self {
        Self {
            keys: 0,
            mouse: 0,
            cursor_x: 0.0,
            cursor_y: 0.0,
            virtual_x: 0.0,
            virtual_y: 0.0,
            captured: false,
            framebuffer_width: 0,
            framebuffer_height: 0,
            content_width: 0,
            content_height: 0,
            should_close: false,
            text: [0; TEXT_CAPACITY],
            text_len: 0,
            text_overflow: false,
            taps,
        }
    }

    /// 处理键盘事件;repeat 与首次按下同样置位(GLFW `Press|Repeat` 语义)。
    pub fn key_event(&mut self, code: KeyCode, pressed: bool) {
        if let Some(bit) = key_bit(code) {
            if pressed {
                self.keys |= 1 << bit;
                if self.taps.recording {
                    self.taps.key_down_mask |= 1 << bit;
                    self.taps.key_down_events += 1;
                }
            } else {
                self.keys &= !(1 << bit);
                if self.taps.recording {
                    self.taps.key_up_mask |= 1 << bit;
                    self.taps.key_up_events += 1;
                }
            }
        }
    }

    /// 处理鼠标主/副键;`primary` 为 true 表示主键。
    pub fn mouse_button(&mut self, primary: bool, pressed: bool) {
        let bit = if primary { 0 } else { 1 };
        if pressed {
            self.mouse |= 1 << bit;
        } else {
            self.mouse &= !(1 << bit);
        }
        if self.taps.recording {
            match (primary, pressed) {
                (true, true) => self.taps.primary_press += 1,
                (true, false) => self.taps.primary_release += 1,
                (false, true) => self.taps.secondary_press += 1,
                (false, false) => self.taps.secondary_release += 1,
            }
        }
    }

    /// 绝对光标移动(逻辑坐标);捕获期间忽略,以免与 delta 合成冲突。
    pub fn cursor_moved(&mut self, x: f64, y: f64) {
        if !self.captured {
            self.cursor_x = x;
            self.cursor_y = y;
        }
    }

    /// 相对位移(DeviceEvent::MouseMotion);只在捕获期间参与虚拟坐标累计。
    pub fn mouse_delta(&mut self, dx: f64, dy: f64) {
        if self.captured {
            self.virtual_x += dx;
            self.virtual_y += dy;
        }
        if self.taps.recording {
            self.taps.mouse_delta_events += 1;
            self.taps.mouse_delta_x += dx;
            self.taps.mouse_delta_y += dy;
        }
    }

    /// 切换捕获状态;进入捕获时虚拟坐标从当前绝对位置续起,退出时把绝对
    /// 位置对齐虚拟位置,保证两种模式切换处视角输入无跳变。
    pub fn set_captured(&mut self, captured: bool) {
        if captured == self.captured {
            return;
        }
        if captured {
            self.virtual_x = self.cursor_x;
            self.virtual_y = self.cursor_y;
        } else {
            self.cursor_x = self.virtual_x;
            self.cursor_y = self.virtual_y;
        }
        self.captured = captured;
    }

    /// 当前是否处于捕获状态。
    pub fn captured(&self) -> bool {
        self.captured
    }

    /// 焦点换手(WebView 与 winit 视图之间的 firstResponder 迁移)时清空
    /// 按键与鼠标键状态:失焦侧此后收不到 keyUp/mouseUp 事件,残留的按下态
    /// 会在重获焦点后被快照持续误报——Go 侧的按键边沿(如 Esc 开暂停)与
    /// 持续键(WASD 移动)都会随之失真。物理仍按住的键在下次按下事件前报告
    /// 为抬起,与窗口失焦的常规输入语义一致,代价是换手瞬间按住的键需要
    /// 重按。光标位置与捕获状态不受影响。
    pub fn clear_button_state(&mut self) {
        self.keys = 0;
        self.mouse = 0;
    }

    /// 记录窗口尺寸(framebuffer 为物理像素,content 为逻辑点)。
    pub fn set_sizes(&mut self, fb_w: u32, fb_h: u32, content_w: u32, content_h: u32) {
        self.framebuffer_width = fb_w;
        self.framebuffer_height = fb_h;
        self.content_width = content_w;
        self.content_height = content_h;
    }

    /// 当前 content 尺寸(逻辑点);spike 自驱动档标注测量口径用。
    pub(crate) fn content_size(&self) -> (u32, u32) {
        (self.content_width, self.content_height)
    }

    /// 记录关闭请求(CloseRequested)。
    pub fn request_close(&mut self) {
        self.should_close = true;
    }

    /// 撤销关闭请求(Go `CancelClose` 语义)。
    pub fn cancel_close(&mut self) {
        self.should_close = false;
    }

    /// 追加一个文本字符;队列满时置 overflow 并丢弃(旧实现语义)。
    pub fn push_text(&mut self, ch: char) {
        if self.text_len == TEXT_CAPACITY {
            self.text_overflow = true;
            return;
        }
        self.text[self.text_len] = ch as u32;
        self.text_len += 1;
        if self.taps.recording {
            self.taps.chars += 1;
        }
    }

    /// 把当前状态编码进 `out`(必须恰好 [`SNAPSHOT_BYTES`] 字节),
    /// 随后排空文本队列与 overflow 标志。
    pub fn encode_snapshot(&mut self, out: &mut [u8]) {
        assert_eq!(out.len(), SNAPSHOT_BYTES);
        out[..SNAPSHOT_HEADER_BYTES].fill(0);
        out[0..4].copy_from_slice(&SNAPSHOT_LAYOUT_VERSION.to_le_bytes());
        let mut flags = 0u32;
        if self.should_close {
            flags |= 1;
        }
        if self.text_overflow {
            flags |= 2;
        }
        out[4..8].copy_from_slice(&flags.to_le_bytes());
        out[8..16].copy_from_slice(&self.keys.to_le_bytes());
        out[16..20].copy_from_slice(&self.mouse.to_le_bytes());
        out[20..24].copy_from_slice(&(self.text_len as u32).to_le_bytes());
        let (x, y) = if self.captured {
            (self.virtual_x, self.virtual_y)
        } else {
            (self.cursor_x, self.cursor_y)
        };
        out[24..32].copy_from_slice(&x.to_le_bytes());
        out[32..40].copy_from_slice(&y.to_le_bytes());
        out[40..44].copy_from_slice(&self.framebuffer_width.to_le_bytes());
        out[44..48].copy_from_slice(&self.framebuffer_height.to_le_bytes());
        out[48..52].copy_from_slice(&self.content_width.to_le_bytes());
        out[52..56].copy_from_slice(&self.content_height.to_le_bytes());
        for (index, ch) in self.text[..self.text_len].iter().enumerate() {
            let offset = SNAPSHOT_HEADER_BYTES + index * 4;
            out[offset..offset + 4].copy_from_slice(&ch.to_le_bytes());
        }
        out[SNAPSHOT_HEADER_BYTES + self.text_len * 4..].fill(0);
        self.text_len = 0;
        self.text_overflow = false;
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
