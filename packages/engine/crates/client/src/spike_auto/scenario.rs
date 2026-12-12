use super::*;

/// 生成整条验证脚本。两条 S1 轮次内容一致,用于验证两态切换后行为不变;
/// 菜单两态回环放在所有测量之后,即便失败也不污染 S1/S2 数据。
pub(super) fn plan_script() -> Vec<Op> {
    let mut ops = vec![
        // —— 自动进入游戏(真实 React onClick → 桥上行 → Go 装配)——
        Op::Mark,
        Op::ClickButton {
            text: "进入游戏",
            label: "menu:点击进入游戏",
        },
        Op::AwaitPhase {
            visible: false,
            timeout_ms: ASSEMBLY_TIMEOUT_MS,
            label: "assembly:进入游戏相位(世界装配完成)",
            soft: false,
        },
        Op::Sleep { ms: 1_500 },
        Op::Mark,
    ];
    // —— 瞄准:按住左键把视角压向地面,让后续采掘有可命中方块 ——
    // 按住期间真实硬件产生的是 LeftMouseDragged,合成路径保持同一类型;
    // 视角旋转走 winit 的 device-event 分支(NSApplication 级),不经过
    // WebView 的 hitTest,因此这条失败不推翻 hitTest 判据,记非门禁。
    ops.push(Op::Mouse {
        primary: true,
        down: true,
    });
    ops.push(Op::Sleep { ms: 60 });
    for _ in 0..12 {
        ops.push(Op::MouseDelta { dx: 0.0, dy: 6.0 });
        ops.push(Op::Sleep { ms: 25 });
    }
    ops.push(Op::Mouse {
        primary: true,
        down: false,
    });
    ops.push(Op::Sleep { ms: 200 });
    ops.push(Op::ExpectMouseDelta {
        min_abs: 30.0,
        label: "aim:合成拖拽位移被 winit 观察(device-event 分支)",
    });
    ops.push(Op::Sleep { ms: 400 });

    // —— S1 两轮 ——
    ops.extend(s1_round(1));
    ops.extend(s1_round(2));

    // —— S2 空载组:不注入任何鼠标事件 ——
    ops.push(Op::Mark);
    ops.push(Op::S2Begin {
        group: S2Group::Idle,
    });
    ops.push(Op::Sleep { ms: S2_WINDOW_MS });
    ops.push(Op::S2End {
        group: S2Group::Idle,
    });

    // —— S2 持续采掘组:左键按住 + 视角扫动 + 快捷栏切换 ——
    ops.push(Op::Mark);
    ops.push(Op::S2Begin {
        group: S2Group::Mining,
    });
    ops.push(Op::Mouse {
        primary: true,
        down: true,
    });
    // 每 120ms 扫动一次视角(横向交替 + 纵向缓慢下压),让准星反复掠过
    // 地形;按固定节奏切一次快捷栏制造 HUD 动画。
    let sweeps = (S2_WINDOW_MS / SWEEP_STEP_MS) as usize;
    let cycle_step = (sweeps / (S2_WINDOW_MS / HOTBAR_CYCLE_MS).max(1) as usize).max(1);
    for step in 0..sweeps {
        let yaw = if step % 2 == 0 { 12.0 } else { -12.0 };
        let pitch = if step % 8 == 0 { 3.0 } else { 0.0 };
        ops.push(Op::MouseDelta { dx: yaw, dy: pitch });
        ops.push(Op::Sleep { ms: SWEEP_STEP_MS });
        if step % cycle_step == cycle_step - 1 {
            let digit = DIGIT_KEYS[(step / cycle_step) % DIGIT_KEYS.len()];
            ops.push(Op::Key {
                vk: digit,
                text: digit_text(digit),
                down: true,
            });
            ops.push(Op::Sleep { ms: 40 });
            ops.push(Op::Key {
                vk: digit,
                text: digit_text(digit),
                down: false,
            });
            ops.push(Op::Sleep { ms: 40 });
        }
    }
    ops.push(Op::Mouse {
        primary: true,
        down: false,
    });
    // 抬起事件要等下一次事件泵才会进入计数,先等一拍再取数与断言。
    ops.push(Op::Sleep { ms: 300 });
    ops.push(Op::S2End {
        group: S2Group::Mining,
    });
    ops.push(Op::ExpectMouse {
        primary: Some(true),
        secondary: None,
        label: "s2:左键按住/抬起到达 winit",
    });
    ops.push(Op::ObserveHud {
        label: "s2:HUD 顶点流随采掘/快捷栏变化",
    });
    ops.push(Op::ExpectUplinkQuiet);

    // —— 菜单两态回环(暂停 → 退回主菜单 → 再次进入游戏)——
    ops.push(Op::Mark);
    ops.push(Op::Key {
        vk: VK_ESCAPE,
        text: "\u{1b}",
        down: true,
    });
    ops.push(Op::Sleep { ms: 80 });
    ops.push(Op::Key {
        vk: VK_ESCAPE,
        text: "\u{1b}",
        down: false,
    });
    ops.push(Op::AwaitPhase {
        visible: true,
        timeout_ms: 10_000,
        label: "pause:暂停覆盖层打开",
        soft: false,
    });
    ops.push(Op::Sleep { ms: 500 });
    ops.push(Op::ClickButton {
        text: "退回主菜单",
        label: "menu:点击退回主菜单",
    });
    ops.push(Op::AwaitPhase {
        visible: true,
        timeout_ms: 30_000,
        label: "menu:回到主菜单",
        soft: false,
    });
    ops.push(Op::Sleep { ms: 1_000 });
    ops.push(Op::ClickButton {
        text: "进入游戏",
        label: "menu:再次点击进入游戏",
    });
    ops.push(Op::AwaitPhase {
        visible: false,
        timeout_ms: ASSEMBLY_TIMEOUT_MS,
        label: "assembly:再次进入游戏相位(应用装配行为,非 WebView 参与)",
        soft: true,
    });
    ops.push(Op::Sleep { ms: 1_000 });
    ops.push(Op::ExpectUplinkQuiet);

    ops.push(Op::Finish);
    ops
}

