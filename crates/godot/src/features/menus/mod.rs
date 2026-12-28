pub(crate) mod death;
pub(crate) mod debug_f3;
pub(crate) mod pause;
pub(crate) mod prompt_task;

#[cfg(test)]
mod tests;

use ::client::contracts::FamilyOperation;
use ::client::presentation::WorldUiView;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use godot::classes::control::MouseFilter;
use godot::classes::input::MouseMode;
use godot::classes::{
    Control, Font, IControl, Input, InputEvent, InputEventKey, InputEventMouseButton,
    InputEventMouseMotion, ResourceLoader,
};
use godot::global::{Key, MouseButton};
use godot::prelude::*;

use crate::host::feature_host::MornleaFeatureHost;
use crate::host::ui_mode::DesktopUiMode;
use crate::hud::settings::HudSettings;

use super::frame_admitted;
use death::{DeathState, death_disconnect_rect, draw_death_overlay};
use debug_f3::{DebugSnapshot, TerrainDebugStats, draw_debug_overlay};
use pause::{PAUSE_BUTTON_COUNT, PauseAction, draw_pause_overlay, hit_test_pause, pause_buttons};
use prompt_task::{PromptTaskState, draw_prompt_and_task};

const UI_FONT_PATH: &str = "res://assets/generated/fonts/NotoSansCJKsc-Regular.otf";

#[derive(GodotClass)]
#[class(base=Control)]
pub(crate) struct MornleaMenusFeature {
    host: Option<Gd<MornleaFeatureHost>>,
    font: Option<Gd<Font>>,
    active: bool,
    admitted: bool,
    last_frame_index: Option<u64>,
    mode: DesktopUiMode,
    debug_open: bool,
    pause_focus: usize,
    pause_hover: Option<PauseAction>,
    death_hover: bool,
    death: DeathState,
    debug: DebugSnapshot,
    hud: PromptTaskState,
    dirty: bool,
    #[base]
    base: Base<Control>,
}

#[godot_api]
impl IControl for MornleaMenusFeature {
    fn init(base: Base<Control>) -> Self {
        Self {
            host: None,
            font: None,
            active: false,
            admitted: false,
            last_frame_index: None,
            mode: DesktopUiMode::Playing,
            debug_open: false,
            pause_focus: 0,
            pause_hover: None,
            death_hover: false,
            death: DeathState::default(),
            debug: DebugSnapshot::default(),
            hud: PromptTaskState::default(),
            dirty: false,
            base,
        }
    }

    fn ready(&mut self) {
        self.font = ResourceLoader::singleton()
            .load(UI_FONT_PATH)
            .and_then(|res| res.try_cast::<Font>().ok());
        self.base_mut().set_z_index(30);
        self.base_mut().set_mouse_filter(MouseFilter::IGNORE);
        self.base_mut().set_process(false);
    }

    fn exit_tree(&mut self) {
        self.deactivate();
    }

    fn process(&mut self, delta: f64) {
        if !self.active {
            return;
        }
        let dt = delta as f32;
        self.debug.record_delta(dt);
        if self.hud.tick(dt) {
            self.dirty = true;
        }
        self.sync_with_host();
        if self.debug_open {
            self.dirty = true;
        }
        if self.dirty {
            self.dirty = false;
            self.base_mut().queue_redraw();
        }
    }

