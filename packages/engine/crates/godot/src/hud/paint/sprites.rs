//! Resolve all artwork at setup. A manual override replaces one complete layer.
//! The painter only sees textures with already resolved pixel regions.
mod local;
mod panels;
mod source;
#[cfg(test)]
mod tests;

use super::{Painter, atlas, rect};
use godot::classes::{Image, ImageTexture, Os, Texture2D, image::Format};
use godot::prelude::*;
use panels::PANELS;
use source::Source;
use std::{collections::BTreeMap, path::Path};

#[derive(Clone)]
pub(super) struct Tile {
    pub(super) texture: Gd<Texture2D>,
    pub(super) region: Rect2,
}

#[derive(Clone)]
pub(super) struct Sprites {
    panels: BTreeMap<&'static str, Gd<Texture2D>>,
    pub(super) tiles: Vec<Tile>,
    pub(super) draw_arrow: bool,
}

fn selected_source() -> Option<Source> {
    let args = Os::singleton().get_cmdline_user_args();
    let mut root = None;
    let mut version = None;
    for arg in args.as_slice() {
        let arg = arg.to_string();
        if let Some(value) = arg.strip_prefix("--minecraft-dir=") {
            if value.is_empty() || root.replace(value.to_owned()).is_some() {
                return None;
            }
        } else if let Some(value) = arg.strip_prefix("--minecraft-version=")
            && version.replace(value.to_owned()).is_some()
        {
            return None;
        }
    }
    let source = Source::open(Path::new(&root?), version.as_deref());
    if source.is_none() {
        godot_print!("[mornlea-hud] No compatible local source. Using built-in art.");
    }
    source
}

fn texture(width: u32, height: u32, pixels: &PackedByteArray) -> Option<Gd<Texture2D>> {
    let image = Image::create_from_data(width as i32, height as i32, false, Format::RGBA8, pixels)?;
    Some(ImageTexture::create_from_image(&image)?.upcast())
}

// Custom charge artwork normally includes the arrow. A separate foreground
// is opt-in when an external source replaces the original gauge.
fn arrow_for(name: &str) -> Option<bool> {
    match name {
        "hotbar_attack_indicator_foreground" => Some(true),
        "hotbar_attack_indicator_background" | "hotbar_attack_indicator_progress" => Some(false),
        _ => None,
    }
}

fn tile_index(name: &str) -> Option<usize> {
    let (category, variant) = name.split_once('/')?;
    if category == "item" {
        return variant
            .parse::<usize>()
            .ok()
            .filter(|id| (1..atlas::HEART).contains(id));
    }
    let base = match category {
        "heart" => atlas::HEART,
        "food" => atlas::FOOD,
        "armor" => atlas::ARMOR,
        "air" => atlas::AIR,
        _ => return None,
    };
    Some(
        base + match variant {
            "empty" => 0,
            "half" if category != "air" => 1,
            "bursting" if category == "air" => 1,
            "full" => 2,
            _ => return None,
        },
    )
}

impl Sprites {
    pub(super) fn load() -> Option<Self> {
        let mut pixels = atlas::pixels()?;
        let mut source = selected_source();
        let mut local_count = 0;
        if let Some(source) = &mut source {
            local_count = local::tiles(source, pixels.as_mut_slice());
        }
        let sheet = texture(16, (atlas::TILES * 16) as u32, &pixels)?;
        let tiles = (0..atlas::TILES)
            .map(|id| {
                let side =
                    if id < atlas::HEART || (atlas::DIGITS..atlas::HEART_VARIANTS).contains(&id) {
                        16.
                    } else {
                        9.
                    };
                Tile {
                    texture: sheet.clone(),
                    region: rect(0., id as f32 * 16., side, side),
                }
            })
            .collect();

        let mut panels = BTreeMap::new();
        let mut draw_arrow = true;
        for &(name, width, height) in PANELS {
            let local = source
                .as_mut()
                .and_then(|src| local::panel(src, name, width, height));
            let rgba = match local {
                Some(rgba) => {
                    local_count += 1;
                    if let Some(show) = arrow_for(name) {
                        draw_arrow = show;
                    }
                    rgba
                }
                None => panels::pixels(name, width, height),
            };
            panels.insert(
                name,
                texture(width, height, &PackedByteArray::from(rgba.as_slice()))?,
            );
        }
        if source.is_some() {
            godot_print!("[mornlea-hud] local_sprites={local_count}");
        }
        Some(Self {
            panels,
            tiles,
            draw_arrow,
        })
    }

    pub(super) fn with_overrides(&self, textures: &VarDictionary) -> Option<Self> {
        if textures.len() > atlas::HEART + 32 {
            return None;
        }
        let mut next = self.clone();
        let mut arrow = None;
        for (k, v) in textures.iter_shared() {
            let name = super::super::model::key_text(k)?;
            let texture = v.try_to::<Gd<Texture2D>>().ok()?;
            let size = texture.get_size();
            if size.x <= 0. || size.y <= 0. {
                return None;
            }
            if let Some(panel) = next.panels.get_mut(name.as_str()) {
                *panel = texture;
                arrow = arrow.max(arrow_for(&name));
            } else {
                next.tiles[tile_index(&name)?] = Tile {
                    texture,
                    region: Rect2::new(Vector2::ZERO, size),
                };
            }
        }
        next.draw_arrow = arrow.unwrap_or(self.draw_arrow);
        Some(next)
    }

    pub(super) fn get(&self, name: &str) -> &Gd<Texture2D> {
        &self.panels[name]
    }
}

impl Painter<'_> {
    pub(super) fn sprite(&mut self, key: &str, dest: Rect2) {
        self.canvas
            .draw_texture_rect(self.sprites.get(key), dest, false);
    }

    pub(super) fn partial(&mut self, key: &str, dest: Rect2, unit: Rect2) {
        let texture = self.sprites.get(key);
        let pixels = texture.get_size();
        let uv = Rect2::new(unit.position * pixels, unit.size * pixels);
        self.canvas.draw_texture_rect_region(texture, dest, uv);
    }

    pub(super) fn tile(&mut self, tile: usize, dest: Rect2, color: Color) {
        let tile = &self.sprites.tiles[tile];
        self.canvas
            .draw_texture_rect_region_ex(&tile.texture, dest, tile.region)
            .modulate(color)
            .done();
    }
}
