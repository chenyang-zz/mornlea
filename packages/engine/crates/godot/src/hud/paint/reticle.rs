use super::{Art, Hud, Indicator, Layout, Mode};
use godot::classes::{BackBufferCopy, Control, ShaderMaterial};
use godot::prelude::*;

#[derive(Copy, Clone, PartialEq)]
pub(super) struct State {
    gui: Vector2,
    scale: f32,
    visible: bool,
    full: bool,
    width: i32,
}

impl Art {
    pub(super) fn reticle(&self, canvas: &Control, layout: &Layout, state: &Hud, blocked: bool) {
        let e = state.extras;
        let spectator = state.context.mode == Mode::Spectator;
        let visible = !blocked
            && !e.hide_hud
            && !e.third_person
            && if spectator {
                state.context.spectator_crosshair
            } else {
                state.inventory.is_some()
            };
        let strength = e
            .attack
            .filter(|_| e.indicator == Indicator::Crosshair && !spectator);
        let full = strength == Some(1.) && e.attack_delay > 5. && e.living_target;
        let width = strength
            .filter(|v| *v < 1.)
            .map_or(-1, |s| (s * 17.) as i32);
        // A blink or pickup animation must not rebind the screen sampler.
        let next = State {
            gui: layout.gui,
            scale: layout.scale,
            visible,
            full,
            width,
        };
        if self.reticle_state.get() == Some(next) {
            return;
        }
        let Some(mut region) = canvas.try_get_node_as::<BackBufferCopy>("Reticle") else {
            return;
        };
        self.reticle_state.set(Some(next));
        region.set_visible(visible);
        let Some(mut ink) = region.try_get_node_as::<Control>("Ink") else {
            return;
        };
        if !visible {
            // Release any custom mask reference immediately when overrides are cleared while hidden.
            if let Some(mut shader) = ink
                .get_material()
                .and_then(|v| v.try_cast::<ShaderMaterial>().ok())
            {
                let mask = self.sprites.get("crosshair");
                shader.set_shader_parameter("custom", &mask.is_some().to_variant());
                shader.set_shader_parameter("custom_mask", &mask.cloned().to_variant());
            }
            return;
        }
        let size = layout.gui;
        let origin = (size / 2.).floor() - Vector2::splat(8.);
        let offset = ((size - Vector2::splat(15.)) / 2.).floor() - origin;
        // The GL renderer reads the copy rectangle in viewport pixels even
        // when the BackBufferCopy node itself has a transform.
        let area = Rect2::new(origin * layout.scale, Vector2::new(16., 33.) * layout.scale);
        region.set_rect(area);
        ink.set_position(area.position);
        ink.set_size(area.size);
        let Some(mut shader) = ink
            .get_material()
            .and_then(|v| v.try_cast::<ShaderMaterial>().ok())
        else {
            return;
        };
        shader.set_shader_parameter("center_offset", &offset.to_variant());
        shader.set_shader_parameter("progress", &width.to_variant());
        shader.set_shader_parameter("ready_mark", &full.to_variant());
        let mask = self.sprites.get("crosshair");
        shader.set_shader_parameter("custom", &mask.is_some().to_variant());
        shader.set_shader_parameter("custom_mask", &mask.cloned().to_variant());
    }
}
