use ::client::input::{ClientIntent, InputAction};
use ::client::presentation::CorrectionReason;
use ::client::presentation::frame::PlayerViewRecord;
use domain::items::ItemStack;
use domain::{HeldActions, LookAngles, Movement, PlayerControl, PlayerControlParts};

use super::interact::{InteractionTarget, SecondaryUseTracker};

const RADIANS_PER_PIXEL: f64 = 0.0025;
const PITCH_LIMIT: f64 = std::f64::consts::FRAC_PI_2 - 0.01;
pub(crate) const TICK_STEP_SECONDS: f64 = 0.05;
const MAX_FRAME_DELTA_SECONDS: f64 = 0.20;
const MAX_TICKS_PER_SAMPLE: u8 = 4;
const TELEPORT_HORIZ_SQ: f64 = 25.0;
const TELEPORT_VERT_DELTA: f64 = 8.0;

pub(crate) fn wrap_tau(value: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let wrapped = value - (value / tau).round_ties_even() * tau;
    if wrapped == -0.0 { 0.0 } else { wrapped }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RawDeviceState {
    pub focused: bool,
    #[cfg(test)]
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

#[derive(Debug, Default)]
pub(crate) struct TickSample {
    pub released_cursor: bool,
    pub actions: Vec<InputAction>,
}

fn plain_action(intent: ClientIntent) -> InputAction {
    InputAction {
        intent,
        container: None,
        crafting: None,
    }
}

#[derive(Debug)]
pub(crate) struct DesktopInputState {
    last_active: bool,
    playing: bool,
    look_changed: bool,
    capture_click: bool,
    captured: bool,
    pub(crate) focused: bool,
    ui_blocked: bool,
    yaw: f64,
    pitch: f64,
    last_confirmed_pos: Option<[f64; 3]>,
    last_confirmed_rev: Option<u64>,
    last_reset_stamp: Option<(u64, u64)>,
    was_alive: bool,
    step_accumulator: f64,
    tick_counter: u64,
    secondary: SecondaryUseTracker,
    primary_click_latched: bool,
    primary_active: bool,
    queued_actions: Vec<InputAction>,
    swing_counter: u64,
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
            ui_blocked: false,
            yaw: 0.0,
            pitch: 0.0,
            last_confirmed_pos: None,
            last_confirmed_rev: None,
            last_reset_stamp: None,
            was_alive: true,
            step_accumulator: 0.0,
            tick_counter: 0,
            secondary: SecondaryUseTracker::default(),
            primary_click_latched: false,
            primary_active: false,
            queued_actions: Vec::new(),
            swing_counter: 0,
        }
    }
}

impl DesktopInputState {
    pub(crate) fn playing(&self) -> bool {
        self.playing
    }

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

    pub(crate) fn live_look(&self) -> Option<(f32, f32)> {
        (self.playing && !self.ui_blocked && self.yaw.is_finite() && self.pitch.is_finite())
            .then_some((self.yaw as f32, self.pitch as f32))
    }

    pub(crate) fn swing_counter(&self) -> u64 {
        self.swing_counter
    }

    pub(crate) fn tick_counter(&self) -> u64 {
        self.tick_counter
    }

    pub(crate) fn tick_alpha(&self) -> f32 {
        if !self.playing || !self.focused || self.ui_blocked || !self.step_accumulator.is_finite() {
            return 1.0;
        }
        (self.step_accumulator / TICK_STEP_SECONDS).clamp(0.0, 1.0) as f32
    }

    pub(crate) fn primary_active(&self) -> bool {
        self.primary_active
    }

    pub(crate) fn eating_active(&self) -> bool {
        self.secondary.eating()
    }

    pub(crate) fn holding_empty_bucket(&self) -> bool {
        self.secondary.holding_empty_bucket()
    }

    pub(crate) fn leave_scene(&mut self) -> bool {
        let was_captured = self.release_cursor();
        *self = Self::default();
        was_captured
    }

    pub(crate) fn capture_cursor(&mut self) {
        self.captured = true;
    }

    pub(crate) fn release_cursor(&mut self) -> bool {
        let was_captured = self.captured;
        self.captured = false;
        self.capture_click = false;
        self.secondary.release_active();
        self.primary_click_latched = false;
        self.primary_active = false;
        was_captured
    }