    fn draw(&mut self) {
        if !self.active || !self.admitted {
            return;
        }
        let viewport = self.base().get_size();
        if viewport.x < 1.0 || viewport.y < 1.0 {
            return;
        }
        let mut control: Gd<Control> = self.to_gd().upcast();
        if matches!(self.mode, DesktopUiMode::Playing)
            && let Some(font) = self.font.as_ref()
        {
            draw_prompt_and_task(&mut control, font, viewport, &self.hud, self.debug_open);
        }
        match self.mode {
            DesktopUiMode::Paused => {
                let settings = self
                    .host
                    .as_ref()
                    .map_or_else(HudSettings::default, |host| host.bind().hud_settings());
                draw_pause_overlay(
                    &mut control,
                    self.font.as_ref(),
                    viewport,
                    self.pause_hover,
                    self.pause_focus,
                    settings,
                );
            }
            DesktopUiMode::Dead => {
                draw_death_overlay(&mut control, self.font.as_ref(), viewport, self.death_hover);
            }
            _ => {}
        }
        if self.debug_open
            && let Some(font) = self.font.as_ref()
        {
            draw_debug_overlay(&mut control, font, viewport, &self.debug);
        }
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        if !self.active
            || !self.admitted
            || !matches!(self.mode, DesktopUiMode::Paused | DesktopUiMode::Dead)
        {
            return;
        }
        let Some(mut viewport) = self.base().get_viewport() else {
            return;
        };
        let size = self.base().get_size();
        if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
            let pos = self.local_pos(motion.get_position());
            match self.mode {
                DesktopUiMode::Paused => {
                    let next = hit_test_pause(size.x, size.y, pos.x, pos.y);
                    if next != self.pause_hover {
                        self.pause_hover = next;
                        self.dirty = true;
                    }
                }
                DesktopUiMode::Dead => {
                    let next = death_disconnect_rect(size.x, size.y).contains(pos.x, pos.y);
                    if next != self.death_hover {
                        self.death_hover = next;
                        self.dirty = true;
                    }
                }
                _ => {}
            }
            return;
        }
        if let Ok(mouse) = event.clone().try_cast::<InputEventMouseButton>() {
            if !mouse.is_pressed() || mouse.get_button_index() != MouseButton::LEFT {
                return;
            }
            let pos = self.local_pos(mouse.get_position());
            match self.mode {
                DesktopUiMode::Paused => {
                    if let Some(action) = hit_test_pause(size.x, size.y, pos.x, pos.y) {
                        self.execute_pause_action(action);
                    }
                    viewport.set_input_as_handled();
                }
                DesktopUiMode::Dead => {
                    if death_disconnect_rect(size.x, size.y).contains(pos.x, pos.y) {
                        self.schedule_disconnect();
                    }
                    viewport.set_input_as_handled();
                }
                _ => {}
            }
            return;
        }
        if let Ok(key) = event.try_cast::<InputEventKey>() {
            if !key.is_pressed() || key.is_echo() {
                return;
            }
            match self.mode {
                DesktopUiMode::Paused => match key.get_keycode() {
                    Key::UP => {
                        self.move_pause_focus(PAUSE_BUTTON_COUNT - 1);
                        viewport.set_input_as_handled();
                    }
                    Key::DOWN | Key::TAB => {
                        self.move_pause_focus(if key.is_shift_pressed() {
                            PAUSE_BUTTON_COUNT - 1
                        } else {
                            1
                        });
                        viewport.set_input_as_handled();
                    }
                    Key::ENTER | Key::KP_ENTER | Key::SPACE => {
                        let buttons = pause_buttons(size.x, size.y, HudSettings::default());
                        self.execute_pause_action(
                            buttons[self.pause_focus % PAUSE_BUTTON_COUNT].action,
                        );
                        viewport.set_input_as_handled();
                    }
                    _ => {}
                },
                DesktopUiMode::Dead => {
                    if matches!(key.get_keycode(), Key::ENTER | Key::KP_ENTER) {
                        self.schedule_disconnect();
                        viewport.set_input_as_handled();
                    }
                }
                _ => {}
            }
        }
    }

    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        if !self.active || !self.admitted || !matches!(self.mode, DesktopUiMode::Paused) {
            return;
        }
        let Ok(key) = event.try_cast::<InputEventKey>() else {
            return;
        };
        if key.is_pressed() && !key.is_echo() && key.get_keycode() == Key::ESCAPE {
            self.execute_pause_action(PauseAction::Resume);
            if let Some(mut viewport) = self.base().get_viewport() {
                viewport.set_input_as_handled();
            }
        }
    }
}

#[godot_api]
impl MornleaMenusFeature {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        GString::from(if feature_id == "menus" {
            ""
        } else {
            "unexpected menus feature ID"
        })
    }

    #[func]
    fn bind_host(&mut self, _services_path: GString) -> GString {
        self.bind_parent_host()
            .err()
            .map_or_else(GString::new, GString::from)
    }

    #[func]
    fn activate_feature(&mut self, epoch: i64) -> GString {
        self.activate(epoch);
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

    // Runs deferred after input() releases the GdMut borrow on this node,
    // avoiding re-entrant borrow failure when request_disconnect resets features.
    #[func(gd_self)]
    fn perform_disconnect(this: Gd<Self>) {
        if let Some(mut host) = this.bind().host.clone() {
            host.bind_mut().request_disconnect();
        }
    }
}

