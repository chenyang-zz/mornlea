//! 菜单层桥的纯逻辑半部:上行事件信封的解析、校验与事件队列。
//!
//! 本模块刻意不依赖任何 WebKit 类型——WebView 只是信封的搬运工,真正的
//! 协议逻辑集中在这里,以便在不创建真实窗口/WebView 的单元测试中完整验证
//! 拒绝语义与保序语义。协议形状以单源
//! `packages/engine/crates/client_legacy/frontend/src/bridge/schema.json` 为权威:
//!
//! - 下行(Go → JS):Go 组装 `uiState` JSON,本 crate 只做相位浅校验后经
//!   `evaluateJavaScript` 转发(见 [`crate::webview`])。
//! - 上行(JS → Go):页面按 `uplinkEnvelope` 形状
//!   `{"v":1,"events":[...]}` postMessage;本模块校验 JSON 可解析、版本为 1、
//!   events 为非空对象数组,并把解析后的事件按产生顺序入队。更深一层的
//!   schema 校验(未知动作、字段越界等)由 Go 消费侧负责——Rust 侧深校验
//!   只会把同一套规则复制两份,任何漂移都会让合法载荷在半路被吞。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// 上行信封协议版本,与 schema.json `uplinkEnvelope.v` 逐值互钉。
pub const UPLINK_ENVELOPE_VERSION: u64 = 1;

/// 单次排空写出的最大事件数,与 schema `uplinkEnvelope.events.maxItems` 逐值互钉;
/// 积压超过该数时分多次排空,保证每次写出的信封本身都是 schema 合法信封。
pub const MAX_EVENTS_PER_DRAIN: usize = 64;

/// 每个渲染器最多积压的桥上行事件数。WebKit 页面是可信资产(仓库内嵌),
/// 该上限只是防热路径无界积压的护栏:超出时整份新信封被拒绝并丢弃,
/// 与既有「校验失败不留下部分输出」同一取舍。
pub const MAX_PENDING_EVENTS: usize = 4096;

/// 信封被拒绝的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvelopeError {
    /// 字节不是合法 UTF-8 或不是合法 JSON。
    Malformed,
    /// 顶层不是对象、版本字段缺失或不等于 [`UPLINK_ENVELOPE_VERSION`]。
    Version,
    /// events 缺失、不是数组、为空,或含非对象元素。
    Events,
    /// 入队会超出 [`MAX_PENDING_EVENTS`] 容量;队列保持不变。
    Capacity,
}

/// 单个渲染器持有的桥上行事件队列:按页面产生顺序保存已浅校验的事件
/// (`serde_json::Value`,恒为 JSON 对象),由渲染器的 `drain_ui_events`
/// 出口消费。
#[derive(Default)]
pub struct UiEventQueue {
    pending: VecDeque<serde_json::Value>,
}

/// 排空失败的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrainError {
    /// 调用方缓冲装不下本次完整信封;队列与缓冲均不变。
    Capacity,
}

impl UiEventQueue {
    /// 创建空队列。
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前积压事件数。
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// 报告队列是否为空;排空前调用方常以此决定零工作路径。
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// 解析一份上行信封并按序入队。校验只做协议最低层(可解析 + 版本 +
    /// 非空对象数组):拒绝时返回 [`EnvelopeError`] 且队列保持不变。
    pub fn enqueue_envelope(&mut self, bytes: &[u8]) -> Result<(), EnvelopeError> {
        let events = parse_envelope_events(bytes)?;
        if self.pending.len() + events.len() > MAX_PENDING_EVENTS {
            return Err(EnvelopeError::Capacity);
        }
        self.pending.extend(events);
        Ok(())
    }

    /// 把积压事件合并为一个版本化信封写进 `out`,返回写入字节数。
    ///
    /// - 空队列写 0 字节(调用方得到"无 UI 状态"的空结果)。
    /// - 单次至多写出 [`MAX_EVENTS_PER_DRAIN`] 条,余量留给下次排空;
    ///   事件按入队顺序出现,跨信封合并不重排。
    /// - `out` 装不下本次应写出的完整信封时返回容量错误,队列与 `out`
    ///   均不变——与旧 ABI「只有完整 batch 可装入才写入并清空」同一语义。
    pub fn drain_into(&mut self, out: &mut [u8]) -> Result<usize, DrainError> {
        if self.pending.is_empty() {
            return Ok(0);
        }
        let take = self.pending.len().min(MAX_EVENTS_PER_DRAIN);
        let batch: Vec<&serde_json::Value> = self.pending.range(..take).collect();
        let envelope = serde_json::json!({ "v": UPLINK_ENVELOPE_VERSION, "events": batch });
        let bytes = serde_json::to_vec(&envelope).map_err(|_| DrainError::Capacity)?;
        if bytes.len() > out.len() {
            return Err(DrainError::Capacity);
        }
        out[..bytes.len()].copy_from_slice(&bytes);
        self.pending.drain(..take);
        Ok(bytes.len())
    }
}