/// 一轮 S1 输入序列:移动/采掘放置/快捷栏/聊天/暂停/背包。
///
/// 断言标签需要 `'static` 以保持 [`Op`] 字段简洁;标签随脚本常驻进程,
/// 与脚本同生命周期,不存在悬挂。
fn s1_round(round: u8) -> Vec<Op> {
    let label = move |name: &str| -> &'static str {
        Box::leak(format!("r{round}:{name}").into_boxed_str())
    };
    let mut ops = Vec::new();

    // 1) WASD 按住/释放。
    ops.push(Op::Mark);
    for (vk, text) in WASD_KEYS {
        ops.push(Op::Key {
            vk,
            text,
            down: true,
        });
        ops.push(Op::Sleep { ms: 150 });
        ops.push(Op::Key {
            vk,
            text,
            down: false,
        });
        ops.push(Op::Sleep { ms: 100 });
    }
    ops.push(Op::ExpectKeys {
        mask: key_mask(&WASD_KEYS.iter().map(|(vk, _)| *vk).collect::<Vec<_>>()),
        label: label("wasd:四向按下与抬起都被 winit 观察"),
    });

    // 2) 左键按住采掘 600ms + 右键单击放置。
    ops.push(Op::Mark);
    ops.push(Op::Mouse {
        primary: true,
        down: true,
    });
    ops.push(Op::Sleep { ms: 600 });
    ops.push(Op::Mouse {
        primary: true,
        down: false,
    });
    ops.push(Op::Sleep { ms: 200 });
    ops.push(Op::Mouse {
        primary: false,
        down: true,
    });
    ops.push(Op::Sleep { ms: 80 });
    ops.push(Op::Mouse {
        primary: false,
        down: false,
    });
    ops.push(Op::Sleep { ms: 200 });
    ops.push(Op::ExpectMouse {
        primary: Some(true),
        secondary: None,
        label: label("mining:左键按住采掘到达 winit"),
    });
    ops.push(Op::ObserveSecondary {
        label: label("mining:右键放置到达 winit"),
    });
    ops.push(Op::ObserveOutline {
        label: label("mining:准星前有可采掘目标(轮廓观察)"),
    });

    // 3) 数字键 1..9 切换快捷栏(滚轮不在输入快照契约内,口径见报告)。
    ops.push(Op::Mark);
    for vk in DIGIT_KEYS {
        ops.push(Op::Key {
            vk,
            text: digit_text(vk),
            down: true,
        });
        ops.push(Op::Sleep { ms: 120 });
        ops.push(Op::Key {
            vk,
            text: digit_text(vk),
            down: false,
        });
        ops.push(Op::Sleep { ms: 120 });
    }
    ops.push(Op::ExpectKeys {
        mask: key_mask(DIGIT_KEYS.as_ref()),
        label: label("hotbar:数字键 1..9 切换快捷栏"),
    });

    // 4) Enter 进入聊天 → ASCII 输入 → Enter 发送。
    ops.push(Op::Mark);
    ops.push(Op::Key {
        vk: VK_RETURN,
        text: "\r",
        down: true,
    });
    ops.push(Op::Sleep { ms: 60 });
    ops.push(Op::Key {
        vk: VK_RETURN,
        text: "\r",
        down: false,
    });
    ops.push(Op::Sleep { ms: 300 });
    for ch in CHAT_TEXT.chars() {
        // `ascii_vk` 对 `CHAT_TEXT` 的完备性由测试钉住;未知字符跳过,由
        // `ExpectChars` 的字符计数断言暴露,而不是注入虚拟键码 0。
        let Some(vk) = ascii_vk(ch) else { continue };
        let text: &'static str = Box::leak(ch.to_string().into_boxed_str());
        ops.push(Op::Key {
            vk,
            text,
            down: true,
        });
        ops.push(Op::Sleep { ms: 40 });
        ops.push(Op::Key {
            vk,
            text,
            down: false,
        });
        ops.push(Op::Sleep { ms: 40 });
    }
    ops.push(Op::Sleep { ms: 200 });
    ops.push(Op::Key {
        vk: VK_RETURN,
        text: "\r",
        down: true,
    });
    ops.push(Op::Sleep { ms: 60 });
    ops.push(Op::Key {
        vk: VK_RETURN,
        text: "\r",
        down: false,
    });
    ops.push(Op::Sleep { ms: 300 });
    ops.push(Op::ExpectKeys {
        mask: key_mask(&[VK_RETURN]),
        label: label("chat:Enter 开合聊天输入"),
    });
    ops.push(Op::ExpectChars {
        at_least: CHAT_TEXT.chars().count() as u64,
        label: label("chat:ASCII 文本入队完整"),
    });

    // 5) Esc 暂停 → 再 Esc 恢复(以暂停覆盖层可见性为玩法层证据)。
    ops.push(Op::Mark);
    ops.push(Op::Key {
        vk: VK_ESCAPE,
        text: "\u{1b}",
        down: true,
    });
    ops.push(Op::Sleep { ms: 80 });
    ops.push(Op::Key {
        vk: VK_ESCAPE,
        text: "\u{1b}",
        down: false,
    });
    ops.push(Op::AwaitPhase {
        visible: true,
        timeout_ms: 10_000,
        label: label("pause:暂停覆盖层打开"),
        soft: false,
    });
    ops.push(Op::Sleep { ms: 500 });
    ops.push(Op::Key {
        vk: VK_ESCAPE,
        text: "\u{1b}",
        down: true,
    });
    ops.push(Op::Sleep { ms: 80 });
    ops.push(Op::Key {
        vk: VK_ESCAPE,
        text: "\u{1b}",
        down: false,
    });
    ops.push(Op::AwaitPhase {
        visible: false,
        timeout_ms: 10_000,
        label: label("pause:暂停覆盖层恢复"),
        soft: false,
    });
    ops.push(Op::Sleep { ms: 400 });
    ops.push(Op::ExpectKeys {
        mask: key_mask(&[VK_ESCAPE]),
        label: label("pause:Esc 到达 winit(开层一侧)"),
    });
    ops.push(Op::ExpectUplinkQuiet);

    // 6) E 打开背包 → 合成单击容器格 → Esc 关闭。
    ops.push(Op::Mark);
    ops.push(Op::Key {
        vk: VK_E,
        text: "e",
        down: true,
    });
    ops.push(Op::Sleep { ms: 60 });
    ops.push(Op::Key {
        vk: VK_E,
        text: "e",
        down: false,
    });
    ops.push(Op::Sleep { ms: 500 });
    ops.push(Op::Mouse {
        primary: true,
        down: true,
    });
    ops.push(Op::Sleep { ms: 60 });
    ops.push(Op::Mouse {
        primary: true,
        down: false,
    });
    ops.push(Op::Sleep { ms: 500 });
    ops.push(Op::Key {
        vk: VK_ESCAPE,
        text: "\u{1b}",
        down: true,
    });
    ops.push(Op::Sleep { ms: 60 });
    ops.push(Op::Key {
        vk: VK_ESCAPE,
        text: "\u{1b}",
        down: false,
    });
    ops.push(Op::Sleep { ms: 500 });
    ops.push(Op::ExpectKeys {
        mask: key_mask(&[VK_E, VK_ESCAPE]),
        label: label("container:E 开背包与 Esc 关闭都到达 winit"),
    });
    ops.push(Op::ExpectMouse {
        primary: Some(true),
        secondary: None,
        label: label("container:容器格合成单击到达 winit"),
    });
    ops.push(Op::ExpectHudChange {
        min_changes: 1,
        label: label("container:容器面板开合改变 HUD 顶点流"),
    });
    ops.push(Op::Sleep { ms: 300 });
    ops
}