    pub(crate) fn on_frame_admitted(
        &mut self,
        admitted: bool,
        confirmed_look: Option<(f64, f64)>,
        focused: bool,
    ) -> Option<bool> {
        if !admitted {
            return (self.playing && self.leave_scene()).then_some(false);
        }
        if self.playing {
            return None;
        }
        self.playing = true;
        if let Some((yaw, pitch)) = confirmed_look {
            self.resync_look(yaw, pitch);
        }
        self.focused = focused;
        if self.focused && !self.ui_blocked {
            self.capture_cursor();
            return Some(true);
        }
        None
    }

    pub(crate) fn observe_player_view(&mut self, record: &PlayerViewRecord) {
        let confirmed = record.confirmed_pose();
        let rev = record.header().revision().get();
        let pos = confirmed.position();
        let mut should_resync = false;

        if let Some(correction) = record.correction()
            && correction.reason() == CorrectionReason::AuthoritativeReset
        {
            let stamp = (rev, correction.last_input_sequence());
            if self.last_reset_stamp != Some(stamp) {
                self.last_reset_stamp = Some(stamp);
                should_resync = true;
            }
        }
        if let Some(prev) = self.last_confirmed_pos
            && self.last_confirmed_rev != Some(rev)
        {
            let (dx, dy, dz) = (pos[0] - prev[0], pos[1] - prev[1], pos[2] - prev[2]);
            if dx * dx + dz * dz > TELEPORT_HORIZ_SQ || dy.abs() > TELEPORT_VERT_DELTA {
                should_resync = true;
            }
        }

        self.last_confirmed_pos = Some(pos);
        self.last_confirmed_rev = Some(rev);
        if should_resync {
            self.resync_look(confirmed.yaw(), confirmed.pitch());
        }
    }

    pub(crate) fn observe_cooldown(&mut self, cooldown: &domain::ItemCooldown) {
        self.secondary.observe_cooldown(cooldown);
    }

    pub(crate) fn observe_inventory(&mut self, selected_slot: u8, stack: ItemStack) {
        self.secondary.observe_inventory(selected_slot, stack);
    }

    pub(crate) fn clear_inventory(&mut self) {
        self.secondary.clear_inventory();
    }

    pub(crate) fn observe_survival(
        &mut self,
        hunger: u8,
        alive: bool,
        confirmed_look: Option<(f64, f64)>,
    ) {
        self.secondary.observe_hunger(hunger);
        if !self.was_alive
            && alive
            && let Some((yaw, pitch)) = confirmed_look
        {
            self.resync_look(yaw, pitch);
        }
        self.was_alive = alive;
    }

    pub(crate) fn set_ui_blocked(&mut self, blocked: bool, focused: bool) -> Option<bool> {
        let was_blocked = self.ui_blocked;
        self.ui_blocked = blocked;
        self.focused = focused;
        if blocked {
            return self.release_cursor().then_some(false);
        }
        if was_blocked && self.playing && focused && !self.captured {
            self.capture_cursor();
            return Some(true);
        }
        None
    }

    pub(crate) fn toggle_cursor(&mut self, ui_blocked: bool, focused: bool) -> Option<bool> {
        if !self.playing || ui_blocked {
            return None;
        }
        self.focused = focused;
        if self.captured {
            self.release_cursor();
            Some(false)
        } else if focused {
            self.capture_cursor();
            Some(true)
        } else {
            None
        }
    }

    pub(crate) fn on_escape_pressed(&mut self) -> bool {
        self.captured && self.release_cursor()
    }

