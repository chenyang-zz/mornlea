use std::f32::consts::{FRAC_PI_2, PI};

use domain::PlayerPose;

use crate::features::desktop_input::wrap_tau;

use super::CameraPose;

/// Maximum third-person camera orbit distance matching Horizon's default 4.0 blocks.
pub(crate) const THIRD_PERSON_MAX_DISTANCE: f32 = 4.0;

/// Desktop camera perspective modes cycled with F5 (`toggle_camera`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum CameraPerspective {
    #[default]
    FirstPerson,
    ThirdPersonBack,
    ThirdPersonFront,
}

impl CameraPerspective {
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::FirstPerson => Self::ThirdPersonBack,
            Self::ThirdPersonBack => Self::ThirdPersonFront,
            Self::ThirdPersonFront => Self::FirstPerson,
        }
    }

    pub(crate) const fn is_first_person(self) -> bool {
        matches!(self, Self::FirstPerson)
    }

    pub(crate) const fn is_third_person(self) -> bool {
        !self.is_first_person()
    }
}

/// Unit look vector in Mornlea/Godot right-handed world space matching `raycast::look_direction`.
pub(crate) fn look_forward(yaw: f32, pitch: f32) -> [f32; 3] {
    let cos_pitch = f64::from(pitch).cos() as f32;
    [
        -(f64::from(yaw).sin() as f32) * cos_pitch,
        f64::from(pitch).sin() as f32,
        -(f64::from(yaw).cos() as f32) * cos_pitch,
    ]
}

/// Orbit ray direction from player eye toward the camera for collision pullback queries.
pub(crate) fn pullback_direction(
    perspective: CameraPerspective,
    yaw: f32,
    pitch: f32,
) -> Option<[f32; 3]> {
    let fwd = look_forward(yaw, pitch);
    match perspective {
        CameraPerspective::FirstPerson => None,
        CameraPerspective::ThirdPersonBack => Some([-fwd[0], -fwd[1], -fwd[2]]),
        CameraPerspective::ThirdPersonFront => Some(fwd),
    }
}

/// Resolves world-space camera position and Euler rotation for the active perspective and pullback.
pub(crate) fn resolve_camera_pose(
    eye: [f32; 3],
    yaw: f32,
    pitch: f32,
    perspective: CameraPerspective,
    pullback_distance: f32,
) -> CameraPose {
    let dist = if pullback_distance.is_finite() {
        pullback_distance.clamp(0.0, THIRD_PERSON_MAX_DISTANCE)
    } else {
        0.0
    };
    let Some(dir) = pullback_direction(perspective, yaw, pitch) else {
        return CameraPose {
            position: eye,
            rotation: [pitch, yaw, 0.0],
        };
    };
    let position = [
        eye[0] + dir[0] * dist,
        eye[1] + dir[1] * dist,
        eye[2] + dir[2] * dist,
    ];
    let rotation = match perspective {
        CameraPerspective::FirstPerson | CameraPerspective::ThirdPersonBack => [pitch, yaw, 0.0],
        CameraPerspective::ThirdPersonFront => {
            let flipped_yaw = wrap_tau(f64::from(yaw) + f64::from(PI)) as f32;
            [-pitch, flipped_yaw, 0.0]
        }
    };
    CameraPose { position, rotation }
}

/// Pure local-space transform targets for the third-person voxel player rig.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LocalPlayerRigPose {
    pub root_pitch: f32,
    pub root_y_offset: f32,
    pub head_offset: [f32; 3],
    pub head_pitch: f32,
    pub torso_offset: [f32; 3],
    pub torso_pitch: f32,
    pub arm_y: f32,
    pub arm_z: f32,
    pub leg_y: f32,
}

/// Computes voxel body part offsets and pitch tilts for standing, crouching, and swimming poses.
pub(crate) fn local_player_pose_layout(pose: PlayerPose, look_pitch: f32) -> LocalPlayerRigPose {
    let clamped_pitch = if look_pitch.is_finite() {
        look_pitch.clamp(-1.4, 1.4)
    } else {
        0.0
    };
    match pose {
        PlayerPose::Standing => LocalPlayerRigPose {
            root_pitch: 0.0,
            root_y_offset: 0.0,
            head_offset: [0.0, 1.61, 0.0],
            head_pitch: clamped_pitch,
            torso_offset: [0.0, 1.05, 0.0],
            torso_pitch: 0.0,
            arm_y: 1.05,
            arm_z: 0.0,
            leg_y: 0.36,
        },
        PlayerPose::Crouching => LocalPlayerRigPose {
            root_pitch: 0.0,
            root_y_offset: 0.0,
            head_offset: [0.0, 1.32, -0.10],
            head_pitch: clamped_pitch,
            torso_offset: [0.0, 0.88, -0.06],
            torso_pitch: -0.45,
            arm_y: 0.88,
            arm_z: -0.08,
            leg_y: 0.32,
        },
        PlayerPose::Swimming => LocalPlayerRigPose {
            root_pitch: -FRAC_PI_2,
            root_y_offset: 0.35,
            head_offset: [0.0, 1.61, 0.0],
            head_pitch: (clamped_pitch + 0.5).clamp(-1.2, 1.2),
            torso_offset: [0.0, 1.05, 0.0],
            torso_pitch: 0.0,
            arm_y: 1.05,
            arm_z: 0.0,
            leg_y: 0.36,
        },
    }
}