impl MornleaMenusFeature {
    pub(crate) fn bind_parent_host(&mut self) -> Result<(), &'static str> {
        self.host = Some(
            self.base()
                .get_parent()
                .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok())
                .ok_or("menus feature host parent is missing")?,
        );
        Ok(())
    }

    pub(crate) fn activate(&mut self, _epoch: i64) {
        self.reset();
        self.active = true;
        self.base_mut().set_process(true);
    }

    pub(crate) fn reset(&mut self) {
        self.admitted = false;
        self.last_frame_index = None;
        self.mode = DesktopUiMode::Playing;
        self.debug_open = false;
        self.pause_focus = 0;
        self.pause_hover = None;
        self.death_hover = false;
        self.death.reset();
        self.debug.clear();
        self.hud.clear();
        self.dirty = false;
        self.base_mut().set_mouse_filter(MouseFilter::IGNORE);
        self.base_mut().queue_redraw();
    }

    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        self.base_mut().set_process(false);
        self.reset();
        self.host = None;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        if !self.active {
            return;
        }
        if !frame_admitted(frame) {
            if self.admitted {
                self.reset();
            }
            return;
        }
        self.admitted = true;
        self.debug.frame_index = frame.frame_index();
        self.debug.confirmed_revision = frame.confirmed_revision().get();
        if self.last_frame_index == Some(frame.frame_index()) {
            return;
        }
        self.last_frame_index = Some(frame.frame_index());
        for family in frame.families() {
            match family.records() {
                FamilyRecords::PlayerView(records) => {
                    if let Some(record) = records.last() {
                        self.debug.apply_player_view(record);
                    }
                }
                FamilyRecords::Diagnostics(records) => {
                    if let Some(record) = records.last() {
                        self.debug.apply_diagnostics(record);
                    }
                }
                FamilyRecords::WorldUi(records) => {
                    for record in records {
                        if record.header().operation() != FamilyOperation::Upsert {
                            continue;
                        }
                        match record.view() {
                            WorldUiView::Survival(survival) => {
                                self.death.on_survival_health(survival.health());
                            }
                            WorldUiView::Environment(environment) => {
                                self.debug.world = Some(environment.world());
                            }
                            WorldUiView::Prompt(prompt) => {
                                if self.hud.set_prompt(prompt.as_ref()) {
                                    self.dirty = true;
                                }
                            }
                            WorldUiView::Task(task) => {
                                if self.hud.on_task(task) {
                                    self.dirty = true;
                                }
                            }
                            WorldUiView::Chat(_) => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn sync_with_host(&mut self) {
        let Some(mut host) = self.host.clone() else {
            return;
        };
        if let Some(alive) = self.death.take_pending_sync() {
            let mut mode = host.bind().ui_mode().clone();
            mode.sync_alive(alive);
            host.bind_mut().set_ui_mode(mode);
        }
        let (next_mode, next_debug, next_terrain) = {
            let bound = host.bind();
            (
                bound.ui_mode().clone(),
                bound.debug_overlay_open(),
                bound.terrain_stats().map(TerrainDebugStats::from_report),
            )
        };
        if next_terrain != self.debug.terrain {
            self.debug.terrain = next_terrain;
            if next_debug {
                self.dirty = true;
            }
        }
        if next_debug != self.debug_open {
            self.debug_open = next_debug;
            self.dirty = true;
        }
        if next_mode != self.mode {
            let modal = matches!(next_mode, DesktopUiMode::Paused | DesktopUiMode::Dead);
            self.mode = next_mode;
            self.pause_focus = 0;
            self.pause_hover = None;
            self.death_hover = false;
            self.base_mut().set_mouse_filter(if modal {
                MouseFilter::STOP
            } else {
                MouseFilter::IGNORE
            });
            if modal {
                Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
            }
            self.dirty = true;
        }
    }

    fn local_pos(&self, pos: Vector2) -> Vector2 {
        self.base()
            .get_global_transform_with_canvas()
            .affine_inverse()
            * pos
    }

    fn move_pause_focus(&mut self, step: usize) {
        self.pause_focus = (self.pause_focus + step) % PAUSE_BUTTON_COUNT;
        self.pause_hover = None;
        self.dirty = true;
    }

    fn execute_pause_action(&mut self, action: PauseAction) {
        match action {
            PauseAction::Resume => {
                if let Some(mut host) = self.host.clone() {
                    let mut mode = host.bind().ui_mode().clone();
                    if matches!(mode, DesktopUiMode::Paused) {
                        mode.on_escape();
                        host.bind_mut().set_ui_mode(mode);
                    }
                }
            }
            PauseAction::HudScale | PauseAction::AttackIndicator => {
                if let Some(mut host) = self.host.clone() {
                    if action == PauseAction::HudScale {
                        host.bind_mut().cycle_hud_scale();
                    } else {
                        host.bind_mut().cycle_attack_indicator();
                    }
                    self.dirty = true;
                }
            }
            PauseAction::TexturePacks => {
                if let Some(mut host) = self.host.clone() {
                    host.bind_mut().set_ui_mode(DesktopUiMode::TexturePacks);
                }
            }
            PauseAction::Disconnect => self.schedule_disconnect(),
            PauseAction::Quit => {
                if self.base().is_inside_tree() {
                    self.base().get_tree().quit();
                }
            }
        }
    }

    fn schedule_disconnect(&mut self) {
        self.base_mut().call_deferred("perform_disconnect", &[]);
    }
}
