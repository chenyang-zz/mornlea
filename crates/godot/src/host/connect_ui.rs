use godot::builtin::Side;
use godot::classes::control::{LayoutPreset, MouseFilter, SizeFlags};
use godot::classes::input::MouseMode;
use godot::classes::text_server::AutowrapMode;
use godot::classes::{
    Button, CanvasLayer, CenterContainer, ColorRect, Control, DisplayServer, Font, HBoxContainer,
    Input, Label, LineEdit, Node, PanelContainer, ResourceLoader, StyleBoxFlat, VBoxContainer,
};
use godot::global::HorizontalAlignment;
use godot::prelude::*;

use super::app_root::MornleaAppRoot;
use super::catalog::parse_tcp_address;

pub(crate) const DEFAULT_SERVER_ADDRESS: &str = "127.0.0.1:25565";

const OVERLAY_LAYER: i32 = 25;
const UI_FONT_PATH: &str = "res://assets/generated/fonts/NotoSansCJKsc-Regular.otf";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConnectUiState {
    pub visible: bool,
    pub address: String,
    pub last_address: String,
    pub status_message: String,
    pub connecting: bool,
}

impl Default for ConnectUiState {
    fn default() -> Self {
        Self::new()
    }
}

impl ConnectUiState {
    pub(crate) fn new() -> Self {
        Self {
            visible: false,
            address: DEFAULT_SERVER_ADDRESS.to_string(),
            last_address: DEFAULT_SERVER_ADDRESS.to_string(),
            status_message: String::new(),
            connecting: false,
        }
    }

    pub(crate) fn show_offline(&mut self) {
        self.visible = true;
        self.connecting = false;
        self.status_message.clear();
        if self.address.trim().is_empty() {
            self.address = self.fallback_address();
        }
    }

    pub(crate) fn show_disconnected(&mut self, reason: Option<&str>) {
        self.visible = true;
        self.connecting = false;
        self.address = self.fallback_address();
        self.status_message = reason
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
            .unwrap_or_default();
    }

    pub(crate) fn begin_connect(&mut self, raw_address: &str) -> Result<String, &'static str> {
        if self.connecting {
            return Err("connection already in progress");
        }
        let trimmed = raw_address.trim();
        self.address = trimmed.to_string();
        match parse_tcp_address(trimmed) {
            Ok(_) => {
                self.connecting = true;
                self.status_message.clear();
                Ok(trimmed.to_string())
            }
            Err(err) => {
                self.connecting = false;
                self.visible = true;
                self.status_message = err.to_string();
                Err(err)
            }
        }
    }

    pub(crate) fn on_connect_error(&mut self, message: &str) {
        self.connecting = false;
        self.visible = true;
        self.status_message = message.trim().to_string();
    }

    pub(crate) fn on_connected(&mut self) {
        if !self.address.is_empty() {
            self.last_address = self.address.clone();
        }
        self.connecting = false;
        self.visible = false;
        self.status_message.clear();
    }

    #[cfg(test)]
    pub(crate) fn hide(&mut self) {
        self.visible = false;
        self.connecting = false;
        self.status_message.clear();
    }

    fn fallback_address(&self) -> String {
        if self.last_address.is_empty() {
            DEFAULT_SERVER_ADDRESS.to_string()
        } else {
            self.last_address.clone()
        }
    }
}

pub(crate) struct ConnectOverlay {
    state: ConnectUiState,
    layer: Gd<CanvasLayer>,
    address_input: Gd<LineEdit>,
    connect_button: Gd<Button>,
    status_label: Gd<Label>,
}

