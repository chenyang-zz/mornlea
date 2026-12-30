use ::client::contracts::SessionEpoch;
use ::client::input::InputBatch;
use ::client::presentation::frame::PresentationFrame;
use godot::classes::Node;
use godot::prelude::*;

use crate::abi::boundary::CoreTokenValue;
use crate::bridge::MornleaClientBridge;
use crate::features::actors::MornleaActorsFeature;
use crate::features::chat::MornleaChatFeature;
use crate::features::containers::MornleaContainersFeature;
use crate::features::desktop_audio::MornleaDesktopAudio;
use crate::features::desktop_input::MornleaDesktopInput;
use crate::features::desktop_lifecycle::MornleaDesktopLifecycle;
use crate::features::hud_bar::MornleaHudBar;
use crate::features::menus::MornleaMenusFeature;
use crate::features::mining_overlay::MornleaMiningOverlay;
use crate::features::player_view::MornleaPlayerViewFeature;
use crate::features::session::MornleaSessionFeature;
use crate::features::world::MornleaWorldFeature;

pub(crate) enum MountedFeature {
    Session(Gd<MornleaSessionFeature>),
    Actors(Gd<MornleaActorsFeature>),
    Chat(Gd<MornleaChatFeature>),
    Containers(Gd<MornleaContainersFeature>),
    DesktopAudio(Gd<MornleaDesktopAudio>),
    DesktopInput(Gd<MornleaDesktopInput>),
    DesktopLifecycle(Gd<MornleaDesktopLifecycle>),
    Menus(Gd<MornleaMenusFeature>),
    PlayerView(Gd<MornleaPlayerViewFeature>),
    MiningOverlay(Gd<MornleaMiningOverlay>),
    HudBar(Gd<MornleaHudBar>),
    World(Gd<MornleaWorldFeature>),
    Generic(Gd<Node>),
}

