use godot::classes::{Control, Font};
use godot::prelude::*;

use super::pause::draw_button;

const BUTTON_W: f32 = 220.0;
const BUTTON_H: f32 = 36.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DeathState {
    alive: bool,
    pending_alive_sync: Option<bool>,
}

impl Default for DeathState {
    fn default() -> Self {
        Self {
            alive: true,
            pending_alive_sync: None,
        }
    }
}

impl DeathState {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn on_survival_health(&mut self, health: u8) {
        let next_alive = health > 0;
        if next_alive != self.alive {
            self.alive = next_alive;
            self.pending_alive_sync = Some(next_alive);
        }
    }

    pub(crate) fn take_pending_sync(&mut self) -> Option<bool> {
        self.pending_alive_sync.take()
    }

    #[cfg(test)]
    pub(crate) fn alive(&self) -> bool {
        self.alive
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DeathButtonRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl DeathButtonRect {
    pub(crate) fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

pub(crate) fn death_disconnect_rect(viewport_w: f32, viewport_h: f32) -> DeathButtonRect {
    DeathButtonRect {
        x: ((viewport_w - BUTTON_W) * 0.5).floor(),
        y: (viewport_h * 0.5 + 36.0).floor(),
        w: BUTTON_W,
        h: BUTTON_H,
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect2 {
    Rect2::new(Vector2::new(x, y), Vector2::new(w, h))
}

fn tint(rgba: u32) -> Color {
    let [r, g, b, a] = rgba.to_be_bytes();
    Color::from_rgba8(r, g, b, a)
}

pub(crate) fn draw_death_overlay(
    canvas: &mut Gd<Control>,
    font: Option<&Gd<Font>>,
    viewport: Vector2,
    hovered: bool,
) {
    let half_h = (viewport.y * 0.5).ceil();
    canvas.draw_rect(rect(0.0, 0.0, viewport.x, half_h), tint(0x5c0c0c8e));
    canvas.draw_rect(
        rect(0.0, half_h, viewport.x, viewport.y - half_h),
        tint(0x3a0606b8),
    );
    let button = death_disconnect_rect(viewport.x, viewport.y);
    if let Some(font) = font {
        let title = "You Died";
        let title_size = 34;
        let tsize = font.get_string_size_ex(title).font_size(title_size).done();
        let tascent = font.get_ascent_ex().font_size(title_size).done();
        let tx = ((viewport.x - tsize.x) * 0.5).round();
        let ty = (viewport.y * 0.5 - 54.0 + tascent).round();
        canvas
            .draw_string_ex(font, Vector2::new(tx + 2.0, ty + 2.0), title)
            .font_size(title_size)
            .modulate(tint(0x280404ee))
            .done();
        canvas
            .draw_string_ex(font, Vector2::new(tx, ty), title)
            .font_size(title_size)
            .modulate(tint(0xffe6e6ff))
            .done();

        let status = "Respawning...";
        let status_size = 15;
        let ssize = font
            .get_string_size_ex(status)
            .font_size(status_size)
            .done();
        let sascent = font.get_ascent_ex().font_size(status_size).done();
        let sx = ((viewport.x - ssize.x) * 0.5).round();
        let sy = (viewport.y * 0.5 - 4.0 + sascent).round();
        canvas
            .draw_string_ex(font, Vector2::new(sx + 1.0, sy + 1.0), status)
            .font_size(status_size)
            .modulate(tint(0x180404dd))
            .done();
        canvas
            .draw_string_ex(font, Vector2::new(sx, sy), status)
            .font_size(status_size)
            .modulate(tint(0xf4c8c8ff))
            .done();
    }
    draw_button(
        canvas,
        font,
        button.x,
        button.y,
        button.w,
        button.h,
        "Disconnect",
        hovered,
    );
}
