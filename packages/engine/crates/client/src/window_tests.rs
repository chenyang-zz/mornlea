use super::{
    LogicalRect, clamp_logical_to_work_area, constrain_outer_frame, fallback_content_size,
    fallback_work_area_points, fit_content_to_visible_frame, should_mount,
};
use crate::webview::state_wants_visible;
use winit::dpi::{LogicalSize, PhysicalSize};

/// 挂载门是 benchmark/capture/`-connect` 零 WebView 参与的唯一落点:
/// 只有「需要菜单参与」且尚未挂载、也未判失败的状态才允许挂载。
/// 纯游戏相位推送(无头路径唯一会收到的状态)永不触发挂载。
#[test]
fn mount_gate_keeps_headless_paths_free_of_webview() {
    // 游戏相位推送:不挂载(GameOverlay 态的视图常驻语义不改变这一点,
    // 因为 WebView 根本没进视图树)。
    assert!(!should_mount(false, false, false));
    // 菜单相位推送:首次允许挂载。
    assert!(should_mount(false, false, true));
    // 已挂载或已判失败:不再重复挂载,推送只走既有实例或降级路径。
    assert!(!should_mount(true, false, true));
    assert!(!should_mount(false, true, true));
    assert!(!should_mount(true, true, true));
}

/// 挂载门消费的判定必须与无头路径的现实一致:三种真实下行形态里,只有
/// 主菜单/暂停层这类菜单相位要求参与;`{"phase":"game"}` 是游戏热路径
/// 的常量快照,不要求参与。非法载荷在挂载判定之前就被拒绝。
#[test]
fn state_visibility_matches_headless_payload_shapes() {
    assert!(
        !state_wants_visible(br#"{"phase":"game"}"#).expect("合法载荷"),
        "游戏相位是纯校验空操作,不触发挂载"
    );
    assert!(state_wants_visible(br#"{"phase":"menu"}"#).expect("合法载荷"));
    assert!(state_wants_visible(br#"{"phase":"paused"}"#).expect("合法载荷"));
    assert!(state_wants_visible(b"\xff\xfe not utf8").is_err());
}

/// 超屏时按最小缩放比缩小,保持宽高比:16:9 请求在 16:9 工作区内两轴同比例。
#[test]
fn oversized_scales_down_preserving_aspect() {
    let got =
        clamp_logical_to_work_area(LogicalSize::new(2560, 1440), LogicalSize::new(1920, 1080));
    assert_eq!(got, LogicalSize::new(1920, 1080));
}

/// 比例不同的两轴取更小者,结果仍在工作区内。
#[test]
fn odd_work_area_uses_smallest_ratio() {
    let got = clamp_logical_to_work_area(LogicalSize::new(1280, 720), LogicalSize::new(1000, 800));
    assert_eq!(got, LogicalSize::new(992, 558));
    assert_eq!(got.width * 9, got.height * 16);
}

/// 尺寸不超过工作区时原样返回,绝不放大。
#[test]
fn fits_within_work_area_is_unchanged() {
    let got = clamp_logical_to_work_area(LogicalSize::new(1280, 720), LogicalSize::new(2560, 1440));
    assert_eq!(got, LogicalSize::new(1280, 720));
}

/// 工作区无效(0×0)时返回原尺寸,由调用方兜底,不吞掉窗口尺寸。
#[test]
fn zero_work_area_returns_requested() {
    let got = clamp_logical_to_work_area(LogicalSize::new(1280, 720), LogicalSize::new(0, 0));
    assert_eq!(got, LogicalSize::new(1280, 720));
}

/// `visibleFrame` 的 point 尺寸远小于全屏 90% 时必须直接使用真实工作区。
#[test]
fn real_visible_frame_beats_full_screen_ninety_percent() {
    let got = clamp_logical_to_work_area(LogicalSize::new(1280, 720), LogicalSize::new(900, 600));
    assert_eq!(got, LogicalSize::new(896, 504));
}

/// fallback 才从物理 monitor/scale 推导保守 point 工作区；Retina 2x 不得
/// 把物理 2880×1800 误作逻辑点再交给窗口 API。
#[test]
fn fallback_separates_retina_pixels_from_logical_points() {
    let got = fallback_work_area_points(PhysicalSize::new(2880, 1800), 2.0);
    assert_eq!(got, LogicalSize::new(1296, 810));
}

/// 三个产品预设均保持精确 16:9，工作区足够时不放大也不缩小。
#[test]
fn all_presets_keep_sixteen_by_nine_without_upscale() {
    for requested in [
        LogicalSize::new(640, 360),
        LogicalSize::new(960, 540),
        LogicalSize::new(1280, 720),
    ] {
        let got = clamp_logical_to_work_area(requested, LogicalSize::new(1600, 900));
        assert_eq!(got, requested);
        assert_eq!(got.width * 9, got.height * 16);
    }
}

/// 工作区内容恰为 16:9 仍不能直接塞入同尺寸 content：标题栏属于 outer
/// frame，必须先从 visibleFrame 扣除 chrome 再保持 16:9 缩小。
#[test]
fn chrome_reduces_content_even_when_visible_frame_is_sixteen_by_nine() {
    let got = fit_content_to_visible_frame(
        LogicalSize::new(1280, 720),
        LogicalRect::new(0.0, 0.0, 1280.0, 720.0),
        LogicalSize::new(0.0, 38.0),
    );
    assert_eq!(got, LogicalSize::new(1200, 675));
}

/// 位于右下边缘的窗口放大后必须平移回 visibleFrame；不能只改 inner size
/// 而把新增的右边或上边留在工作区外。
#[test]
fn resize_near_bottom_right_repositions_outer_frame() {
    let got = constrain_outer_frame(
        LogicalRect::new(900.0, 650.0, 800.0, 500.0),
        LogicalRect::new(100.0, 50.0, 1000.0, 700.0),
    );
    assert_eq!(got, LogicalRect::new(300.0, 250.0, 800.0, 500.0));
}

/// 左侧或下侧显示器可以使用负 origin；约束必须在 NSScreen 坐标系内完成，
/// 不能错误地把屏幕原点假定为 (0,0)。
#[test]
fn negative_visible_origin_is_preserved_when_repositioning() {
    let got = constrain_outer_frame(
        LogicalRect::new(-500.0, 700.0, 1000.0, 600.0),
        LogicalRect::new(-1440.0, -100.0, 1440.0, 900.0),
    );
    assert_eq!(got, LogicalRect::new(-1000.0, 200.0, 1000.0, 600.0));
}

/// AppKit 获取失败且没有 monitor 时，fallback 仍把任意大请求限制到有界的
/// 640×360 content；不会完全跳过钳制。
#[test]
fn fallback_without_monitor_is_bounded() {
    let got = fallback_content_size(LogicalSize::new(2560, 1440), None, 2.0);
    assert_eq!(got, LogicalSize::new(640, 360));
}
