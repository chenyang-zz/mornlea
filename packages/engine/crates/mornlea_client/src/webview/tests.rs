use super::{StateError, evaluate_state_script, state_wants_visible, state_wants_visible_parsed};
use crate::overlay::{OverlayMode, mode_for_phase, plan_transition};

/// 相位枚举全值覆盖:菜单族(menu/starting/loading/settings/paused)与
/// 叠加可见调试面板的游戏相位都要求 WebView 全参与,只有无 chrome 的
/// 游戏相位进入 GameOverlay。这是参与模式推导的唯一输入,漏一个相位值
/// 就会让该相位既没有 chrome 又吞输入。
#[test]
fn phase_visibility_covers_the_schema_phase_enum() {
    for phase in ["menu", "starting", "loading", "settings", "paused"] {
        assert!(
            state_wants_visible_parsed(phase, &serde_json::json!({"phase": phase})),
            "phase={phase} 必须全参与"
        );
    }
    assert!(!state_wants_visible_parsed(
        "game",
        &serde_json::json!({"phase": "game"})
    ));
    // debug.visible 叠加在游戏相位:调试面板需要键盘与指针,回到全参与。
    assert!(state_wants_visible_parsed(
        "game",
        &serde_json::json!({"phase": "game", "debug": {"visible": true}})
    ));
    // debug.visible 为 false 的游戏相位仍是 GameOverlay。
    assert!(!state_wants_visible_parsed(
        "game",
        &serde_json::json!({"phase": "game", "debug": {"visible": false}})
    ));
}

