use ::client::contracts::{FamilyOperation, SessionEpoch};
use ::client::prediction::MiningFeedback;
use ::client::presentation::InventoryUiView;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use domain::items::{HOTBAR_SLOTS, ITEM_NONE};
use domain::{BlockPos, LookAngles};
use godot::classes::{INode, InputEvent, InputEventKey, InputEventMouseButton, Node};
use godot::prelude::*;

use crate::abi::boundary::CoreTokenValue;
use crate::bridge::MornleaClientBridge;
use crate::host::feature_host::MornleaFeatureHost;

use super::camera::{CameraMotionTrack, MornleaCamera, PlayerBodySample};
use super::desktop_input::MornleaDesktopInput;
use super::frame_admitted;
use super::mining_overlay::MornleaMiningOverlay;
use super::target_outline::TargetOutlineNode;
use super::viewmodel::ViewmodelNode;

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaPlayerViewFeature {
    bridge: Option<Gd<MornleaClientBridge>>,
    host: Option<Gd<MornleaFeatureHost>>,
    desktop_input: Option<Gd<MornleaDesktopInput>>,
    camera: Option<Gd<MornleaCamera>>,
    overlay: Option<Gd<MornleaMiningOverlay>>,
    target_outline: TargetOutlineNode,
    viewmodel: ViewmodelNode,
    epoch: i64,
    cached_token: Option<CoreTokenValue>,
    cached_epoch: Option<SessionEpoch>,
    cached_modal_ui_blocked: bool,
    cached_hud_hidden: bool,
    explicit_ui_blocked: bool,
    admitted: bool,
    motion: CameraMotionTrack,
    last_body: Option<PlayerBodySample>,
    last_rendered_body: Option<PlayerBodySample>,
    last_crosshair_block: Option<BlockPos>,
    mining_active: bool,
    last_swing_counter: u64,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaPlayerViewFeature {
    fn init(base: Base<Node>) -> Self {
        Self {
            bridge: None,
            host: None,
            desktop_input: None,
            camera: None,
            overlay: None,
            target_outline: TargetOutlineNode::default(),
            viewmodel: ViewmodelNode::default(),
            epoch: 0,
            cached_token: None,
            cached_epoch: None,
            cached_modal_ui_blocked: false,
            cached_hud_hidden: false,
            explicit_ui_blocked: false,
            admitted: false,
            motion: CameraMotionTrack::default(),
            last_body: None,
            last_rendered_body: None,
            last_crosshair_block: None,
            mining_active: false,
            last_swing_counter: 0,
            base,
        }
    }

    fn ready(&mut self) {
        self.camera = self.base().try_get_node_as::<MornleaCamera>("Camera");
        self.overlay = self
            .base()
            .try_get_node_as::<MornleaMiningOverlay>("MiningOverlay");
        let mut root = self.to_gd().upcast::<Node>();
        self.target_outline.ensure_mounted(&mut root);
        if let Some(camera) = self.camera.as_ref()
            && let Some(mut camera_3d) = camera.bind().camera_node()
        {
            self.viewmodel.ensure_mounted(&mut camera_3d);
        }
    }

    fn exit_tree(&mut self) {
        self.target_outline.teardown();
        self.viewmodel.teardown();
        self.host = None;
        self.desktop_input = None;
        self.cached_token = None;
        self.cached_epoch = None;
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        if !self.admitted || self.explicit_ui_blocked {
            return;
        }
        let event = match event.try_cast::<InputEventKey>() {
            Ok(key) => key.upcast::<InputEvent>(),
            Err(event) => match event.try_cast::<InputEventMouseButton>() {
                Ok(button) => button.upcast::<InputEvent>(),
                Err(_) => return,
            },
        };
        if event.is_echo() || !event.is_action_pressed("toggle_camera") {
            return;
        }
        self.refresh_host_state();
        if self.cached_modal_ui_blocked {
            return;
        }
        if let Some(camera) = self.camera.as_mut() {
            camera.bind_mut().cycle_perspective();
            self.mark_input_handled();
        }
    }

    fn process(&mut self, delta: f64) {
        self.refresh_host_state();
        let visuals_hidden = self.visuals_hidden();
        let (live_look, tick_alpha, primary_active, eating_active, swing_counter) =
            self.read_input_signals();
        if swing_counter != self.last_swing_counter {
            self.last_swing_counter = swing_counter;
            self.viewmodel.trigger_swing();
        }
        if self.explicit_ui_blocked || self.cached_modal_ui_blocked {
            self.motion.snap_to_current();
        }
        if let Some(mut sample) = self.last_body
            && self.admitted
            && !self.explicit_ui_blocked
        {
            if let Some(feet) = self.motion.interpolated_feet(tick_alpha) {
                sample.feet = feet;
            }
            if let Some((yaw, pitch)) = live_look {
                sample.yaw = yaw;
                sample.pitch = pitch;
            }
            self.last_rendered_body = Some(sample);
            let bridge = self.bridge.clone();
            let handles = self.cached_token.zip(self.cached_epoch);
            if let Some(camera) = self.camera.as_mut() {
                let _ = camera
                    .bind_mut()
                    .apply_body_sample(sample, |eye, dir, max| {
                        query_pullback(&bridge, handles, eye, dir, max)
                    });
            }
            self.update_target_outline(sample.yaw, sample.pitch, visuals_hidden);
        } else {
            self.last_rendered_body = None;
            self.last_crosshair_block = None;
            self.target_outline.hide();
        }

        let first_person = self
            .camera
            .as_ref()
            .is_some_and(|cam| cam.bind().perspective().is_first_person());
        self.viewmodel.update(
            delta as f32,
            self.admitted,
            first_person,
            visuals_hidden,
            primary_active || self.mining_active,
            eating_active,
        );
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
        self.explicit_ui_blocked = blocked;
        if let Some(camera) = self.camera.as_mut() {
            camera.bind_mut().set_ui_blocked(blocked);
        }
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.bind_mut().set_ui_blocked(blocked);
        }
        if blocked {
            self.motion.snap_to_current();
            self.last_crosshair_block = None;
            self.target_outline.hide();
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
        if let Some(mut camera_3d) = camera.bind().camera_node() {
            self.viewmodel.ensure_mounted(&mut camera_3d);
        }
        overlay.bind_mut().bind_bridge(bridge)?;
        self.bridge = Some(bridge.clone());
        self.host = self
            .base()
            .get_parent()
            .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok());
        Ok(())
    }

    pub(crate) fn activate(&mut self, epoch: i64) -> Result<(), &'static str> {
        let (Some(camera), Some(overlay)) = (self.camera.as_mut(), self.overlay.as_mut()) else {
            return Err("activation before player-view bind");
        };
        self.epoch = epoch;
        camera.bind_mut().activate()?;
        overlay.bind_mut().reset();
        self.clear_session_state();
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
        self.clear_session_state();
    }

    pub(crate) fn deactivate(&mut self) {
        self.cached_token = None;
        self.cached_epoch = None;
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.bind_mut().deactivate();
        }
        if let Some(camera) = self.camera.as_mut() {
            camera.bind_mut().deactivate();
        }
        self.clear_session_state();
        self.bridge = None;
        self.host = None;
        self.desktop_input = None;
        self.epoch = 0;
    }

    fn clear_session_state(&mut self) {
        self.admitted = false;
        self.motion.reset();
        self.last_body = None;
        self.last_rendered_body = None;
        self.last_crosshair_block = None;
        self.mining_active = false;
        self.cached_modal_ui_blocked = false;
        self.cached_hud_hidden = false;
        self.target_outline.hide();
        self.viewmodel.reset();
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) -> Result<(), String> {
        let admitted = frame_admitted(frame);
        self.admitted = admitted;
        self.cached_epoch = Some(frame.session_epoch());

        let mut mining_active = false;
        for family in frame.families() {
            match family.records() {
                FamilyRecords::PlayerView(items) => {
                    if let Some(record) = items.first() {
                        mining_active =
                            matches!(record.mining_feedback(), MiningFeedback::Crack { .. });
                    }
                }
                FamilyRecords::InventoryUi(records) => {
                    for record in records {
                        if let InventoryUiView::Inventory(inv) = record.view() {
                            if record.header().operation() == FamilyOperation::Upsert {
                                let slot = inv.selected().get();
                                if usize::from(slot) < HOTBAR_SLOTS
                                    && inv.hotbar().len() == HOTBAR_SLOTS
                                {
                                    let item = inv.hotbar()[usize::from(slot)].item();
                                    self.viewmodel.observe_held(slot, item);
                                }
                            } else {
                                self.viewmodel.observe_held(0, ITEM_NONE);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        self.mining_active = admitted && mining_active;

        let tick_counter = self.read_tick_counter();
        let (Some(camera), Some(overlay)) = (self.camera.as_mut(), self.overlay.as_mut()) else {
            return Err("player-view components are missing".to_string());
        };
        let observed = camera.bind_mut().observe_frame(frame)?;
        overlay.bind_mut().apply_frame(frame);

        if let Some((sample, reset_stamp)) = observed {
            self.motion.observe(sample.feet, tick_counter, reset_stamp);
            self.last_body = Some(sample);
        } else if !admitted {
            self.motion.reset();
            self.last_body = None;
            self.last_rendered_body = None;
            self.last_crosshair_block = None;
            self.target_outline.hide();
            self.viewmodel.reset();
        }
        Ok(())
    }

    pub(crate) fn is_third_person(&self) -> bool {
        self.camera
            .as_ref()
            .is_some_and(|cam| !cam.bind().perspective().is_first_person())
    }

    pub(crate) fn live_melee_ray(&self) -> Option<([f32; 3], [f32; 3], f32)> {
        if !self.admitted || self.explicit_ui_blocked || self.cached_modal_ui_blocked {
            return None;
        }
        let sample = self.last_rendered_body.or(self.last_body)?;
        let eye = sample.eye();
        let dir = crate::features::camera::perspective::look_forward(sample.yaw, sample.pitch);
        let mut max_dist = domain::combat::MELEE_REACH;
        if let Some(pos) = self.last_crosshair_block {
            max_dist = crate::hud::attack::clamp_melee_reach_for_block(eye, dir, pos, max_dist);
        }
        Some((eye, dir, max_dist))
    }

    fn visuals_hidden(&self) -> bool {
        self.explicit_ui_blocked || self.cached_modal_ui_blocked || self.cached_hud_hidden
    }

    fn desktop_input(&mut self) -> Option<Gd<MornleaDesktopInput>> {
        if self
            .desktop_input
            .as_ref()
            .is_some_and(|node| !node.is_instance_valid())
        {
            self.desktop_input = None;
        }
        if self.desktop_input.is_none() {
            self.desktop_input = self.base().get_parent().and_then(|parent| {
                parent.try_get_node_as::<MornleaDesktopInput>("DesktopInputFeature")
            });
        }
        self.desktop_input.clone()
    }

    fn read_tick_counter(&mut self) -> u64 {
        self.desktop_input()
            .map_or(0, |input| input.bind().tick_counter())
    }

    fn refresh_host_state(&mut self) {
        if self.host.is_none() {
            self.host = self
                .base()
                .get_parent()
                .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok());
        }
        let Some(host) = self.host.as_ref() else {
            return;
        };
        let guard = host.bind();
        self.cached_modal_ui_blocked = guard.ui_mode().blocks_world_input();
        self.cached_hud_hidden = guard.hud_hidden();
        if let Some((_, token, epoch)) = guard.session_handles() {
            self.cached_token = Some(token);
            self.cached_epoch = Some(epoch);
        }
    }

    fn read_input_signals(&mut self) -> (Option<(f32, f32)>, f32, bool, bool, u64) {
        let Some(input) = self.desktop_input() else {
            return (None, 1.0, false, false, self.last_swing_counter);
        };
        let guard = input.bind();
        (
            guard.live_look(),
            guard.tick_alpha(),
            guard.primary_active(),
            guard.eating_active(),
            guard.swing_counter(),
        )
    }

    fn update_target_outline(&mut self, yaw: f32, pitch: f32, ui_blocked: bool) {
        if !self.admitted || ui_blocked {
            self.last_crosshair_block = None;
            self.target_outline.hide();
            return;
        }
        let (Some(bridge), Some(token), Some(epoch)) =
            (self.bridge.as_ref(), self.cached_token, self.cached_epoch)
        else {
            self.last_crosshair_block = None;
            self.target_outline.hide();
            return;
        };
        let Ok(look) = LookAngles::try_new(yaw, pitch) else {
            self.last_crosshair_block = None;
            self.target_outline.hide();
            return;
        };
        let target = bridge
            .bind()
            .query_crosshair_target_typed(token, epoch, look)
            .ok()
            .and_then(|hit| hit.block.map(|block| (block.pos, block.block_id)));
        self.last_crosshair_block = target.map(|(pos, _)| pos);
        let anchor = self
            .camera
            .as_ref()
            .and_then(|c| c.bind().camera_node())
            .map(|n| n.get_global_position());
        self.target_outline
            .update(self.admitted, ui_blocked, target, anchor);
    }

    fn mark_input_handled(&self) {
        if let Some(mut viewport) = self.base().get_viewport() {
            viewport.set_input_as_handled();
        }
    }
}

fn query_pullback(
    bridge: &Option<Gd<MornleaClientBridge>>,
    handles: Option<(CoreTokenValue, SessionEpoch)>,
    eye: [f32; 3],
    dir: [f32; 3],
    max_distance: f32,
) -> f32 {
    let (Some(bridge), Some((token, epoch))) = (bridge.as_ref(), handles) else {
        return max_distance;
    };
    bridge
        .bind()
        .query_camera_pullback_typed(token, epoch, eye, dir, max_distance)
        .unwrap_or(max_distance)
}
