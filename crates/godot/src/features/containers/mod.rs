pub(crate) mod drag;
pub(crate) mod input;
pub(crate) mod layout;
mod paint;

#[cfg(test)]
mod tests;

use ::client::input::InputAction;
use ::client::presentation::frame::PresentationFrame;
use domain::items::{HOTBAR_SLOTS, ItemStack};
use godot::classes::control::MouseFilter;
use godot::classes::input::MouseMode;
use godot::classes::{
    Control, Font, IControl, Input, InputEvent, InputEventKey, InputEventMouseButton,
    InputEventMouseMotion, ResourceLoader, Time,
};
use godot::global::{Key, MouseButton};
use godot::obj::EngineEnum;
use godot::prelude::*;

use crate::host::feature_host::MornleaFeatureHost;
use crate::host::ui_mode::{EscapeOutcome, InventoryToggleOutcome};
use crate::hud::atlas;

use super::frame_admitted;
use drag::{ContainerClickState, MouseClickButton};
use input::{ActiveTarget, sync_active_screen};
pub(crate) use input::{ContainersState, HostModeSync};
use layout::{ContainerLayout, HitTarget, ScreenKind};

const UI_FONT_PATH: &str = "res://assets/generated/fonts/NotoSansCJKsc-Regular.otf";

#[derive(GodotClass)]
#[class(base=Control)]
pub(crate) struct MornleaContainersFeature {
    host: Option<Gd<MornleaFeatureHost>>,
    sheet: Option<atlas::Sheet>,
    font: Option<Gd<Font>>,
    active: bool,
    admitted: bool,
    state: ContainersState,
    clicks: ContainerClickState,
    pending_sync: Vec<HostModeSync>,
    active_screen: Option<(ScreenKind, ActiveTarget)>,
    cursor: Vector2,
    hovered_slot: Option<u8>,
    dirty: bool,
    #[base]
    base: Base<Control>,
}

#[godot_api]
impl IControl for MornleaContainersFeature {
    fn init(base: Base<Control>) -> Self {
        Self {
            host: None,
            sheet: None,
            font: None,
            active: false,
            admitted: false,
            state: ContainersState::default(),
            clicks: ContainerClickState::default(),
            pending_sync: Vec::new(),
            active_screen: None,
            cursor: Vector2::ZERO,
            hovered_slot: None,
            dirty: false,
            base,
        }
    }

    fn ready(&mut self) {
        self.sheet = atlas::Sheet::load();
        self.font = ResourceLoader::singleton()
            .load(UI_FONT_PATH)
            .and_then(|res| res.try_cast::<Font>().ok());
        self.base_mut().set_z_index(20);
        self.base_mut().set_mouse_filter(MouseFilter::IGNORE);
        self.base_mut().set_visible(false);
        self.base_mut().set_process(false);
    }

    fn exit_tree(&mut self) {
        self.deactivate();
    }

    fn process(&mut self, _delta: f64) {
        if !self.active {
            return;
        }
        self.flush_host_sync();
        let next_screen = if self.admitted {
            self.host
                .as_ref()
                .and_then(|host| self.state.active_screen(host.bind().ui_mode()))
        } else {
            None
        };
        let sync = sync_active_screen(
            &mut self.active_screen,
            &mut self.clicks,
            &mut self.hovered_slot,
            next_screen,
        );
        if sync.screen_changed {
            if sync.closed_inventory
                && self.admitted
                && let Some(action) = self.state.personal_close_action()
            {
                self.submit_actions(vec![action]);
            }
            self.base_mut().set_visible(sync.now_open);
            self.base_mut().set_mouse_filter(if sync.now_open {
                MouseFilter::STOP
            } else {
                MouseFilter::IGNORE
            });
            if sync.became_open {
                Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
            }
            if sync.now_open {
                self.cursor = self.base().get_local_mouse_position();
                self.refresh_hover();
            }
            self.dirty = true;
        }
        if self.sheet.as_ref().is_some_and(atlas::Sheet::refresh) {
            self.dirty = true;
        }
        if self.dirty && self.active_screen.is_some() {
            self.dirty = false;
            self.base_mut().queue_redraw();
        }
    }