impl ConnectOverlay {
    pub(crate) fn mount(parent: &mut Gd<Node>, app_root: &Gd<MornleaAppRoot>) -> Self {
        let state = ConnectUiState::new();
        let font = ResourceLoader::singleton()
            .load(UI_FONT_PATH)
            .and_then(|res| res.try_cast::<Font>().ok());

        let mut layer = CanvasLayer::new_alloc();
        layer.set_name("ConnectOverlay");
        layer.set_layer(OVERLAY_LAYER);
        layer.set_visible(false);

        let mut backdrop = ColorRect::new_alloc();
        backdrop.set_name("Backdrop");
        backdrop.set_color(tint(0x090b12d9));
        backdrop.set_mouse_filter(MouseFilter::STOP);
        layer.add_child(&backdrop);
        backdrop.set_anchors_and_offsets_preset(LayoutPreset::FULL_RECT);

        let mut center = CenterContainer::new_alloc();
        center.set_name("Center");
        center.set_mouse_filter(MouseFilter::STOP);
        layer.add_child(&center);
        center.set_anchors_and_offsets_preset(LayoutPreset::FULL_RECT);

        let mut panel = PanelContainer::new_alloc();
        panel.set_name("Panel");
        panel.set_custom_minimum_size(Vector2::new(340.0, 0.0));
        panel.add_theme_stylebox_override("panel", &panel_style());
        center.add_child(&panel);

        let mut column = VBoxContainer::new_alloc();
        column.set_name("Layout");
        column.add_theme_constant_override("separation", 14);
        panel.add_child(&column);

        let mut title = Label::new_alloc();
        title.set_name("Title");
        title.set_text("MORNLEA");
        title.set_horizontal_alignment(HorizontalAlignment::CENTER);
        title.add_theme_font_size_override("font_size", 24);
        title.add_theme_color_override("font_color", tint(0xf0f4ffff));
        apply_font(&mut title.clone().upcast(), font.as_ref());
        column.add_child(&title);

        let mut address_input = LineEdit::new_alloc();
        address_input.set_name("AddressInput");
        address_input.set_text(&state.address);
        address_input.set_placeholder(DEFAULT_SERVER_ADDRESS);
        address_input.set_custom_minimum_size(Vector2::new(284.0, 38.0));
        address_input.add_theme_font_size_override("font_size", 15);
        address_input.add_theme_color_override("font_color", tint(0xf0f4ffff));
        address_input.add_theme_color_override("font_placeholder_color", tint(0x768098ff));
        address_input.add_theme_stylebox_override("normal", &input_style(0x5b647ad8));
        address_input.add_theme_stylebox_override("focus", &input_style(0x8ea8e6ff));
        apply_font(&mut address_input.clone().upcast(), font.as_ref());
        let on_submit = Callable::from_object_method(app_root, "on_address_submitted");
        address_input.connect("text_submitted", &on_submit);
        column.add_child(&address_input);

        let mut actions = HBoxContainer::new_alloc();
        actions.set_name("Actions");
        actions.add_theme_constant_override("separation", 12);
        column.add_child(&actions);

        let mut connect_button = build_button("ConnectButton", "Connect", font.as_ref(), true);
        let on_connect = Callable::from_object_method(app_root, "on_connect_pressed");
        connect_button.connect("pressed", &on_connect);
        actions.add_child(&connect_button);

        let mut quit_button = build_button("QuitButton", "Quit", font.as_ref(), false);
        let on_quit = Callable::from_object_method(app_root, "on_quit_pressed");
        quit_button.connect("pressed", &on_quit);
        actions.add_child(&quit_button);

        let mut packs_button =
            build_button("TexturePacksButton", "Texture Packs", font.as_ref(), false);
        let on_packs = Callable::from_object_method(app_root, "on_texture_packs_pressed");
        packs_button.connect("pressed", &on_packs);
        column.add_child(&packs_button);

        let mut status_label = Label::new_alloc();
        status_label.set_name("Status");
        status_label.set_horizontal_alignment(HorizontalAlignment::CENTER);
        status_label.set_autowrap_mode(AutowrapMode::WORD_SMART);
        status_label.set_visible(false);
        status_label.add_theme_font_size_override("font_size", 14);
        status_label.add_theme_color_override("font_color", tint(0xf4b4a8ff));
        apply_font(&mut status_label.clone().upcast(), font.as_ref());
        column.add_child(&status_label);

        parent.add_child(&layer);
        Self {
            state,
            layer,
            address_input,
            connect_button,
            status_label,
        }
    }

    pub(crate) fn address_input(&self) -> String {
        self.address_input.get_text().to_string()
    }

