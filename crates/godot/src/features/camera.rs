mod local_player;
pub(crate) mod perspective;
pub(crate) mod smooth;
#[cfg(test)]
mod tests;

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

    pub(crate) fn apply_frame_with_pullback<F>(
        &mut self,
        frame: &PresentationFrame,
        live_look: Option<(f32, f32)>,
        query_pullback: F,
    ) -> Result<Option<PlayerBodySample>, String>
    where
        F: FnOnce([f32; 3], [f32; 3], f32) -> f32,
    {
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
        let Some(mut sample) = extract_body_sample(record) else {
            return Err(self.fail("the camera pose is not finite"));
        };
        if let Some((yaw, pitch)) = live_look
            && yaw.is_finite()
            && pitch.is_finite()
        {
            sample.yaw = yaw;
            sample.pitch = pitch;
        }
        self.apply_body_sample(sample, query_pullback)?;
        self.ready_state = true;
        self.last_error.clear();
        self.apply_count += 1;
        Ok(Some(sample))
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
