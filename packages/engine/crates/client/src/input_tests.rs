use super::*;

fn decode_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn decode_f64(bytes: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

#[test]
fn key_bits_match_go_iota_order() {
    // 锁定与 Go client.Key 常量一一对应的位序;任何重排都会破坏快照契约。
    let expected: [(KeyCode, u32); 29] = [
        (KeyCode::KeyW, 0),
        (KeyCode::KeyA, 1),
        (KeyCode::KeyS, 2),
        (KeyCode::KeyD, 3),
        (KeyCode::Space, 4),
        (KeyCode::ShiftLeft, 5),
        (KeyCode::ControlLeft, 6),
        (KeyCode::Escape, 7),
        (KeyCode::Digit1, 8),
        (KeyCode::Digit2, 9),
        (KeyCode::Digit3, 10),
        (KeyCode::Digit4, 11),
        (KeyCode::Digit5, 12),
        (KeyCode::Digit6, 13),
        (KeyCode::Digit7, 14),
        (KeyCode::Digit8, 15),
        (KeyCode::Digit9, 16),
        (KeyCode::KeyE, 17),
        (KeyCode::KeyQ, 18),
        (KeyCode::F3, 19),
        (KeyCode::F5, 20),
        (KeyCode::F6, 21),
        (KeyCode::ArrowUp, 22),
        (KeyCode::ArrowDown, 23),
        (KeyCode::ArrowLeft, 24),
        (KeyCode::ArrowRight, 25),
        (KeyCode::Enter, 26),
        (KeyCode::AltLeft, 27),
        (KeyCode::Backspace, 28),
    ];
    for (code, bit) in expected {
        assert_eq!(key_bit(code), Some(bit), "{code:?}");
    }
    assert_eq!(key_bit(KeyCode::KeyZ), None);
}

#[test]
fn snapshot_encodes_state_and_drains_text() {
    let mut state = InputState::new();
    state.key_event(KeyCode::KeyW, true);
    state.key_event(KeyCode::Space, true);
    state.key_event(KeyCode::KeyW, false);
    state.mouse_button(true, true);
    state.cursor_moved(12.5, -3.25);
    state.set_sizes(2560, 1440, 1280, 720);
    state.push_text('你');
    state.push_text('A');

    let mut out = vec![0u8; SNAPSHOT_BYTES];
    state.encode_snapshot(&mut out);
    assert_eq!(decode_u32(&out, 0), SNAPSHOT_LAYOUT_VERSION);
    assert_eq!(decode_u32(&out, 4), 0);
    assert_eq!(u64::from_le_bytes(out[8..16].try_into().unwrap()), 1 << 4);
    assert_eq!(decode_u32(&out, 16), 1);
    assert_eq!(decode_u32(&out, 20), 2);
    assert_eq!(decode_f64(&out, 24), 12.5);
    assert_eq!(decode_f64(&out, 32), -3.25);
    assert_eq!(decode_u32(&out, 40), 2560);
    assert_eq!(decode_u32(&out, 48), 1280);
    assert_eq!(decode_u32(&out, 64), '你' as u32);
    assert_eq!(decode_u32(&out, 68), 'A' as u32);

    // 第二次快照:文本已排空,按键状态保持。
    state.encode_snapshot(&mut out);
    assert_eq!(decode_u32(&out, 20), 0);
    assert_eq!(u64::from_le_bytes(out[8..16].try_into().unwrap()), 1 << 4);
}

#[test]
fn text_queue_is_bounded_with_overflow_flag() {
    let mut state = InputState::new();
    for _ in 0..TEXT_CAPACITY + 5 {
        state.push_text('x');
    }
    let mut out = vec![0u8; SNAPSHOT_BYTES];
    state.encode_snapshot(&mut out);
    assert_eq!(decode_u32(&out, 20), TEXT_CAPACITY as u32);
    assert_eq!(decode_u32(&out, 4) & 2, 2, "overflow 标志必须置位");

    // 排空后重新开始:无 overflow、计数归零。
    state.push_text('y');
    state.encode_snapshot(&mut out);
    assert_eq!(decode_u32(&out, 20), 1);
    assert_eq!(decode_u32(&out, 4) & 2, 0);
}

#[test]
fn captured_cursor_is_continuous_across_toggle() {
    let mut state = InputState::new();
    state.cursor_moved(100.0, 200.0);
    state.set_captured(true);
    // 捕获期间绝对移动被忽略,delta 累计生效。
    state.cursor_moved(0.0, 0.0);
    state.mouse_delta(30.0, -10.0);
    state.mouse_delta(5.0, 5.0);
    let mut out = vec![0u8; SNAPSHOT_BYTES];
    state.encode_snapshot(&mut out);
    assert_eq!(decode_f64(&out, 24), 135.0);
    assert_eq!(decode_f64(&out, 32), 195.0);

    // 未捕获时 delta 不再生效,释放处无跳变。
    state.set_captured(false);
    state.mouse_delta(50.0, 50.0);
    state.encode_snapshot(&mut out);
    assert_eq!(decode_f64(&out, 24), 135.0);
    assert_eq!(decode_f64(&out, 32), 195.0);

    // 幂等:重复设置同一状态无副作用。
    state.set_captured(false);
    assert!(!state.captured());
}

#[test]
fn close_request_and_cancel_roundtrip() {
    let mut state = InputState::new();
    state.request_close();
    let mut out = vec![0u8; SNAPSHOT_BYTES];
    state.encode_snapshot(&mut out);
    assert_eq!(decode_u32(&out, 4) & 1, 1);
    state.cancel_close();
    state.encode_snapshot(&mut out);
    assert_eq!(decode_u32(&out, 4) & 1, 0);
}

#[test]
fn clear_button_state_zeroes_keys_and_mouse_only() {
    // 焦点换手清键鼠:键位与鼠标位归零,光标/捕获/关闭请求保持——清的
    // 只是「哪些物理键被认为按着」,不是窗口输入语义本身。
    let mut state = InputState::new();
    state.key_event(KeyCode::KeyW, true);
    state.key_event(KeyCode::Escape, true);
    state.mouse_button(true, true);
    state.cursor_moved(320.0, 240.0);
    state.set_captured(true);
    state.mouse_delta(10.0, 4.0);
    state.request_close();
    state.clear_button_state();
    let mut out = vec![0u8; SNAPSHOT_BYTES];
    state.encode_snapshot(&mut out);
    assert_eq!(u64::from_le_bytes(out[8..16].try_into().unwrap()), 0);
    assert_eq!(decode_u32(&out, 16), 0);
    // 光标在虚拟坐标上继续累计的值保留,关闭请求不受影响。
    assert_eq!(decode_f64(&out, 24), 330.0);
    assert_eq!(decode_f64(&out, 32), 244.0);
    assert_eq!(decode_u32(&out, 4) & 1, 1);
    // 清空后新的按下事件照常置位。
    state.key_event(KeyCode::KeyW, true);
    state.encode_snapshot(&mut out);
    assert_eq!(u64::from_le_bytes(out[8..16].try_into().unwrap()), 1 << 0);
}
