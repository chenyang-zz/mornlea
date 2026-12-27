use ::client::presentation::frame::PresentationFrame;
use godot::classes::{INode, Node};
use godot::prelude::*;

use crate::bridge::MornleaClientBridge;

use super::entities::MornleaEntityPresentation;
use super::remote_players::MornleaRemotePlayers;

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaActorsFeature {
    bridge: Option<Gd<MornleaClientBridge>>,
    remote_players: Option<Gd<MornleaRemotePlayers>>,
    entities: Option<Gd<MornleaEntityPresentation>>,
    epoch: i64,
    active: bool,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaActorsFeature {
    fn init(base: Base<Node>) -> Self {
        Self {
            bridge: None,
            remote_players: None,
            entities: None,
            epoch: 0,
            active: false,
            base,
        }
    }

    fn ready(&mut self) {
        self.remote_players = self
            .base()
            .try_get_node_as::<MornleaRemotePlayers>("RemotePlayers");
        self.ensure_entities();
    }
}

#[godot_api]
impl MornleaActorsFeature {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "actors" {
            GString::new()
        } else {
            GString::from("unexpected actors feature ID")
        }
    }

    #[func]
    fn bind_host(&mut self, services_path: GString) -> GString {
        let Some(bridge) = self
            .base()
            .try_get_node_as::<MornleaClientBridge>(services_path.to_string().as_str())
        else {
            return GString::from("the Rust scene frame bridge is missing");
        };
        match self.bind_bridge(bridge) {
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
}

impl MornleaActorsFeature {
    fn ensure_entities(&mut self) -> Gd<MornleaEntityPresentation> {
        if let Some(existing) = self.entities.as_ref() {
            return existing.clone();
        }
        if let Some(found) = self
            .base()
            .try_get_node_as::<MornleaEntityPresentation>("EntityPresentation")
        {
            self.entities = Some(found.clone());
            return found;
        }
        let mut node = MornleaEntityPresentation::new_alloc();
        node.set_name("EntityPresentation");
        self.base_mut().add_child(&node);
        self.entities = Some(node.clone());
        node
    }

    pub(crate) fn bind_bridge(
        &mut self,
        bridge: Gd<MornleaClientBridge>,
    ) -> Result<(), &'static str> {
        let Some(remote_players) = self.remote_players.as_ref() else {
            return Err("the remote-player presentation pool is missing");
        };
        remote_players.bind().check_pool()?;
        self.ensure_entities();
        self.bridge = Some(bridge);
        Ok(())
    }

    pub(crate) fn activate(&mut self, epoch: i64) -> Result<(), &'static str> {
        if self.bridge.is_none() {
            return Err("actors activation before bind");
        }
        let Some(remote_players) = self.remote_players.as_mut() else {
            return Err("actors activation before bind");
        };
        self.epoch = epoch;
        remote_players.bind_mut().reset(epoch);
        let mut entities = self.ensure_entities();
        entities.bind_mut().reset(epoch);
        self.active = true;
        Ok(())
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.epoch = epoch;
        if let Some(remote_players) = self.remote_players.as_mut() {
            remote_players.bind_mut().reset(epoch);
        }
        if let Some(entities) = self.entities.as_mut() {
            entities.bind_mut().reset(epoch);
        }
    }

    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        if let Some(remote_players) = self.remote_players.as_mut() {
            remote_players.bind_mut().deactivate();
        }
        if let Some(entities) = self.entities.as_mut() {
            entities.bind_mut().deactivate();
        }
        self.bridge = None;
        self.epoch = 0;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) -> Result<(), String> {
        let Some(remote_players) = self.remote_players.as_mut() else {
            return Err("the remote players presentation is missing".to_string());
        };
        remote_players.bind_mut().apply_frame(frame)?;
        let mut entities = self.ensure_entities();
        entities.bind_mut().apply_frame(frame)?;
        Ok(())
    }
}
