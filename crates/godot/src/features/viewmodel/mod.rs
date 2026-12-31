mod equipment;
mod survival;
#[cfg(test)]
mod tests;
pub(crate) mod visuals;

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

use domain::items::{ITEM_NONE, ITEM_SHIELD};
use godot::classes::base_material_3d::{CullMode, TextureFilter, TextureParam, Transparency};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{
    BoxMesh, Camera3D, MeshInstance3D, Node3D, QuadMesh, StandardMaterial3D, Texture2D,
};
use godot::prelude::*;

use visuals::{HeldItemShape, item_visual, load_atlas_bytes, load_layer_texture};

pub(crate) const VIEWMODEL_BASE_POS: [f32; 3] = [0.56, -0.52, -0.72];
pub(crate) const EQUIP_RAISE_SPEED: f32 = 8.0;
pub(crate) const SWING_DURATION_SECONDS: f32 = 0.30;
pub(crate) const EAT_CYCLE_SECONDS: f32 = 1.60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ViewmodelPose {
    pub visible: bool,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
}

#[derive(Clone, Debug)]
pub(crate) struct ViewmodelState {
    selected_slot: Option<u8>,
    held_item: u16,
    equip_height: f32,
    swing_progress: f32,
    swinging: bool,
    eat_elapsed: f32,
    eating: bool,
}

impl Default for ViewmodelState {
    fn default() -> Self {
        Self {
            selected_slot: None,
            held_item: ITEM_NONE,
            equip_height: 1.0,
            swing_progress: 0.0,
            swinging: false,
            eat_elapsed: 0.0,
            eating: false,
        }
    }
}

impl ViewmodelState {
    #[cfg(test)]
    pub(crate) fn equip_height(&self) -> f32 {
        self.equip_height
    }