    fn draw(&mut self) {
        let (Some((kind, _)), Some(sheet)) = (self.active_screen, self.sheet.as_ref()) else {
            return;
        };
        let viewport = self.base().get_size();
        let Some(layout) = ContainerLayout::build(kind, viewport.x, viewport.y) else {
            return;
        };
        let sheet = sheet.texture();
        let mut control: Gd<Control> = self.to_gd().upcast();
        let drag_preview = self.clicks.drag_preview(kind, &self.state);
        paint::draw_container_screen(
            &mut control,
            &sheet,
            self.font.as_ref(),
            &layout,
            &self.state,
            drag_preview.as_ref(),
            self.hovered_slot,
            self.cursor,
            viewport,
        );
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        let Some((kind, target)) = self.active_screen else {
            return;
        };
        let Some(mut viewport) = self.base().get_viewport() else {
            return;
        };
        let size = self.base().get_size();
        let Some(layout) = ContainerLayout::build(kind, size.x, size.y) else {
            return;
        };
        if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
            let pos = self
                .base()
                .get_global_transform_with_canvas()
                .affine_inverse()
                * motion.get_position();
            self.cursor = pos;
            let hit = layout.hit_test(pos.x, pos.y);
            self.hovered_slot = match hit {
                HitTarget::Slot(slot) => Some(slot),
                HitTarget::Panel | HitTarget::Outside => None,
            };
            self.clicks.on_mouse_move(kind, &self.state, hit);
            self.dirty = true;
            return;
        }
        if let Ok(mouse) = event.clone().try_cast::<InputEventMouseButton>() {
            let button = match mouse.get_button_index() {
                MouseButton::LEFT => MouseClickButton::Left,
                MouseButton::RIGHT => MouseClickButton::Right,
                _ => return,
            };
            let pos = self
                .base()
                .get_global_transform_with_canvas()
                .affine_inverse()
                * mouse.get_position();
            self.cursor = pos;
            let hit = layout.hit_test(pos.x, pos.y);
            self.hovered_slot = match hit {
                HitTarget::Slot(slot) => Some(slot),
                HitTarget::Panel | HitTarget::Outside => None,
            };
            if mouse.is_pressed() {
                let now_ms = Time::singleton().get_ticks_msec();
                if let Some(menu_action) = self.clicks.on_mouse_press(
                    kind,
                    &self.state,
                    hit,
                    button,
                    mouse.is_shift_pressed(),
                    now_ms,
                ) && let Some(action) = target.build_input_action(menu_action)
                {
                    self.submit_actions(vec![action]);
                }
            } else {
                let menu_actions = self.clicks.on_mouse_release(
                    &self.state,
                    hit,
                    button,
                    mouse.is_shift_pressed(),
                );
                if !menu_actions.is_empty()
                    && let Some(actions) = target.build_input_actions(menu_actions)
                {
                    self.submit_actions(actions);
                }
            }
            viewport.set_input_as_handled();
            self.dirty = true;
            return;
        }
        if let Ok(key) = event.try_cast::<InputEventKey>() {
            if !key.is_pressed() || key.is_echo() {
                return;
            }
            let carried_empty = self.state.carried() == ItemStack::EMPTY;
            let logical = key.get_keycode();
            let physical = match key.get_physical_keycode() {
                Key::NONE => logical,
                code => code,
            };
            let digit = physical.ord() - Key::KEY_1.ord();
            if (0..HOTBAR_SLOTS as i32).contains(&digit)
                && !key.is_ctrl_pressed()
                && !key.is_alt_pressed()
                && !key.is_meta_pressed()
            {
                if let Some(menu_action) =
                    self.clicks
                        .on_hotbar_key(self.hovered_slot, digit as u8, carried_empty)
                    && let Some(action) = target.build_input_action(menu_action)
                {
                    self.submit_actions(vec![action]);
                }
                viewport.set_input_as_handled();
                return;
            }
            if logical == Key::Q {
                if let Some(menu_action) = self.clicks.on_throw_key(
                    self.hovered_slot,
                    key.is_ctrl_pressed(),
                    carried_empty,
                ) && let Some(action) = target.build_input_action(menu_action)
                {
                    self.submit_actions(vec![action]);
                }
                viewport.set_input_as_handled();
            }
        }
    }

    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        if self.active_screen.is_none() {
            return;
        }
        let Ok(key) = event.try_cast::<InputEventKey>() else {
            return;
        };
        if !key.is_pressed() || key.is_echo() {
            return;
        }
        let Some(mut host) = self.host.clone() else {
            return;
        };
        let mut mode = host.bind().ui_mode().clone();
        if !mode.is_container_screen() {
            return;
        }
        let close_action = if key.get_keycode() == Key::ESCAPE {
            match mode.on_escape() {
                EscapeOutcome::ClosedContainer(token) => {
                    ActiveTarget::Container(token).build_close_action()
                }
                EscapeOutcome::ClosedWorkbench(token) => {
                    ActiveTarget::Workbench(token).build_close_action()
                }
                EscapeOutcome::ClosedInventory => None,
                _ => return,
            }
        } else if key.get_keycode() == Key::E {
            match mode.on_inventory_toggle() {
                InventoryToggleOutcome::ClosedContainer(token) => {
                    ActiveTarget::Container(token).build_close_action()
                }
                InventoryToggleOutcome::ClosedWorkbench(token) => {
                    ActiveTarget::Workbench(token).build_close_action()
                }
                InventoryToggleOutcome::ClosedInventory => None,
                _ => return,
            }
        } else {
            return;
        };
        host.bind_mut().set_ui_mode(mode);
        self.clicks.reset();
        if let Some(action) = close_action {
            host.bind_mut().submit_actions_typed(vec![action]);
        }
        if let Some(mut viewport) = self.base().get_viewport() {
            viewport.set_input_as_handled();
        }
    }
}

