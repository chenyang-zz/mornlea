mod local_player;
pub(crate) mod perspective;
#[cfg(test)]
pub(crate) mod smooth;
#[cfg(test)]
mod tests;

use ::client::presentation::CorrectionReason;
use ::client::presentation::frame::{FamilyRecords, PlayerViewRecord, PresentationFrame};
use domain::PlayerPose;
use godot::classes::{Camera3D, INode, Node};
use godot::prelude::*;

use crate::bridge::MornleaClientBridge;

use super::frame_admitted;
use local_player::LocalPlayerMeshNode;
pub(crate) use perspective::{
    CameraPerspective, THIRD_PERSON_MAX_DISTANCE, pullback_direction, resolve_camera_pose,
};

pub(crate) const DEFAULT_EYE_HEIGHT: f64 = 1.62;
const TELEPORT_HORIZ_SQ: f32 = 25.0;
const TELEPORT_VERT_DELTA: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CameraMotionTrack {
    prev_feet: Option<[f32; 3]>,
    curr_feet: Option<[f32; 3]>,
    last_tick: Option<u64>,
    last_reset_stamp: Option<(u64, u64)>,
}

impl CameraMotionTrack {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn snap_to_current(&mut self) {
        self.prev_feet = self.curr_feet;
    }

    pub(crate) fn observe(&mut self, feet: [f32; 3], tick: u64, reset_stamp: Option<(u64, u64)>) {
        if !feet.iter().all(|v| v.is_finite()) {
            return;
        }
        let mut snap = false;
        if let Some(stamp) = reset_stamp
            && self.last_reset_stamp != Some(stamp)
        {
            self.last_reset_stamp = Some(stamp);
            snap = true;
        }
        let Some(curr) = self.curr_feet else {
            self.prev_feet = Some(feet);
            self.curr_feet = Some(feet);
            self.last_tick = Some(tick);
            return;
        };
        let dx = feet[0] - curr[0];
        let dy = feet[1] - curr[1];
        let dz = feet[2] - curr[2];
        if snap || dx * dx + dz * dz > TELEPORT_HORIZ_SQ || dy.abs() > TELEPORT_VERT_DELTA {
            self.prev_feet = Some(feet);
            self.curr_feet = Some(feet);
            self.last_tick = Some(tick);
            return;
        }
        if self.last_tick != Some(tick) {
            self.prev_feet = Some(curr);
            self.curr_feet = Some(feet);
            self.last_tick = Some(tick);
        } else {
            self.curr_feet = Some(feet);
        }
    }