    #[cfg(test)]
    pub(crate) fn swing_progress(&self) -> f32 {
        if self.swinging {
            self.swing_progress
        } else {
            0.0
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn observe_held(&mut self, slot: u8, item: u16) {
        let changed = self.selected_slot != Some(slot) || self.held_item != item;
        self.selected_slot = Some(slot);
        self.held_item = item;
        if changed {
            self.equip_height = if item == ITEM_NONE { 1.0 } else { 0.0 };
            if item == ITEM_NONE {
                self.swinging = false;
                self.swing_progress = 0.0;
                self.eating = false;
                self.eat_elapsed = 0.0;
            }
        }
    }

    pub(crate) fn trigger_swing(&mut self) {
        if self.held_item == ITEM_NONE {
            return;
        }
        if !self.swinging || self.swing_progress >= 0.5 {
            self.swinging = true;
            self.swing_progress = 0.0;
        }
    }

    pub(crate) fn step(&mut self, delta_seconds: f32, primary_or_mining: bool, eating: bool) {
        let dt = if delta_seconds.is_finite() && delta_seconds > 0.0 {
            delta_seconds.min(0.1)
        } else {
            0.0
        };
        if self.held_item == ITEM_NONE {
            self.swinging = false;
            self.swing_progress = 0.0;
            self.eating = false;
            self.eat_elapsed = 0.0;
            return;
        }

        self.equip_height = (self.equip_height + EQUIP_RAISE_SPEED * dt).clamp(0.0, 1.0);

        if eating {
            self.eating = true;
            self.eat_elapsed = (self.eat_elapsed + dt) % EAT_CYCLE_SECONDS;
            self.swinging = false;
            self.swing_progress = 0.0;
            return;
        }
        self.eating = false;
        self.eat_elapsed = 0.0;

        if primary_or_mining && (!self.swinging || self.swing_progress >= 0.5) {
            self.swinging = true;
            self.swing_progress = 0.0;
        }
        if self.swinging {
            self.swing_progress += dt / SWING_DURATION_SECONDS;
            if self.swing_progress >= 1.0 {
                if primary_or_mining {
                    self.swing_progress -= 1.0;
                } else {
                    self.swinging = false;
                    self.swing_progress = 0.0;
                }
            }
        }
    }

    pub(crate) fn pose(
        &self,
        admitted: bool,
        first_person: bool,
        ui_blocked: bool,
    ) -> ViewmodelPose {
        let visual = item_visual(self.held_item);
        let visible = admitted && first_person && !ui_blocked && visual.is_some();
        let shape = visual.map_or(HeldItemShape::Block, |v| v.shape);
        let inverse_height = 1.0 - self.equip_height;
        let mut pos = [
            VIEWMODEL_BASE_POS[0],
            VIEWMODEL_BASE_POS[1] - inverse_height * 0.6,
            VIEWMODEL_BASE_POS[2],
        ];
        let mut rot = match shape {
            HeldItemShape::Block => [0.0, 45.0_f32.to_radians(), 0.0],
            HeldItemShape::Tool => [
                (-12.0_f32).to_radians(),
                (-15.0_f32).to_radians(),
                (12.0_f32).to_radians(),
            ],
            HeldItemShape::FlatItem => [0.0, (-12.0_f32).to_radians(), 0.0],
        };

        if self.eating && self.held_item == ITEM_SHIELD {
            // Steady defensive guard pose raised across the lower front view.
            pos = [
                VIEWMODEL_BASE_POS[0] - 0.34,
                VIEWMODEL_BASE_POS[1] + 0.12,
                VIEWMODEL_BASE_POS[2] + 0.16,
            ];
            rot = [
                (-6.0_f32).to_radians(),
                (18.0_f32).to_radians(),
                (-10.0_f32).to_radians(),
            ];
        } else if self.eating {
            let progress = (self.eat_elapsed / EAT_CYCLE_SECONDS).clamp(0.0, 1.0);
            let remaining_frac = 1.0 - progress;
            let jiggle = 1.0 - remaining_frac.powf(27.0);
            let bob = ((self.eat_elapsed * 20.0 / 4.0 * PI).cos() * 0.08).abs();
            pos[0] -= 0.28 * jiggle;
            pos[1] += 0.14 * jiggle + bob;
            pos[2] += 0.10 * jiggle;
            rot[0] += (jiggle * 15.0).to_radians();
            rot[1] += (jiggle * 35.0).to_radians();
            rot[2] += (jiggle * 20.0).to_radians();
        } else if self.swinging {
            let a = self.swing_progress.clamp(0.0, 1.0);
            let root = a.sqrt();
            pos[0] += -0.4 * (root * PI).sin();
            pos[1] += 0.2 * (root * TAU).sin();
            pos[2] += -0.2 * (a * PI).sin();
            rot[0] += ((root * PI).sin() * -80.0).to_radians();
            rot[1] += (-(a * a * PI).sin() * 20.0).to_radians();
            rot[2] += ((root * PI).sin() * -20.0).to_radians();
        }

        ViewmodelPose {
            visible,
            position: pos,
            rotation: rot,
        }
    }
}

#[derive(Default)]
pub(crate) struct ViewmodelNode {
    root: Option<Gd<Node3D>>,
    mesh_instance: Option<Gd<MeshInstance3D>>,
    material: Option<Gd<StandardMaterial3D>>,
    block_mesh: Option<Gd<BoxMesh>>,
    tool_mesh: Option<Gd<QuadMesh>>,
    flat_mesh: Option<Gd<QuadMesh>>,
    atlas_bytes: Option<Vec<u8>>,
    atlas_attempted: bool,
    atlas_generation: u64,
    texture_cache: HashMap<usize, Gd<Texture2D>>,
    applied_item: u16,
    state: ViewmodelState,
}

impl ViewmodelNode {
    pub(crate) fn ensure_mounted(&mut self, camera: &mut Gd<Camera3D>) {
        if self.root.is_some() {
            return;
        }
        let mut root = Node3D::new_alloc();
        root.set_name("HeldItemViewmodel");
        root.set_visible(false);

        let mut block_mesh = BoxMesh::new_gd();
        block_mesh.set_size(Vector3::new(0.34, 0.34, 0.34));

        let mut tool_mesh = QuadMesh::new_gd();
        tool_mesh.set_size(Vector2::new(0.42, 0.42));

        let mut flat_mesh = QuadMesh::new_gd();
        flat_mesh.set_size(Vector2::new(0.34, 0.34));

        let mut material = StandardMaterial3D::new_gd();
        material.set_texture_filter(TextureFilter::NEAREST);

        let mut instance = MeshInstance3D::new_alloc();
        instance.set_name("HeldItemMesh");
        instance.set_mesh(&block_mesh);
        instance.set_material_override(&material);
        instance.set_cast_shadows_setting(ShadowCastingSetting::OFF);

        root.add_child(&instance);
        camera.add_child(&root);

        self.root = Some(root);
        self.mesh_instance = Some(instance);
        self.material = Some(material);
        self.block_mesh = Some(block_mesh);
        self.tool_mesh = Some(tool_mesh);
        self.flat_mesh = Some(flat_mesh);
    }

    pub(crate) fn observe_held(&mut self, slot: u8, item: u16) {
        self.state.observe_held(slot, item);
        self.sync_item_mesh(item);
    }

    pub(crate) fn trigger_swing(&mut self) {
        self.state.trigger_swing();
    }

    pub(crate) fn refresh_atlas(&mut self) {
        let next_gen = crate::texture_pack::generation();
        if next_gen == self.atlas_generation {
            return;
        }
        self.atlas_generation = next_gen;
        self.texture_cache.clear();
        self.atlas_bytes = None;
        self.atlas_attempted = false;
        let item = self.applied_item;
        self.applied_item = ITEM_NONE;
        if item != ITEM_NONE {
            self.sync_item_mesh(item);
        }
    }

    pub(crate) fn update(
        &mut self,
        delta_seconds: f32,
        admitted: bool,
        first_person: bool,
        ui_blocked: bool,
        primary_or_mining: bool,
        eating: bool,
    ) {
        self.refresh_atlas();
        self.state.step(delta_seconds, primary_or_mining, eating);
        let pose = self.state.pose(admitted, first_person, ui_blocked);
        let Some(root) = self.root.as_mut() else {
            return;
        };
        if !pose.visible {
            root.set_visible(false);
            return;
        }
        root.set_position(Vector3::from_array(pose.position));
        root.set_rotation(Vector3::from_array(pose.rotation));
        root.set_visible(true);
    }

    pub(crate) fn reset(&mut self) {
        self.state.reset();
        self.applied_item = ITEM_NONE;
        if let Some(root) = self.root.as_mut() {
            root.set_visible(false);
        }
    }

    pub(crate) fn teardown(&mut self) {
        self.state.reset();
        self.applied_item = ITEM_NONE;
        if let Some(mut root) = self.root.take() {
            root.queue_free();
        }
        self.mesh_instance = None;
        self.material = None;
        self.block_mesh = None;
        self.tool_mesh = None;
        self.flat_mesh = None;
        self.texture_cache.clear();
        self.atlas_bytes = None;
        self.atlas_attempted = false;
        self.atlas_generation = 0;
    }

    fn sync_item_mesh(&mut self, item: u16) {
        if self.applied_item == item {
            return;
        }
        self.applied_item = item;
        let Some(visual) = item_visual(item) else {
            return;
        };
        let texture = self.layer_texture(visual.atlas_layer);
        let (Some(instance), Some(material)) =
            (self.mesh_instance.as_mut(), self.material.as_mut())
        else {
            return;
        };
        match visual.shape {
            HeldItemShape::Block => {
                if let Some(mesh) = self.block_mesh.as_ref() {
                    instance.set_mesh(mesh);
                }
                material.set_cull_mode(CullMode::BACK);
                material.set_transparency(Transparency::DISABLED);
            }
            HeldItemShape::Tool => {
                if let Some(mesh) = self.tool_mesh.as_ref() {
                    instance.set_mesh(mesh);
                }
                material.set_cull_mode(CullMode::DISABLED);
                material.set_transparency(if texture.is_some() {
                    Transparency::ALPHA_SCISSOR
                } else {
                    Transparency::DISABLED
                });
            }
            HeldItemShape::FlatItem => {
                if let Some(mesh) = self.flat_mesh.as_ref() {
                    instance.set_mesh(mesh);
                }
                material.set_cull_mode(CullMode::DISABLED);
                material.set_transparency(if texture.is_some() {
                    Transparency::ALPHA_SCISSOR
                } else {
                    Transparency::DISABLED
                });
            }
        }
        if let Some(tex) = texture {
            material.set_texture(TextureParam::ALBEDO, &tex);
            material.set_albedo(Color::WHITE);
            material.set_alpha_scissor_threshold(0.5);
        } else {
            material.set_texture(TextureParam::ALBEDO, Gd::<Texture2D>::null_arg());
            material.set_albedo(Color::from_rgb(
                visual.color[0],
                visual.color[1],
                visual.color[2],
            ));
        }
    }

    fn layer_texture(&mut self, layer: usize) -> Option<Gd<Texture2D>> {
        if let Some(cached) = self.texture_cache.get(&layer) {
            return Some(cached.clone());
        }
        if !self.atlas_attempted {
            self.atlas_attempted = true;
            self.atlas_generation = crate::texture_pack::generation();
            self.atlas_bytes = load_atlas_bytes();
        }
        let bytes = self.atlas_bytes.as_deref()?;
        let texture = load_layer_texture(bytes, layer)?;
        self.texture_cache.insert(layer, texture.clone());
        Some(texture)
    }
}
