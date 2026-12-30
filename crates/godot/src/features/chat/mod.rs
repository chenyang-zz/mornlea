pub(crate) mod format;

#[cfg(test)]
mod tests;

use ::client::contracts::FamilyOperation;
use ::client::input::{ClientIntent, InputAction};
use ::client::presentation::WorldUiView;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use godot::classes::control::MouseFilter;
use godot::classes::input::MouseMode;
use godot::classes::{
    Control, Font, IControl, Input, InputEvent, InputEventKey, InputEventMouseButton,
    ResourceLoader,
};
use godot::global::{Key, MouseButton};
use godot::prelude::*;

use crate::host::feature_host::MornleaFeatureHost;
use crate::host::ui_mode::DesktopUiMode;

use super::frame_admitted;
use format::{ChatInputState, ChatLog};

const UI_FONT_PATH: &str = "res://assets/generated/fonts/NotoSansCJKsc-Regular.otf";
const CLOSED_MAX_LINES: usize = 10;
const OPEN_MAX_LINES: usize = 16;
const CHAT_FONT_SIZE: i32 = 15;
const LINE_HEIGHT: f32 = 22.0;
const INPUT_HEIGHT: f32 = 30.0;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect2 {
    Rect2::new(Vector2::new(x, y), Vector2::new(w, h))
}

fn tint_alpha(rgba: u32, alpha_scale: f32) -> Color {
    let [r, g, b, a] = rgba.to_be_bytes();
    let scaled_a = ((f32::from(a) * alpha_scale).round().clamp(0.0, 255.0)) as u8;
    Color::from_rgba8(r, g, b, scaled_a)
}

#[derive(GodotClass)]
#[class(base=Control)]
pub(crate) struct MornleaChatFeature {
    host: Option<Gd<MornleaFeatureHost>>,
    font: Option<Gd<Font>>,
    active: bool,
    admitted: bool,
    chat_open: bool,
    last_frame_index: Option<u64>,
    log: ChatLog,
    input: ChatInputState,
    blink_secs: f32,
    dirty: bool,
    #[base]
    base: Base<Control>,
}

#[godot_api]
impl IControl for MornleaChatFeature {
    fn init(base: Base<Control>) -> Self {
        Self {
            host: None,
            font: None,
            active: false,
            admitted: false,
            chat_open: false,
            last_frame_index: None,
            log: ChatLog::default(),
            input: ChatInputState::default(),
            blink_secs: 0.0,
            dirty: false,
            base,
        }
    }