    pub(crate) fn show_offline(&mut self) {
        let was_visible = self.state.visible;
        self.state.show_offline();
        self.sync_nodes(was_visible);
    }

    pub(crate) fn show_disconnected(&mut self, reason: Option<&str>) {
        let was_visible = self.state.visible;
        self.state.show_disconnected(reason);
        self.sync_nodes(was_visible);
    }

    pub(crate) fn begin_connect(&mut self, raw_address: &str) -> Result<String, &'static str> {
        let was_visible = self.state.visible;
        let result = self.state.begin_connect(raw_address);
        self.sync_nodes(was_visible);
        result
    }

    pub(crate) fn on_connect_error(&mut self, message: &str) {
        let was_visible = self.state.visible;
        self.state.on_connect_error(message);
        self.sync_nodes(was_visible);
    }

    pub(crate) fn on_connected(&mut self) {
        let was_visible = self.state.visible;
        self.state.on_connected();
        self.sync_nodes(was_visible);
    }

    fn sync_nodes(&mut self, was_visible: bool) {
        self.layer.set_visible(self.state.visible);
        if self.address_input.get_text().to_string() != self.state.address {
            self.address_input.set_text(&self.state.address);
        }
        self.address_input.set_editable(!self.state.connecting);
        self.connect_button.set_disabled(self.state.connecting);
        let has_status = !self.state.status_message.is_empty();
        self.status_label.set_text(&self.state.status_message);
        self.status_label.set_visible(has_status);
        if self.state.visible && !is_headless() {
            Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
            if !was_visible && self.address_input.is_inside_tree() {
                self.address_input.grab_focus();
                self.address_input
                    .set_caret_column(self.state.address.chars().count() as i32);
            }
        }
    }
}

fn is_headless() -> bool {
    DisplayServer::singleton().get_name() == "headless"
}

fn tint(rgba: u32) -> Color {
    let [r, g, b, a] = rgba.to_be_bytes();
    Color::from_rgba8(r, g, b, a)
}

fn apply_font(control: &mut Gd<Control>, font: Option<&Gd<Font>>) {
    if let Some(font) = font {
        control.add_theme_font_override("font", font);
    }
}

fn box_style(bg: u32, border: u32, radius: i32, pad_x: f32, pad_y: f32) -> Gd<StyleBoxFlat> {
    let mut style = StyleBoxFlat::new_gd();
    style.set_bg_color(tint(bg));
    style.set_border_color(tint(border));
    style.set_border_width_all(1);
    style.set_corner_radius_all(radius);
    style.set_content_margin(Side::LEFT, pad_x);
    style.set_content_margin(Side::RIGHT, pad_x);
    style.set_content_margin(Side::TOP, pad_y);
    style.set_content_margin(Side::BOTTOM, pad_y);
    style
}

fn panel_style() -> Gd<StyleBoxFlat> {
    box_style(0x161923f2, 0x4d556ad8, 6, 28.0, 24.0)
}

fn input_style(border: u32) -> Gd<StyleBoxFlat> {
    box_style(0x0f121aff, border, 4, 10.0, 6.0)
}

fn build_button(name: &str, text: &str, font: Option<&Gd<Font>>, primary: bool) -> Gd<Button> {
    let (normal_bg, hover_bg, pressed_bg, border) = if primary {
        (0x334466f2, 0x425782ff, 0x283652ff, 0x8ca4d8ff)
    } else {
        (0x222634eb, 0x2e3447ff, 0x1a1e2aff, 0x687085d8)
    };
    let mut button = Button::new_alloc();
    button.set_name(name);
    button.set_text(text);
    button.set_h_size_flags(SizeFlags::EXPAND_FILL);
    button.set_custom_minimum_size(Vector2::new(0.0, 36.0));
    button.add_theme_font_size_override("font_size", 15);
    button.add_theme_color_override("font_color", tint(0xf0f4ffff));
    button.add_theme_color_override("font_hover_color", Color::WHITE);
    button.add_theme_color_override("font_pressed_color", tint(0xd8e0f5ff));
    button.add_theme_stylebox_override("normal", &box_style(normal_bg, border, 4, 12.0, 6.0));
    button.add_theme_stylebox_override("hover", &box_style(hover_bg, border, 4, 12.0, 6.0));
    button.add_theme_stylebox_override("pressed", &box_style(pressed_bg, border, 4, 12.0, 6.0));
    button.add_theme_stylebox_override("focus", &box_style(hover_bg, 0xb6ccf8ff, 4, 12.0, 6.0));
    apply_font(&mut button.clone().upcast(), font);
    button
}

