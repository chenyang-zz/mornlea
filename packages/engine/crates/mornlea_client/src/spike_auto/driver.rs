use super::*;

impl Driver {
    pub(super) fn new() -> Self {
        let ops = plan_script();
        eprintln!(
            "mornlea spike auto: 自驱动档开启 arm={} 共 {} 条操作;窗口即将出现并接收合成输入,期间请勿触碰键鼠",
            arm_tag(),
            ops.len()
        );
        Self {
            started: Instant::now(),
            ops,
            pc: 0,
            wait: None,
            await_deadline: None,
            await_soft: false,
            base_taps: InputTaps::default(),
            base_obs: Observations::default(),
            cursor_x: 0.0,
            cursor_y: 0.0,
            cursor_centered: false,
            left_down: false,
            pending_click: None,
            next_request_id: 1,
            s1_records: Vec::new(),
            s2: [None, None],
            any_failed: false,
        }
    }

    /// 记录一条门禁断言结果。
    pub(super) fn record(&mut self, label: &str, passed: bool, detail: String) {
        if !passed {
            self.any_failed = true;
        }
        self.push_record(label, passed, true, detail);
    }

    /// 记录一条非门禁观察:照实展示,不参与判据与退出码。
    pub(super) fn record_note(&mut self, label: &str, passed: bool, detail: String) {
        self.push_record(label, passed, false, detail);
    }

    fn push_record(&mut self, label: &str, passed: bool, gating: bool, detail: String) {
        eprintln!(
            "mornlea spike auto: {}{} {} — {detail}",
            if passed { "PASS" } else { "FAIL" },
            if gating { "" } else { "(非门禁)" },
            label
        );
        self.s1_records.push(StepRecord {
            label: label.to_string(),
            passed,
            gating,
            detail,
        });
    }

    /// 驱动一帧。
    pub(super) fn on_frame(&mut self, ctx: &FrameContext<'_>) {
        let now = Instant::now();
        // 合成光标从窗口中心起算:窗口边缘的点击落在 AppKit 的 resize/
        // chrome 区域,不会进入内容视图,不能作为 hitTest 证据。
        if !self.cursor_centered && ctx.content_width > 1.0 {
            self.cursor_x = ctx.content_width / 2.0;
            self.cursor_y = ctx.content_height / 2.0;
            self.cursor_centered = true;
        }
        // 静默相位观察:穿透断言的分母(观察了多少帧游戏相位)。
        with_observations(note_quiet_frame);
        // 总时长兜底。
        if now.duration_since(self.started) > Duration::from_millis(TOTAL_TIMEOUT_MS) {
            self.finish(ctx, "总时长超限");
        }
        // 当前 Await 超时:按卡点落盘部分结果并退出。
        if let Some(deadline) = self.await_deadline
            && now >= deadline
        {
            let label = self.ops.get(self.pc).map_or("<unknown>", op_label);
            let detail = format!("等待超时,当前操作:{label}");
            if self.await_soft {
                self.record_note(label, false, detail);
                self.pc += 1;
                self.await_deadline = None;
                self.await_soft = false;
                return;
            }
            self.record(label, false, detail);
            self.finish(ctx, label);
        }
        // 定时等待:未到点本帧不做任何事;到点后按语义推进或重跑当前操作。
        if let Some((kind, at)) = self.wait {
            if now < at {
                return;
            }
            self.wait = None;
            if kind == WaitKind::Advance {
                // 等待本身就是这条操作的完成,推进到下一条;下一帧继续。
                self.pc += 1;
                self.await_deadline = None;
                return;
            }
        }
        for _ in 0..MAX_OPS_PER_FRAME {
            let Some(op) = self.ops.get(self.pc).cloned() else {
                self.finish(ctx, "脚本到达末尾");
            };
            match self.execute(&op, ctx, now) {
                Flow::Advance => {
                    self.pc += 1;
                    self.await_deadline = None;
                }
                Flow::SleepUntil(at) => {
                    self.wait = Some((WaitKind::Advance, at));
                    return;
                }
                Flow::RetryAt(at) => {
                    self.wait = Some((WaitKind::Retry, at));
                    return;
                }
                Flow::Await(deadline) => {
                    // 超时点在操作开始时确立,不得被后续帧顺延,否则条件
                    // 永不满足时脚本会无限等待。
                    if self.await_deadline.is_none() {
                        self.await_deadline = Some(deadline);
                    }
                    return;
                }
            }
        }
    }

