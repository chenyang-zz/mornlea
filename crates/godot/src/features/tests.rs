use ::client::SessionPhase;
use ::client::contracts::{
    CloseReason, ConfirmedRevision, FamilyOperation, RecordHeader, SessionEpoch,
};
use ::client::presentation::frame::{
    ActorDimension, ActorId, ActorKind, ActorRecord, PlayerViewRecord,
};
use ::client::presentation::{FiniteRay, MovementIntent, Pose};
use domain::{Dimension, LookAngles, MiningState, PlayerId, PlayerPose, Season, Weather};

use super::camera::{DEFAULT_EYE_HEIGHT, extract_camera_pose};
use super::desktop_input::{DesktopInputState, RawDeviceState, wrap_tau};
use super::environment::{WEATHER_CLEAR, WEATHER_RAIN, WEATHER_THUNDER, season_code, weather_code};
use super::format_player_uuid;
use super::remote_players::{MAX_REMOTE_PLAYERS, RemotePlayerPool, SlotUpdate};
use super::session::session_display;
use super::world::validate_shader_code;

fn header(op: FamilyOperation) -> RecordHeader {
    RecordHeader::try_new(
        SessionEpoch::try_new(1).unwrap(),
        ConfirmedRevision::new(1),
        Some(1),
        op,
    )
    .unwrap()
}

fn remote_actor(id_byte: u8, op: FamilyOperation, pos: Option<[f64; 3]>) -> ActorRecord {
    let mut bytes = [0u8; 16];
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes[15] = id_byte;
    ActorRecord::try_new(
        header(op),
        ActorKind::RemotePlayer,
        ActorId::RemotePlayer(PlayerId::try_from_bytes(bytes).unwrap()),
        ActorDimension::Known(Dimension::new(0).unwrap()),
        pos,
        pos.map(|_| 0.5),
        pos.map(|_| -0.25),
        None,
        None,
    )
    .unwrap()
}

#[test]
fn session_display_maps_phases_and_terminal_causes() {
    let cases = [
        (SessionPhase::Connecting, None, "Connecting", ""),
        (SessionPhase::Handshaking, None, "Logging in", ""),
        (SessionPhase::Admitted, None, "Play", ""),
        (SessionPhase::Closing, None, "Disconnected", ""),
        (
            SessionPhase::Admitted,
            Some(CloseReason::LocalClose),
            "Disconnected",
            "",
        ),
        (
            SessionPhase::Admitted,
            Some(CloseReason::Timeout),
            "Disconnected",
            "Timeout",
        ),
        (
            SessionPhase::Admitted,
            Some(CloseReason::Capacity),
            "Disconnected",
            "Capacity",
        ),
    ];
    for (phase, terminal, want_phase, want_error) in cases {
        let (got_phase, got_error) = session_display(&phase, terminal.as_ref());
        assert_eq!(got_phase, want_phase);
        assert_eq!(got_error, want_error);
    }
}

#[test]
fn remote_player_pool_allocates_reuses_and_retires_slots() {
    let mut pool = RemotePlayerPool::default();
    let updates = pool
        .apply_records(
            true,
            &[
                remote_actor(1, FamilyOperation::Upsert, Some([1.0, 64.0, 2.0])),
                remote_actor(2, FamilyOperation::Upsert, Some([3.0, 65.0, 4.0])),
            ],
        )
        .unwrap();
    assert_eq!(pool.active_count(), 2);
    assert_eq!(pool.last_callback_units(), 2);
    assert!(matches!(updates.get(&0), Some(SlotUpdate::Active(_))));
    assert!(matches!(updates.get(&1), Some(SlotUpdate::Active(_))));

    let removed = pool
        .apply_records(true, &[remote_actor(1, FamilyOperation::Remove, None)])
        .unwrap();
    assert_eq!(pool.active_count(), 1);
    assert_eq!(removed.get(&0), Some(&SlotUpdate::Retire));
    assert!(!removed.contains_key(&1));

    let not_admitted = pool.apply_records(false, &[]).unwrap();
    assert_eq!(pool.active_count(), 0);
    assert_eq!(not_admitted.get(&1), Some(&SlotUpdate::Retire));
}

#[test]
fn remote_player_pool_rejects_overflow_and_incomplete_pose() {
    let mut pool = RemotePlayerPool::default();
    let err = pool
        .apply_records(true, &[remote_actor(1, FamilyOperation::Upsert, None)])
        .unwrap_err();
    assert_eq!(err, "the remote-player pose is incomplete");

    let overflow: Vec<ActorRecord> = (1..=(MAX_REMOTE_PLAYERS as u8 + 1))
        .map(|id| {
            remote_actor(
                id,
                FamilyOperation::Upsert,
                Some([f64::from(id), 64.0, 0.0]),
            )
        })
        .collect();
    let err = pool.apply_records(true, &overflow).unwrap_err();
    assert_eq!(err, "the remote-player updates exceed the pool capacity");
}

