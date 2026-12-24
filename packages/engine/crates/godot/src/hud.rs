//! Retained canvas. Only its adapter has a session, and only the host
//! submits requests. Signals carry intents, not gameplay state.

mod atlas;
mod model;
mod paint;
mod selection;

use domain::items::HOTBAR_SLOTS;
use godot::classes::{
    Control, IControl, Input, InputEvent, InputEventKey, InputEventMouseButton, Time,
    input::MouseMode,
};
use godot::global::{Key, MouseButton};
use godot::obj::EngineEnum;
use godot::prelude::*;
use model::{Effects, Hud};
use paint::context::Mode;
use selection::Selection;

#[derive(GodotClass)]
#[class(base=Control, init)]
struct MornleaHud {
    base: Base<Control>,
    view: Hud,
    art: Option<paint::Art>,
    blocked: bool,
    selection: Selection,
    effects: Effects,
}

enum Action {
    Select(usize),
    Scroll(i32),
    Activate,
    Swap,
}

#[godot_api]
impl IControl for MornleaHud {
    fn ready(&mut self) {
        self.art = paint::Art::load();
        self.base_mut().set_process(false);
        self.base_mut().set_process_unhandled_input(false);
    }

    fn process(&mut self, delta: f64) {
        if self.effects.tick(delta as f32) {
            self.base_mut().queue_redraw();
        }
        if !self.effects.active() {
            self.base_mut().set_process(false);
        }
    }

    fn draw(&mut self) {
        let layout = paint::Layout::new(self.base().get_size(), self.view.extras);
        if let (Some(art), Some(layout)) = (&self.art, layout) {
            art.draw(
                &mut self.to_gd().upcast(),
                layout,
                &self.view,
                &self.effects,
                self.blocked,
            );
        }
    }

    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        if self.blocked
            || !event.is_pressed()
            || event.is_echo()
            || !self.base().is_visible_in_tree()
        {
            return;
        }
        let Some(mut viewport) = self.base().get_viewport() else {
            return;
        };
        if viewport.gui_get_focus_owner().is_some() {
            return;
        }
        let spectating = self.view.context.mode == Mode::Spectator;
        if spectating && self.view.extras.hide_hud {
            return;
        }
        let action = if let Ok(key) = event.clone().try_cast::<InputEventKey>() {
            if key.is_ctrl_pressed() || key.is_alt_pressed() || key.is_meta_pressed() {
                return;
            }
            let logical_key = key.get_keycode();
            // Keep number-row positions across layouts and support logical-only input events.
            let number_key = match key.get_physical_keycode() {
                Key::NONE => logical_key,
                physical => physical,
            };
            let code = number_key.ord() - Key::KEY_1.ord();
            if logical_key == Key::F && self.view.extras.offhand.is_some() && !spectating {
                Action::Swap
            } else if (0..HOTBAR_SLOTS as i32).contains(&code) {
                Action::Select(code as usize)
            } else {
                return;
            }
        } else if let Ok(mouse) = event.try_cast::<InputEventMouseButton>() {
            let button = mouse.get_button_index();
            match button {
                MouseButton::WHEEL_UP
                | MouseButton::WHEEL_DOWN
                | MouseButton::WHEEL_LEFT
                | MouseButton::WHEEL_RIGHT => {
                    if spectating && !self.effects.menu.active() {
                        return;
                    }
                    let direction =
                        if matches!(button, MouseButton::WHEEL_UP | MouseButton::WHEEL_LEFT) {
                            -1.
                        } else {
                            1.
                        };
                    let Some(step) = self.selection.step(direction * mouse.get_factor()) else {
                        viewport.set_input_as_handled();
                        return;
                    };
                    Action::Scroll(step)
                }
                MouseButton::MIDDLE if spectating => Action::Activate,
                MouseButton::LEFT
                    if Input::singleton().get_mouse_mode() == MouseMode::VISIBLE
                        && !self.view.extras.hide_hud =>
                {
                    let Some(layout) = paint::Layout::new(self.base().get_size(), self.view.extras)
                    else {
                        return;
                    };
                    let position = self
                        .base()
                        .get_global_transform_with_canvas()
                        .affine_inverse()
                        * mouse.get_position();
                    let slot = if spectating {
                        self.effects.menu.hit(&layout, position)
                    } else {
                        layout.hit(position)
                    };
                    let Some(slot) = slot else {
                        return;
                    };
                    Action::Select(slot)
                }
                _ => return,
            }
        } else {
            return;
        };
        viewport.set_input_as_handled();
        self.intent(action);
    }
}

