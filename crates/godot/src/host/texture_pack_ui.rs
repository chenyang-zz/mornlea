//! In-game and pre-connect Texture Packs selection overlay styled after `ConnectOverlay`.

mod state;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use godot::builtin::Side;
use godot::classes::control::{LayoutPreset, MouseFilter, SizeFlags};
use godot::classes::input::MouseMode;
use godot::classes::text_server::AutowrapMode;
use godot::classes::{
    Button, CanvasLayer, CenterContainer, ColorRect, Control, DisplayServer, Font, HBoxContainer,
    Input, Label, Node, Os, PanelContainer, ResourceLoader, ScrollContainer, StyleBoxFlat,
    VBoxContainer,
};
use godot::global::HorizontalAlignment;
use godot::prelude::*;

use crate::texture_pack;

use super::app_root::MornleaAppRoot;
pub(crate) use state::TexturePackUiState;

const OVERLAY_LAYER: i32 = 26;
const UI_FONT_PATH: &str = "res://assets/generated/fonts/NotoSansCJKsc-Regular.otf";
const DEFAULT_PACK_LABEL: &str = "Default (Pastelcraft)";

pub(crate) struct TexturePackOverlay {
    state: TexturePackUiState,
    app_root: Gd<MornleaAppRoot>,
    font: Option<Gd<Font>>,
    layer: Gd<CanvasLayer>,
    list_box: Gd<VBoxContainer>,
    open_folder_button: Gd<Button>,
    done_button: Gd<Button>,
    status_label: Gd<Label>,
}

impl TexturePackOverlay {
    pub(crate) fn mount(parent: &mut Gd<Node>, app_root: &Gd<MornleaAppRoot>) -> Self {
        let font = ResourceLoader::singleton()
            .load(UI_FONT_PATH)
            .and_then(|res| res.try_cast::<Font>().ok());

        let mut layer = CanvasLayer::new_alloc();
        layer.set_name("TexturePackOverlay");
        layer.set_layer(OVERLAY_LAYER);
        layer.set_visible(false);

        let mut backdrop = ColorRect::new_alloc();
        backdrop.set_name("Backdrop");
        backdrop.set_color(tint(0x090b12e0));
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
        panel.set_custom_minimum_size(Vector2::new(400.0, 0.0));
        panel.add_theme_stylebox_override("panel", &panel_style());
        center.add_child(&panel);

        let mut column = VBoxContainer::new_alloc();
        column.set_name("Layout");
        column.add_theme_constant_override("separation", 12);
        panel.add_child(&column);

        let mut title = Label::new_alloc();
        title.set_name("Title");
        title.set_text("Texture Packs");
        title.set_horizontal_alignment(HorizontalAlignment::CENTER);
        title.add_theme_font_size_override("font_size", 22);
        title.add_theme_color_override("font_color", tint(0xf0f4ffff));
        apply_font(&mut title.clone().upcast(), font.as_ref());
        column.add_child(&title);

        let mut scroll = ScrollContainer::new_alloc();
        scroll.set_name("PackScroll");
        scroll.set_custom_minimum_size(Vector2::new(344.0, 220.0));
        column.add_child(&scroll);

        let mut list_box = VBoxContainer::new_alloc();
        list_box.set_name("PackList");
        list_box.set_h_size_flags(SizeFlags::EXPAND_FILL);
        list_box.add_theme_constant_override("separation", 6);
        scroll.add_child(&list_box);

        let mut status_label = Label::new_alloc();
        status_label.set_name("Status");
        status_label.set_horizontal_alignment(HorizontalAlignment::CENTER);
        status_label.set_autowrap_mode(AutowrapMode::WORD_SMART);
        status_label.set_visible(false);
        status_label.add_theme_font_size_override("font_size", 14);
        status_label.add_theme_color_override("font_color", tint(0xf4b4a8ff));
        apply_font(&mut status_label.clone().upcast(), font.as_ref());
        column.add_child(&status_label);

        let mut actions = HBoxContainer::new_alloc();
        actions.set_name("Actions");
        actions.add_theme_constant_override("separation", 12);
        column.add_child(&actions);

        let mut open_folder_button =
            build_button("OpenFolderButton", "Open Folder", font.as_ref(), false);
        let on_open = Callable::from_object_method(app_root, "on_tp_open_folder_pressed");
        open_folder_button.connect("pressed", &on_open);
        actions.add_child(&open_folder_button);

        let mut done_button = build_button("DoneButton", "Done", font.as_ref(), true);
        let on_done = Callable::from_object_method(app_root, "on_tp_done_pressed");
        done_button.connect("pressed", &on_done);
        actions.add_child(&done_button);

        parent.add_child(&layer);
        Self {
            state: TexturePackUiState::default(),
            app_root: app_root.clone(),
            font,
            layer,
            list_box,
            open_folder_button,
            done_button,
            status_label,
        }
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.state.visible
    }

