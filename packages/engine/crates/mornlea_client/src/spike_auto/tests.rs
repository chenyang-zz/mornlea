use super::{
    CHAT_TEXT, DIGIT_KEYS, Op, S2Group, arm_tag_for, ascii_vk, click_button_script, digit_text,
    go_bit, key_mask, plan_script,
};
use winit::keyboard::KeyCode;

use crate::input::key_bit;
use crate::overlay::OverlayMode;

/// 臂位标注是结果文件与跨臂比较的主键:不强制 = `baseline`(生产路径,
/// 参与模式由相位推导,游戏相位即 GameOverlay),强制 Menu = 对照臂
/// (**复测取基线用这一臂**),强制 GameOverlay = 验证臂。标注名沿用
/// A 组口径,语义迁移记录在 checklist 与 design D7;改名会让既有结果
/// 文件与报告失去可比性,必须同步文档。
#[test]
fn arm_tag_follows_forced_mode() {
    assert_eq!(arm_tag_for(None), "baseline");
    assert_eq!(arm_tag_for(Some(OverlayMode::Menu)), "menu");
    assert_eq!(arm_tag_for(Some(OverlayMode::GameOverlay)), "game");
}

/// 合成事件用的虚拟键码必须与 winit 的扫描码→`PhysicalKey` 映射以及
/// Go `client.Key` 位序三方一致,否则断言的位掩码与真实键位脱节。
#[test]
fn virtual_keycodes_match_go_key_bits() {
    let pairs = [
        (super::VK_W, KeyCode::KeyW),
        (super::VK_A, KeyCode::KeyA),
        (super::VK_S, KeyCode::KeyS),
        (super::VK_D, KeyCode::KeyD),
        (super::VK_E, KeyCode::KeyE),
        (super::VK_RETURN, KeyCode::Enter),
        (super::VK_ESCAPE, KeyCode::Escape),
    ];
    for (vk, code) in pairs {
        assert_eq!(go_bit(vk), key_bit(code), "vk={vk:#x} code={code:?}");
    }
    for (index, vk) in DIGIT_KEYS.iter().enumerate() {
        let code = match index {
            0 => KeyCode::Digit1,
            1 => KeyCode::Digit2,
            2 => KeyCode::Digit3,
            3 => KeyCode::Digit4,
            4 => KeyCode::Digit5,
            5 => KeyCode::Digit6,
            6 => KeyCode::Digit7,
            7 => KeyCode::Digit8,
            _ => KeyCode::Digit9,
        };
        assert_eq!(go_bit(*vk), key_bit(code), "vk={vk:#x} code={code:?}");
    }
}

/// 脚本必须完整覆盖 S1 序列、两组 S2 测量与菜单两态回环,且以 Finish 收尾。
#[test]
fn script_covers_s1_s2_and_menu_round_trip() {
    let ops = plan_script();
    assert!(
        matches!(ops.last(), Some(Op::Finish)),
        "脚本必须以 Finish 收尾"
    );
    let count = |predicate: &dyn Fn(&Op) -> bool| ops.iter().filter(|op| predicate(op)).count();
    // 两组 S2 测量各自成对出现。
    assert_eq!(
        count(&|op| matches!(
            op,
            Op::S2Begin {
                group: S2Group::Idle
            }
        )),
        1
    );
    assert_eq!(
        count(&|op| matches!(
            op,
            Op::S2End {
                group: S2Group::Idle
            }
        )),
        1
    );
    assert_eq!(
        count(&|op| matches!(
            op,
            Op::S2Begin {
                group: S2Group::Mining
            }
        )),
        1
    );
    assert_eq!(
        count(&|op| matches!(
            op,
            Op::S2End {
                group: S2Group::Mining
            }
        )),
        1
    );
    // 菜单按钮点击:进入游戏 + 退回主菜单,且每条 ClickButton 后都跟装配等待。
    assert!(count(&|op| matches!(op, Op::ClickButton { .. })) >= 3);
    assert!(count(&|op| matches!(op, Op::AwaitPhase { .. })) >= 6);
    // 穿透断言在两轮 S1 与测量结束后各一次。
    assert!(count(&|op| matches!(op, Op::ExpectUplinkQuiet)) >= 3);
    // 数字键 1..9 在两轮 S1 里都被按下。
    let digit_taps = ops
        .iter()
        .filter(|op| matches!(op, Op::Key { vk, down: true, .. } if DIGIT_KEYS.contains(vk)))
        .count();
    assert!(digit_taps >= 18, "两轮各 9 个数字键,实际 {digit_taps}");
}

/// 断言用的位掩码必须覆盖全部数字键与 WASD。
#[test]
fn key_masks_cover_all_targets() {
    assert_eq!(
        key_mask(&DIGIT_KEYS),
        (8..=16).fold(0u64, |acc, bit| acc | (1 << bit))
    );
    assert_eq!(
        key_mask(&[super::VK_W, super::VK_A, super::VK_S, super::VK_D]),
        (1 << 0) | (1 << 1) | (1 << 2) | (1 << 3)
    );
}

/// 页面脚本按文本查找启用按钮,带回退路径,并把请求号与命中信息写进回执。
#[test]
fn click_script_targets_enabled_button_with_fallback() {
    let script = click_button_script(7, "进入游戏");
    assert!(script.contains("var id=7;"), "回执必须携带请求号:{script}");
    assert!(
        script.contains(r#"var want="进入游戏";"#),
        "目标文本必须内插:{script}"
    );
    // 选择器只锚定菜单结构的稳定类名,不触碰组件内部实现。
    assert!(script.contains("querySelectorAll('.menu-button')"));
    assert!(script.contains("querySelector('.menu-buttons')"));
    // 命中路径 click() 走真实 React onClick;未命中回执携带 ok:false。
    assert!(script.contains("hit.click()"));
    assert!(script.contains("ok:false"));
}

/// 数字键与 ASCII 字符的映射必须有对应字符,否则聊天步会注入空文本。
#[test]
fn key_text_mappings_are_total_for_script_use() {
    for vk in DIGIT_KEYS {
        assert_eq!(digit_text(vk).len(), 1, "vk={vk:#x}");
    }
    for ch in CHAT_TEXT.chars() {
        assert!(ascii_vk(ch).is_some(), "字符 {ch} 必须有虚拟键码");
    }
    assert_eq!(ascii_vk('1'), None, "非字母字符不走字母映射");
}
