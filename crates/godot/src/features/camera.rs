use ::client::presentation::frame::{FamilyRecords, PlayerViewRecord, PresentationFrame};
use godot::classes::{Camera3D, INode, Node};
use godot::prelude::*;

use crate::bridge::MornleaClientBridge;

use super::frame_admitted;

pub(crate) const DEFAULT_EYE_HEIGHT: f64 = 1.62;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CameraPose {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
}

pub(crate) fn extract_camera_pose(record: &PlayerViewRecord) -> Option<CameraPose> {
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
    let x = origin[0];
    let y = origin[1] + eye_height;
    let z = origin[2];
    if !x.is_finite() || !y.is_finite() || !z.is_finite() || !yaw.is_finite() || !pitch.is_finite()
    {
        return None;
    }
    Some(CameraPose {
        position: [x as f32, y as f32, z as f32],
        rotation: [pitch as f32, yaw as f32, 0.0],
    })
}

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaCamera {
    bridge: Option<Gd<MornleaClientBridge>>,
    camera: Option<Gd<Camera3D>>,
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
            ui_blocked: false,
            ready_state: false,
            last_error: String::new(),
            apply_count: 0,
            base,
        }
    }

    fn ready(&mut self) {
        self.camera = self.base().try_get_node_as::<Camera3D>("Camera3D");
        self.set_visible(false);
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
        self.hide_for_boundary();
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        self.hide_for_boundary();
    }

    pub(crate) fn deactivate(&mut self) {
        self.hide_for_boundary();
        self.bridge = None;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) -> Result<(), String> {
        if !frame_admitted(frame) || self.ui_blocked {
            self.hide_for_boundary();
            return Ok(());
        }
        let Some(record) = frame
            .families()
            .iter()
            .find_map(|family| match family.records() {
                FamilyRecords::PlayerView(items) => items.first(),
                _ => None,
            })
        else {
            return Ok(());
        };
        let Some(pose) = extract_camera_pose(record) else {
            return Err(self.fail("the camera pose is not finite"));
        };
        let Some(camera) = self.camera.as_mut() else {
            return Err(self.fail("the Camera3D presentation node is missing"));
        };
        camera.set_position(Vector3::new(
            pose.position[0],
            pose.position[1],
            pose.position[2],
        ));
        camera.set_rotation(Vector3::new(
            pose.rotation[0],
            pose.rotation[1],
            pose.rotation[2],
        ));
        camera.set_current(true);
        self.ready_state = true;
        self.last_error.clear();
        self.apply_count += 1;
        Ok(())
    }

    fn hide_for_boundary(&mut self) {
        self.ready_state = false;
        self.set_visible(false);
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