    pub(crate) fn on_mouse_motion(&mut self, dx: f64, dy: f64) {
        if !self.captured || !self.focused || self.ui_blocked {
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
        if !self.playing || self.captured || !focused || escape_held || self.ui_blocked {
            return false;
        }
        self.capture_cursor();
        self.capture_click = true;
        true
    }

    pub(crate) fn on_primary_pressed(&mut self) {
        if self.playing && self.captured && !self.ui_blocked {
            self.primary_click_latched = true;
            self.swing_counter = self.swing_counter.wrapping_add(1);
        }
    }

    pub(crate) fn on_secondary_pressed(&mut self) {
        if self.playing && self.captured && !self.ui_blocked {
            self.secondary.queue_click();
        }
    }

    pub(crate) fn queue_drop(&mut self, ui_blocked: bool) -> bool {
        if !self.playing || ui_blocked {
            return false;
        }
        self.queued_actions
            .push(plain_action(ClientIntent::DropSelectedItem));
        true
    }

    pub(crate) fn accumulate_delta(&mut self, delta_seconds: f64) {
        if !self.playing || !delta_seconds.is_finite() || delta_seconds <= 0.0 {
            return;
        }
        let limit = TICK_STEP_SECONDS * f64::from(MAX_TICKS_PER_SAMPLE);
        self.step_accumulator =
            (self.step_accumulator + delta_seconds.min(MAX_FRAME_DELTA_SECONDS)).min(limit);
    }

    #[cfg(test)]
    pub(crate) fn sample(&mut self, device: RawDeviceState) -> (bool, Option<PlayerControl>) {
        let released = (!device.focused || device.escape) && self.release_cursor();
        let (tick_released, control, _) =
            self.sample_one_tick(device, self.ui_blocked, |_| InteractionTarget::default());
        (released || tick_released, control)
    }

    pub(crate) fn sample_cadence<F>(
        &mut self,
        delta_seconds: f64,
        device: RawDeviceState,
        ui_blocked: bool,
        mut query_target: F,
    ) -> TickSample
    where
        F: FnMut(LookAngles) -> InteractionTarget,
    {
        self.accumulate_delta(delta_seconds);
        let mut result = TickSample::default();
        self.ui_blocked = ui_blocked;
        self.focused = device.focused;

        if !self.focused || ui_blocked {
            result.released_cursor = self.release_cursor();
            self.step_accumulator = 0.0;
            if self.last_active {
                let (rel, control, _) =
                    self.sample_one_tick(device, true, |_| InteractionTarget::default());
                result.released_cursor |= rel;
                if let Some(control) = control {
                    result
                        .actions
                        .push(plain_action(ClientIntent::PlayerInput(control)));
                }
            }
            result.actions.extend(self.queued_actions.drain(..));
            return result;
        }

        let mut ticks: u8 = 0;
        while self.step_accumulator >= TICK_STEP_SECONDS && ticks < MAX_TICKS_PER_SAMPLE {
            self.step_accumulator -= TICK_STEP_SECONDS;
            ticks += 1;
        }
        if ticks == 0 {
            result.actions.extend(self.queued_actions.drain(..));
            return result;
        }
        self.tick_counter = self.tick_counter.wrapping_add(1);
        for _ in 0..ticks {
            let (rel, control, extra) = self.sample_one_tick(device, ui_blocked, &mut query_target);
            result.released_cursor |= rel;
            if let Some(control) = control {
                result
                    .actions
                    .push(plain_action(ClientIntent::PlayerInput(control)));
            }
            result.actions.extend(self.queued_actions.drain(..));
            if let Some(intent) = extra {
                result.actions.push(plain_action(intent));
            }
        }
        result
    }

    fn resync_look(&mut self, yaw: f64, pitch: f64) {
        if yaw.is_finite() {
            self.yaw = wrap_tau(yaw);
        }
        if pitch.is_finite() {
            self.pitch = pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT);
        }
        self.look_changed = false;
    }

    fn sample_one_tick<F>(
        &mut self,
        device: RawDeviceState,
        ui_blocked: bool,
        mut query_target: F,
    ) -> (bool, Option<PlayerControl>, Option<ClientIntent>)
    where
        F: FnMut(LookAngles) -> InteractionTarget,
    {
        self.focused = device.focused;
        let released_cursor = if !self.focused || ui_blocked {
            self.release_cursor()
        } else {
            if !device.primary {
                self.capture_click = false;
            }
            false
        };

        let active = self.captured && !ui_blocked;
        let look = LookAngles::try_new(self.yaw as f32, self.pitch as f32).ok();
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
        let latched_primary = std::mem::take(&mut self.primary_click_latched);
        let primary = active && !self.capture_click && (device.primary || latched_primary);
        let sprinting = active && device.sprint;
        let sneaking = active && device.sneak;
        self.primary_active = primary;

        let extra = self.secondary.step(
            active,
            active && device.secondary,
            sneaking,
            look,
            &mut query_target,
        );
        if extra.is_some() {
            self.swing_counter = self.swing_counter.wrapping_add(1);
        }
        let actions = HeldActions {
            primary,
            eating: active && self.secondary.eating(),
            sprinting,
            sneaking,
        };
        let moving = move_x != 0
            || move_z != 0
            || jump
            || actions.primary
            || actions.eating
            || actions.sprinting
            || actions.sneaking;
        if !moving && !self.last_active && !self.look_changed {
            return (released_cursor, None, extra);
        }
        self.last_active = moving;
        self.look_changed = false;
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
        (released_cursor, control, extra)
    }
}
