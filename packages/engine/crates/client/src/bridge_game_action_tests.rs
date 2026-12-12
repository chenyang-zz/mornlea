use super::*;
#[test]
fn invalid_game_actions_never_enter_queue() {
    for event in [
        serde_json::json!({"type":"game-action","token":1,"op":"slot","area":"inventory","index":36,"button":"left","shift":false}),
        serde_json::json!({"type":"game-action","token":1,"op":"close","index":0}),
        serde_json::json!({"type":"game-action","token":0,"op":"close"}),
        // 旧字段集（缺按键语义）被新 schema 拒绝属预期，前端与 Go 同批发布。
        serde_json::json!({"type":"game-action","token":1,"op":"slot","area":"inventory","index":0}),
        serde_json::json!({"type":"game-action","token":1,"op":"slot","area":"inventory","index":0,"button":"left"}),
        serde_json::json!({"type":"game-action","token":1,"op":"slot","area":"inventory","index":0,"shift":false}),
        serde_json::json!({"type":"game-action","token":1,"op":"slot","area":"inventory","index":0,"button":"middle","shift":false}),
        serde_json::json!({"type":"game-action","token":1,"op":"slot","area":"inventory","index":0,"button":"left","shift":"false"}),
        // Drops reject missing fields, unknown areas, and area-specific index overflow.
        serde_json::json!({"type":"game-action","token":1,"op":"drop","area":"inventory"}),
        serde_json::json!({"type":"game-action","token":1,"op":"drop","area":"output","index":0}),
        serde_json::json!({"type":"game-action","token":1,"op":"drop","area":"inventory","index":36}),
        serde_json::json!({"type":"game-action","token":1,"op":"drop","area":"inventory","index":0,"button":"left"}),
        // Drag moves reject missing endpoints, unknown areas, and area-specific index overflow.
        serde_json::json!({"type":"game-action","token":1,"op":"dragMove","fromArea":"inventory","fromIndex":0,"toArea":"inventory"}),
        serde_json::json!({"type":"game-action","token":1,"op":"dragMove","fromArea":"output","fromIndex":0,"toArea":"inventory","toIndex":0}),
        serde_json::json!({"type":"game-action","token":1,"op":"dragMove","fromArea":"inventory","fromIndex":36,"toArea":"inventory","toIndex":0}),
        serde_json::json!({"type":"game-action","token":1,"op":"dragMove","fromArea":"inventory","fromIndex":0,"toArea":"chest","toIndex":27}),
    ] {
        let mut queue = UiEventQueue::new();
        let data = serde_json::to_vec(&serde_json::json!({"v":1,"events":[event]})).unwrap();
        assert!(queue.enqueue_envelope(&data).is_err());
        assert!(queue.is_empty());
    }
}

/// 槽位事件的按键语义字段（`button`/`shift`）必须能过原生桥浅校验进入
/// 队列——否则分堆/快捷搬运的合法载荷会在半路被吞，Go 永远收不到。
/// The same rule covers `drop` and `dragMove`: rejection invalidates the entire envelope.
#[test]
fn slot_pointer_semantics_enter_queue() {
    for event in [
        serde_json::json!({"type":"game-action","token":1,"op":"slot","area":"inventory","index":0,"button":"left","shift":false}),
        serde_json::json!({"type":"game-action","token":1,"op":"slot","area":"furnace","index":2,"button":"right","shift":true}),
        serde_json::json!({"type":"game-action","token":1,"op":"slot","area":"chest","index":26,"button":"right","shift":true}),
        serde_json::json!({"type":"game-action","token":1,"op":"drop","area":"chest","index":26}),
        serde_json::json!({"type":"game-action","token":1,"op":"drop","area":"inventory","index":35}),
        serde_json::json!({"type":"game-action","token":1,"op":"dragMove","fromArea":"inventory","fromIndex":35,"toArea":"crafting","toIndex":8}),
        serde_json::json!({"type":"game-action","token":1,"op":"dragMove","fromArea":"chest","fromIndex":26,"toArea":"furnace","toIndex":2}),
    ] {
        let mut queue = UiEventQueue::new();
        let data = serde_json::to_vec(&serde_json::json!({"v":1,"events":[event]})).unwrap();
        assert!(queue.enqueue_envelope(&data).is_ok());
        assert_eq!(queue.len(), 1);
    }
}