    fn ready(&mut self) {
        self.font = ResourceLoader::singleton()
            .load(UI_FONT_PATH)
            .and_then(|res| res.try_cast::<Font>().ok());
        self.base_mut().set_z_index(10);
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
        let host_chat_open = self.admitted
            && self
                .host
                .as_ref()
                .is_some_and(|host| matches!(host.bind().ui_mode(), DesktopUiMode::Chat));
        if host_chat_open != self.chat_open {
            self.chat_open = host_chat_open;
            self.blink_secs = 0.0;
            self.log.reset_scroll();
            if self.chat_open {
                Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
            } else {
                self.input.cancel();
            }
            self.dirty = true;
        }
        if self.log.tick(dt) && !self.chat_open {
            self.dirty = true;
        }
        if self.chat_open {
            let prev_phase = (self.blink_secs * 2.0) as i32;
            self.blink_secs = (self.blink_secs + dt) % 1000.0;
            if (self.blink_secs * 2.0) as i32 != prev_phase {
                self.dirty = true;
            }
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
        let Some(font) = self.font.clone() else {
            return;
        };
        let viewport = self.base().get_size();
        if viewport.x < 64.0 || viewport.y < 64.0 {
            return;
        }
        let panel_w = (viewport.x * 0.46).clamp(300.0, 560.0);
        let left = 14.0;
        let input_y = viewport.y - INPUT_HEIGHT - 16.0;
        let max_lines = if self.chat_open {
            OPEN_MAX_LINES
        } else {
            CLOSED_MAX_LINES
        };
        let visible = self.log.visible_bottom_up(self.chat_open, max_lines);
        let ascent = font.get_ascent_ex().font_size(CHAT_FONT_SIZE).done();
        let text_offset_y =
            ((LINE_HEIGHT - font.get_height_ex().font_size(CHAT_FONT_SIZE).done()) * 0.5).max(1.0)
                + ascent;

        let mut canvas: Gd<Control> = self.to_gd().upcast();
        let mut y = input_y - 8.0 - LINE_HEIGHT;
        for (line, alpha) in visible {
            if y < 12.0 {
                break;
            }
            canvas.draw_rect(
                rect(left, y, panel_w, LINE_HEIGHT),
                tint_alpha(0x090b129e, alpha),
            );
            canvas.draw_rect(
                rect(left, y + 1.0, 2.0, LINE_HEIGHT - 2.0),
                tint_alpha(line.tone.accent_rgba(), alpha),
            );
            let tx = left + 8.0;
            let ty = y + text_offset_y;
            canvas
                .draw_string_ex(&font, Vector2::new(tx + 1.0, ty + 1.0), &line.text)
                .width(panel_w - 14.0)
                .font_size(CHAT_FONT_SIZE)
                .modulate(tint_alpha(0x06070bcc, alpha))
                .done();
            canvas
                .draw_string_ex(&font, Vector2::new(tx, ty), &line.text)
                .width(panel_w - 14.0)
                .font_size(CHAT_FONT_SIZE)
                .modulate(tint_alpha(line.tone.text_rgba(), alpha))
                .done();
            y -= LINE_HEIGHT + 2.0;
        }

        if self.chat_open {
            let input_w = (viewport.x - left * 2.0).min(640.0);
            canvas.draw_rect(
                rect(left, input_y, input_w, INPUT_HEIGHT),
                tint_alpha(0x0c0f18e0, 1.0),
            );
            canvas
                .draw_rect_ex(
                    rect(left, input_y, input_w, INPUT_HEIGHT),
                    tint_alpha(0x7692c8cc, 1.0),
                )
                .filled(false)
                .width(1.0)
                .done();
            let prefix = "> ";
            let text = self.input.text();
            let display = format!("{prefix}{text}");
            let base_y = input_y
                + ((INPUT_HEIGHT - font.get_height_ex().font_size(CHAT_FONT_SIZE).done()) * 0.5)
                    .max(1.0)
                + ascent;
            canvas
                .draw_string_ex(&font, Vector2::new(left + 8.0, base_y), &display)
                .width(input_w - 16.0)
                .font_size(CHAT_FONT_SIZE)
                .modulate(Color::WHITE)
                .done();
            if ((self.blink_secs * 2.0) as i32) % 2 == 0 {
                let before = format!("{prefix}{}", &text[..self.input.cursor_byte()]);
                let advance = font
                    .get_string_size_ex(&before)
                    .font_size(CHAT_FONT_SIZE)
                    .done()
                    .x;
                let caret_x = (left + 8.0 + advance).min(left + input_w - 8.0);
                canvas.draw_rect(
                    rect(caret_x, input_y + 6.0, 2.0, INPUT_HEIGHT - 12.0),
                    tint_alpha(0xf0f4ffff, 1.0),
                );
            }
        }
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        if !self.active || !self.chat_open {
            return;
        }
        let Some(mut viewport) = self.base().get_viewport() else {
            return;
        };
        if let Ok(mouse) = event.clone().try_cast::<InputEventMouseButton>()
            && mouse.is_pressed()
        {
            match mouse.get_button_index() {
                MouseButton::WHEEL_UP => {
                    self.log.scroll_by(1, OPEN_MAX_LINES);
                    self.dirty = true;
                    viewport.set_input_as_handled();
                }
                MouseButton::WHEEL_DOWN => {
                    self.log.scroll_by(-1, OPEN_MAX_LINES);
                    self.dirty = true;
                    viewport.set_input_as_handled();
                }
                _ => {}
            }
            return;
        }
        let Ok(key) = event.try_cast::<InputEventKey>() else {
            return;
        };
        if !key.is_pressed() {
            return;
        }
        viewport.set_input_as_handled();
        self.blink_secs = 0.0;
        match key.get_keycode() {
            Key::ESCAPE => {
                self.close_chat_mode();
            }
            Key::ENTER | Key::KP_ENTER => {
                let intent = self.input.submit();
                self.close_chat_mode();
                if let Some(chat_intent) = intent
                    && let Some(mut host) = self.host.clone()
                {
                    host.bind_mut().submit_actions_typed(vec![InputAction {
                        intent: ClientIntent::Chat(chat_intent),
                        container: None,
                        crafting: None,
                    }]);
                }
            }
            Key::BACKSPACE => {
                self.input.backspace();
                self.dirty = true;
            }
            Key::DELETE => {
                self.input.delete();
                self.dirty = true;
            }
            Key::LEFT => {
                self.input.move_left();
                self.dirty = true;
            }
            Key::RIGHT => {
                self.input.move_right();
                self.dirty = true;
            }
            Key::HOME => {
                self.input.move_home();
                self.dirty = true;
            }
            Key::END => {
                self.input.move_end();
                self.dirty = true;
            }
            Key::UP => {
                self.input.recall_older();
                self.dirty = true;
            }
            Key::DOWN => {
                self.input.recall_newer();
                self.dirty = true;
            }
            _ => {
                if !key.is_ctrl_pressed() && !key.is_alt_pressed() && !key.is_meta_pressed() {
                    let unicode = key.get_unicode();
                    if unicode > 0
                        && let Some(ch) = char::from_u32(unicode as u32)
                        && self.input.insert_char(ch)
                    {
                        self.dirty = true;
                    }
                }
            }
        }
    }
}

#[godot_api]
impl MornleaChatFeature {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "chat" {
            GString::new()
        } else {
            GString::from("unexpected chat feature ID")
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

impl MornleaChatFeature {
    pub(crate) fn bind_parent_host(&mut self) -> Result<(), &'static str> {
        let Some(host) = self
            .base()
            .get_parent()
            .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok())
        else {
            return Err("chat feature host parent is missing");
        };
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
        self.chat_open = false;
        self.last_frame_index = None;
        self.log.clear();
        self.input.clear_all();
        self.blink_secs = 0.0;
        self.dirty = false;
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
        if self.last_frame_index == Some(frame.frame_index()) {
            return;
        }
        self.last_frame_index = Some(frame.frame_index());
        for family in frame.families() {
            let FamilyRecords::WorldUi(records) = family.records() else {
                continue;
            };
            for record in records {
                if record.header().operation() != FamilyOperation::Upsert {
                    continue;
                }
                if let WorldUiView::Chat(event) = record.view()
                    && self.log.push_event(event)
                {
                    self.dirty = true;
                }
            }
        }
    }

    fn close_chat_mode(&mut self) {
        self.input.cancel();
        self.log.reset_scroll();
        self.chat_open = false;
        self.dirty = true;
        if let Some(mut host) = self.host.clone() {
            let mut mode = host.bind().ui_mode().clone();
            if matches!(mode, DesktopUiMode::Chat) {
                mode.on_escape();
                host.bind_mut().set_ui_mode(mode);
            }
        }
    }
}
