use std::cell::{Cell, RefCell};

use godot::classes::canvas_item::TextureFilter;
use godot::classes::control::{LayoutPreset, MouseFilter};
use godot::classes::image::Format;
use godot::classes::texture_rect::StretchMode;
use godot::classes::{
    CanvasLayer, Image, ImageTexture, Node, RenderingServer, Shader, ShaderMaterial, Texture2D,
    TextureRect,
};
use godot::prelude::*;

use super::raster::QuantizedAtmosphere;

pub(crate) const SOFTWARE_BACKDROP_CANVAS_LAYER: i32 = -1;

#[derive(Clone, Copy, PartialEq)]
struct FogState {
    key: ([u8; 3], u16, bool),
    color: Vector3,
    density: f32,
    enclosed: bool,
}

impl Default for FogState {
    fn default() -> Self {
        Self::from_atmosphere(QuantizedAtmosphere::default())
    }
}

impl FogState {
    fn from_atmosphere(atmosphere: QuantizedAtmosphere) -> Self {
        let [r, g, b] = atmosphere.fog_rgb_f32();
        Self {
            key: atmosphere.fog_key(),
            color: Vector3::new(r, g, b),
            density: atmosphere.fog_density(),
            enclosed: atmosphere.enclosed_fog(),
        }
    }

    fn apply(self, material: &mut Gd<ShaderMaterial>) {
        material.set_shader_parameter("fog_color", &Variant::from(self.color));
        material.set_shader_parameter("fog_density", &Variant::from(self.density));
        material.set_shader_parameter("enclosed_fog", &Variant::from(self.enclosed));
    }
}

thread_local! {
    static IS_SOFTWARE: Cell<Option<bool>> = const { Cell::new(None) };
    static ACTIVE_DEPTH_TEX: RefCell<Option<Gd<ImageTexture>>> = const { RefCell::new(None) };
    static ACTIVE_WATER_TEX: RefCell<Option<Gd<ImageTexture>>> = const { RefCell::new(None) };
    static ACTIVE_FOG: Cell<Option<FogState>> = const { Cell::new(None) };
    static BOUND_DEPTH_MATERIALS: RefCell<Vec<(Gd<ShaderMaterial>, bool)>> = const { RefCell::new(Vec::new()) };
    static COLOR_SHADER: RefCell<Option<Gd<Shader>>> = const { RefCell::new(None) };
    static ALPHA_SHADER: RefCell<Option<Gd<Shader>>> = const { RefCell::new(None) };
    static TEXTURED_SHADER: RefCell<Option<Gd<Shader>>> = const { RefCell::new(None) };
}

fn is_software_renderer() -> bool {
    if !godot::init::is_main_thread() {
        return false;
    }
    IS_SOFTWARE.with(|cell| {
        if let Some(cached) = cell.get() {
            return cached;
        }
        let adapter = RenderingServer::singleton()
            .get_video_adapter_name()
            .to_string();
        let sw = crate::terrain_resources::uses_software_terrain(std::env::consts::OS, &adapter);
        cell.set(Some(sw));
        sw
    })
}

fn empty_rgba8_image() -> Option<Gd<Image>> {
    let bytes = PackedByteArray::from(&[0u8, 0u8, 0u8, 0u8][..]);
    Image::create_from_data(1, 1, false, Format::RGBA8, &bytes)
}

fn register_material(material: &mut Gd<ShaderMaterial>, has_fog_uniforms: bool) {
    ACTIVE_DEPTH_TEX.with(|slot| {
        if let Some(tex) = slot.borrow().as_ref() {
            material.set_shader_parameter("terrain_depth", &tex.to_variant());
        }
    });
    ACTIVE_WATER_TEX.with(|slot| {
        if let Some(tex) = slot.borrow().as_ref() {
            material.set_shader_parameter("terrain_water", &tex.to_variant());
        }
    });
    if has_fog_uniforms && let Some(fog) = ACTIVE_FOG.with(Cell::get) {
        fog.apply(material);
    }
    BOUND_DEPTH_MATERIALS.with(|list| {
        let mut guard = list.borrow_mut();
        guard.retain(|(existing, _)| existing.is_instance_valid());
        let rid = material.get_rid();
        if !guard.iter().any(|(existing, _)| existing.get_rid() == rid) {
            guard.push((material.clone(), has_fog_uniforms));
        }
    });
}

fn bind_active_texture_all(param: &str, tex: Option<&Gd<ImageTexture>>) {
    let variant = match tex {
        Some(t) => t.to_variant(),
        None => Variant::nil(),
    };
    BOUND_DEPTH_MATERIALS.with(|list| {
        let mut guard = list.borrow_mut();
        guard.retain(|(existing, _)| existing.is_instance_valid());
        for (material, _) in guard.iter_mut() {
            material.set_shader_parameter(param, &variant);
        }
    });
}