    pub(crate) fn from_pause(&self) -> bool {
        self.state.from_pause
    }

    pub(crate) fn open_from_store(&mut self, from_pause: bool) {
        let user_dir = texture_pack::user_data_dir()
            .unwrap_or_else(|| PathBuf::from(Os::singleton().get_user_data_dir().to_string()));
        let cached = texture_pack::request_catalog_refresh(user_dir).unwrap_or_default();
        let applied = texture_pack::enabled_packs();
        let last_error = texture_pack::last_error();
        self.state.open(
            cached.discovered,
            cached.display_names,
            applied,
            last_error,
            from_pause,
            true,
        );
        self.sync_nodes();
    }

    pub(crate) fn on_catalog_loaded(
        &mut self,
        discovered: Vec<String>,
        display_names: BTreeMap<String, String>,
    ) {
        self.state.on_catalog_loaded(discovered, display_names);
        if self.state.visible {
            self.sync_nodes();
        }
    }

    pub(crate) fn open_folder(&mut self) {
        let user_dir = texture_pack::user_data_dir()
            .unwrap_or_else(|| PathBuf::from(Os::singleton().get_user_data_dir().to_string()));
        let dir = texture_pack::packs_root(&user_dir);
        if let Err(err) = fs::create_dir_all(&dir) {
            self.set_status(format!("cannot create texturepacks folder: {err}"));
            return;
        }
        let url = format!("file://{}", dir.display());
        let _ = Os::singleton().shell_open(&url);
    }

    pub(crate) fn toggle(&mut self, folder: &str) {
        self.state.toggle(folder);
        self.sync_nodes();
    }

    pub(crate) fn move_by(&mut self, folder: &str, delta: i64) {
        self.state.move_by(folder, delta);
        self.sync_nodes();
    }

    pub(crate) fn begin_done(&mut self) -> Option<Vec<String>> {
        let result = self.state.begin_done();
        self.sync_nodes();
        result
    }

    pub(crate) fn cancel(&mut self) -> bool {
        let closed = self.state.cancel();
        self.sync_nodes();
        closed
    }

    pub(crate) fn on_apply_succeeded(&mut self, enabled: Vec<String>) -> bool {
        let should_close = self.state.on_apply_succeeded(enabled);
        self.sync_nodes();
        should_close
    }

    pub(crate) fn on_apply_failed(&mut self, error: String, reverted_to: Vec<String>) {
        self.state.on_apply_failed(error, reverted_to);
        self.sync_nodes();
    }

    pub(crate) fn set_status(&mut self, message: String) {
        self.state.set_status(message);
        self.sync_nodes();
    }

    fn sync_nodes(&mut self) {
        self.layer.set_visible(self.state.visible);
        self.open_folder_button.set_disabled(self.state.loading);
        self.done_button.set_disabled(self.state.loading);
        let has_status = !self.state.status.is_empty();
        self.status_label.set_text(&self.state.status);
        self.status_label.set_visible(has_status);
        let status_color = if self.state.loading || self.state.scanning {
            tint(0xd8e0f5ff)
        } else {
            tint(0xf4b4a8ff)
        };
        self.status_label
            .add_theme_color_override("font_color", status_color);
        if self.state.visible {
            self.rebuild_list();
            if DisplayServer::singleton().get_name() != "headless" {
                Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
            }
        }
    }

