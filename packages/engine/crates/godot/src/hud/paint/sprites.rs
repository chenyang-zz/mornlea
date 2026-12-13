//! Optional user-supplied textures, including AtlasTexture slices. Lookup
//! names are resolved at install time, never per slot or per frame.
use super::{Painter, atlas, rect};
use godot::classes::Texture2D;
use godot::prelude::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::hud) struct Sprites {
    panels: BTreeMap<String, Gd<Texture2D>>,
    pub(super) tiles: BTreeMap<usize, Gd<Texture2D>>,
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
    pub(in crate::hud) fn parse(textures: &VarDictionary) -> Option<Self> {
        if textures.len() > atlas::HEART + 32 {
            return None;
        }
        let mut next = Self::default();
        for (k, v) in textures.iter_shared() {
            let name = super::super::model::key_text(k)?;
            let texture = v.try_to::<Gd<Texture2D>>().ok()?;
            if texture.get_width() <= 0 || texture.get_height() <= 0 {
                return None;
            }
            match name.as_str() {
                "hotbar"
                | "hotbar_selection"
                | "hotbar_offhand_left"
                | "hotbar_offhand_right"
                | "experience_bar_background"
                | "experience_bar_progress"
                | "hotbar_attack_indicator_background"
                | "hotbar_attack_indicator_progress"
                | "jump_bar_background"
                | "jump_bar_progress"
                | "jump_bar_cooldown"
                | "locator_bar_background"
                | "crosshair" => {
                    next.panels.insert(name, texture);
                }
                _ => {
                    next.tiles.insert(tile_index(&name)?, texture);
                }
            }
        }
        Some(next)
    }
    pub(super) fn get(&self, name: &str) -> Option<&Gd<Texture2D>> {
        self.panels.get(name)
    }
}

impl Painter<'_> {
    pub(super) fn sprite(&mut self, key: &str, dest: Rect2) -> bool {
        let Some(texture) = self.sprites.get(key) else {
            return false;
        };
        self.canvas.draw_texture_rect(texture, dest, false);
        true
    }

    pub(super) fn partial(&mut self, key: &str, dest: Rect2, unit: Rect2) -> bool {
        let Some(texture) = self.sprites.get(key) else {
            return false;
        };
        let pixels = texture.get_size();
        let uv = rect(
            unit.position.x * pixels.x,
            unit.position.y * pixels.y,
            unit.size.x * pixels.x,
            unit.size.y * pixels.y,
        );
        self.canvas.draw_texture_rect_region(texture, dest, uv);
        true
    }
}
