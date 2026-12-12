use super::*;
#[test]
fn panels_and_free_cursor_own_input_but_keep_game_transparent() {
    for (kind, free) in [
        ("none", false),
        ("none", true),
        ("inventory", true),
        ("chest", true),
        ("character", true),
    ] {
        let state = serde_json::json!({"phase":"game","game":{"kind":kind,"cursorFree":free}});
        let participates = state_wants_visible_parsed("game", &state);
        assert_eq!(participates, free);
        let transition = crate::overlay::plan_transition(OverlayMode::GameOverlay, participates);
        assert!(!transition.hide_view);
        assert_eq!(transition.hit_test_passthrough, !free);
        assert_eq!(transition.focus_game_view, !free);
    }
}
