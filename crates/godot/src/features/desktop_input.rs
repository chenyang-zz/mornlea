use ::client::contracts::SessionEpoch;
use ::client::input::{ClientIntent, InputAction, InputBatch};
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use domain::{HeldActions, LookAngles, Movement, PlayerControl, PlayerControlParts};
use godot::classes::input::MouseMode;
use godot::classes::{
    INode, Input, InputEvent, InputEventMouseButton, InputEventMouseMotion, Node, Window,
};
use godot::prelude::*;

use crate::bridge::MornleaClientBridge;

use super::frame_admitted;

const RADIANS_PER_PIXEL: f64 = 0.0025;
const PITCH_LIMIT: f64 = std::f64::consts::FRAC_PI_2 - 0.01;

pub(crate) fn wrap_tau(value: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let wrapped = value - (value / tau).round_ties_even() * tau;
    if wrapped == -0.0 { 0.0 } else { wrapped }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RawDeviceState {
    pub focused: bool,
    pub escape: bool,
    pub move_forward: bool,
    pub move_back: bool,
    pub move_left: bool,
    pub move_right: bool,
    pub jump: bool,
    pub primary: bool,
    pub secondary: bool,
    pub sprint: bool,
    pub sneak: bool,
}

#[derive(Debug)]
pub(crate) struct DesktopInputState {
    last_active: bool,
    playing: bool,
    look_changed: bool,
    capture_click: bool,
    captured: bool,
    focused: bool,
    yaw: f64,
    pitch: f64,
}

impl Default for DesktopInputState {
    fn default() -> Self {
        Self {
            last_active: false,
            playing: false,
            look_changed: false,
            capture_click: false,
            captured: false,
            focused: true,
            yaw: 0.0,
            pitch: 0.0,
        }
    }
}

impl DesktopInputState {
    pub(crate) fn captured(&self) -> bool {
        self.captured
    }

    #[cfg(test)]
    pub(crate) fn yaw(&self) -> f64 {
        self.yaw
    }

    #[cfg(test)]
    pub(crate) fn pitch(&self) -> f64 {
        self.pitch
    }

    pub(crate) fn leave_scene(&mut self) -> bool {
        let was_captured = self.release_cursor();
        self.last_active = false;
        self.look_changed = false;
        self.playing = false;
        self.yaw = 0.0;
        self.pitch = 0.0;
        was_captured
    }

    pub(crate) fn capture_cursor(&mut self) {
        self.captured = true;
    }

    pub(crate) fn release_cursor(&mut self) -> bool {
        let was_captured = self.captured;
        self.captured = false;
        self.capture_click = false;
        was_captured
    }

    pub(crate) fn on_frame_admitted(
        &mut self,
        admitted: bool,
        confirmed_look: Option<(f64, f64)>,
        focused: bool,
    ) -> Option<bool> {
        if !admitted {
            if self.playing && self.leave_scene() {
                return Some(false);
            }
            return None;
        }
        if self.playing {
            return None;
        }
        self.playing = true;
        if let Some((yaw, pitch)) = confirmed_look {
            self.yaw = yaw;
            self.pitch = pitch;
        }
        self.focused = focused;
        if self.focused {
            self.capture_cursor();
            return Some(true);
        }
        None
    }

    pub(crate) fn on_escape_pressed(&mut self) -> bool {
        if self.captured {
            return self.release_cursor();
        }
        false
    }

    pub(crate) fn on_mouse_motion(&mut self, dx: f64, dy: f64) {
        if !self.captured || !self.focused {
            return;
        }
        let dx = if dx.is_finite() { dx } else { 0.0 };
        let dy = if dy.is_finite() { dy } else { 0.0 };
        if dx != 0.0 || dy != 0.0 {
            self.yaw = wrap_tau(self.yaw - dx * RADIANS_PER_PIXEL);
            self.pitch = (self.pitch - dy * RADIANS_PER_PIXEL).clamp(-PITCH_LIMIT, PITCH_LIMIT);
            self.look_changed = true;
        }
    }

    pub(crate) fn on_unhandled_primary_click(&mut self, focused: bool, escape_held: bool) -> bool {
        if !self.playing || self.captured || !focused || escape_held {
            return false;
        }
        self.capture_cursor();
        self.capture_click = true;
        true
    }

    pub(crate) fn sample(&mut self, device: RawDeviceState) -> (bool, Option<PlayerControl>) {
        self.focused = device.focused;
        let mut released_cursor = false;
        if !self.focused || device.escape {
            released_cursor = self.release_cursor();
        } else if !device.primary {
            self.capture_click = false;
        }
        let active = self.captured;
        let move_x = if active {
            i8::from(device.move_right) - i8::from(device.move_left)
        } else {
            0
        };
        let move_z = if active {
            i8::from(device.move_forward) - i8::from(device.move_back)
        } else {
            0
        };
        let jump = active && device.jump;
        let actions = HeldActions {
            primary: active && !self.capture_click && device.primary,
            eating: active && device.secondary,
            sprinting: active && device.sprint,
            sneaking: active && device.sneak,
        };
        let moving = move_x != 0
            || move_z != 0
            || jump
            || actions.primary
            || actions.eating
            || actions.sprinting
            || actions.sneaking;
        if !moving && !self.last_active && !self.look_changed {
            return (released_cursor, None);
        }
        self.last_active = moving;
        self.look_changed = false;
        let look = LookAngles::try_new(self.yaw as f32, self.pitch as f32).ok();
        let control = look.map(|look| {
            PlayerControl::new(PlayerControlParts {
                movement: Movement {
                    move_x,
                    move_z,
                    jump,
                },
                look,
                actions,
            })
        });
        (released_cursor, control)
    }
}

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaDesktopInput {
    bridge: Option<Gd<MornleaClientBridge>>,
    window: Option<Gd<Window>>,
    epoch: i64,
    state: DesktopInputState,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaDesktopInput {
    fn init(base: Base<Node>) -> Self {
        Self {
            bridge: None,
            window: None,
            epoch: 0,
            state: DesktopInputState::default(),
            base,
        }
    }

    fn exit_tree(&mut self) {
        self.window = None;
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        if self.state.captured() && event.is_action_pressed("escape") {
            if self.state.on_escape_pressed() {
                Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
            }
            return;
        }
        if let Ok(motion) = event.try_cast::<InputEventMouseMotion>() {
            let delta = motion.get_screen_relative();
            self.state
                .on_mouse_motion(f64::from(delta.x), f64::from(delta.y));
        }
    }

    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        if let Ok(button) = event.try_cast::<InputEventMouseButton>()
            && button.is_action_pressed("primary")
        {
            let focused = self.window_focused();
            let escape_held = Input::singleton().is_action_pressed("escape");
            if self.state.on_unhandled_primary_click(focused, escape_held) {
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
    }

    pub(crate) fn activate(&mut self, epoch: i64) {
        self.epoch = epoch;
        self.state.focused = true;
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.epoch = epoch;
        if self.state.leave_scene() {
            Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
        }
    }

    pub(crate) fn deactivate(&mut self) {
        if self.state.leave_scene() {
            Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
        }
        self.bridge = None;
        self.window = None;
        self.epoch = 0;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        let admitted = frame_admitted(frame);
        let confirmed_look = frame
            .families()
            .iter()
            .find_map(|family| match family.records() {
                FamilyRecords::PlayerView(items) => items
                    .first()
                    .map(|view| (view.confirmed_pose().yaw(), view.confirmed_pose().pitch())),
                _ => None,
            });
        let focused = if admitted {
            self.window_focused()
        } else {
            false
        };
        if let Some(capture) = self
            .state
            .on_frame_admitted(admitted, confirmed_look, focused)
        {
            Input::singleton().set_mouse_mode(if capture {
                MouseMode::CAPTURED
            } else {
                MouseMode::VISIBLE
            });
        }
    }

    pub(crate) fn sample_input(&mut self, epoch: SessionEpoch) -> Option<InputBatch> {
        let device = Input::singleton();
        let raw = RawDeviceState {
            focused: self.window_focused(),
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
        let (released, control) = self.state.sample(raw);
        if released {
            Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
        }
        let control = control?;
        InputBatch::try_new(
            epoch,
            vec![InputAction {
                intent: ClientIntent::PlayerInput(control),
                container: None,
                crafting: None,
            }],
        )
        .ok()
    }

    fn window_focused(&mut self) -> bool {
        if self.window.is_none() {
            self.window = self.base().get_window();
        }
        self.window.as_ref().is_some_and(|w| w.has_focus())
    }
}
