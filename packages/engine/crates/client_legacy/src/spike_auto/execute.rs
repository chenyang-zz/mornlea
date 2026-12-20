use super::*;

impl Driver {
    /// 执行单条操作。
    pub(super) fn execute(&mut self, op: &Op, ctx: &FrameContext<'_>, now: Instant) -> Flow {
        match op {
            Op::Mark => {
                self.base_taps = ctx.taps;
                self.base_obs = observations_snapshot();
                Flow::Advance
            }
            Op::Sleep { ms } => Flow::SleepUntil(now + Duration::from_millis(*ms)),
            Op::Key { vk, text, down } => {
                // SAFETY: 主线程(FFI 窗口出口约束);事件立即投递。
                let posted = unsafe { post_key_event(*vk, text, *down, ctx.window_number) };
                if !posted {
                    self.record("post:key", false, "NSEvent 构造或投递失败".to_string());
                }
                Flow::Advance
            }
            Op::Mouse { primary, down } => {
                if *primary {
                    self.left_down = *down;
                }
                let event_type = match (*primary, *down) {
                    (true, true) => EVENT_LEFT_MOUSE_DOWN,
                    (true, false) => EVENT_LEFT_MOUSE_UP,
                    (false, true) => EVENT_RIGHT_MOUSE_DOWN,
                    (false, false) => EVENT_RIGHT_MOUSE_UP,
                };
                // SAFETY: 主线程;事件立即投递。
                let posted = unsafe {
                    post_mouse_event(
                        event_type,
                        NSPoint::new(self.cursor_x, self.cursor_y),
                        1,
                        ctx.window_number,
                    )
                };
                if !posted {
                    self.record("post:mouse", false, "NSEvent 构造或投递失败".to_string());
                }
                Flow::Advance
            }
            Op::MouseDelta { dx, dy } => {
                self.cursor_x += dx;
                self.cursor_y += dy;
                // 按住左键期间真实硬件产生的是 LeftMouseDragged;其余走
                // MouseMoved,覆盖 winit 的同一条 device-event 分发分支。
                let event_type = if self.left_down {
                    EVENT_LEFT_MOUSE_DRAGGED
                } else {
                    EVENT_MOUSE_MOVED
                };
                // SAFETY: 主线程;事件立即投递。
                let posted = unsafe {
                    post_mouse_event(
                        event_type,
                        NSPoint::new(self.cursor_x, self.cursor_y),
                        0,
                        ctx.window_number,
                    )
                };
                if !posted {
                    self.record(
                        "post:mouse-delta",
                        false,
                        "NSEvent 构造或投递失败".to_string(),
                    );
                }
                Flow::Advance
            }
            Op::AwaitPhase {
                visible,
                timeout_ms,
                label,
                soft,
            } => {
                let obs = observations_snapshot();
                if obs.phase_wants_visible == Some(*visible) {
                    self.record(label, true, format!("相位已达 wants_visible={visible}"));
                    return Flow::Advance;
                }
                self.await_soft = *soft;
                Flow::Await(now + Duration::from_millis(*timeout_ms))
            }
            Op::ClickButton { text, label } => self.click_button(ctx, text, label, now),
            Op::ExpectKeys { mask, label } => {
                let delta = ctx.taps.delta_since(self.base_taps);
                // 掩码取累计值(重复按键在第二轮的增量掩码恒为 0),事件数取
                // 增量:前者证明「按的是这些键」,后者证明「本步骤内确实发生」。
                let taps = &ctx.taps;
                let missing_down = mask & !taps.key_down_mask;
                let missing_up = mask & !taps.key_up_mask;
                let passed = missing_down == 0 && missing_up == 0;
                self.record(
                    label,
                    passed,
                    format!(
                        "expect={mask:#x} down_mask={:#x} up_mask={:#x} events(down=+{},up=+{})",
                        taps.key_down_mask,
                        taps.key_up_mask,
                        delta.key_down_events,
                        delta.key_up_events
                    ),
                );
                Flow::Advance
            }
            Op::ExpectChars { at_least, label } => {
                let delta = ctx.taps.delta_since(self.base_taps);
                self.record(
                    label,
                    delta.chars >= *at_least,
                    format!("chars={} expect>={at_least}", delta.chars),
                );
                Flow::Advance
            }
            Op::ExpectMouse {
                primary,
                secondary,
                label,
            } => {
                let delta = ctx.taps.delta_since(self.base_taps);
                let mut detail = Vec::new();
                let mut passed = true;
                for (name, want, press, release, total) in [
                    (
                        "primary",
                        *primary,
                        delta.primary_press,
                        delta.primary_release,
                        ctx.taps.primary_press,
                    ),
                    (
                        "secondary",
                        *secondary,
                        delta.secondary_press,
                        delta.secondary_release,
                        ctx.taps.secondary_press,
                    ),
                ] {
                    let Some(want) = want else { continue };
                    detail.push(format!(
                        "{name} press=+{press} release=+{release} (total={total})"
                    ));
                    if want && (press == 0 || release == 0) {
                        passed = false;
                    }
                }
                self.record(label, passed, detail.join(", "));
                Flow::Advance
            }
            Op::ExpectMouseDelta { min_abs, label } => {
                let delta = ctx.taps.delta_since(self.base_taps);
                let abs = delta.mouse_delta_x.abs() + delta.mouse_delta_y.abs();
                self.record_note(
                    label,
                    delta.mouse_delta_events > 0 && abs >= *min_abs,
                    format!(
                        "delta_events={} |dx|+|dy|={abs:.1} expect_events>0 expect_abs>={min_abs} \
                         (非门禁:device-event 在 NSApplication 级分发,不经过 WebView hitTest)",
                        delta.mouse_delta_events
                    ),
                );
                Flow::Advance
            }
            Op::ExpectHudChange { min_changes, label } => {
                let obs = observations_snapshot();
                let changes = obs.hud_changes.saturating_sub(self.base_obs.hud_changes);
                self.record(
                    label,
                    changes >= *min_changes,
                    format!("hud_changes={changes} hud_bytes={}", obs.hud_bytes),
                );
                Flow::Advance
            }
            Op::ObserveOutline { label } => {
                let obs = observations_snapshot();
                let flips = obs
                    .outline_flips
                    .saturating_sub(self.base_obs.outline_flips);
                self.record_note(
                    label,
                    flips > 0,
                    format!(
                        "outline_flips=+{flips} present={} (非门禁:合成位移无法驱动视角时仅作佐证)",
                        obs.outline_present
                    ),
                );
                Flow::Advance
            }
            Op::ObserveSecondary { label } => {
                let delta = ctx.taps.delta_since(self.base_taps);
                self.record_note(
                    label,
                    delta.secondary_press > 0 && delta.secondary_release > 0,
                    format!(
                        "secondary press=+{} release=+{} (total={}) (非门禁:合成右键未进入 responder 链,三臂一致)",
                        delta.secondary_press,
                        delta.secondary_release,
                        ctx.taps.secondary_press
                    ),
                );
                Flow::Advance
            }
            Op::ObserveHud { label } => {
                let obs = observations_snapshot();
                let changes = obs.hud_changes.saturating_sub(self.base_obs.hud_changes);
                self.record_note(
                    label,
                    changes > 0,
                    format!(
                        "hud_changes=+{changes} hud_bytes={} (非门禁:采掘条与弹条入流受装配进度影响)",
                        obs.hud_bytes
                    ),
                );
                Flow::Advance
            }
            Op::ExpectUplinkQuiet => {
                let obs = observations_snapshot();
                let leaked = obs
                    .uplink_in_quiet_phase
                    .saturating_sub(self.base_obs.uplink_in_quiet_phase);
                self.record(
                    "uplink:静默相位内桥上行事件为 0",
                    leaked == 0,
                    format!(
                        "leaked={leaked} quiet_frames={} uplink_total={}",
                        obs.quiet_frames.saturating_sub(self.base_obs.quiet_frames),
                        obs.uplink_total
                    ),
                );
                Flow::Advance
            }
            Op::S2Begin { group } => match crate::overlay_spike::frame_probe() {
                Some(probe) => {
                    probe.begin_steady_window();
                    Flow::Advance
                }
                None => {
                    self.record(
                        group.label(),
                        false,
                        "帧探针未开启(MORNLEA_SPIKE_FPS 未设置),该组无 S2 数据".to_string(),
                    );
                    Flow::Advance
                }
            },
            Op::S2End { group } => {
                let stats =
                    crate::overlay_spike::frame_probe().and_then(|probe| probe.window_stats());
                match stats {
                    Some(stats) => {
                        eprintln!(
                            "mornlea spike auto: S2[{}] frames={} frame_us(mean={} p95={}) \
                             interval_us(mean={} p95={})",
                            group.label(),
                            stats.samples,
                            stats.frame_us.mean,
                            stats.frame_us.p95,
                            stats.interval_us.mean,
                            stats.interval_us.p95
                        );
                        self.s2[group.index()] = Some(stats);
                    }
                    None => self.record(
                        group.label(),
                        false,
                        "S2 稳态窗口样本不足(帧探针未开启或采样过少)".to_string(),
                    ),
                }
                Flow::Advance
            }
            Op::Finish => {
                self.finish(ctx, "脚本完成");
            }
        }
    }
}
