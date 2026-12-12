use super::*;

impl Driver {
    /// 汇总判据、写结果文件并退出进程。
    pub(super) fn finish(&mut self, ctx: &FrameContext<'_>, reason: &str) -> ! {
        let summary = build_summary(self, ctx, reason);
        eprintln!(
            "mornlea spike auto: 结束 arm={} reason={} s1 通过 {}/{} S2 完成 {}/2 上行泄漏 {}",
            summary.arm,
            reason,
            summary.s1_passed,
            summary.s1_total,
            summary.s2_done,
            summary.uplink_in_quiet_phase
        );
        write_results(&summary);
        let code = if summary.any_failed { 3 } else { 0 };
        // 先落盘再退出;spike 进程的退出路径不需要优雅收尾。
        std::process::exit(code);
    }
}

// ---------------------------------------------------------------------------
// 汇总与落盘
// ---------------------------------------------------------------------------

/// 一臂的验证结果汇总(落盘前在内存里成形)。
struct Summary {
    arm: &'static str,
    generated_at: String,
    host: HostInfo,
    /// content 尺寸(逻辑点),S2 口径的一部分。
    content_width: f64,
    content_height: f64,
    s1_records: Vec<StepRecord>,
    s1_passed: usize,
    s1_total: usize,
    s2_done: usize,
    s2_idle: Option<WindowStats>,
    s2_mining: Option<WindowStats>,
    uplink_in_quiet_phase: u64,
    uplink_total: u64,
    quiet_frames: u64,
    phase_flips: u64,
    outline_flips: u64,
    reason: String,
    any_failed: bool,
}

/// 机型/系统信息;命令不可用时如实标注 unknown。
#[derive(Debug, Clone)]
struct HostInfo {
    /// `sysctl -n machdep.cpu.brand_string`。
    cpu: String,
    /// `sw_vers -productVersion`。
    macos: String,
}

impl HostInfo {
    fn probe() -> Self {
        Self {
            cpu: command_output("sysctl", &["-n", "machdep.cpu.brand_string"]),
            macos: command_output("sw_vers", &["-productVersion"]),
        }
    }
}

/// 运行一条命令并取首行输出;失败返回 unknown。
fn command_output(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program)
        .args(args)
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

/// 从驱动器状态构造汇总。
fn build_summary(driver: &Driver, ctx: &FrameContext<'_>, reason: &str) -> Summary {
    let obs = observations_snapshot();
    // 门禁断言决定判据;非门禁观察(装配时长、device-event 分支、HUD 入流
    // 口径)照实展示但不推翻结论。
    let gating: Vec<_> = driver
        .s1_records
        .iter()
        .filter(|record| record.gating)
        .cloned()
        .collect();
    // S1 总判据:全部门禁断言通过,且游戏静默相位内桥上行事件始终为 0。
    let s1_clean = obs.uplink_in_quiet_phase == 0;
    let s1_passed = gating.iter().filter(|record| record.passed).count() + usize::from(s1_clean);
    let any_failed = driver.any_failed || !s1_clean;
    Summary {
        arm: arm_tag(),
        generated_at: iso_timestamp(),
        host: HostInfo::probe(),
        content_width: 0.0,
        content_height: 0.0,
        s1_records: driver.s1_records.clone(),
        s1_passed,
        s1_total: gating.len() + 1,
        s2_done: driver.s2.iter().filter(|stats| stats.is_some()).count(),
        s2_idle: driver.s2[0],
        s2_mining: driver.s2[1],
        uplink_in_quiet_phase: obs.uplink_in_quiet_phase,
        uplink_total: obs.uplink_total,
        quiet_frames: obs.quiet_frames,
        phase_flips: obs.phase_flips,
        outline_flips: obs.outline_flips,
        reason: reason.to_string(),
        any_failed,
    }
    .with_context(ctx)
}

/// 把窗口尺寸并入汇总;真实窗口的 content 预设是 S2 口径的一部分。
impl Summary {
    fn with_context(mut self, ctx: &FrameContext<'_>) -> Self {
        self.content_width = ctx.content_width;
        self.content_height = ctx.content_height;
        self
    }
}

/// ISO 8601 本地时间戳(秒精度);时钟倒退等异常时退化为空串。
fn iso_timestamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    // 只做 UTC 的固定偏移换算,足够标注执行时间;不引入时间库。
    let days = now / 86_400;
    let rest = now % 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        (rest % 3_600) / 60,
        rest % 60
    )
}

/// 天数 → 公历年月日(Howard Hinnant 的 civil_from_days 算法,公有领域)。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// 写 `spike-result.json`(跨臂合并)与 `spike-report.md`(按臂追加)。
fn write_results(summary: &Summary) {
    let dir = out_dir();
    if let Err(error) = write_result_json(&dir, summary) {
        eprintln!("mornlea spike auto: 结果 JSON 写入失败: {error}");
    }
    if let Err(error) = write_report_md(&dir, summary) {
        eprintln!("mornlea spike auto: 报告写入失败: {error}");
    }
}

/// 读旧 JSON、按臂 upsert、写回;旧内容不是合法 JSON 时整份重建并留痕。
fn write_result_json(dir: &Path, summary: &Summary) -> std::io::Result<()> {
    let path = dir.join(RESULT_JSON);
    let mut root: serde_json::Map<String, serde_json::Value> = match std::fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(serde_json::Value::Object(map)) => map,
            _ => {
                eprintln!("mornlea spike auto: 既有结果文件不可解析,重建 {path:?}");
                serde_json::Map::new()
            }
        },
        Err(_) => serde_json::Map::new(),
    };
    let arms = root
        .entry("arms")
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    if let Some(arms) = arms.as_object_mut() {
        arms.insert(summary.arm.to_string(), arm_record_json(summary));
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&root).unwrap_or_default())
}