/// 浅校验的拒绝面:非 UTF-8、非 JSON、非对象、缺 phase、phase 非字符串
/// 一律 `Malformed`,绝不触碰运行态——这是「未知状态类型/非法 UTF-8
/// 被拒绝且不触碰呈现状态」契约在 Rust 侧的落点。
#[test]
fn malformed_state_is_rejected_without_touching_runtime() {
    assert_eq!(state_wants_visible(b"\xff\xfe"), Err(StateError::Malformed));
    assert_eq!(
        state_wants_visible(b"not json at all"),
        Err(StateError::Malformed)
    );
    assert_eq!(state_wants_visible(b"[1,2,3]"), Err(StateError::Malformed));
    assert_eq!(state_wants_visible(b"{}"), Err(StateError::Malformed));
    assert_eq!(
        state_wants_visible(br#"{"phase":7}"#),
        Err(StateError::Malformed)
    );
}

/// 未知相位字符串兜底为全参与(Menu):Rust 浅校验只认识「非 game 即
/// 菜单族」,schema 相位枚举新增值或大小写漂移时会先落到「WebView 全
/// 参与」这一侧——宁可让页面消费键盘,也不让未知相位进入 GameOverlay
/// 后既无 chrome 又吞输入。枚举值的合法性由 Go 组装侧与 TS 守卫的深
/// 校验承担,非法值在下行前就被拒绝。
#[test]
fn unknown_phase_falls_back_to_full_participation() {
    for phase in ["lobby", "GAME", "Game", "", "游戏", "game "] {
        let state = serde_json::json!({ "phase": phase });
        assert!(
            state_wants_visible_parsed(phase, &state),
            "phase={phase:?} 必须兜底为全参与"
        );
        assert_eq!(
            mode_for_phase(state_wants_visible_parsed(phase, &state)),
            OverlayMode::Menu,
            "phase={phase:?} 参与模式必须是 Menu"
        );
    }
}

/// hud 状态族的「Rust 半部」是**显式不校验**:下行状态在 Rust 侧只做
/// 相位浅校验(`phase` 存在与否 + `debug.visible`),不把 `uiState` 反
/// 序列化成类型,因此桥 schema 单源(`frontend/src/bridge/schema.json`)
/// 的 hudState 族钉值由 Go 组装侧与 TS 守卫承接,Rust 不另立类型钉值
/// ——上行信封那半部(`bridge` 的协议常量对 `$defs.uplinkEnvelope` 钉值)
/// 与本条合起来才是三端钉值中 Rust 侧的完整边界。本测试钉住该边界:
/// hud 族的字段值不参与参与模式推导,越界/未知 hud 字段也不改变相位判定。
#[test]
fn hud_family_stays_outside_the_rust_validation_surface() {
    // 相位判定只由 phase 字段决定,hud 内容(哪怕越界)不改变它。
    assert!(!state_wants_visible_parsed(
        "game",
        &serde_json::json!({"phase": "game", "hud": {"hotbar": {"selected": 99}}})
    ));
    assert!(state_wants_visible_parsed(
        "menu",
        &serde_json::json!({"phase": "menu", "hud": {"health": -1, "unknown": true}})
    ));
    // hud 族缺席与存在等价:字段缺席不构成 Malformed,浅校验面不扩大。
    assert_eq!(
        state_wants_visible(br#"{"phase":"game"}"#),
        state_wants_visible(br#"{"phase":"game","hud":{}}"#),
        "hud 族存在与否不得改变浅校验结果"
    );
}

/// 生产路径(无 spike 强制)下,参与模式完全由相位推导:菜单相位 →
/// Menu(隐藏动作表与既有行为一致),游戏相位 → GameOverlay(可见 +
/// 穿透 + 焦点归还 winit)。GameOverlay 态下状态求值必须继续,游戏相
/// 位的 HUD 下行才进得了页面。
#[test]
fn production_mode_follows_phase_and_keeps_game_phase_wired() {
    // 游戏相位:GameOverlay,视图不隐藏,状态持续下行(渲染接线的前提)。
    let mode = mode_for_phase(false);
    let transition = plan_transition(mode, false);
    assert_eq!(mode, OverlayMode::GameOverlay);
    assert!(!transition.hide_view, "GameOverlay 态必须持续合成");
    assert!(transition.hit_test_passthrough);
    assert!(transition.focus_game_view);

    // 菜单相位:Menu,既有行为逐项一致。
    let mode = mode_for_phase(true);
    let transition = plan_transition(mode, true);
    assert_eq!(mode, OverlayMode::Menu);
    assert!(!transition.hide_view);
    assert!(!transition.hit_test_passthrough);
    assert!(!transition.focus_game_view);
}

/// spike 遗留强制档位的语义收敛:强制档位只改「模式来源」,不新增动作
/// 语义——菜单相位下两态动作逐项一致,菜单 chrome 可点与模式无关。
/// 强制 Menu 的游戏相位即旧隐藏语义,已由
/// `crate::overlay::tests::menu_mode_reproduces_legacy_semantics` 钉住,
/// 这里不重复;强制 GameOverlay 与生产 GameOverlay 是同一个枚举值,共用
/// 同一张动作表,不构成独立断言。
#[test]
fn spike_forced_modes_converge_on_the_production_action_table() {
    for mode in [OverlayMode::Menu, OverlayMode::GameOverlay] {
        assert_eq!(
            plan_transition(mode, true),
            plan_transition(OverlayMode::Menu, true),
            "mode={mode:?}: 菜单相位动作必须与 Menu 态逐项一致"
        );
    }
}

/// 状态求值脚本必须把状态原文作为 JS 表达式内插(`window.mornlea.onState`
/// 的单一下行通道),并自带桥全局就绪重试;脚本形态变化会破坏页面桥约定。
#[test]
fn state_script_forwards_state_expression() {
    let script = evaluate_state_script(r#"{"phase":"menu"}"#);
    assert!(script.contains(r#"var s={"phase":"menu"};"#));
    assert!(script.contains("window.mornlea.onState(s)"));
    assert!(script.contains("setInterval"));
    assert!(script.ends_with("}})()"));
}

/// `evaluate_state` 的脚本是纯函数 [`evaluate_state_script`] 的产物;
/// 这里钉住脚本的自我重试边界:10 秒后放弃,不留给页面常驻定时器。
#[test]
fn state_script_retry_window_is_bounded() {
    let script = evaluate_state_script("{}");
    assert!(script.contains("10000"));
    assert!(script.contains("16"));
}
