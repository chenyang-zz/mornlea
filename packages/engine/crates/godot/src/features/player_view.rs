use ::client::presentation::frame::PresentationFrame;
use godot::classes::{INode, Node};
use godot::prelude::*;

use crate::bridge::MornleaClientBridge;

use super::camera::MornleaCamera;
use super::mining_overlay::MornleaMiningOverlay;

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaPlayerViewFeature {
    bridge: Option<Gd<MornleaClientBridge>>,
    camera: Option<Gd<MornleaCamera>>,
    overlay: Option<Gd<MornleaMiningOverlay>>,
    epoch: i64,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaPlayerViewFeature {
    fn init(base: Base<Node>) -> Self {
        Self {
            bridge: None,
            camera: None,
            overlay: None,
            epoch: 0,
            base,
        }
    }

    fn ready(&mut self) {
        self.camera = self.base().try_get_node_as::<MornleaCamera>("Camera");
        self.overlay = self
            .base()
            .try_get_node_as::<MornleaMiningOverlay>("MiningOverlay");
    }
}

#[godot_api]
impl MornleaPlayerViewFeature {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "player_view" {
            GString::new()
        } else {
            GString::from("unexpected player-view feature ID")
        }
    }

    #[func]
    fn bind_host(&mut self, services_path: GString) -> GString {
        let Some(mut bridge) = self
            .base()
            .try_get_node_as::<MornleaClientBridge>(services_path.to_string().as_str())
        else {
            return GString::from("typed bridge service node is missing");
        };
        match self.bind_bridge(&mut bridge) {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
        }
    }

    #[func]
    fn activate_feature(&mut self, epoch: i64) -> GString {
        match self.activate(epoch) {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
        }
    }

    #[func]
    fn reset_feature(&mut self, epoch: i64) {
        self.reset(epoch);
    }

    #[func]
    fn deactivate_feature(&mut self) {
        self.deactivate();
    }

    #[func]
    fn set_ui_blocked(&mut self, blocked: bool) {
        if let Some(camera) = self.camera.as_mut() {
            camera.bind_mut().set_ui_blocked(blocked);
        }
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.bind_mut().set_ui_blocked(blocked);
        }
    }
}

impl MornleaPlayerViewFeature {
    pub(crate) fn bind_bridge(
        &mut self,
        bridge: &mut Gd<MornleaClientBridge>,
    ) -> Result<(), &'static str> {
        let (Some(camera), Some(overlay)) = (self.camera.as_mut(), self.overlay.as_mut()) else {
            return Err("player-view components are missing");
        };
        camera.bind_mut().bind_bridge(bridge.clone())?;
        overlay.bind_mut().bind_bridge(bridge)?;
        self.bridge = Some(bridge.clone());
        Ok(())
    }

    pub(crate) fn activate(&mut self, epoch: i64) -> Result<(), &'static str> {
        let (Some(camera), Some(overlay)) = (self.camera.as_mut(), self.overlay.as_mut()) else {
            return Err("activation before player-view bind");
        };
        self.epoch = epoch;
        camera.bind_mut().activate()?;
        overlay.bind_mut().reset();
        Ok(())
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.epoch = epoch;
        if let Some(camera) = self.camera.as_mut() {
            camera.bind_mut().reset();
        }
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.bind_mut().reset();
        }
    }

    pub(crate) fn deactivate(&mut self) {
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.bind_mut().deactivate();
        }
        if let Some(camera) = self.camera.as_mut() {
            camera.bind_mut().deactivate();
        }
        self.bridge = None;
        self.epoch = 0;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) -> Result<(), String> {
        let (Some(camera), Some(overlay)) = (self.camera.as_mut(), self.overlay.as_mut()) else {
            return Err("player-view components are missing".to_string());
        };
        camera.bind_mut().apply_frame(frame)?;
        overlay.bind_mut().apply_frame(frame);
        Ok(())
    }
}
