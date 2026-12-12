use super::tests_support::*;

/// 昼/夜两个时间点的 sky 输出必须不同:证明 daylight/star uniform
/// 真实参与渲染,而非被常量折叠。
#[test]
fn day_and_night_sky_differ() {
    let Some(mut renderer) = renderer_or_skip_pub(64, 32) else {
        return;
    };
    let mut day = empty_frame_pub();
    day.daylight = 1.0;
    day.star_visibility = 0.0;
    renderer.render_frame(&day);
    let mut day_img = vec![0u8; 64 * 32 * 4];
    assert!(renderer.readback(&mut day_img));

    let mut night = empty_frame_pub();
    night.daylight = 0.05;
    night.star_visibility = 1.0;
    night.sky_color = [0.01, 0.01, 0.03, 1.0];
    renderer.render_frame(&night);
    let mut night_img = vec![0u8; 64 * 32 * 4];
    assert!(renderer.readback(&mut night_img));
    assert_ne!(day_img, night_img, "昼夜 sky 输出不应相同");
}