#[godot_api]
impl MornleaHud {
    #[signal]
    fn slot_requested(slot: i64);
    #[signal]
    fn swap_requested();
    #[signal]
    fn spectator_requested(action: i64);
    #[signal]
    fn bubble_popped(volume: f64, pitch: f64);

    #[func]
    fn assets_ready(&self) -> bool {
        self.art.is_some()
    }

    #[func]
    fn set_hud_sprites(&mut self, textures: VarDictionary) -> bool {
        if !self.art.as_mut().is_some_and(|a| a.install(&textures)) {
            return false;
        }
        self.base_mut().queue_redraw();
        true
    }

    #[func]
    fn clear_hud(&mut self) {
        self.selection = Selection::default();
        self.effects = Effects::default();
        self.view = Hud::default();
        self.refresh();
    }

    #[func]
    fn set_ui_blocked(&mut self, blocked: bool) {
        if self.blocked == blocked {
            return;
        }
        self.blocked = blocked;
        self.selection = Selection::default();
        self.refresh();
    }

    #[func]
    fn reject_slot(&mut self, slot: i64) {
        if (0..HOTBAR_SLOTS as i64).contains(&slot) {
            self.selection.reject(slot as usize);
        }
    }

    #[func(gd_self)]
    fn apply_hud(mut this: Gd<Self>, patch: VarDictionary) -> bool {
        let pop = {
            let mut guard = this.bind_mut();
            let hud = &mut *guard;
            let Some(next) = hud.view.updated(&patch) else {
                return false;
            };
            if next.context.mode != hud.view.context.mode || next.inventory.is_none() {
                hud.selection = Selection::default();
            } else if let Some(bar) = next.inventory
                && patch.contains_key("inventory")
            {
                let changed = hud
                    .view
                    .inventory
                    .is_some_and(|old| old.selected != bar.selected);
                hud.selection.confirm(bar.selected, changed);
            }
            if hud.view != next {
                let pop = hud.effects.transition(&hud.view, &next);
                hud.view = next;
                hud.refresh();
                pop
            } else {
                None
            }
        };
        if let Some(sound) = pop {
            this.upcast_mut::<Control>().emit_signal(
                "bubble_popped",
                &[sound.volume.to_variant(), sound.pitch.to_variant()],
            );
        }
        true
    }

    fn intent(&mut self, action: Action) {
        if self.view.context.mode == Mode::Spectator {
            let page = self.view.context.spectator;
            let menu = &mut self.effects.menu;
            let choice = match action {
                Action::Select(slot) => menu.select(page, slot),
                Action::Scroll(step) => {
                    menu.scroll(page, step);
                    None
                }
                Action::Activate => menu.activate(page),
                Action::Swap => None,
            };
            self.refresh();
            if let Some(id) = choice {
                self.base_mut()
                    .emit_signal("spectator_requested", &[id.to_variant()]);
            }
            return;
        }
        let Some(bar) = self.view.inventory else {
            return;
        };
        let now = Time::singleton().get_ticks_msec();
        let current = self.selection.target(bar.selected, now);
        let target = match action {
            Action::Select(slot) => slot,
            Action::Scroll(step) => Selection::next(current, step),
            Action::Swap => {
                self.base_mut().emit_signal("swap_requested", &[]);
                return;
            }
            Action::Activate => return,
        };
        if target != current {
            self.selection.request(target, now);
            self.base_mut()
                .emit_signal("slot_requested", &[(target as i64).to_variant()]);
        }
    }

    fn refresh(&mut self) {
        let animate = self.effects.active();
        let listen = !self.blocked
            && (self.view.inventory.is_some() || self.view.context.mode == Mode::Spectator);
        self.base_mut().set_process(animate);
        self.base_mut().set_process_unhandled_input(listen);
        self.base_mut().queue_redraw();
    }
}
