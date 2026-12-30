use std::f32::consts::{FRAC_PI_2, PI};

use domain::PlayerPose;

use super::CameraMotionTrack;
use super::perspective::{
    CameraPerspective, THIRD_PERSON_MAX_DISTANCE, local_player_pose_layout, look_forward,
    pullback_direction, resolve_camera_pose,
};

#[test]
fn f5_perspective_cycles_first_back_front_first() {
    let p = CameraPerspective::default();
    assert_eq!(p, CameraPerspective::FirstPerson);
    assert!(p.is_first_person());
    assert!(!p.is_third_person());

    let back = p.next();
    assert_eq!(back, CameraPerspective::ThirdPersonBack);
    assert!(back.is_third_person());

    let front = back.next();
    assert_eq!(front, CameraPerspective::ThirdPersonFront);
    assert!(front.is_third_person());

    assert_eq!(front.next(), CameraPerspective::FirstPerson);
}

#[test]
fn third_person_back_and_front_pullback_and_facing_match_horizon() {
    let eye = [10.0, 65.62, -4.0];

    let back_dir = pullback_direction(CameraPerspective::ThirdPersonBack, 0.0, 0.0).unwrap();
    assert!((back_dir[0]).abs() < 1e-6);
    assert!((back_dir[1]).abs() < 1e-6);
    assert!((back_dir[2] - 1.0).abs() < 1e-6);
    let back_pose = resolve_camera_pose(eye, 0.0, 0.0, CameraPerspective::ThirdPersonBack, 2.5);
    assert!((back_pose.position[2] - (eye[2] + 2.5)).abs() < 1e-5);
    assert_eq!(back_pose.rotation, [0.0, 0.0, 0.0]);

    let yaw = 0.35_f32;
    let pitch = 0.4_f32;
    let front_dir = pullback_direction(CameraPerspective::ThirdPersonFront, yaw, pitch).unwrap();
    let fwd = look_forward(yaw, pitch);
    assert_eq!(front_dir, fwd);
    let front_pose = resolve_camera_pose(eye, yaw, pitch, CameraPerspective::ThirdPersonFront, 3.0);
    for axis in 0..3 {
        assert!((front_pose.position[axis] - (eye[axis] + fwd[axis] * 3.0)).abs() < 1e-5);
    }
    let cam_look = look_forward(front_pose.rotation[1], front_pose.rotation[0]);
    for axis in 0..3 {
        assert!((cam_look[axis] + fwd[axis]).abs() < 1e-5);
    }

    let clamped = resolve_camera_pose(eye, 0.0, 0.0, CameraPerspective::ThirdPersonBack, 99.0);
    assert!((clamped.position[2] - (eye[2] + THIRD_PERSON_MAX_DISTANCE)).abs() < 1e-5);
    let nan_pose = resolve_camera_pose(eye, 0.0, 0.0, CameraPerspective::ThirdPersonBack, f32::NAN);
    assert_eq!(nan_pose.position, eye);
    let _ = PI;
}

#[test]
fn local_player_rig_lowers_and_tilts_for_crouch_and_swim() {
    let standing = local_player_pose_layout(PlayerPose::Standing, 0.3);
    let crouching = local_player_pose_layout(PlayerPose::Crouching, 0.3);
    let swimming = local_player_pose_layout(PlayerPose::Swimming, 0.3);

    assert!(crouching.head_offset[1] < standing.head_offset[1]);
    assert!(crouching.torso_pitch < 0.0);
    assert!((crouching.head_pitch - 0.3).abs() < 1e-6);
    assert!((swimming.root_pitch + FRAC_PI_2).abs() < 1e-6);
}

#[test]
fn motion_track_interpolates_between_ticks_and_snaps_on_teleport_or_reset() {
    let mut track = CameraMotionTrack::default();
    assert_eq!(track.interpolated_feet(0.5), None);

    track.observe([0.0, 64.0, 0.0], 0, None);
    assert_eq!(track.interpolated_feet(0.0), Some([0.0, 64.0, 0.0]));
    assert_eq!(track.interpolated_feet(0.5), Some([0.0, 64.0, 0.0]));

    track.observe([0.3, 64.0, -0.6], 1, None);
    let mid = track.interpolated_feet(0.5).unwrap();
    assert!((mid[0] - 0.15).abs() < 1e-6);
    assert!((mid[1] - 64.0).abs() < 1e-6);
    assert!((mid[2] + 0.3).abs() < 1e-6);

    track.observe([0.32, 64.0, -0.64], 1, None);
    let refined = track.interpolated_feet(0.5).unwrap();
    assert!((refined[0] - 0.16).abs() < 1e-6);

    track.observe([0.32, 64.0, -0.64], 2, None);
    assert_eq!(track.interpolated_feet(0.0), Some([0.32, 64.0, -0.64]));

    track.observe([10.0, 64.0, 0.0], 3, None);
    assert_eq!(track.interpolated_feet(0.0), Some([10.0, 64.0, 0.0]));
    track.observe([10.0, 75.0, 0.0], 4, None);
    assert_eq!(track.interpolated_feet(0.0), Some([10.0, 75.0, 0.0]));

    track.observe([11.0, 75.0, 0.0], 5, Some((10, 4)));
    assert_eq!(track.interpolated_feet(0.0), Some([11.0, 75.0, 0.0]));
    track.observe([11.3, 75.0, 0.0], 6, Some((10, 4)));
    let after_same_stamp = track.interpolated_feet(0.5).unwrap();
    assert!((after_same_stamp[0] - 11.15).abs() < 1e-6);

    track.reset();
    assert_eq!(track.interpolated_feet(0.5), None);
    track.observe([20.0, 70.0, -5.0], 7, None);
    assert_eq!(track.interpolated_feet(0.0), Some([20.0, 70.0, -5.0]));
}

#[test]
fn camera_smoother_advances_monotonically_settles_and_snaps_on_teleport() {
    use super::smooth::CameraSmoother;

    let mut smoother = CameraSmoother::default();
    smoother.observe([10.0, 64.0, 20.0]);
    assert_eq!(smoother.current(), [10.0, 64.0, 20.0]);

    smoother.observe([11.0, 64.0, 20.0]);
    assert_eq!(smoother.current(), [10.0, 64.0, 20.0]);
    let mid = smoother.advance(0.025);
    assert!((mid[0] - 10.5).abs() < 1e-5);

    smoother.observe([12.0, 64.0, 20.0]);
    assert!((smoother.current()[0] - mid[0]).abs() < 1e-5);
    let next = smoother.advance(0.025);
    assert!((next[0] - 11.25).abs() < 1e-5);
    let settled = smoother.advance(0.05);
    assert_eq!(settled, [12.0, 64.0, 20.0]);

    for _ in 0..6 {
        smoother.observe([12.0, 64.0, 20.0]);
        assert_eq!(smoother.advance(0.016), [12.0, 64.0, 20.0]);
    }

    smoother.observe([20.0, 64.0, 20.0]);
    assert_eq!(smoother.current(), [20.0, 64.0, 20.0]);

    smoother.reset();
    assert_eq!(smoother.advance(0.025), [0.0, 0.0, 0.0]);
}