/// 把一组虚拟键码折叠成 Go `client.Key` 位掩码。
pub(super) fn key_mask(vks: &[u16]) -> u64 {
    vks.iter()
        .filter_map(|vk| go_bit(*vk))
        .fold(0u64, |acc, bit| acc | (1 << bit))
}

/// 生成「按文本查找启用按钮并 `.click()`」的页面脚本。
///
/// 选择器按精确 → 容器内回退的顺序尝试:先在 `.menu-button` 里找文本完全
/// 一致的启用项,未命中再在 `.menu-buttons` 容器内做「包含关键字的启用项」
/// 模糊匹配,最后退到容器内首个启用按钮;命中与选择路径都写进回执,便于
/// 如实记录。回执是 JSON 文本,`id` 用于驱动侧丢弃过期回执。
pub(super) fn click_button_script(id: u32, text: &str) -> String {
    format!(
        "(function(){{var id={id};var want={text:?};var buttons=Array.prototype.slice.call(\
         document.querySelectorAll('.menu-button'));function enabled(b){{return b&&!b.disabled;}}\
         function text(b){{return (b.textContent||'').trim();}}\
         var hit=buttons.filter(function(b){{return enabled(b)&&text(b)===want;}})[0];\
         var selector=hit?'.menu-button':'';\
         if(!hit){{var wrap=document.querySelector('.menu-buttons');\
         if(wrap){{var all=Array.prototype.slice.call(wrap.querySelectorAll('button'));\
         hit=all.filter(function(b){{return enabled(b)&&(text(b).indexOf(want)>=0);}})[0];\
         if(!hit){{hit=all.filter(enabled)[0];}}\
         if(hit){{selector='fuzzy:.menu-buttons';}}}}}}\
         if(!hit){{return JSON.stringify({{ok:false,id:id,selector:'',count:buttons.length}});}}\
         var r=hit.getBoundingClientRect();hit.click();\
         return JSON.stringify({{ok:true,id:id,selector:selector,text:text(hit),\
         count:buttons.length,x:r.left+r.width/2,y:r.top+r.height/2,\
         vw:window.innerWidth,vh:window.innerHeight}});}})()",
        id = id,
        text = text
    )
}

/// 当前操作的标签(超时报告用)。
pub(super) fn op_label(op: &Op) -> &'static str {
    match op {
        Op::Mark => "mark",
        Op::Sleep { .. } => "sleep",
        Op::Key { .. } => "key",
        Op::Mouse { .. } => "mouse",
        Op::MouseDelta { .. } => "mouse-delta",
        Op::AwaitPhase { label, .. } | Op::ClickButton { label, .. } => label,
        Op::ExpectKeys { label, .. }
        | Op::ExpectChars { label, .. }
        | Op::ExpectMouse { label, .. }
        | Op::ExpectMouseDelta { label, .. }
        | Op::ExpectHudChange { label, .. } => label,
        Op::ExpectUplinkQuiet => "uplink:静默相位内桥上行事件为 0",
        Op::ObserveOutline { label }
        | Op::ObserveHud { label }
        | Op::ObserveSecondary { label } => label,
        Op::S2Begin { group } | Op::S2End { group } => group.label(),
        Op::Finish => "finish",
    }
}