pub(super) fn set_active_fog(atmosphere: QuantizedAtmosphere) {
    if !godot::init::is_main_thread() {
        return;
    }
    let next = FogState::from_atmosphere(atmosphere);
    let unchanged = ACTIVE_FOG.with(|cell| {
        if cell.get().is_some_and(|prev| prev.key == next.key) {
            return true;
        }
        cell.set(Some(next));
        false
    });
    if unchanged {
        return;
    }
    BOUND_DEPTH_MATERIALS.with(|list| {
        let mut guard = list.borrow_mut();
        guard.retain(|(existing, _)| existing.is_instance_valid());
        for (material, has_fog) in guard.iter_mut() {
            if *has_fog {
                next.apply(material);
            }
        }
    });
}

fn cached_shader(
    slot: &'static std::thread::LocalKey<RefCell<Option<Gd<Shader>>>>,
    source: &'static str,
) -> Gd<Shader> {
    slot.with(|cell| {
        let mut guard = cell.borrow_mut();
        if let Some(shader) = guard.as_ref()
            && shader.is_instance_valid()
        {
            return shader.clone();
        }
        let mut shader = Shader::new_gd();
        shader.set_code(source);
        *guard = Some(shader.clone());
        shader
    })
}

pub(crate) fn register_external_depth_material(material: &mut Gd<ShaderMaterial>) {
    if !is_software_renderer() {
        material.set_shader_parameter("use_terrain_depth", &Variant::from(false));
        return;
    }
    material.set_shader_parameter("use_terrain_depth", &Variant::from(true));
    register_material(material, false);
}

pub(crate) fn make_software_color_material(
    color: Color,
    alpha_blend: bool,
    use_vertex_color: bool,
    depth_bias: f32,
) -> Option<Gd<ShaderMaterial>> {
    if !is_software_renderer() {
        return None;
    }
    let shader = if alpha_blend {
        cached_shader(&ALPHA_SHADER, include_str!("occlude_alpha.gdshader"))
    } else {
        cached_shader(&COLOR_SHADER, include_str!("occlude_color.gdshader"))
    };
    let mut material = ShaderMaterial::new_gd();
    material.set_shader(&shader);
    material.set_shader_parameter("albedo_color", &Variant::from(color));
    material.set_shader_parameter("use_vertex_color", &Variant::from(use_vertex_color));
    material.set_shader_parameter("depth_bias", &Variant::from(depth_bias));
    register_material(&mut material, true);
    Some(material)
}

pub(crate) fn make_software_textured_material(
    texture: &Gd<Texture2D>,
    uv_scale: Vector2,
    uv_offset: Vector2,
) -> Option<Gd<ShaderMaterial>> {
    if !is_software_renderer() {
        return None;
    }
    let shader = cached_shader(&TEXTURED_SHADER, include_str!("occlude_textured.gdshader"));
    let mut material = ShaderMaterial::new_gd();
    material.set_shader(&shader);
    material.set_shader_parameter("albedo_tex", &texture.to_variant());
    material.set_shader_parameter("uv_scale", &Variant::from(uv_scale));
    material.set_shader_parameter("uv_offset", &Variant::from(uv_offset));
    register_material(&mut material, true);
    Some(material)
}

pub(crate) fn clear_cached_resources() {
    if !godot::init::is_main_thread() {
        return;
    }
    ACTIVE_DEPTH_TEX.with(|slot| {
        *slot.borrow_mut() = None;
    });
    ACTIVE_WATER_TEX.with(|slot| {
        *slot.borrow_mut() = None;
    });
    ACTIVE_FOG.with(|cell| cell.set(None));
    BOUND_DEPTH_MATERIALS.with(|list| {
        for (mut material, _) in list.borrow_mut().drain(..) {
            if material.is_instance_valid() {
                material.set_shader_parameter("terrain_depth", &Variant::nil());
                material.set_shader_parameter("terrain_water", &Variant::nil());
            }
        }
    });
    COLOR_SHADER.with(|cell| {
        *cell.borrow_mut() = None;
    });
    ALPHA_SHADER.with(|cell| {
        *cell.borrow_mut() = None;
    });
    TEXTURED_SHADER.with(|cell| {
        *cell.borrow_mut() = None;
    });
    IS_SOFTWARE.with(|cell| cell.set(None));
}

pub(super) struct Backdrop {
    layer: Gd<CanvasLayer>,
    rect: Gd<TextureRect>,
    color_texture: Gd<ImageTexture>,
    depth_texture: Gd<ImageTexture>,
    water_texture: Gd<ImageTexture>,
    has_depth: bool,
    has_water: bool,
}

impl Backdrop {
    pub(super) fn new(parent: &Gd<Node>) -> Result<Self, &'static str> {
        let depth_image =
            empty_rgba8_image().ok_or("could not allocate the software depth image")?;
        let depth_texture = ImageTexture::create_from_image(&depth_image)
            .ok_or("could not allocate the software depth texture")?;
        let water_image =
            empty_rgba8_image().ok_or("could not allocate the software water image")?;
        let water_texture = ImageTexture::create_from_image(&water_image)
            .ok_or("could not allocate the software water texture")?;
        let color_texture = ImageTexture::new_gd();