/// 把一臂汇总转成结构化 JSON:臂位配置、S1 逐条 pass/fail、S2 两组四列统计。
///
/// serde 未入本 crate 依赖面(只有 serde_json),手工组装也便于把判据语义
/// (如 `s1Verdict`)与字段一一对应。
fn arm_record_json(summary: &Summary) -> serde_json::Value {
    let stats_json = |stats: &Option<WindowStats>| match stats {
        Some(stats) => serde_json::json!({
            "samples": stats.samples,
            "interval_us": {
                "mean": stats.interval_us.mean,
                "p50": stats.interval_us.p50,
                "p95": stats.interval_us.p95,
                "max": stats.interval_us.max,
            },
            "frame_us": {
                "mean": stats.frame_us.mean,
                "p50": stats.frame_us.p50,
                "p95": stats.frame_us.p95,
                "max": stats.frame_us.max,
            },
        }),
        None => serde_json::Value::Null,
    };
    serde_json::json!({
        "arm": summary.arm,
        "overlay": summary.arm,
        "fps_probe": crate::overlay_spike::frame_probe().is_some(),
        "generated_at": summary.generated_at,
        "host": { "cpu": summary.host.cpu, "macos": summary.host.macos },
        "content_size_pt": [summary.content_width, summary.content_height],
        "exit_reason": summary.reason,
        "s1": {
            "verdict": if summary.any_failed { "fail" } else { "pass" },
            "passed": summary.s1_passed,
            "total": summary.s1_total,
            "uplink_events_in_quiet_phase": summary.uplink_in_quiet_phase,
            "quiet_phase_frames": summary.quiet_frames,
            "phase_flips": summary.phase_flips,
            "outline_flips": summary.outline_flips,
            "steps": summary.s1_records.iter().map(|record| serde_json::json!({
                "label": record.label,
                "pass": record.passed,
                "detail": record.detail,
            })).collect::<Vec<_>>(),
        },
        "s2": {
            "idle": stats_json(&summary.s2_idle),
            "mining": stats_json(&summary.s2_mining),
        },
    })
}

/// 追加一节人读报告;文件不存在时先写表头。
fn write_report_md(dir: &Path, summary: &Summary) -> std::io::Result<()> {
    let path = dir.join(REPORT_MD);
    let mut out = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(_) => String::from("# GameOverlay spike 自驱动执行报告\n"),
    };
    out.push_str(&render_report_section(summary));
    std::fs::write(&path, out)
}

/// 生成单臂的报告小节(Markdown)。
fn render_report_section(summary: &Summary) -> String {
    let mut text = String::new();
    text.push_str(&format!(
        "\n## 臂位 `{}`(执行 {})\n\n- 机型/CPU:`{}`;macOS `{}`\n- 退出原因:`{}`\n\
         - content 尺寸:{:.0}×{:.0} pt;相位翻转 {} 次;静默相位观察 {} 帧\n\
         - 桥上行:总 {} 条;**静默相位内 {} 条**(GameOverlay 穿透断言要求 0)\n\
         - 目标方块轮廓翻转 {} 次(准星是否对上地形的间接证据)\n\n",
        summary.arm,
        summary.generated_at,
        summary.host.cpu,
        summary.host.macos,
        summary.reason,
        summary.content_width,
        summary.content_height,
        summary.phase_flips,
        summary.quiet_frames,
        summary.uplink_total,
        summary.uplink_in_quiet_phase,
        summary.outline_flips,
    ));

    text.push_str(&format!(
        "### S1 输入序列(通过 {}/{}{})\n\n| # | 断言 | 结果 | 依据 |\n| --- | --- | --- | --- |\n",
        summary.s1_passed,
        summary.s1_total,
        if summary.any_failed {
            "、判据不达成"
        } else {
            ""
        }
    ));
    for (index, record) in summary.s1_records.iter().enumerate() {
        text.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            index + 1,
            record.label.replace('|', "\\|"),
            if record.passed { "PASS" } else { "FAIL" },
            record.detail.replace('|', "\\|")
        ));
    }
    if summary.uplink_in_quiet_phase == 0 {
        text.push_str("\n静默相位内桥上行事件为 0:`GameOverlay` 不产生任何上行,穿透断言成立。\n");
    } else {
        text.push_str(&format!(
            "\n**静默相位内出现 {} 条桥上行事件**:WebView 参与了响应链,hitTest 分级不成立。\n",
            summary.uplink_in_quiet_phase
        ));
    }

    text.push_str("\n### S2 帧开销\n\n| 组 | samples | interval_us mean | interval_us p50 | interval_us p95 | interval_us max | frame_us mean | frame_us p50 | frame_us p95 | frame_us max |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n");
    for (label, stats) in [("idle", summary.s2_idle), ("mining", summary.s2_mining)] {
        match stats {
            Some(stats) => text.push_str(&format!(
                "| {label} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                stats.samples,
                stats.interval_us.mean,
                stats.interval_us.p50,
                stats.interval_us.p95,
                stats.interval_us.max,
                stats.frame_us.mean,
                stats.frame_us.p50,
                stats.frame_us.p95,
                stats.frame_us.max
            )),
            None => text.push_str(&format!(
                "| {label} | — 无数据(帧探针未开启或样本不足) | — | — | — | — | — | — | — | — |\n"
            )),
        }
    }
    text.push('\n');
    text
}
