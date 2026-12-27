use godot::classes::{Control, Font};
use godot::prelude::*;

use crate::hud::settings::HudSettings;

const BUTTON_W: f32 = 260.0;
const BUTTON_H: f32 = 34.0;
const BUTTON_GAP: f32 = 10.0;

pub(crate) const PAUSE_BUTTON_COUNT: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PauseAction {
    Resume,
    HudScale,
    AttackIndicator,
    TexturePacks,
    Disconnect,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PauseButton {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub label: &'static str,
    pub action: PauseAction,
}

impl PauseButton {
    pub(crate) fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

pub(crate) fn pause_buttons(
    viewport_w: f32,
    viewport_h: f32,
    settings: HudSettings,
) -> [PauseButton; PAUSE_BUTTON_COUNT] {
    let x = ((viewport_w - BUTTON_W) * 0.5).floor();
    let count = PAUSE_BUTTON_COUNT as f32;
    let total_h = BUTTON_H * count + BUTTON_GAP * (count - 1.0);
    let y0 = ((viewport_h - total_h) * 0.5 + 16.0).floor();
    let step = BUTTON_H + BUTTON_GAP;
    [
        PauseButton {
            x,
            y: y0,
            w: BUTTON_W,
            h: BUTTON_H,
            label: "Resume",
            action: PauseAction::Resume,
        },
        PauseButton {
            x,
            y: y0 + step,
            w: BUTTON_W,
            h: BUTTON_H,
            label: settings.gui_scale_label(),
            action: PauseAction::HudScale,
        },
        PauseButton {
            x,
            y: y0 + step * 2.0,
            w: BUTTON_W,
            h: BUTTON_H,
            label: settings.indicator_label(),
            action: PauseAction::AttackIndicator,
        },
        PauseButton {
            x,
            y: y0 + step * 3.0,
            w: BUTTON_W,
            h: BUTTON_H,
            label: "Texture Packs",
            action: PauseAction::TexturePacks,
        },
        PauseButton {
            x,
            y: y0 + step * 4.0,
            w: BUTTON_W,
            h: BUTTON_H,
            label: "Disconnect",
            action: PauseAction::Disconnect,
        },
        PauseButton {
            x,
            y: y0 + step * 5.0,
            w: BUTTON_W,
            h: BUTTON_H,
            label: "Quit",
            action: PauseAction::Quit,
        },
    ]
}

pub(crate) fn hit_test_pause(
    viewport_w: f32,
    viewport_h: f32,
    px: f32,
    py: f32,
) -> Option<PauseAction> {
    pause_buttons(viewport_w, viewport_h, HudSettings::default())
        .into_iter()
        .find(|button| button.contains(px, py))
        .map(|button| button.action)
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect2 {
    Rect2::new(Vector2::new(x, y), Vector2::new(w, h))
}

fn tint(rgba: u32) -> Color {
    let [r, g, b, a] = rgba.to_be_bytes();
    Color::from_rgba8(r, g, b, a)
}

pub(crate) fn draw_button(
    canvas: &mut Gd<Control>,
    font: Option<&Gd<Font>>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    highlighted: bool,
) {
    let (bg, border, top_hi) = if highlighted {
        (0x3a4868eb, 0xdce6ffff, 0x6278a8ff)
    } else {
        (0x222634e6, 0x767c90d8, 0x3b4052ff)
    };
    canvas.draw_rect(rect(x, y, w, h), tint(bg));
    canvas.draw_rect(rect(x + 1.0, y + 1.0, w - 2.0, 2.0), tint(top_hi));
    canvas
        .draw_rect_ex(rect(x, y, w, h), tint(border))
        .filled(false)
        .width(1.0)
        .done();
    if let Some(font) = font {
        let font_size = 16;
        let size = font.get_string_size_ex(label).font_size(font_size).done();
        let ascent = font.get_ascent_ex().font_size(font_size).done();
        let tx = (x + (w - size.x) * 0.5).round();
        let ty = (y + (h - size.y) * 0.5 + ascent).round();
        canvas
            .draw_string_ex(font, Vector2::new(tx + 1.0, ty + 1.0), label)
            .font_size(font_size)
            .modulate(tint(0x0a0c12d8))
            .done();
        canvas
            .draw_string_ex(font, Vector2::new(tx, ty), label)
            .font_size(font_size)
            .modulate(Color::WHITE)
            .done();
    }
}

pub(crate) fn draw_pause_overlay(
    canvas: &mut Gd<Control>,
    font: Option<&Gd<Font>>,
    viewport: Vector2,
    hovered: Option<PauseAction>,
    focused: usize,
    settings: HudSettings,
) {
    canvas.draw_rect(rect(0.0, 0.0, viewport.x, viewport.y), tint(0x090b12a6));
    let buttons = pause_buttons(viewport.x, viewport.y, settings);
    if let Some(font) = font {
        let title = "Paused";
        let font_size = 24;
        let size = font.get_string_size_ex(title).font_size(font_size).done();
        let ascent = font.get_ascent_ex().font_size(font_size).done();
        let tx = ((viewport.x - size.x) * 0.5).round();
        let ty = (buttons[0].y - 36.0 + ascent).round();
        canvas
            .draw_string_ex(font, Vector2::new(tx + 1.0, ty + 1.0), title)
            .font_size(font_size)
            .modulate(tint(0x080a10dd))
            .done();
        canvas
            .draw_string_ex(font, Vector2::new(tx, ty), title)
            .font_size(font_size)
            .modulate(Color::WHITE)
            .done();
    }
    for (index, button) in buttons.iter().enumerate() {
        let highlighted = hovered == Some(button.action) || (hovered.is_none() && focused == index);
        draw_button(
            canvas,
            font,
            button.x,
            button.y,
            button.w,
            button.h,
            button.label,
            highlighted,
        );
    }
}
