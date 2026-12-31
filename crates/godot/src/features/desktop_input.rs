mod interact;
mod state;
mod survival;
#[cfg(test)]
mod tests;

use ::client::contracts::{FamilyOperation, SessionEpoch};
use ::client::input::InputBatch;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use ::client::presentation::{InventoryUiView, WorldUiView};
use domain::items::HOTBAR_SLOTS;
use godot::classes::input::MouseMode;
use godot::classes::{
    INode, Input, InputEvent, InputEventMouseButton, InputEventMouseMotion, Node, Window,
};
use godot::prelude::*;

use crate::abi::boundary::CoreTokenValue;
use crate::bridge::MornleaClientBridge;
use crate::host::feature_host::MornleaFeatureHost;

use super::frame_admitted;
use interact::InteractionTarget;

pub(crate) use state::{DesktopInputState, RawDeviceState, wrap_tau};

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaDesktopInput {
    bridge: Option<Gd<MornleaClientBridge>>,
    host: Option<Gd<MornleaFeatureHost>>,
    window: Option<Gd<Window>>,
    epoch: i64,
    cached_token: Option<CoreTokenValue>,
    cached_ui_blocked: bool,
    state: DesktopInputState,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaDesktopInput {
    fn init(base: Base<Node>) -> Self {
        Self {
            bridge: None,
            host: None,
            window: None,
            epoch: 0,
            cached_token: None,
            cached_ui_blocked: false,
            state: DesktopInputState::default(),
            base,
        }
    }

    fn exit_tree(&mut self) {
        self.window = None;
        self.host = None;
        self.cached_token = None;
    }

    fn process(&mut self, _delta: f64) {
        self.refresh_host_state();
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        let event = match event.try_cast::<InputEventMouseMotion>() {
            Ok(motion) => {
                if !self.cached_ui_blocked {
                    let delta = motion.get_screen_relative();
                    self.state
                        .on_mouse_motion(f64::from(delta.x), f64::from(delta.y));
                }
                return;
            }
            Err(event) => event,
        };

        if !event.is_echo() {
            if event.is_action_pressed("debug_overlay") {
                if let Some(mut host) = self.feature_host()
                    && host.bind().dev_mode()
                {
                    host.bind_mut().toggle_debug_overlay();
                    self.mark_input_handled();
                }
                return;
            }
            if self.state.playing() {
                if event.is_action_pressed("escape") {
                    self.handle_escape_press();
                    return;
                }
                if (event.is_action_pressed("inventory") && self.handle_inventory_press())
                    || (event.is_action_pressed("chat") && self.handle_chat_press())
                    || (event.is_action_pressed("toggle_cursor") && self.handle_toggle_cursor())
                    || (event.is_action_pressed("drop") && self.handle_drop_press())
                {
                    return;
                }
            }
        }

        if let Ok(button) = event.try_cast::<InputEventMouseButton>()
            && !button.is_echo()
        {
            self.refresh_host_ui_blocked();
            if !self.cached_ui_blocked {
                if button.is_action_pressed("primary") {
                    self.state.on_primary_pressed();
                } else if button.is_action_pressed("secondary") {
                    self.state.on_secondary_pressed();
                }
            }
        }
    }

    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        if let Ok(button) = event.try_cast::<InputEventMouseButton>()
            && button.is_action_pressed("primary")
        {
            self.refresh_host_ui_blocked();
            let focused = self.window_focused();
            let escape_held = Input::singleton().is_action_pressed("escape");
            if !self.cached_ui_blocked
                && self.state.on_unhandled_primary_click(focused, escape_held)
            {
                Input::singleton().set_mouse_mode(MouseMode::CAPTURED);
            }
        }
    }
}

