//! spike 自驱动档:进程内驱动 hitTest 分级(S1)与合成开销(S2)两项验证。
//!
//! `MORNLEA_SPIKE_AUTO=1` 时,本模块挂在既有事件泵
//! ([`crate::window::ClientWindow::poll`],每帧一次、主线程)上执行一条固定
//! 验证脚本,执行者不需要触碰键鼠:
//!
//! 1. **自动进入游戏**:等主菜单就绪后经 WebView `evaluateJavaScript` 查询
//!    `.menu-button`(文本为「进入游戏」的启用项)并 `.click()`——走真实
//!    React onClick → 桥上行 → Go 装配路径;以「下行相位从要求 WebView 可见
//!    变为不可见」作为装配完成的信号。
//! 2. **进程内合成事件**:经 `NSApplication postEvent:atStart:` 投递构造的
//!    `NSEvent`。这走的是真实事件管线(窗口 hitTest → responder 链 → winit
//!    视图),正是 hitTest 分级要验证的路径;不需要辅助功能权限。每一步都用
//!    输入计数探针([`crate::input::InputTaps`])断言事件确实到达 winit,并
//!    用 HUD 顶点流长度变化佐证玩法层确实响应。
//! 3. **S2 测量**:空载与持续采掘两组各 60 秒,组间经
//!    [`crate::overlay_spike::FrameProbe::begin_steady_window`] 丢弃预热帧,
//!    结束后读取环形窗口统计。
//! 4. **结果落盘**:写 `build/spike-result.json`(跨臂合并)与
//!    `build/spike-report.md`(按臂追加一节),随后 `std::process::exit`。
//!
//! 与生产路径的隔离:全部入口由 `MORNLEA_SPIKE_AUTO` 显式开启;计数点以一次
//! 布尔分支守卫,关闭时零写入;文件 I/O 只发生在退出前的一次性落盘,不进入
//! 渲染或权威 tick 热路径。验证完成后本模块随 spike 整体移除。
//!
//! 线程约束:全部入口都在创建窗口的 OS 主线程调用(与 [`crate::webview`]
//! 一致);互斥量只承担借用约束,不存在真实跨线程竞争。
//!
//! 自动化已知限制(三臂一致,不影响跨臂比较;结论只取跨臂差异):
//!
//! - **视角旋转(device-event)**:合成 `NSEvent` 不携带 delta 字段,winit
//!   的 `DeviceEvent::Motion` 在 NSApplication 级分发、本就不经过 WebView
//!   的 `hitTest`,记为非门禁观察。
//! - **右键(副键)**:`+mouseEventWithType:` 构造的右键事件被 AppKit 在
//!   进入 responder 链之前丢弃(左键同路径正常;三臂均未观察到副键计数),
//!   记为非门禁观察。左键与右键走同一条「窗口 hitTest → 内容视图」路径,
//!   左键在 GameOverlay 态与基线一致即足以支撑 hitTest 判据。

use std::ffi::CStr;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Duration;
use std::time::Instant;

use block2::RcBlock;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSPoint, NSString};

use crate::input::InputTaps;
use crate::overlay_spike::WindowStats;
use crate::webview::MenuWebview;

mod observations;
pub(crate) use observations::{note_hud, note_outline, note_phase, note_uplink_envelope};
use observations::{note_quiet_frame, observations_snapshot, with_observations};
mod javascript;
pub(crate) use javascript::js_completion_block;
use javascript::take_js_reply;
mod events;
use events::{
    CHAT_TEXT, DIGIT_KEYS, EVENT_LEFT_MOUSE_DOWN, EVENT_LEFT_MOUSE_DRAGGED, EVENT_LEFT_MOUSE_UP,
    EVENT_MOUSE_MOVED, EVENT_RIGHT_MOUSE_DOWN, EVENT_RIGHT_MOUSE_UP, VK_E, VK_ESCAPE, VK_RETURN,
    WASD_KEYS, ascii_vk, digit_text, go_bit, post_key_event, post_mouse_event,
};
mod scenario;
use scenario::{click_button_script, op_label, plan_script};
mod driver;
mod execute;
mod report;

/// 结果输出目录(相对进程工作目录,`make run` 即仓库根);可用
/// `MORNLEA_SPIKE_OUT_DIR` 覆盖,目录不可用时回落 `/tmp/mornlea-spike`,
/// 保证失败路径的部分结果也能落盘。
const OUT_DIR_ENV: &str = "MORNLEA_SPIKE_OUT_DIR";
/// 默认输出目录。
const OUT_DIR_DEFAULT: &str = "build";
/// 结构化结果文件名(跨臂合并:每臂跑完读旧值、按臂 upsert、写回)。
const RESULT_JSON: &str = "spike-result.json";
/// 人读报告文件名(每臂追加一节)。
const REPORT_MD: &str = "spike-report.md";

