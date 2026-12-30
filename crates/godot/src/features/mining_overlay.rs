use ::client::prediction::MiningFeedback;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use godot::classes::object::ConnectFlags;
use godot::classes::{DisplayServer, INode, MeshInstance3D, Node, RenderingServer, ShaderMaterial};
use godot::global::Error;
use godot::prelude::*;

use crate::bridge::MornleaClientBridge;

use super::frame_admitted;

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaMiningOverlay {
    mesh: Option<Gd<MeshInstance3D>>,
    material: Option<Gd<ShaderMaterial>>,
    blocked: bool,
    warmup_callable: Option<Callable>,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaMiningOverlay {
    fn init(base: Base<Node>) -> Self {
        Self {
            mesh: None,
            material: None,
            blocked: false,
            warmup_callable: None,
            base,
        }
    }

    fn ready(&mut self) {
        self.mesh = self.base().try_get_node_as::<MeshInstance3D>("Crack");
        let Some(mut preview) = self.base().get_node_or_null("PrepareCrack") else {
            return;
        };
        if DisplayServer::singleton().get_name() == "headless" {
            preview.queue_free();
            return;
        }
        let release = Callable::from_object_method(&preview, "queue_free");
        let err = RenderingServer::singleton().connect_flags(
            "frame_post_draw",
            &release,
            ConnectFlags::ONE_SHOT,
        );
        if err != Error::OK {
            preview.queue_free();
            return;
        }
        self.warmup_callable = Some(release);
    }

    fn exit_tree(&mut self) {
        self.release_warmup();
        self.material = None;
        self.mesh = None;
    }
}

#[godot_api]
impl MornleaMiningOverlay {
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
            return GString::from("the mining overlay cannot bind its material");
        };
        match self.bind_bridge(&mut bridge) {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
        }
    }

    #[func]
    fn activate_feature(&mut self, _epoch: i64) -> GString {
        self.reset();
        GString::new()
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
        self.blocked = blocked;
        if blocked && let Some(mesh) = self.mesh.as_mut() {
            mesh.set_visible(false);
        }
    }

    #[func]
    fn apply_typed_frame(&mut self, frame: VarDictionary) {
        let Some(families) = frame
            .get("families")
            .and_then(|v| v.try_to::<VarArray>().ok())
        else {
            self.apply_feedback(MiningFeedback::Idle);
            return;
        };
        let mut admitted = false;
        let mut crack: Option<(i64, i64, i64, i64)> = None;
        for entry in families.iter_shared() {
            let Ok(family) = entry.try_to::<VarDictionary>() else {
                continue;
            };
            let name = family
                .get("key")
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                .and_then(|k| k.get("logical_name"))
                .and_then(|v| v.try_to::<GString>().ok())
                .map(|s| s.to_string());
            let Some(records) = family
                .get("records")
                .and_then(|v| v.try_to::<VarArray>().ok())
            else {
                continue;
            };
            if records.len() != 1 {
                continue;
            }
            let Some(record) = records.at(0).try_to::<VarDictionary>().ok() else {
                continue;
            };
            match name.as_deref() {
                Some("session") => {
                    let phase = record
                        .get("phase")
                        .and_then(|v| v.try_to::<GString>().ok())
                        .map(|s| s.to_string());
                    let has_terminal = record
                        .get("terminal")
                        .is_some_and(|v| v.try_to::<VarDictionary>().is_ok());
                    admitted = phase.as_deref() == Some("Admitted") && !has_terminal;
                }
                Some("player-view") => {
                    if let Some(feedback) = record
                        .get("mining_feedback")
                        .and_then(|v| v.try_to::<VarDictionary>().ok())
                        && feedback
                            .get("tag")
                            .and_then(|v| v.try_to::<GString>().ok())
                            .map(|s| s.to_string())
                            .as_deref()
                            == Some("Crack")
                        && let Some(value) = feedback
                            .get("value")
                            .and_then(|v| v.try_to::<VarDictionary>().ok())
                        && let Some(target) = value
                            .get("target")
                            .and_then(|v| v.try_to::<VarDictionary>().ok())
                        && let (Some(x), Some(y), Some(z), Some(stage)) = (
                            target.get("x").and_then(|v| v.try_to::<i64>().ok()),
                            target.get("y").and_then(|v| v.try_to::<i64>().ok()),
                            target.get("z").and_then(|v| v.try_to::<i64>().ok()),
                            value.get("stage").and_then(|v| v.try_to::<i64>().ok()),
                        )
                    {
                        crack = Some((x, y, z, stage));
                    }
                }
                _ => {}
            }
        }
        if !admitted {
            self.hide_mesh();
            return;
        }
        match crack {
            Some((x, y, z, stage)) => self.show_crack(x, y, z, stage),
            None => self.hide_mesh(),
        }
    }
}

impl MornleaMiningOverlay {
    pub(crate) fn bind_bridge(
        &mut self,
        bridge: &mut Gd<MornleaClientBridge>,
    ) -> Result<(), &'static str> {
        self.mesh = self.base().try_get_node_as::<MeshInstance3D>("Crack");
        let Some(mesh) = self.mesh.as_ref() else {
            return Err("the mining overlay mesh node is missing");
        };
        let Some(mut material) = mesh
            .get_material_override()
            .and_then(|m| m.try_cast::<ShaderMaterial>().ok())
        else {
            return Err("the mining overlay cannot bind its material");
        };
        if !bridge
            .bind_mut()
            .bind_mining_overlay_typed(material.clone())
        {
            return Err("the mining overlay atlas is unavailable");
        }
        crate::terrain_resources::register_external_depth_material(&mut material);
        self.material = Some(material);
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        self.blocked = false;
        self.hide_mesh();
    }

    pub(crate) fn deactivate(&mut self) {
        self.release_warmup();
        self.hide_mesh();
        self.material = None;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        if !frame_admitted(frame) {
            self.hide_mesh();
            return;
        }
        let feedback = frame
            .families()
            .iter()
            .find_map(|family| match family.records() {
                FamilyRecords::PlayerView(items) if items.len() == 1 => {
                    Some(items[0].mining_feedback())
                }
                _ => None,
            });
        if let Some(feedback) = feedback {
            self.apply_feedback(feedback);
        }
    }

    fn apply_feedback(&mut self, feedback: MiningFeedback) {
        match feedback {
            MiningFeedback::Crack { target, stage } => self.show_crack(
                i64::from(target.x()),
                i64::from(target.y()),
                i64::from(target.z()),
                i64::from(stage),
            ),
            MiningFeedback::Idle | MiningFeedback::Broken { .. } => self.hide_mesh(),
        }
    }

    fn show_crack(&mut self, x: i64, y: i64, z: i64, stage: i64) {
        if self.blocked {
            self.hide_mesh();
            return;
        }
        let (Some(mesh), Some(material)) = (self.mesh.as_mut(), self.material.as_mut()) else {
            self.hide_mesh();
            return;
        };
        mesh.set_position(Vector3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5));
        material.set_shader_parameter("stage", &Variant::from(stage));
        mesh.set_visible(true);
    }

    fn hide_mesh(&mut self) {
        if let Some(mesh) = self.mesh.as_mut() {
            mesh.set_visible(false);
        }
    }

    fn release_warmup(&mut self) {
        if let Some(callable) = self.warmup_callable.take() {
            let mut server = RenderingServer::singleton();
            if server.is_connected("frame_post_draw", &callable) {
                server.disconnect("frame_post_draw", &callable);
            }
        }
        if let Some(mut preview) = self.base().get_node_or_null("PrepareCrack") {
            preview.queue_free();
        }
    }
}
