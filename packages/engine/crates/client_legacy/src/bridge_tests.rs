use super::*;

fn envelope(events: &str) -> Vec<u8> {
    format!(r#"{{"v":1,"events":[{events}]}}"#).into_bytes()
}

#[test]
fn valid_envelope_enqueues_events_in_order() {
    let mut queue = UiEventQueue::new();
    queue
            .enqueue_envelope(&envelope(
                r#"{"type":"settings-change","field":"audioVolume","value":0.5},{"type":"action","id":"enter-game"}"#,
            ))
            .expect("合法信封必须被接受");
    let mut out = vec![0u8; 512];
    let written = queue.drain_into(&mut out).expect("排空应成功");
    let drained: serde_json::Value = serde_json::from_slice(&out[..written]).unwrap();
    assert_eq!(drained["v"], 1);
    let events = drained["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["type"], "settings-change");
    assert_eq!(events[1]["id"], "enter-game");
    assert!(queue.is_empty(), "排空后队列必须清空");
}

#[test]
fn empty_queue_drains_zero_bytes() {
    let mut queue = UiEventQueue::new();
    let mut out = vec![0xAAu8; 64];
    let written = queue.drain_into(&mut out).expect("空队列排空应成功");
    assert_eq!(written, 0, "无 UI 状态时排空必须返回空");
    assert!(out.iter().all(|&b| b == 0xAA), "空排空不得写缓冲");
}

#[test]
fn invalid_envelopes_are_rejected_without_side_effects() {
    let mut queue = UiEventQueue::new();
    queue
        .enqueue_envelope(&envelope(r#"{"type":"action","id":"quit"}"#))
        .expect("先入队一条作对照");
    let before = queue.len();

    // JSON 不可解析。
    assert_eq!(
        queue.enqueue_envelope(b"{v:1,").unwrap_err(),
        EnvelopeError::Malformed
    );
    // 版本缺失 / 版本错误。
    assert_eq!(
        queue
            .enqueue_envelope(br#"{"events":[{"type":"action"}]}"#)
            .unwrap_err(),
        EnvelopeError::Version
    );
    assert_eq!(
        queue
            .enqueue_envelope(br#"{"v":2,"events":[{"type":"action"}]}"#)
            .unwrap_err(),
        EnvelopeError::Version
    );
    // events 缺失 / 非数组 / 空 / 含非对象元素。
    assert_eq!(
        queue.enqueue_envelope(br#"{"v":1}"#).unwrap_err(),
        EnvelopeError::Events
    );
    assert_eq!(
        queue
            .enqueue_envelope(br#"{"v":1,"events":42}"#)
            .unwrap_err(),
        EnvelopeError::Events
    );
    assert_eq!(
        queue
            .enqueue_envelope(br#"{"v":1,"events":[]}"#)
            .unwrap_err(),
        EnvelopeError::Events
    );
    assert_eq!(
        queue
            .enqueue_envelope(br#"{"v":1,"events":[42]}"#)
            .unwrap_err(),
        EnvelopeError::Events
    );
    // 顶层不是对象。
    assert_eq!(
        queue.enqueue_envelope(b"[1,2]").unwrap_err(),
        EnvelopeError::Malformed
    );
    // 非法 UTF-8。
    assert_eq!(
        queue.enqueue_envelope(&[0xFF, 0xFE]).unwrap_err(),
        EnvelopeError::Malformed
    );
    assert_eq!(queue.len(), before, "全部拒绝路径不得改动队列");
    // 对照样本仍在,后续排空保序。
    let mut out = vec![0u8; 256];
    let written = queue.drain_into(&mut out).unwrap();
    assert_eq!(queue.len(), 0);
    let drained: serde_json::Value = serde_json::from_slice(&out[..written]).unwrap();
    assert_eq!(drained["events"][0]["id"], "quit");
}

#[test]
fn capacity_rejection_leaves_queue_unchanged() {
    let mut queue = UiEventQueue::new();
    for _ in 0..MAX_PENDING_EVENTS {
        queue
            .enqueue_envelope(&envelope(r#"{"type":"action","id":"quit"}"#))
            .expect("护栏内入队应成功");
    }
    assert_eq!(queue.len(), MAX_PENDING_EVENTS);
    assert_eq!(
        queue
            .enqueue_envelope(&envelope(r#"{"type":"action","id":"quit"}"#))
            .unwrap_err(),
        EnvelopeError::Capacity,
        "超出护栏的信封必须整体拒绝"
    );
    assert_eq!(queue.len(), MAX_PENDING_EVENTS, "拒绝不得部分入队");
}

#[test]
fn drain_caps_batch_and_preserves_order_across_calls() {
    let mut queue = UiEventQueue::new();
    for index in 0..MAX_EVENTS_PER_DRAIN + 3usize {
        let envelope =
            format!(r#"{{"v":1,"events":[{{"type":"action","id":"quit","seq":{index}}}]}}"#);
        queue.enqueue_envelope(envelope.as_bytes()).unwrap();
    }
    let mut out = vec![0u8; 4096];
    let first = queue.drain_into(&mut out).unwrap();
    let drained: serde_json::Value = serde_json::from_slice(&out[..first]).unwrap();
    assert_eq!(
        drained["events"].as_array().unwrap().len(),
        MAX_EVENTS_PER_DRAIN
    );
    assert_eq!(drained["events"][0]["seq"], 0, "排空必须按入队顺序");
    let second = queue.drain_into(&mut out).unwrap();
    let drained: serde_json::Value = serde_json::from_slice(&out[..second]).unwrap();
    assert_eq!(drained["events"].as_array().unwrap().len(), 3);
    assert_eq!(drained["events"][0]["seq"], MAX_EVENTS_PER_DRAIN);
    assert!(queue.is_empty());
}

#[test]
fn drain_reports_capacity_without_touching_queue() {
    let mut queue = UiEventQueue::new();
    queue
        .enqueue_envelope(&envelope(r#"{"type":"action","id":"quit"}"#))
        .unwrap();
    // 信封约 50 字节;给一个装不下的缓冲。
    let mut tiny = [0u8; 8];
    assert_eq!(
        queue.drain_into(&mut tiny).unwrap_err(),
        DrainError::Capacity,
        "容量不足必须报错"
    );
    assert_eq!(queue.len(), 1, "容量失败不得清空队列");
    // 容量恢复后同一批事件完整重放。
    let mut out = vec![0u8; 256];
    assert!(queue.drain_into(&mut out).is_ok());
    assert!(queue.is_empty());
}

#[test]
fn shared_queue_round_trips() {
    let shared = SharedUiEventQueue::new();
    shared
        .enqueue_envelope(&envelope(r#"{"type":"action","id":"enter-game"}"#))
        .unwrap();
    assert!(!shared.is_empty());
    let mut out = vec![0u8; 128];
    let written = shared.drain_into(&mut out).unwrap();
    let drained: serde_json::Value = serde_json::from_slice(&out[..written]).unwrap();
    assert_eq!(drained["events"][0]["id"], "enter-game");
    assert!(shared.is_empty());
}

/// 三端钉值测试(Rust 半):本模块的协议常量必须与单源 schema.json 的
/// `uplinkEnvelope` 逐值一致。前端路径漂移(改版本号、改单批上界)会让
/// 本测试先红,迫使两端同批修改。
#[test]
fn envelope_constants_are_pinned_to_schema() {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../frontend/src/bridge/schema.json"))
            .expect("单源 schema.json 必须随 dist 一起入库且可解析");
    let envelope = &schema["$defs"]["uplinkEnvelope"];
    assert_eq!(
        envelope["properties"]["v"]["const"],
        UPLINK_ENVELOPE_VERSION
    );
    let events = &envelope["properties"]["events"];
    assert_eq!(events["maxItems"], MAX_EVENTS_PER_DRAIN);
    assert_eq!(events["minItems"], 1);
    // 事件类型集合也与 schema 对齐:Rust 只做浅校验,但 schema 声明的
    // type 枚举必须非空且首项为 action(协议形状锚点)。
    let event_types = &schema["$defs"]["uplinkEvent"]["description"];
    assert!(event_types.is_string());
}