/// 单步无进展超时;超过即按卡点落盘部分结果并以非零码退出。
const STEP_TIMEOUT_MS: u64 = 30_000;
/// 世界装配(进入游戏/退回主菜单后再进入)的等待上限。
const ASSEMBLY_TIMEOUT_MS: u64 = 120_000;
/// 整个脚本的总时长上限;兜底防止脚本自身缺陷让窗口永不关闭。
const TOTAL_TIMEOUT_MS: u64 = 600_000;
/// S2 每组测量时长。
const S2_WINDOW_MS: u64 = 60_000;
/// S2 采掘组的视角扫动周期(毫秒)。
const SWEEP_STEP_MS: u64 = 120;
/// S2 采掘组的快捷栏切换周期(毫秒),制造 HUD 动画(选中态/物品名弹条)。
const HOTBAR_CYCLE_MS: u64 = 2_400;
/// 单帧内最多连续执行的「无等待」操作数;脚本里连续的 Mark/Key 恒为有限个,
/// 该上限只是防御性护栏。
const MAX_OPS_PER_FRAME: usize = 16;

// ---------------------------------------------------------------------------
// 开关与臂位
// ---------------------------------------------------------------------------

/// 返回自驱动档是否开启;进程内只解析一次环境变量。
pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(crate::overlay_spike::auto_enabled_from_env)
}

/// 当前臂位:由 spike 强制档位推导,只用于结果标注。
///
/// 标注沿 A 组执行时的命名,但语义已随两态参与模型生产化迁移:不强制
/// (= 生产路径,参与模式由下行相位推导,游戏相位 GameOverlay 常驻可见)
/// 标为 `baseline`;强制 `Menu`(游戏相位回退旧隐藏语义)标为
/// 对照臂 `menu`;强制 `GameOverlay`(与生产的游戏相位行为
/// 一致)标为验证臂 `game`。**复测取基线必须用 `menu` 强制档**——生产化后
/// 缺省档就是 GameOverlay,拿它当基线是 GameOverlay 自比,判据恒过且无
/// 信息量(迁移说明见 `spike-checklist.md` 第 0/1/3 节与 design.md D7)。
fn arm_tag() -> &'static str {
    arm_tag_for(crate::overlay_spike::forced_mode_from_env())
}

/// [`arm_tag`] 的纯函数核,便于在无环境变量的测试里钉值。
fn arm_tag_for(forced: Option<crate::overlay::OverlayMode>) -> &'static str {
    match forced {
        Some(crate::overlay::OverlayMode::Menu) => "menu",
        Some(crate::overlay::OverlayMode::GameOverlay) => "game",
        None => "baseline",
    }
}