    fn rebuild_list(&mut self) {
        let count = self.list_box.get_child_count();
        for i in (0..count).rev() {
            if let Some(mut child) = self.list_box.get_child(i) {
                self.list_box.remove_child(&child);
                child.queue_free();
            }
        }
        for row in self.state.rows() {
            let mut hbox = HBoxContainer::new_alloc();
            hbox.set_h_size_flags(SizeFlags::EXPAND_FILL);
            hbox.add_theme_constant_override("separation", 6);

            let label = if row.enabled {
                format!("\u{2713} {}", row.label)
            } else {
                row.label.clone()
            };
            let mut toggle = build_button("PackToggle", &label, self.font.as_ref(), row.enabled);
            toggle.set_text_alignment(HorizontalAlignment::LEFT);
            toggle.set_disabled(self.state.loading);
            let on_toggle = Callable::from_object_method(&self.app_root, "on_tp_toggle_pack")
                .bind(&[GString::from(row.folder.as_str()).to_variant()]);
            toggle.connect("pressed", &on_toggle);
            hbox.add_child(&toggle);

            if row.enabled {
                let mut up = build_small_button("\u{25b2}", self.font.as_ref());
                up.set_disabled(self.state.loading || !row.can_move_up);
                let on_up =
                    Callable::from_object_method(&self.app_root, "on_tp_move_pack").bind(&[
                        GString::from(row.folder.as_str()).to_variant(),
                        (-1_i64).to_variant(),
                    ]);
                up.connect("pressed", &on_up);
                hbox.add_child(&up);

                let mut down = build_small_button("\u{25bc}", self.font.as_ref());
                down.set_disabled(self.state.loading || !row.can_move_down);
                let on_down =
                    Callable::from_object_method(&self.app_root, "on_tp_move_pack").bind(&[
                        GString::from(row.folder.as_str()).to_variant(),
                        1_i64.to_variant(),
                    ]);
                down.connect("pressed", &on_down);
                hbox.add_child(&down);
            }
            self.list_box.add_child(&hbox);
        }

        let mut default_row =
            build_button("DefaultPack", DEFAULT_PACK_LABEL, self.font.as_ref(), false);
        default_row.set_text_alignment(HorizontalAlignment::LEFT);
        default_row.set_disabled(true);
        self.list_box.add_child(&default_row);
    }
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
    button.set_custom_minimum_size(Vector2::new(0.0, 34.0));
    button.add_theme_font_size_override("font_size", 14);
    button.add_theme_color_override("font_color", tint(0xf0f4ffff));
    button.add_theme_color_override("font_hover_color", Color::WHITE);
    button.add_theme_color_override("font_pressed_color", tint(0xd8e0f5ff));
    button.add_theme_color_override("font_disabled_color", tint(0x9ca4b8ff));
    button.add_theme_stylebox_override("normal", &box_style(normal_bg, border, 4, 12.0, 6.0));
    button.add_theme_stylebox_override("hover", &box_style(hover_bg, border, 4, 12.0, 6.0));
    button.add_theme_stylebox_override("pressed", &box_style(pressed_bg, border, 4, 12.0, 6.0));
    button
        .add_theme_stylebox_override("disabled", &box_style(0x1a1d28d8, 0x454c5ed8, 4, 12.0, 6.0));
    button.add_theme_stylebox_override("focus", &box_style(hover_bg, 0xb6ccf8ff, 4, 12.0, 6.0));
    apply_font(&mut button.clone().upcast(), font);
    button
}

fn build_small_button(text: &str, font: Option<&Gd<Font>>) -> Gd<Button> {
    let mut button = build_button("MoveButton", text, font, false);
    button.set_h_size_flags(SizeFlags::SHRINK_CENTER);
    button.set_custom_minimum_size(Vector2::new(34.0, 34.0));
    button
}
