use super::*;

/// 借出观察快照;尚无任何观察时返回默认值(只发生在首个驱动帧之前)。
pub(super) fn observations_snapshot() -> Observations {
    OBSERVATIONS
        .lock()
        .expect("spike 自驱动观察锁中毒")
        .clone()
        .unwrap_or_default()
}

pub(super) fn with_observations(f: impl FnOnce(&mut Observations)) {
    let mut guard = OBSERVATIONS.lock().expect("spike 自驱动观察锁中毒");
    f(guard.get_or_insert_with(Observations::default));
}

/// 记录一次下行相位;由 `ClientWindow::push_ui_state` 在每次下行推送时调用。
pub(crate) fn note_phase(wants_visible: bool) {
    if !enabled() {
        return;
    }
    with_observations(|obs| {
        if obs
            .phase_wants_visible
            .is_some_and(|previous| previous != wants_visible)
        {
            obs.phase_flips += 1;
        }
        obs.phase_wants_visible = Some(wants_visible);
    });
}

/// 记录一批到达桥的原始上行信封;由 `webview` 的脚本消息回调调用。
///
/// 只有自驱动档开启才解析(统计批内事件数);信封是否被接受由桥的入队
/// 返回值决定,这里只统计到达数,静默相位内的到达即穿透断言的异常信号。
pub(crate) fn note_uplink_envelope(bytes: &[u8]) {
    if !enabled() {
        return;
    }
    let events = serde_json::from_slice::<serde_json::Value>(bytes)
        .ok()
        .and_then(|value| {
            value
                .get("events")
                .and_then(|events| events.as_array())
                .cloned()
        })
        .map(|events| events.len())
        .unwrap_or(0);
    if events == 0 {
        return;
    }
    with_observations(|obs| {
        obs.uplink_total += events as u64;
        // 暂停覆盖层可见时,Esc 由页面侧键盘路由回传 pause-back,属合法上行;
        // 只有静默相位(WebView 不参与响应链)的上行才是 GameOverlay 穿透
        // 断言要抓的异常。
        if obs.phase_wants_visible == Some(false) {
            obs.uplink_in_quiet_phase += events as u64;
        }
    });
}

/// 记录一帧的 HUD 顶点流字节数;由渲染器的帧入口调用。
pub(crate) fn note_hud(bytes: usize) {
    if !enabled() {
        return;
    }
    with_observations(|obs| {
        let bytes = bytes as u64;
        if obs.hud_bytes != bytes {
            obs.hud_changes += 1;
        }
        obs.hud_bytes = bytes;
    });
}

/// 记录一帧是否绘制目标方块轮廓;与 [`note_hud`] 同一调用点。
pub(crate) fn note_outline(present: bool) {
    if !enabled() {
        return;
    }
    with_observations(|obs| {
        if obs.outline_present != present {
            obs.outline_flips += 1;
        }
        obs.outline_present = present;
    });
}

/// 每帧的静默相位观察计数;由驱动帧入口调用(非静默相位不计)。
pub(super) fn note_quiet_frame(obs: &mut Observations) {
    if obs.phase_wants_visible == Some(false) {
        obs.quiet_frames += 1;
    }
}