/// 把信封的 `events` 数组整体解析为浅校验过的事件列表。
///
/// 页面真正发送的是 JS 对象;WebKit 经 `WKScriptMessage.body` 交给宿主后,
/// 宿主用 `NSJSONSerialization` 还原为 JSON 字节再交到这里,因此这里总是
/// 处理标准 JSON 文本。
fn parse_envelope_events(bytes: &[u8]) -> Result<Vec<serde_json::Value>, EnvelopeError> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| EnvelopeError::Malformed)?;
    let object = value.as_object().ok_or(EnvelopeError::Malformed)?;
    match object.get("v") {
        Some(serde_json::Value::Number(number))
            if number.as_u64() == Some(UPLINK_ENVELOPE_VERSION) => {}
        _ => return Err(EnvelopeError::Version),
    }
    let Some(events) = object.get("events").and_then(|events| events.as_array()) else {
        return Err(EnvelopeError::Events);
    };
    if events.is_empty() || events.iter().any(|event| !event.is_object()) {
        return Err(EnvelopeError::Events);
    }
    if events.iter().any(|event| {
        event.get("type").and_then(|v| v.as_str()) == Some("game-action")
            && !valid_game_action(event)
    }) {
        return Err(EnvelopeError::Events);
    }
    Ok(events.clone())
}

/// 游戏上行先在原生桥拒绝额外字段与越界索引，Go 再校验视图身份。
fn valid_game_action(event: &serde_json::Value) -> bool {
    let Some(object) = event.as_object() else {
        return false;
    };
    let token = event.get("token").and_then(|v| v.as_u64());
    if !token.is_some_and(|v| v > 0 && v <= 9_007_199_254_740_991) {
        return false;
    }
    let mut keys = vec!["type", "token", "op"];
    let limit = match event.get("op").and_then(|v| v.as_str()) {
        Some("close" | "capture" | "inventory" | "character" | "take-output") => None,
        Some("hotbar") => Some(8),
        Some("recipe") => Some(9),
        Some("slot") => {
            keys.push("area");
            keys.push("button");
            keys.push("shift");
            // 槽位操作必携按键类型与 Shift 修饰位:分堆/快捷搬运的语义分派
            // 依赖这两个字段,缺失或非法值在此整包拒绝(旧字段集同拒)。
            if !event
                .get("button")
                .and_then(|v| v.as_str())
                .is_some_and(|button| button == "left" || button == "right")
            {
                return false;
            }
            if event.get("shift").and_then(|v| v.as_bool()).is_none() {
                return false;
            }
            match event.get("area").and_then(|v| v.as_str()) {
                Some("inventory") => Some(35),
                Some("crafting") => Some(8),
                Some("chest") => Some(26),
                Some("furnace") => Some(2),
                _ => return false,
            }
        }
        // A whole-stack drop uses the slot-click bounds for its single endpoint and has no button fields.
        Some("drop") => {
            keys.push("area");
            match event.get("area").and_then(|v| v.as_str()) {
                Some("inventory") => Some(35),
                Some("crafting") => Some(8),
                Some("chest") => Some(26),
                Some("furnace") => Some(2),
                _ => return false,
            }
        }
        // A drag move validates both endpoint areas and indices independently and permits cross-area moves.
        Some("dragMove") => {
            keys.push("fromArea");
            keys.push("fromIndex");
            keys.push("toArea");
            keys.push("toIndex");
            for (area_key, index_key) in [("fromArea", "fromIndex"), ("toArea", "toIndex")] {
                let end_limit = match event.get(area_key).and_then(|v| v.as_str()) {
                    Some("inventory") => 35,
                    Some("crafting") => 8,
                    Some("chest") => 26,
                    Some("furnace") => 2,
                    _ => return false,
                };
                if !event
                    .get(index_key)
                    .and_then(|v| v.as_u64())
                    .is_some_and(|v| v <= end_limit)
                {
                    return false;
                }
            }
            None
        }
        _ => return false,
    };
    if let Some(limit) = limit {
        keys.push("index");
        if !event
            .get("index")
            .and_then(|v| v.as_u64())
            .is_some_and(|v| v <= limit)
        {
            return false;
        }
    }
    object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
}

/// 跨线程共享的队列句柄:WebKit 回调(主线程)与渲染器排空(同一主线程)
/// 之间只隔着一把无竞争的锁。互斥量保证协议回调与 FFI 排空即使在意外的
/// 线程组合下也不会撕裂队列。
#[derive(Default, Clone)]
pub struct SharedUiEventQueue(Arc<Mutex<UiEventQueue>>);

/// 进程级桥事件队列单例:WebView 挂在窗口侧,而上行事件的既有排空出口
/// (`drain_ui_events`)在渲染器句柄上,两侧经本单例交汇;benchmark/capture
/// 进程从不创建 WebView,队列恒空,零参与语义天然成立。
static SHARED_QUEUE: std::sync::OnceLock<SharedUiEventQueue> = std::sync::OnceLock::new();

/// 返回进程级桥事件队列单例。
pub fn shared_queue() -> &'static SharedUiEventQueue {
    SHARED_QUEUE.get_or_init(SharedUiEventQueue::new)
}

impl SharedUiEventQueue {
    /// 创建空队列句柄。
    pub fn new() -> Self {
        Self::default()
    }

    /// 解析并按序入队一份信封;拒绝时队列不变。
    pub fn enqueue_envelope(&self, bytes: &[u8]) -> Result<(), EnvelopeError> {
        self.0
            .lock()
            .expect("桥事件队列锁中毒")
            .enqueue_envelope(bytes)
    }

    /// 排空到 `out`,语义同 [`UiEventQueue::drain_into`]。
    pub fn drain_into(&self, out: &mut [u8]) -> Result<usize, DrainError> {
        self.0.lock().expect("桥事件队列锁中毒").drain_into(out)
    }

    /// 当前积压事件数;测试与零参与断言用。
    pub fn len(&self) -> usize {
        self.0.lock().expect("桥事件队列锁中毒").len()
    }

    /// 报告队列是否为空。
    pub fn is_empty(&self) -> bool {
        self.0.lock().expect("桥事件队列锁中毒").is_empty()
    }
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bridge_game_action_tests.rs"]
mod game_action_tests;