#[godot_api]
impl MornleaContainersFeature {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "containers" {
            GString::new()
        } else {
            GString::from("unexpected containers feature ID")
        }
    }

    #[func]
    fn bind_host(&mut self, _services_path: GString) -> GString {
        match self.bind_parent_host() {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
        }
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
}

impl MornleaContainersFeature {
    pub(crate) fn bind_parent_host(&mut self) -> Result<(), &'static str> {
        let Some(host) = self
            .base()
            .get_parent()
            .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok())
        else {
            return Err("containers feature host parent is missing");
        };
        if self.sheet.is_none() {
            return Err("containers item atlas unavailable");
        }
        self.host = Some(host);
        Ok(())
    }

    pub(crate) fn activate(&mut self, _epoch: i64) {
        self.reset();
        self.active = true;
        self.base_mut().set_process(true);
    }

    pub(crate) fn reset(&mut self) {
        self.admitted = false;
        self.state.clear();
        self.clicks.reset();
        self.pending_sync.clear();
        self.active_screen = None;
        self.hovered_slot = None;
        self.dirty = false;
        self.base_mut().set_visible(false);
        self.base_mut().set_mouse_filter(MouseFilter::IGNORE);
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
        let update = self.state.apply_frame(frame);
        if update.rejected
            || (self.clicks.is_dragging() && self.state.carried() == ItemStack::EMPTY)
        {
            self.clicks.reset();
        }
        if !update.syncs.is_empty() {
            self.pending_sync.extend(update.syncs);
        }
        if update.changed {
            self.dirty = true;
        }
    }

    fn flush_host_sync(&mut self) {
        if self.pending_sync.is_empty() {
            return;
        }
        let Some(mut host) = self.host.clone() else {
            self.pending_sync.clear();
            return;
        };
        let mut mode = host.bind().ui_mode().clone();
        for sync in self.pending_sync.drain(..) {
            match sync {
                HostModeSync::OpenContainer { reference, token } => {
                    mode.open_container(reference, token);
                }
                HostModeSync::OpenWorkbench { token } => {
                    mode.open_workbench(token);
                }
                HostModeSync::ServerClosed => {
                    mode.on_server_container_closed();
                }
            }
        }
        host.bind_mut().set_ui_mode(mode);
    }

    fn submit_actions(&mut self, actions: Vec<InputAction>) {
        if !actions.is_empty()
            && let Some(mut host) = self.host.clone()
        {
            host.bind_mut().submit_actions_typed(actions);
        }
    }

    fn refresh_hover(&mut self) {
        let Some((kind, _)) = self.active_screen else {
            self.hovered_slot = None;
            return;
        };
        let size = self.base().get_size();
        let Some(layout) = ContainerLayout::build(kind, size.x, size.y) else {
            self.hovered_slot = None;
            return;
        };
        self.hovered_slot = match layout.hit_test(self.cursor.x, self.cursor.y) {
            HitTarget::Slot(slot) => Some(slot),
            HitTarget::Panel | HitTarget::Outside => None,
        };
    }
}