/// 解析结果输出目录;不可用时回落 `/tmp/mornlea-spike`。
fn out_dir() -> PathBuf {
    let base = std::env::var(OUT_DIR_ENV).unwrap_or_else(|_| OUT_DIR_DEFAULT.to_string());
    let path = PathBuf::from(base);
    if std::fs::create_dir_all(&path).is_ok() {
        return path;
    }
    let fallback = PathBuf::from("/tmp/mornlea-spike");
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

// ---------------------------------------------------------------------------
// 观察通道:窗口/桥/渲染三处回调写入,驱动脚本在此之上断言
// ---------------------------------------------------------------------------

/// 跨回调共享的观察值:下行相位、桥上行与渲染侧 HUD 读数。
///
/// 写入点都是主线程上的 FFI 回调,互斥量只承担借用约束;计数字段单调递增,
/// 断言按「自基准以来的增量」解读。
#[derive(Debug, Default, Clone)]
struct Observations {
    /// 最近一次下行状态是否要求 WebView 可见(`None` 表示尚未收到下行)。
    phase_wants_visible: Option<bool>,
    /// 相位翻转次数(进入/退出游戏与暂停开合都计入)。
    phase_flips: u64,
    /// 静默相位(不要求 WebView 可见,即游戏相位)内观察到的驱动帧数。
    quiet_frames: u64,
    /// 静默相位内到达桥上行的上行事件数;GameOverlay 穿透断言的数据源,
    /// 全程必须为 0。
    uplink_in_quiet_phase: u64,
    /// 全程到达桥上行的上行事件总数(菜单点击等合法上行也计入)。
    uplink_total: u64,
    /// 最近一帧 HUD 顶点流字节数。
    hud_bytes: u64,
    /// HUD 顶点流长度发生变化的次数(相邻两帧比较)。
    hud_changes: u64,
    /// 最近一帧是否绘制了目标方块轮廓(准星前有可交互方块)。
    outline_present: bool,
    /// 目标方块轮廓从无到有/从有到无的翻转次数。
    outline_flips: u64,
}

static OBSERVATIONS: Mutex<Option<Observations>> = Mutex::new(None);

// ---------------------------------------------------------------------------
// JavaScript 求值回执
// ---------------------------------------------------------------------------

/// 一条 `evaluateJavaScript` 回执。
#[derive(Debug, Clone)]
struct JsReply {
    /// 脚本是否成功求值且回执可读。
    ok: bool,
    /// 回执正文(脚本约定的 JSON 文本)或失败原因。
    body: String,
}

/// 单条操作。脚本是一条平铺的操作序列,由 [`Driver`] 逐条驱动;断言类操作
/// 都以「最近一次 [`Op::Mark`] 以来」的增量解读,避免累计计数互相污染。
///
/// `Clone` 供驱动循环把当前操作从脚本里拷出来执行,避免 `&self.ops` 与
/// `&mut self`(断言记录)互相借用。
#[derive(Debug, Clone)]
enum Op {
    /// 记录断言基准(输入计数 + 观察)。
    Mark,
    /// 等待 `ms` 毫秒。
    Sleep { ms: u64 },
    /// 按下(`down`)或抬起一个键。
    Key {
        vk: u16,
        text: &'static str,
        down: bool,
    },
    /// 按下或抬起鼠标键;`primary` 为 true 表示左键。
    Mouse { primary: bool, down: bool },
    /// 以当前合成光标位置为基准再位移一次(窗口坐标,point)。
    MouseDelta { dx: f64, dy: f64 },
    /// 等待下行相位达到 `visible`(世界装配/暂停开合的信号);`soft` 为真时
    /// 超时只记为非门禁观察,不终止脚本(用于与 WebView 参与无关的应用
    /// 装配行为,三臂口径一致)。
    AwaitPhase {
        visible: bool,
        timeout_ms: u64,
        label: &'static str,
        soft: bool,
    },
    /// 经页面脚本按文本查找启用按钮并 `.click()`,等待页面回执;未命中按
    /// 250ms 重试(页面可能尚未渲染),直到 [`STEP_TIMEOUT_MS`]。
    ClickButton {
        text: &'static str,
        label: &'static str,
    },
    /// 断言自基准以来这些键位的按下与抬起都被 winit 观察到。
    ExpectKeys { mask: u64, label: &'static str },
    /// 断言自基准以来文本字符入队数不少于 `at_least`。
    ExpectChars { at_least: u64, label: &'static str },
    /// 断言自基准以来鼠标键的按下/抬起都被观察到(`None` 表示不断言该键)。
    ExpectMouse {
        primary: Option<bool>,
        secondary: Option<bool>,
        label: &'static str,
    },
    /// 断言自基准以来合成位移被 winit 观察到且累计幅值非零。
    ExpectMouseDelta { min_abs: f64, label: &'static str },
    /// 断言自基准以来 HUD 顶点流长度至少变化 `min_changes` 次。
    ExpectHudChange {
        min_changes: u64,
        label: &'static str,
    },
    /// 断言自基准以来静默相位内桥上行事件数为 0(GameOverlay 穿透断言)。
    ExpectUplinkQuiet,
    /// 记录目标方块轮廓观察(准星是否有可交互方块),不参与判据。
    ObserveOutline { label: &'static str },
    /// 记录 HUD 顶点流变化观察,不参与判据。
    ObserveHud { label: &'static str },
    /// 记录右键(副键)按下/抬起计数,不参与判据:AppKit 的
    /// `+mouseEventWithType:` 合成右键进不了 responder 链(见模块注释)。
    ObserveSecondary { label: &'static str },
    /// 开始一组 S2 测量:重置帧探针稳态窗口并丢弃预热帧。
    S2Begin { group: S2Group },
    /// 结束一组 S2 测量:读取环形窗口统计写入结果。
    S2End { group: S2Group },
    /// 脚本结束:汇总判据、落盘并退出。
    Finish,
}

/// S2 测量分组。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum S2Group {
    /// 空载:不注入任何鼠标事件。
    Idle,
    /// 持续采掘:左键按住 + 视角扫动 + 快捷栏切换。
    Mining,
}

impl S2Group {
    /// 组名(结果标注用)。
    fn label(self) -> &'static str {
        match self {
            S2Group::Idle => "idle",
            S2Group::Mining => "mining",
        }
    }

    /// 结果数组下标。
    fn index(self) -> usize {
        match self {
            S2Group::Idle => 0,
            S2Group::Mining => 1,
        }
    }
}

/// 一条断言/动作的记录。
#[derive(Debug, Clone)]
struct StepRecord {
    /// 断言名(人读)。
    label: String,
    /// 是否通过;动作类操作恒为 true,失败语义只来自断言与超时。
    passed: bool,
    /// 是否参与 S1 判据:与 WebView 参与无关的观察(装配时长、采样口径)
    /// 记为非门禁,失败照实展示但不推翻判据。
    gating: bool,
    /// 判读依据(计数、相位或页面回执)。
    detail: String,
}

// ---------------------------------------------------------------------------
// 驱动器
// ---------------------------------------------------------------------------

/// 一次驱动帧需要的窗口/WebView 能力;由 `ClientWindow::poll` 组装。
pub(crate) struct FrameContext<'a> {
    /// 已挂载的菜单 WebView(尚未挂载时为 `None`,脚本会等待)。
    pub webview: Option<&'a MenuWebview>,
    /// NSWindow `windowNumber`(合成事件的归属窗口)。
    pub window_number: i64,
    /// content 尺寸(逻辑点)。
    pub content_width: f64,
    /// content 高度(逻辑点)。
    pub content_height: f64,
    /// 输入计数快照(累计值)。
    pub taps: InputTaps,
}

/// 单条操作的一次执行结果。
enum Flow {
    /// 立即推进到下一条。
    Advance,
    /// 等到指定时刻后**推进到下一条**(`Sleep` 的语义:等待本身即完成)。
    SleepUntil(Instant),
    /// 等到指定时刻后**重新执行本条**(`ClickButton` 的回执轮询节流)。
    RetryAt(Instant),
    /// 反复探测直到条件满足;`Instant` 是超时点,超时按卡点落盘退出。
    Await(Instant),
}

/// 在途定时等待的语义:到点后是推进还是重跑当前操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaitKind {
    Advance,
    Retry,
}

/// 在途的按钮点击:已注入脚本,等待页面回执。
struct PendingClick {
    /// 本次注入对应的请求号。
    request: u32,
    /// 注入时刻;重试共用同一超时点。
    started: Instant,
}

/// 脚本驱动器:操作游标、断言基准、合成光标位置与已收集的测量结果。
struct Driver {
    /// 脚本起点(总时长兜底)。
    started: Instant,
    ops: Vec<Op>,
    pc: usize,
    /// 当前操作的定时等待(语义 + 到点时刻);`None` 表示立即可执行。
    wait: Option<(WaitKind, Instant)>,
    /// 当前 Await 的超时点;离开当前操作时清空。
    await_deadline: Option<Instant>,
    /// 当前 Await 超时是否只记录不退出(非门禁观察)。
    await_soft: bool,
    /// 断言基准:输入计数。
    base_taps: InputTaps,
    /// 断言基准:观察值。
    base_obs: Observations,
    /// 合成光标的窗口坐标(point,原点在 content 左下角)。
    cursor_x: f64,
    cursor_y: f64,
    /// 是否已把合成光标放到窗口中心。
    cursor_centered: bool,
    /// 左键当前是否按住(决定位移事件的类型)。
    left_down: bool,
    /// 在途按钮点击。
    pending_click: Option<PendingClick>,
    /// 下一个回执请求号。
    next_request_id: u32,
    /// 已执行的 S1 断言记录。
    s1_records: Vec<StepRecord>,
    /// S2 各组测量结果;`None` 表示该组尚未完成。
    s2: [Option<WindowStats>; 2],
    /// 是否出现过失败断言。
    any_failed: bool,
}

/// 驱动器单例;只在主线程访问,互斥量承担借用约束。
static DRIVER: Mutex<Option<Driver>> = Mutex::new(None);

/// 驱动一帧;由 `ClientWindow::poll` 在事件泵与快照编码之后调用。
pub(crate) fn on_frame(ctx: &FrameContext<'_>) {
    if !enabled() {
        return;
    }
    let mut guard = DRIVER.lock().expect("spike 自驱动锁中毒");
    if guard.is_none() {
        *guard = Some(Driver::new());
    }
    if let Some(driver) = guard.as_mut() {
        driver.on_frame(ctx);
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
use events::{VK_A, VK_D, VK_S, VK_W};
#[cfg(test)]
use scenario::key_mask;