    /// 注入「按文本查找启用按钮并 `.click()`」的脚本并等待页面回执。
    ///
    /// 页面可能尚未渲染(挂载后首帧),`{ok:false}` 与无回执都按 250ms 重试;
    /// 超时按卡点退出。
    pub(super) fn click_button(
        &mut self,
        ctx: &FrameContext<'_>,
        text: &'static str,
        label: &'static str,
        now: Instant,
    ) -> Flow {
        let Some(webview) = ctx.webview else {
            // WebView 尚未挂载:等它出现,超时按卡点退出。
            self.pending_click = None;
            return Flow::Await(now + Duration::from_millis(STEP_TIMEOUT_MS));
        };
        // 已在途:查回执。
        if let Some(pending) = &self.pending_click {
            let request = pending.request;
            let started = pending.started;
            match take_js_reply() {
                None => return Flow::RetryAt(now + Duration::from_millis(250)),
                Some(reply) => {
                    self.pending_click = None;
                    if !reply.ok {
                        // 求值失败(页面未就绪等):重试,共用同一超时点。
                        if now >= started + Duration::from_millis(STEP_TIMEOUT_MS) {
                            self.record(label, false, format!("页面求值失败: {}", reply.body));
                            self.finish(ctx, label);
                        }
                        eprintln!("mornlea spike auto: 求值失败,250ms 后重试({})", reply.body);
                        return Flow::RetryAt(now + Duration::from_millis(250));
                    }
                    // 回执归属校验:正文里的请求号不匹配说明是过期回执,
                    // 丢弃后继续等本次请求。
                    let echoed = serde_json::from_str::<serde_json::Value>(&reply.body)
                        .ok()
                        .and_then(|value| value.get("id").and_then(|id| id.as_u64()))
                        .map(|id| id as u32);
                    if echoed != Some(request) {
                        if now >= started + Duration::from_millis(STEP_TIMEOUT_MS) {
                            self.record(
                                label,
                                false,
                                format!(
                                    "回执请求号不符(期望 {request},收到 {echoed:?}): {}",
                                    reply.body
                                ),
                            );
                            self.finish(ctx, label);
                        }
                        eprintln!(
                            "mornlea spike auto: 回执请求号不符(期望 {request},收到 {echoed:?}),丢弃"
                        );
                        return Flow::RetryAt(now + Duration::from_millis(250));
                    }
                    match serde_json::from_str::<serde_json::Value>(&reply.body) {
                        Ok(value) if value.get("ok") == Some(&serde_json::json!(true)) => {
                            self.record(
                                label,
                                true,
                                format!(
                                    "selector={} text={} buttons={} viewport={}x{}",
                                    value
                                        .get("selector")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("?"),
                                    value.get("text").and_then(|v| v.as_str()).unwrap_or("?"),
                                    value.get("count").and_then(|v| v.as_u64()).unwrap_or(0),
                                    value.get("vw").and_then(|v| v.as_u64()).unwrap_or(0),
                                    value.get("vh").and_then(|v| v.as_u64()).unwrap_or(0)
                                ),
                            );
                            return Flow::Advance;
                        }
                        Ok(value) => {
                            if now >= started + Duration::from_millis(STEP_TIMEOUT_MS) {
                                self.record(
                                    label,
                                    false,
                                    format!("按钮未命中(自动进入游戏失败): {value}"),
                                );
                                self.finish(ctx, label);
                            }
                            eprintln!("mornlea spike auto: 按钮未命中,250ms 后重试 page={value}");
                            return Flow::RetryAt(now + Duration::from_millis(250));
                        }
                        Err(error) => {
                            self.record(
                                label,
                                false,
                                format!("回执不是 JSON: {error} body={}", reply.body),
                            );
                            return Flow::Advance;
                        }
                    }
                }
            }
        }
        // 首次注入。
        let request = self.next_request_id;
        self.next_request_id += 1;
        let script = click_button_script(request, text);
        eprintln!("mornlea spike auto: 注入按钮点击脚本 request={request} text={text}");
        webview.spike_evaluate(&script);
        self.pending_click = Some(PendingClick {
            request,
            started: now,
        });
        Flow::RetryAt(now + Duration::from_millis(250))
    }
}