        let mut rect = TextureRect::new_alloc();
        rect.set_name("SoftwareTerrainRect");
        rect.set_anchors_and_offsets_preset(LayoutPreset::FULL_RECT);
        rect.set_stretch_mode(StretchMode::SCALE);
        rect.set_texture_filter(TextureFilter::NEAREST);
        rect.set_mouse_filter(MouseFilter::IGNORE);
        rect.set_texture(&color_texture);
        rect.set_visible(false);

        let mut layer = CanvasLayer::new_alloc();
        layer.set_name("SoftwareTerrainBackdrop");
        layer.set_layer(SOFTWARE_BACKDROP_CANVAS_LAYER);
        layer.add_child(&rect);
        parent.clone().add_child(&layer);

        ACTIVE_DEPTH_TEX.with(|slot| {
            *slot.borrow_mut() = Some(depth_texture.clone());
        });
        ACTIVE_WATER_TEX.with(|slot| {
            *slot.borrow_mut() = Some(water_texture.clone());
        });
        bind_active_texture_all("terrain_depth", Some(&depth_texture));
        bind_active_texture_all("terrain_water", Some(&water_texture));
        Ok(Self {
            layer,
            rect,
            color_texture,
            depth_texture,
            water_texture,
            has_depth: false,
            has_water: false,
        })
    }

    pub(super) fn update(
        &mut self,
        width: usize,
        height: usize,
        color_bytes: &PackedByteArray,
        depth_bytes: &PackedByteArray,
        water_bytes: Option<&PackedByteArray>,
    ) -> bool {
        let (w, h) = (width as i32, height as i32);
        let (Some(color_image), Some(depth_image)) = (
            Image::create_from_data(w, h, false, Format::RGBA8, color_bytes),
            Image::create_from_data(w, h, false, Format::RGBA8, depth_bytes),
        ) else {
            return false;
        };
        let water_image = match water_bytes {
            Some(bytes) => match Image::create_from_data(w, h, false, Format::RGBA8, bytes) {
                Some(img) => Some(img),
                None => return false,
            },
            None => None,
        };
        if self.color_texture.get_width() == w && self.color_texture.get_height() == h {
            self.color_texture.update(&color_image);
        } else {
            self.color_texture.set_image(&color_image);
            self.rect.set_texture(&self.color_texture);
        }
        if self.depth_texture.get_width() == w && self.depth_texture.get_height() == h {
            self.depth_texture.update(&depth_image);
        } else {
            self.depth_texture.set_image(&depth_image);
            bind_active_texture_all("terrain_depth", Some(&self.depth_texture));
        }
        if let Some(water_image) = water_image {
            if self.water_texture.get_width() == w && self.water_texture.get_height() == h {
                self.water_texture.update(&water_image);
            } else {
                self.water_texture.set_image(&water_image);
                bind_active_texture_all("terrain_water", Some(&self.water_texture));
            }
            self.has_water = true;
        }
        self.has_depth = true;
        true
    }

    pub(super) fn set_visible(&mut self, visible: bool) {
        self.rect.set_visible(visible);
        if !visible {
            if self.has_depth {
                if let Some(img) = empty_rgba8_image() {
                    self.depth_texture.set_image(&img);
                    bind_active_texture_all("terrain_depth", Some(&self.depth_texture));
                }
                self.has_depth = false;
            }
            if self.has_water {
                if let Some(img) = empty_rgba8_image() {
                    self.water_texture.set_image(&img);
                    bind_active_texture_all("terrain_water", Some(&self.water_texture));
                }
                self.has_water = false;
            }
        }
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        if !godot::init::is_main_thread() {
            godot_error!("[mornlea-terrain] refusing off-main-thread backdrop teardown");
            return;
        }
        ACTIVE_DEPTH_TEX.with(|slot| {
            *slot.borrow_mut() = None;
        });
        ACTIVE_WATER_TEX.with(|slot| {
            *slot.borrow_mut() = None;
        });
        ACTIVE_FOG.with(|cell| cell.set(None));
        let default_fog = FogState::default();
        BOUND_DEPTH_MATERIALS.with(|list| {
            let mut guard = list.borrow_mut();
            guard.retain(|(existing, _)| existing.is_instance_valid());
            for (material, has_fog) in guard.iter_mut() {
                material.set_shader_parameter("terrain_depth", &Variant::nil());
                material.set_shader_parameter("terrain_water", &Variant::nil());
                if *has_fog {
                    default_fog.apply(material);
                }
            }
        });
        if self.layer.is_instance_valid() {
            if self.layer.is_inside_tree() {
                self.layer.queue_free();
            } else {
                self.layer.clone().free();
            }
        }
    }
}