    pub(crate) fn interpolated_feet(&self, alpha: f32) -> Option<[f32; 3]> {
        let (prev, curr) = (self.prev_feet?, self.curr_feet?);
        let t = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        Some([
            prev[0] + (curr[0] - prev[0]) * t,
            prev[1] + (curr[1] - prev[1]) * t,
            prev[2] + (curr[2] - prev[2]) * t,
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CameraPose {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlayerBodySample {
    pub feet: [f32; 3],
    pub eye_height: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub pose: PlayerPose,
}

impl PlayerBodySample {
    pub(crate) fn eye(self) -> [f32; 3] {
        [self.feet[0], self.feet[1] + self.eye_height, self.feet[2]]
    }
}

pub(crate) fn extract_body_sample(record: &PlayerViewRecord) -> Option<PlayerBodySample> {
    let (origin, yaw, pitch) = if let Some(ray) = record.look_ray() {
        (
            ray.origin(),
            f64::from(ray.look().yaw()),
            f64::from(ray.look().pitch()),
        )
    } else {
        let pose = record
            .predicted_pose()
            .unwrap_or_else(|| record.confirmed_pose());
        (pose.position(), pose.yaw(), pose.pitch())
    };
    let eye_height = f64::from(record.eye_height());
    let eye_height = if eye_height.is_finite() {
        eye_height
    } else {
        DEFAULT_EYE_HEIGHT
    };
    if !origin.iter().all(|v| v.is_finite()) || !yaw.is_finite() || !pitch.is_finite() {
        return None;
    }
    Some(PlayerBodySample {
        feet: [origin[0] as f32, origin[1] as f32, origin[2] as f32],
        eye_height: eye_height as f32,
        yaw: yaw as f32,
        pitch: pitch as f32,
        pose: record.pose(),
    })
}

pub(crate) fn extract_camera_pose(record: &PlayerViewRecord) -> Option<CameraPose> {
    let sample = extract_body_sample(record)?;
    Some(CameraPose {
        position: sample.eye(),
        rotation: [sample.pitch, sample.yaw, 0.0],
    })
}

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaCamera {
    bridge: Option<Gd<MornleaClientBridge>>,
    camera: Option<Gd<Camera3D>>,
    local_player: LocalPlayerMeshNode,
    perspective: CameraPerspective,
    ui_blocked: bool,
    ready_state: bool,
    last_error: String,
    apply_count: i64,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaCamera {
    fn init(base: Base<Node>) -> Self {
        Self {
            bridge: None,
            camera: None,
            local_player: LocalPlayerMeshNode::default(),
            perspective: CameraPerspective::FirstPerson,
            ui_blocked: false,
            ready_state: false,
            last_error: String::new(),
            apply_count: 0,
            base,
        }
    }

    fn ready(&mut self) {
        self.camera = self.base().try_get_node_as::<Camera3D>("Camera3D");
        let mut root = self.to_gd().upcast::<Node>();
        self.local_player.ensure_mounted(&mut root);
        self.set_visible(false);
    }

    fn exit_tree(&mut self) {
        self.local_player.teardown();
        self.camera = None;
    }
}

#[godot_api]
impl MornleaCamera {
    #[func]
    fn bind_host(&mut self, bridge_path: GString) -> GString {
        let Some(bridge) = self
            .base()
            .try_get_node_as::<MornleaClientBridge>(bridge_path.to_string().as_str())
        else {
            return GString::from("the Rust scene frame bridge is missing");
        };
        match self.bind_bridge(bridge) {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
        }
    }

    #[func]
    fn activate_feature(&mut self, _epoch: i64) -> GString {
        match self.activate() {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
        }
    }

    #[func]
    fn reset_feature(&mut self, _epoch: i64) {
        self.reset();
    }

    #[func]
    fn deactivate_feature(&mut self) {
        self.deactivate();
    }

    #[func]
    pub(crate) fn set_ui_blocked(&mut self, blocked: bool) {
        self.ui_blocked = blocked;
        if blocked {
            self.hide_for_boundary();
        }
    }

    #[func]
    fn camera_ready(&self) -> bool {
        self.ready_state
    }

    #[func]
    fn last_error(&self) -> GString {
        GString::from(self.last_error.as_str())
    }

    #[func]
    fn apply_count(&self) -> i64 {
        self.apply_count
    }
}

impl MornleaCamera {
    pub(crate) fn bind_bridge(
        &mut self,
        bridge: Gd<MornleaClientBridge>,
    ) -> Result<(), &'static str> {
        if self.camera.is_none() {
            return Err("the Camera3D presentation node is missing");
        }
        self.bridge = Some(bridge);
        Ok(())
    }

    pub(crate) fn activate(&mut self) -> Result<(), &'static str> {
        if self.bridge.is_none() {
            return Err("camera activation before bind");
        }
        self.perspective = CameraPerspective::FirstPerson;
        self.hide_for_boundary();
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        self.perspective = CameraPerspective::FirstPerson;
        self.hide_for_boundary();
    }

    pub(crate) fn deactivate(&mut self) {
        self.perspective = CameraPerspective::FirstPerson;
        self.hide_for_boundary();
        self.bridge = None;
    }

    pub(crate) fn perspective(&self) -> CameraPerspective {
        self.perspective
    }

    pub(crate) fn cycle_perspective(&mut self) -> CameraPerspective {
        self.perspective = self.perspective.next();
        self.perspective
    }

    pub(crate) fn camera_node(&self) -> Option<Gd<Camera3D>> {
        self.camera.clone()
    }

    pub(crate) fn observe_frame(
        &mut self,
        frame: &PresentationFrame,
    ) -> Result<Option<(PlayerBodySample, Option<(u64, u64)>)>, String> {
        if !frame_admitted(frame) || self.ui_blocked {
            self.hide_for_boundary();
            return Ok(None);
        }
        let Some(record) = frame
            .families()
            .iter()
            .find_map(|family| match family.records() {
                FamilyRecords::PlayerView(items) => items.first(),
                _ => None,
            })
        else {
            return Ok(None);
        };
        let Some(sample) = extract_body_sample(record) else {
            return Err(self.fail("the camera pose is not finite"));
        };
        let reset_stamp = record
            .correction()
            .filter(|c| c.reason() == CorrectionReason::AuthoritativeReset)
            .map(|c| (record.header().revision().get(), c.last_input_sequence()));
        self.ready_state = true;
        self.last_error.clear();
        self.apply_count += 1;
        Ok(Some((sample, reset_stamp)))
    }

    pub(crate) fn apply_body_sample<F>(
        &mut self,
        sample: PlayerBodySample,
        query_pullback: F,
    ) -> Result<(), String>
    where
        F: FnOnce([f32; 3], [f32; 3], f32) -> f32,
    {
        if self.ui_blocked {
            self.hide_for_boundary();
            return Ok(());
        }
        let eye = sample.eye();
        let pullback = match pullback_direction(self.perspective, sample.yaw, sample.pitch) {
            Some(dir) => query_pullback(eye, dir, THIRD_PERSON_MAX_DISTANCE),
            None => 0.0,
        };
        let pose = resolve_camera_pose(eye, sample.yaw, sample.pitch, self.perspective, pullback);
        let Some(camera) = self.camera.as_mut() else {
            return Err(self.fail("the Camera3D presentation node is missing"));
        };
        camera.set_position(Vector3::from_array(pose.position));
        camera.set_rotation(Vector3::from_array(pose.rotation));
        camera.set_current(true);
        self.local_player.update(
            sample.feet,
            sample.yaw,
            sample.pitch,
            sample.pose,
            self.perspective.is_third_person(),
        );
        Ok(())
    }

    fn hide_for_boundary(&mut self) {
        self.ready_state = false;
        self.set_visible(false);
        self.local_player.hide();
    }

    fn set_visible(&mut self, visible: bool) {
        if let Some(camera) = self.camera.as_mut() {
            camera.set_current(visible);
        }
    }

    fn fail(&mut self, message: &str) -> String {
        self.hide_for_boundary();
        self.last_error.clear();
        self.last_error.push_str(message);
        message.to_string()
    }
}
