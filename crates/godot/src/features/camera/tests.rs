use std::f32::consts::{FRAC_PI_2, PI};

use domain::PlayerPose;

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

    // Facing -Z (yaw = 0, pitch = 0): Back orbits along +Z and still looks toward -Z.
    let back_dir = pullback_direction(CameraPerspective::ThirdPersonBack, 0.0, 0.0).unwrap();
    assert!((back_dir[0]).abs() < 1e-6);
    assert!((back_dir[1]).abs() < 1e-6);
    assert!((back_dir[2] - 1.0).abs() < 1e-6);
    let back_pose = resolve_camera_pose(eye, 0.0, 0.0, CameraPerspective::ThirdPersonBack, 2.5);
    assert!((back_pose.position[2] - (eye[2] + 2.5)).abs() < 1e-5);
    assert_eq!(back_pose.rotation, [0.0, 0.0, 0.0]);

    // Front orbits along -Z (in front of player) and flips yaw by PI and pitch by -pitch.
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
        // Camera in ThirdPersonFront looks directly back toward the player eye (-fwd).
        assert!((cam_look[axis] + fwd[axis]).abs() < 1e-5);
    }

    // Pullback distance clamps cleanly to [0, THIRD_PERSON_MAX_DISTANCE] and ignores non-finite.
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