#[test]
fn camera_pose_prefers_look_ray_and_applies_eye_height() {
    let confirmed = Pose::try_new([1.0, 10.0, 2.0], 0.25, -0.1).unwrap();
    let predicted = Pose::try_new([4.0, 20.0, 5.0], 0.5, 0.2).unwrap();
    let movement = MovementIntent::try_new(None, true).unwrap();
    let record = PlayerViewRecord::try_new(
        header(FamilyOperation::Upsert),
        confirmed,
        Some(predicted),
        None,
        movement.clone(),
        None,
        MiningState::Idle,
    )
    .unwrap();
    let pose = extract_camera_pose(&record).unwrap();
    assert!((pose.position[0] - 4.0).abs() < 1e-5);
    assert!((pose.position[1] - (20.0 + DEFAULT_EYE_HEIGHT as f32)).abs() < 1e-4);
    assert!((pose.rotation[0] - 0.2).abs() < 1e-5);
    assert!((pose.rotation[1] - 0.5).abs() < 1e-5);

    let ray = FiniteRay::try_new(
        [7.0, 30.0, 8.0],
        LookAngles::try_new(1.0, -0.4).unwrap(),
        4.5,
    )
    .unwrap();
    let with_ray = PlayerViewRecord::try_new(
        header(FamilyOperation::Upsert),
        confirmed,
        Some(predicted),
        Some(ray),
        movement,
        None,
        MiningState::Idle,
    )
    .unwrap()
    .with_pose(PlayerPose::Crouching);
    let ray_pose = extract_camera_pose(&with_ray).unwrap();
    let crouch_eye = PlayerPose::Crouching.eye_height(DEFAULT_EYE_HEIGHT as f32);
    assert!((ray_pose.position[0] - 7.0).abs() < 1e-5);
    assert!((ray_pose.position[1] - (30.0 + crouch_eye)).abs() < 1e-4);
    assert!((ray_pose.rotation[0] + 0.4).abs() < 1e-5);
    assert!((ray_pose.rotation[1] - 1.0).abs() < 1e-5);
}

#[test]
fn desktop_input_handles_capture_debounce_look_clamp_and_neutral_release() {
    let mut state = DesktopInputState::default();
    assert_eq!(
        state.on_frame_admitted(true, Some((0.5, 0.1)), true),
        Some(true)
    );
    assert!(state.captured());

    state.on_mouse_motion(400.0, -10_000.0);
    assert!((state.yaw() - wrap_tau(0.5 - 1.0)).abs() < 1e-9);
    assert!(state.pitch() <= std::f64::consts::FRAC_PI_2 - 0.01 + 1e-9);

    assert!(state.on_escape_pressed());
    assert!(!state.captured());
    assert!(state.on_unhandled_primary_click(true, false));
    assert!(state.captured());

    let (_, suppressed) = state.sample(RawDeviceState {
        focused: true,
        primary: true,
        ..RawDeviceState::default()
    });
    assert!(suppressed.is_some());
    assert!(!suppressed.unwrap().actions().primary);

    let (_, released_click) = state.sample(RawDeviceState {
        focused: true,
        primary: false,
        ..RawDeviceState::default()
    });
    assert!(released_click.is_none());

    let (_, active_move) = state.sample(RawDeviceState {
        focused: true,
        move_forward: true,
        primary: true,
        ..RawDeviceState::default()
    });
    let control = active_move.unwrap();
    assert_eq!(control.movement().move_z, 1);
    assert!(control.actions().primary);

    let (_, neutral_edge) = state.sample(RawDeviceState {
        focused: true,
        ..RawDeviceState::default()
    });
    let neutral = neutral_edge.unwrap();
    assert_eq!(neutral.movement().move_z, 0);
    assert!(!neutral.actions().primary);

    let (_, idle_after_neutral) = state.sample(RawDeviceState {
        focused: true,
        ..RawDeviceState::default()
    });
    assert!(idle_after_neutral.is_none());
}

#[test]
fn environment_and_shader_token_validation_enforces_contracts() {
    assert_eq!(weather_code(Weather::Clear), WEATHER_CLEAR);
    assert_eq!(weather_code(Weather::Rain), WEATHER_RAIN);
    assert_eq!(weather_code(Weather::Thunder), WEATHER_THUNDER);
    assert_eq!(season_code(Season::Spring), 0);
    assert_eq!(season_code(Season::Winter), 3);

    let valid_water = "shader_type spatial; render_mode blend_mix, depth_draw_never, cull_disabled;\n\
        uniform sampler2DArray atlas : filter_nearest_mipmap, repeat_enable;\n\
        uniform float daylight; uniform float sky_light_floor; varying vec4 terrain_data; void fragment() { ALPHA = 0.5; }";
    assert!(validate_shader_code("water", valid_water).is_ok());
    assert!(validate_shader_code("water", "shader_type spatial;").is_err());
    assert_eq!(
        format_player_uuid(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]),
        "00010203-0405-0607-0809-0a0b0c0d0e0f"
    );
}