#[godot_api]
impl MornleaDesktopInput {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "platform.desktop.input" {
            GString::new()
        } else {
            GString::from("unexpected desktop-input feature ID")
        }
    }

    #[func]
    fn bind_host(&mut self, services_path: GString) -> GString {
        let Some(bridge) = self
            .base()
            .try_get_node_as::<MornleaClientBridge>(services_path.to_string().as_str())
        else {
            return GString::from("typed bridge service node is missing");
        };
        self.bind_bridge(bridge);
        GString::new()
    }

    #[func]
    fn activate_feature(&mut self, epoch: i64) -> GString {
        self.activate(epoch);
        GString::new()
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

impl MornleaDesktopInput {
    pub(crate) fn bind_bridge(&mut self, bridge: Gd<MornleaClientBridge>) {
        self.bridge = Some(bridge);
        self.host = self
            .base()
            .get_parent()
            .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok());
    }

    pub(crate) fn activate(&mut self, epoch: i64) {
        self.epoch = epoch;
        self.state.focused = true;
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.epoch = epoch;
        self.cached_ui_blocked = false;
        self.leave_scene_on_disconnect();
    }

    pub(crate) fn leave_scene_on_disconnect(&mut self) {
        if self.state.leave_scene() {
            Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
        }
    }

    pub(crate) fn deactivate(&mut self) {
        if self.state.leave_scene() {
            Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
        }
        self.bridge = None;
        self.host = None;
        self.window = None;
        self.cached_token = None;
        self.cached_ui_blocked = false;
        self.epoch = 0;
    }

    pub(crate) fn live_look(&self) -> Option<(f32, f32)> {
        self.state.live_look()
    }

    pub(crate) fn primary_active(&self) -> bool {
        self.state.primary_active()
    }

    pub(crate) fn eating_active(&self) -> bool {
        self.state.eating_active()
    }

    pub(crate) fn swing_counter(&self) -> u64 {
        self.state.swing_counter()
    }

    pub(crate) fn tick_counter(&self) -> u64 {
        self.state.tick_counter()
    }

    pub(crate) fn tick_alpha(&self) -> f32 {
        self.state.tick_alpha()
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        let admitted = frame_admitted(frame);
        if !admitted {
            if let Some(capture) = self.state.on_frame_admitted(false, None, false) {
                Self::apply_mouse_mode(capture);
            }
            return;
        }
        let player_view = frame
            .families()
            .iter()
            .find_map(|family| match family.records() {
                FamilyRecords::PlayerView(items) => items.first(),
                _ => None,
            });
        let confirmed_look =
            player_view.map(|view| (view.confirmed_pose().yaw(), view.confirmed_pose().pitch()));
        for family in frame.families() {
            match family.records() {
                FamilyRecords::InventoryUi(records) => {
                    for record in records {
                        if let InventoryUiView::Inventory(inv) = record.view() {
                            if record.header().operation() == FamilyOperation::Upsert {
                                let slot = inv.selected().get();
                                if usize::from(slot) < HOTBAR_SLOTS
                                    && inv.hotbar().len() == HOTBAR_SLOTS
                                {
                                    self.state.observe_inventory(
                                        slot,
                                        inv.hotbar()[usize::from(slot)].clone(),
                                    );
                                }
                            } else {
                                self.state.clear_inventory();
                            }
                        }
                    }
                }
                FamilyRecords::WorldUi(records) => {
                    for record in records {
                        if let WorldUiView::Survival(survival) = record.view()
                            && record.header().operation() == FamilyOperation::Upsert
                        {
                            self.state.observe_survival(
                                survival.hunger(),
                                survival.health() > 0,
                                confirmed_look,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        let focused = self.window_focused();
        if let Some(capture) = self.state.on_frame_admitted(true, confirmed_look, focused) {
            Self::apply_mouse_mode(capture);
        }
        if let Some(view) = player_view {
            self.state.observe_player_view(view);
        }
    }

    pub(crate) fn sample_input(
        &mut self,
        delta: f64,
        token: CoreTokenValue,
        epoch: SessionEpoch,
        ui_blocked: bool,
    ) -> Option<InputBatch> {
        self.cached_token = Some(token);
        self.cached_ui_blocked = ui_blocked;
        let device = Input::singleton();
        let raw = RawDeviceState {
            focused: self.window_focused(),
            #[cfg(test)]
            escape: device.is_action_pressed("escape"),
            move_forward: device.is_action_pressed("move_forward"),
            move_back: device.is_action_pressed("move_back"),
            move_left: device.is_action_pressed("move_left"),
            move_right: device.is_action_pressed("move_right"),
            jump: device.is_action_pressed("jump"),
            primary: device.is_action_pressed("primary"),
            secondary: device.is_action_pressed("secondary"),
            sprint: device.is_action_pressed("sprint"),
            sneak: device.is_action_pressed("sneak"),
        };
        let bridge = self.bridge.clone();
        let sample = self
            .state
            .sample_cadence(delta, raw, ui_blocked, |look| match &bridge {
                Some(bridge) => bridge
                    .bind()
                    .query_crosshair_target_typed(token, epoch, look)
                    .map(InteractionTarget::from)
                    .unwrap_or_default(),
                None => InteractionTarget::default(),
            });
        if sample.released_cursor {
            Self::apply_mouse_mode(false);
        }
        if sample.actions.is_empty() {
            return None;
        }
        InputBatch::try_new(epoch, sample.actions).ok()
    }

    fn feature_host(&mut self) -> Option<Gd<MornleaFeatureHost>> {
        if self.host.is_none() {
            self.host = self
                .base()
                .get_parent()
                .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok());
        }
        self.host.clone()
    }

    fn refresh_host_state(&mut self) {
        let Some(host) = self.feature_host() else {
            return;
        };
        let (token, blocked) = {
            let guard = host.bind();
            (
                guard.session_handles().map(|(_, token, _)| token),
                guard.ui_mode().blocks_world_input(),
            )
        };
        self.cached_token = token;
        self.cached_ui_blocked = blocked;
        let focused = self.window_focused();
        if let Some(capture) = self.state.set_ui_blocked(blocked, focused) {
            Self::apply_mouse_mode(capture);
        }
    }

    fn refresh_host_ui_blocked(&mut self) {
        if let Some(host) = self.feature_host() {
            let blocked = host.bind().ui_mode().blocks_world_input();
            self.cached_ui_blocked = blocked;
            let focused = self.window_focused();
            if let Some(capture) = self.state.set_ui_blocked(blocked, focused) {
                Self::apply_mouse_mode(capture);
            }
        }
    }

    fn handle_escape_press(&mut self) {
        let focused = self.window_focused();
        let Some(mut host) = self.feature_host() else {
            if self.state.captured() && self.state.on_escape_pressed() {
                Self::apply_mouse_mode(false);
                self.mark_input_handled();
            }
            return;
        };
        let mut mode = host.bind().ui_mode().clone();
        let transition = interact::apply_escape_key(&mut mode, focused);
        self.commit_modal_transition(&mut host, mode, transition, focused);
    }

    fn handle_inventory_press(&mut self) -> bool {
        let focused = self.window_focused();
        let Some(mut host) = self.feature_host() else {
            return false;
        };
        let mut mode = host.bind().ui_mode().clone();
        let transition = interact::apply_inventory_key(&mut mode, focused);
        self.commit_modal_transition(&mut host, mode, transition, focused)
    }

    fn handle_chat_press(&mut self) -> bool {
        let focused = self.window_focused();
        let Some(mut host) = self.feature_host() else {
            return false;
        };
        let mut mode = host.bind().ui_mode().clone();
        let transition = interact::apply_chat_key(&mut mode);
        self.commit_modal_transition(&mut host, mode, transition, focused)
    }

    fn commit_modal_transition(
        &mut self,
        host: &mut Gd<MornleaFeatureHost>,
        mode: crate::host::ui_mode::DesktopUiMode,
        transition: interact::ModalTransition,
        focused: bool,
    ) -> bool {
        if !transition.handled {
            return false;
        }
        let blocked = mode.blocks_world_input();
        {
            let mut guard = host.bind_mut();
            guard.set_ui_mode(mode);
            if let Some(action) = transition.close_action {
                guard.submit_actions_typed(vec![action]);
            }
        }
        self.cached_ui_blocked = blocked;
        self.apply_modal_cursor(blocked, transition.capture_cursor, focused);
        self.mark_input_handled();
        true
    }

    fn handle_toggle_cursor(&mut self) -> bool {
        self.refresh_host_ui_blocked();
        let focused = self.window_focused();
        if let Some(capture) = self.state.toggle_cursor(self.cached_ui_blocked, focused) {
            Self::apply_mouse_mode(capture);
            self.mark_input_handled();
            return true;
        }
        false
    }

    fn handle_drop_press(&mut self) -> bool {
        self.refresh_host_ui_blocked();
        if self.state.queue_drop(self.cached_ui_blocked) {
            self.mark_input_handled();
            return true;
        }
        false
    }

    fn apply_modal_cursor(&mut self, blocked: bool, explicit: Option<bool>, focused: bool) {
        let sync = self.state.set_ui_blocked(blocked, focused);
        match explicit.or(sync) {
            Some(true) => {
                self.state.capture_cursor();
                Self::apply_mouse_mode(true);
            }
            Some(false) => {
                self.state.release_cursor();
                Self::apply_mouse_mode(false);
            }
            None => {}
        }
    }

    fn apply_mouse_mode(captured: bool) {
        Input::singleton().set_mouse_mode(if captured {
            MouseMode::CAPTURED
        } else {
            MouseMode::VISIBLE
        });
    }

    fn mark_input_handled(&self) {
        if let Some(mut viewport) = self.base().get_viewport() {
            viewport.set_input_as_handled();
        }
    }

    fn window_focused(&mut self) -> bool {
        if self.window.is_none() {
            self.window = self.base().get_window();
        }
        self.window.as_ref().is_some_and(|w| w.has_focus())
    }
}