impl MountedFeature {
    pub(crate) fn from_node(node: Gd<Node>) -> Self {
        if let Ok(n) = node.clone().try_cast::<MornleaSessionFeature>() {
            return Self::Session(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaActorsFeature>() {
            return Self::Actors(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaChatFeature>() {
            return Self::Chat(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaContainersFeature>() {
            return Self::Containers(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaDesktopAudio>() {
            return Self::DesktopAudio(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaDesktopInput>() {
            return Self::DesktopInput(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaDesktopLifecycle>() {
            return Self::DesktopLifecycle(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaMenusFeature>() {
            return Self::Menus(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaPlayerViewFeature>() {
            return Self::PlayerView(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaMiningOverlay>() {
            return Self::MiningOverlay(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaHudBar>() {
            return Self::HudBar(n);
        }
        if let Ok(n) = node.clone().try_cast::<MornleaWorldFeature>() {
            return Self::World(n);
        }
        Self::Generic(node)
    }

    pub(crate) fn accepts_generic_typed_frame(&self) -> bool {
        matches!(self, Self::Generic(node) if node.has_method("apply_typed_frame"))
    }

    pub(crate) fn validate(&mut self, feature_id: &str) -> Result<(), String> {
        let expected = match self {
            Self::Session(_) => "session",
            Self::Actors(_) => "actors",
            Self::Chat(_) => "chat",
            Self::Containers(_) => "containers",
            Self::DesktopAudio(_) => "platform.desktop.audio",
            Self::DesktopInput(_) => "platform.desktop.input",
            Self::DesktopLifecycle(_) => "platform.desktop.lifecycle",
            Self::Menus(_) => "menus",
            Self::PlayerView(_) | Self::MiningOverlay(_) => "player_view",
            Self::HudBar(_) => "ui",
            Self::World(_) => "world",
            Self::Generic(node) => {
                for method in [
                    "validate_feature",
                    "bind_host",
                    "activate_feature",
                    "reset_feature",
                    "deactivate_feature",
                ] {
                    if !node.has_method(method) {
                        return Err(format!("is missing lifecycle method {method}"));
                    }
                }
                let result = call_text(
                    node,
                    "validate_feature",
                    &[GString::from(feature_id).to_variant()],
                );
                return if result.is_empty() {
                    Ok(())
                } else {
                    Err(format!("validate failed: {result}"))
                };
            }
        };
        if feature_id == expected {
            Ok(())
        } else {
            Err(format!("validate failed: unexpected {expected} feature ID"))
        }
    }

    pub(crate) fn bind(
        &mut self,
        bridge: &mut Gd<MornleaClientBridge>,
        bridge_path: &str,
    ) -> Result<(), String> {
        let result = match self {
            Self::Session(n) => {
                n.bind_mut().bind_bridge(bridge.clone());
                Ok(())
            }
            Self::Actors(n) => n
                .bind_mut()
                .bind_bridge(bridge.clone())
                .map_err(str::to_string),
            Self::Chat(n) => n.bind_mut().bind_parent_host().map_err(str::to_string),
            Self::Containers(n) => n.bind_mut().bind_parent_host().map_err(str::to_string),
            Self::DesktopAudio(n) => {
                n.bind_mut().bind_bridge(bridge.clone());
                Ok(())
            }
            Self::DesktopInput(n) => {
                n.bind_mut().bind_bridge(bridge.clone());
                Ok(())
            }
            Self::DesktopLifecycle(n) => {
                n.bind_mut().bind_bridge(bridge.clone());
                Ok(())
            }
            Self::Menus(n) => n.bind_mut().bind_parent_host().map_err(str::to_string),
            Self::PlayerView(n) => n.bind_mut().bind_bridge(bridge).map_err(str::to_string),
            Self::MiningOverlay(n) => n.bind_mut().bind_bridge(bridge).map_err(str::to_string),
            Self::HudBar(n) => n.bind_mut().bind_parent_host().map_err(str::to_string),
            Self::World(n) => n.bind_mut().bind_bridge(bridge.clone()),
            Self::Generic(node) => {
                let text = call_text(
                    node,
                    "bind_host",
                    &[GString::from(bridge_path).to_variant()],
                );
                if text.is_empty() { Ok(()) } else { Err(text) }
            }
        };
        result.map_err(|err| format!("bind failed: {err}"))
    }

    pub(crate) fn activate(&mut self, epoch: i64) -> Result<(), String> {
        let result = match self {
            Self::Session(n) => n.bind_mut().activate(epoch).map_err(str::to_string),
            Self::Actors(n) => n.bind_mut().activate(epoch).map_err(str::to_string),
            Self::Chat(n) => {
                n.bind_mut().activate(epoch);
                Ok(())
            }
            Self::Containers(n) => {
                n.bind_mut().activate(epoch);
                Ok(())
            }
            Self::DesktopAudio(n) => {
                n.bind_mut().activate(epoch);
                Ok(())
            }
            Self::DesktopInput(n) => {
                n.bind_mut().activate(epoch);
                Ok(())
            }
            Self::DesktopLifecycle(n) => {
                n.bind_mut().activate(epoch);
                Ok(())
            }
            Self::Menus(n) => {
                n.bind_mut().activate(epoch);
                Ok(())
            }
            Self::PlayerView(n) => n.bind_mut().activate(epoch).map_err(str::to_string),
            Self::MiningOverlay(n) => {
                n.bind_mut().reset();
                Ok(())
            }
            Self::HudBar(n) => {
                n.bind_mut().activate(epoch);
                Ok(())
            }
            Self::World(n) => n.bind_mut().activate(epoch),
            Self::Generic(node) => {
                let text = call_text(node, "activate_feature", &[epoch.to_variant()]);
                if text.is_empty() { Ok(()) } else { Err(text) }
            }
        };
        result.map_err(|err| format!("activate failed: {err}"))
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        match self {
            Self::Session(n) => n.bind_mut().reset(epoch),
            Self::Actors(n) => n.bind_mut().reset(epoch),
            Self::Chat(n) => n.bind_mut().reset(),
            Self::Containers(n) => n.bind_mut().reset(),
            Self::DesktopAudio(n) => n.bind_mut().reset(epoch),
            Self::DesktopInput(n) => n.bind_mut().reset(epoch),
            Self::DesktopLifecycle(n) => n.bind_mut().reset(epoch),
            Self::Menus(n) => n.bind_mut().reset(),
            Self::PlayerView(n) => n.bind_mut().reset(epoch),
            Self::MiningOverlay(n) => n.bind_mut().reset(),
            Self::HudBar(n) => n.bind_mut().reset(),
            Self::World(n) => n.bind_mut().reset(epoch),
            Self::Generic(node) => {
                node.call("reset_feature", &[epoch.to_variant()]);
            }
        }
    }

    pub(crate) fn deactivate_and_free(self) {
        match self {
            Self::Session(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::Actors(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::Chat(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::Containers(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::DesktopAudio(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::DesktopInput(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::DesktopLifecycle(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::Menus(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::PlayerView(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::MiningOverlay(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::HudBar(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::World(mut n) => {
                n.bind_mut().deactivate();
                n.queue_free();
            }
            Self::Generic(mut node) => {
                node.call("deactivate_feature", &[]);
                node.queue_free();
            }
        }
    }

    pub(crate) fn free_without_deactivate(self) {
        match self {
            Self::Session(mut n) => n.queue_free(),
            Self::Actors(mut n) => n.queue_free(),
            Self::Chat(mut n) => n.queue_free(),
            Self::Containers(mut n) => n.queue_free(),
            Self::DesktopAudio(mut n) => n.queue_free(),
            Self::DesktopInput(mut n) => n.queue_free(),
            Self::DesktopLifecycle(mut n) => n.queue_free(),
            Self::Menus(mut n) => n.queue_free(),
            Self::PlayerView(mut n) => n.queue_free(),
            Self::MiningOverlay(mut n) => n.queue_free(),
            Self::HudBar(mut n) => n.queue_free(),
            Self::World(mut n) => n.queue_free(),
            Self::Generic(mut n) => n.queue_free(),
        }
    }

    pub(crate) fn sample_input(
        &mut self,
        delta: f64,
        token: CoreTokenValue,
        epoch: SessionEpoch,
        ui_blocked: bool,
    ) -> Option<InputBatch> {
        match self {
            Self::DesktopInput(n) => n.bind_mut().sample_input(delta, token, epoch, ui_blocked),
            _ => None,
        }
    }

    pub(crate) fn apply_frame(
        &mut self,
        frame: &PresentationFrame,
        token: CoreTokenValue,
        epoch: SessionEpoch,
    ) -> Result<(), String> {
        match self {
            Self::Session(n) => n.bind_mut().apply_frame(frame),
            Self::Actors(n) => n.bind_mut().apply_frame(frame),
            Self::Chat(n) => {
                n.bind_mut().apply_frame(frame);
                Ok(())
            }
            Self::Containers(n) => {
                n.bind_mut().apply_frame(frame);
                Ok(())
            }
            Self::DesktopAudio(n) => {
                n.bind_mut().apply_frame(frame);
                Ok(())
            }
            Self::DesktopInput(n) => {
                n.bind_mut().apply_frame(frame);
                Ok(())
            }
            Self::DesktopLifecycle(n) => {
                n.bind_mut().apply_frame(frame);
                Ok(())
            }
            Self::Menus(n) => {
                n.bind_mut().apply_frame(frame);
                Ok(())
            }
            Self::PlayerView(n) => n.bind_mut().apply_frame(frame),
            Self::MiningOverlay(n) => {
                n.bind_mut().apply_frame(frame);
                Ok(())
            }
            Self::HudBar(n) => {
                n.bind_mut().apply_frame(frame);
                Ok(())
            }
            Self::World(n) => n.bind_mut().apply_frame(frame, token, epoch),
            Self::Generic(_) => Ok(()),
        }
    }

    pub(crate) fn apply_generic_typed_frame(&mut self, frame: &VarDictionary) {
        if let Self::Generic(node) = self
            && node.has_method("apply_typed_frame")
        {
            node.call("apply_typed_frame", &[frame.to_variant()]);
        }
    }
}

fn call_text(node: &mut Gd<Node>, method: &str, args: &[Variant]) -> String {
    node.call(method, args)
        .try_to::<GString>()
        .map(|s| s.to_string())
        .unwrap_or_default()
}