#[cfg(test)]
mod tests {
    use super::{ConnectUiState, DEFAULT_SERVER_ADDRESS};

    #[test]
    fn offline_init_shows_default_address_with_empty_status() {
        let mut state = ConnectUiState::new();
        assert!(!state.visible);
        assert_eq!(state.address, DEFAULT_SERVER_ADDRESS);
        assert_eq!(state.last_address, DEFAULT_SERVER_ADDRESS);
        assert!(state.status_message.is_empty());
        assert!(!state.connecting);

        state.show_offline();
        assert!(state.visible);
        assert_eq!(state.address, DEFAULT_SERVER_ADDRESS);
        assert!(state.status_message.is_empty());
        assert!(!state.connecting);
    }

    #[test]
    fn connect_success_remembers_address_and_hides_overlay() {
        let mut state = ConnectUiState::new();
        state.show_offline();

        let normalized = state.begin_connect(" 127.0.0.1:25570 ").unwrap();
        assert_eq!(normalized, "127.0.0.1:25570");
        assert!(state.connecting);
        assert!(state.status_message.is_empty());
        assert!(state.begin_connect("127.0.0.1:25570").is_err());

        state.on_connected();
        assert!(!state.visible);
        assert!(!state.connecting);
        assert_eq!(state.last_address, "127.0.0.1:25570");
        assert!(state.status_message.is_empty());
    }

    #[test]
    fn connect_failure_and_validation_preserve_last_address_and_surface_error() {
        let mut state = ConnectUiState::new();
        assert_eq!(
            state.begin_connect("127.0.0.1:25570").unwrap(),
            "127.0.0.1:25570"
        );
        state.on_connected();

        for invalid in [
            "",
            "   ",
            "localhost:25565",
            "127.0.0.1:0",
            "127.0.0.1:70000",
            "127.0.0.1",
        ] {
            let err = state.begin_connect(invalid).unwrap_err();
            assert!(!err.is_empty());
            assert!(state.visible);
            assert!(!state.connecting);
            assert_eq!(state.status_message, err);
            assert_eq!(state.last_address, "127.0.0.1:25570");
        }

        assert_eq!(state.begin_connect("[::1]:25580").unwrap(), "[::1]:25580");
        state.on_connect_error("  the rust core refused the connection (Io) ");
        assert!(state.visible);
        assert!(!state.connecting);
        assert_eq!(
            state.status_message,
            "the rust core refused the connection (Io)"
        );
        assert_eq!(state.address, "[::1]:25580");
        assert_eq!(state.last_address, "127.0.0.1:25570");
    }

    #[test]
    fn disconnect_notice_prefills_last_address_and_clears_status_on_retry_or_hide() {
        let mut state = ConnectUiState::new();
        assert_eq!(
            state.begin_connect("127.0.0.1:25575").unwrap(),
            "127.0.0.1:25575"
        );
        state.on_connected();

        state.address = "10.0.0.1:9999".to_string();
        state.show_disconnected(Some("Disconnected."));
        assert!(state.visible);
        assert!(!state.connecting);
        assert_eq!(state.address, "127.0.0.1:25575");
        assert_eq!(state.status_message, "Disconnected.");

        state.begin_connect("127.0.0.1:25575").unwrap();
        assert!(state.status_message.is_empty());
        state.on_connect_error("Connection closed.");
        assert_eq!(state.status_message, "Connection closed.");

        state.show_disconnected(None);
        assert!(state.visible);
        assert!(state.status_message.is_empty());

        state.show_disconnected(Some("Server closed."));
        state.hide();
        assert!(!state.visible);
        assert!(!state.connecting);
        assert!(state.status_message.is_empty());
    }
}
