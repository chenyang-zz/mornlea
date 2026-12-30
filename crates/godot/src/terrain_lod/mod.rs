pub(crate) mod bookkeeping;
pub(crate) mod decode;

use std::collections::BTreeMap;

use ::client::PreparedGeometry;
use ::client::contracts::SessionEpoch;
use ::client::presentation::frame::PresentationFrame;
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{ArrayMesh, MeshInstance3D, Node, Node3D, Shader, ShaderMaterial};
use godot::obj::EngineEnum;
use godot::prelude::*;

use crate::abi::boundary::CoreTokenValue;
use crate::bridge::MornleaClientBridge;
use crate::features::frame_admitted;

#[cfg(test)]
pub(crate) use bookkeeping::{FarTerrainAction, PendingFarUpsert};
pub(crate) use bookkeeping::{FarTileBookkeeping, FarTileKey, FarTileVersion, extract_far_actions};
use decode::{DecodedFarMesh, FarQuad, LOD_TILE_COLUMNS, decode_lod_quads_with_atlas};

pub(crate) const GPU_FAR_UPLOAD_BUDGET_PER_FRAME: usize = 2;

const FAR_TERRAIN_SHADER: &str = include_str!("far.gdshader");

pub(crate) fn far_daylight_brightness(daylight: f32) -> f32 {
    let level = if daylight.is_finite() {
        daylight.clamp(0.08, 1.0)
    } else {
        1.0
    };
    let gate = ((level - 0.15) / 0.35).clamp(0.0, 1.0);
    let day_t = gate * gate * (3.0 - 2.0 * gate);
    let night_amb = 0.3 + 0.7 * day_t;
    let night_expo = 0.5 + 0.5 * day_t;
    (level * night_amb * night_expo).clamp(0.04, 1.0)
}

pub(crate) struct FarTerrainRenderer {
    root: Option<Gd<Node3D>>,
    material: Option<Gd<ShaderMaterial>>,
    tiles: BTreeMap<FarTileKey, Gd<MeshInstance3D>>,
    idle_nodes: Vec<Gd<MeshInstance3D>>,
    bookkeeping: FarTileBookkeeping,
    last_daylight: f32,
    software_bridge: Option<Gd<MornleaClientBridge>>,
}

impl Default for FarTerrainRenderer {
    fn default() -> Self {
        Self {
            root: None,
            material: None,
            tiles: BTreeMap::new(),
            idle_nodes: Vec::new(),
            bookkeeping: FarTileBookkeeping::default(),
            last_daylight: -1.0,
            software_bridge: None,
        }
    }
}

impl FarTerrainRenderer {
    pub(crate) fn mount(&mut self, parent: &mut Node) {
        if self.root.is_some() {
            return;
        }
        let mut root = Node3D::new_alloc();
        root.set_name("TerrainFar");
        parent.add_child(&root);
        self.root = Some(root);
        self.set_daylight(1.0);
    }

    pub(crate) fn set_software_bridge(&mut self, bridge: Option<Gd<MornleaClientBridge>>) {
        self.software_bridge = bridge;
    }

    fn ensure_gpu_material(&mut self) -> &Gd<ShaderMaterial> {
        let daylight = if self.last_daylight >= 0.0 {
            self.last_daylight
        } else {
            1.0
        };
        self.material.get_or_insert_with(|| {
            let mut shader = Shader::new_gd();
            shader.set_code(FAR_TERRAIN_SHADER);
            let mut material = ShaderMaterial::new_gd();
            material.set_shader(&shader);
            material.set_shader_parameter("daylight", &Variant::from(daylight));
            material
        })
    }

    pub(crate) fn set_daylight(&mut self, daylight: f32) {
        let clamped = if daylight.is_finite() {
            daylight.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if (self.last_daylight - clamped).abs() <= 1e-3 {
            return;
        }
        self.last_daylight = clamped;
        if let Some(material) = self.material.as_mut() {
            material.set_shader_parameter("daylight", &Variant::from(clamped));
        }
    }

    pub(crate) fn apply_frame(
        &mut self,
        frame: &PresentationFrame,
        bridge: Option<&Gd<MornleaClientBridge>>,
        session: Option<(CoreTokenValue, SessionEpoch)>,
    ) {
        if !frame_admitted(frame) {
            self.clear_tiles();
            return;
        }
        let software_mode = self
            .software_bridge
            .as_ref()
            .is_some_and(Gd::is_instance_valid);
        let defer_cutouts = bridge.is_some_and(|b| b.bind().has_pending_near_uploads_typed());
        let evicted = self
            .bookkeeping
            .apply_actions(extract_far_actions(frame), defer_cutouts);
        for key in evicted {
            self.remove_tile_node(key);
        }
        if let (Some(bridge), Some((token, epoch))) = (bridge, session)
            && epoch == frame.session_epoch()
        {
            self.flush_pending(bridge, token, epoch, software_mode, defer_cutouts);
        }
    }

    fn flush_pending(
        &mut self,
        bridge: &Gd<MornleaClientBridge>,
        token: CoreTokenValue,
        epoch: SessionEpoch,
        software_mode: bool,
        defer_cutouts: bool,
    ) {
        if self.bookkeeping.pending_len() == 0 {
            return;
        }
        if !software_mode && self.root.is_none() {
            return;
        }
        let limit = (!software_mode).then_some(GPU_FAR_UPLOAD_BUDGET_PER_FRAME);
        let pending = self.bookkeeping.take_ready_pending(defer_cutouts, limit);
        for item in pending {
            if item.resource.epoch() != epoch {
                continue;
            }
            let Ok(geometry) = bridge.bind().prepared_resource_typed(token, &item.resource) else {
                continue;
            };
            let PreparedGeometry::Far(quads) = geometry.as_ref() else {
                continue;
            };
            if let Some(sw_bridge) = self.software_bridge.as_ref()
                && sw_bridge.is_instance_valid()
            {
                let far_quads: Vec<FarQuad> = quads.iter().map(FarQuad::from).collect();
                if far_quads.is_empty() {
                    if self.bookkeeping.mark_empty(item.key) {
                        self.remove_tile_node(item.key);
                    }
                    continue;
                }
                let origin = [
                    (item.key.tile.x() * LOD_TILE_COLUMNS) as f32,
                    0.0,
                    (item.key.tile.z() * LOD_TILE_COLUMNS) as f32,
                ];
                sw_bridge
                    .bind()
                    .upsert_far_tile_software(item.key, origin, &far_quads);
                self.bookkeeping.mark_uploaded(item.key, item.version);
                continue;
            }
            let decoded = bridge.bind().with_terrain_atlas_pixels(|atlas| {
                decode_lod_quads_with_atlas(item.key.tile, quads, atlas)
            });
            if decoded.is_empty() {
                if self.bookkeeping.mark_empty(item.key) {
                    self.remove_tile_node(item.key);
                }
                continue;
            }
            self.upload_tile_mesh(item.key, item.version, &decoded);
        }
    }

    pub(crate) fn reset(&mut self) {
        self.clear_tiles();
    }

    pub(crate) fn deactivate(&mut self) {
        self.clear_tiles();
        self.software_bridge = None;
        self.material = None;
        if let Some(mut root) = self.root.take() {
            root.queue_free();
        }
        self.last_daylight = -1.0;
    }

    fn clear_tiles(&mut self) {
        if let Some(sw_bridge) = self.software_bridge.as_ref()
            && sw_bridge.is_instance_valid()
        {
            sw_bridge.bind().clear_far_tiles_software();
        }
        let _ = self.bookkeeping.clear();
        for (_, mut node) in std::mem::take(&mut self.tiles) {
            node.queue_free();
        }
        for mut node in self.idle_nodes.drain(..) {
            node.queue_free();
        }
    }

    fn remove_tile_node(&mut self, key: FarTileKey) {
        if let Some(sw_bridge) = self.software_bridge.as_ref()
            && sw_bridge.is_instance_valid()
        {
            sw_bridge.bind().remove_far_tile_software(key);
        }
        if let Some(mut node) = self.tiles.remove(&key) {
            node.set_visible(false);
            self.idle_nodes.push(node);
        }
    }

    fn upload_tile_mesh(
        &mut self,
        key: FarTileKey,
        version: FarTileVersion,
        decoded: &DecodedFarMesh,
    ) {
        if self.root.is_none() {
            return;
        }
        let mesh = build_array_mesh(decoded);
        if let Some(existing) = self.tiles.get_mut(&key) {
            existing.set_mesh(&mesh);
            existing.set_position(Vector3::from_array(decoded.origin));
            existing.set_visible(true);
            self.bookkeeping.mark_uploaded(key, version);
            return;
        }
        let material = self.ensure_gpu_material().clone();
        let name = format!("LodTile_{}_{}", key.tile.x(), key.tile.z());
        let mut instance = if let Some(mut recycled) = self.idle_nodes.pop() {
            recycled.set_name(name.as_str());
            recycled.set_mesh(&mesh);
            recycled.set_material_override(&material);
            recycled.set_position(Vector3::from_array(decoded.origin));
            recycled.set_visible(true);
            recycled
        } else {
            let mut created = MeshInstance3D::new_alloc();
            created.set_name(name.as_str());
            created.set_mesh(&mesh);
            created.set_material_override(&material);
            created.set_cast_shadows_setting(ShadowCastingSetting::OFF);
            created.set_position(Vector3::from_array(decoded.origin));
            if let Some(root) = self.root.as_mut() {
                root.add_child(&created);
            }
            created
        };
        instance.set_visible(true);
        self.tiles.insert(key, instance);
        self.bookkeeping.mark_uploaded(key, version);
    }
}

fn build_array_mesh(decoded: &DecodedFarMesh) -> Gd<ArrayMesh> {
    let mut positions = PackedVector3Array::new();
    positions.resize(decoded.positions.len());
    for (dst, &pos) in positions.as_mut_slice().iter_mut().zip(&decoded.positions) {
        *dst = Vector3::from_array(pos);
    }

    let mut normals = PackedVector3Array::new();
    normals.resize(decoded.normals.len());
    for (dst, &n) in normals.as_mut_slice().iter_mut().zip(&decoded.normals) {
        *dst = Vector3::from_array(n);
    }

    let mut colors = PackedColorArray::new();
    colors.resize(decoded.colors.len());
    for (dst, &c) in colors.as_mut_slice().iter_mut().zip(&decoded.colors) {
        *dst = Color::from_rgba(c[0], c[1], c[2], c[3]);
    }

    let indices = PackedInt32Array::from(decoded.indices.as_slice());

    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &Variant::from(positions));
    arrays.set(ArrayType::NORMAL.ord() as usize, &Variant::from(normals));
    arrays.set(ArrayType::COLOR.ord() as usize, &Variant::from(colors));
    arrays.set(ArrayType::INDEX.ord() as usize, &Variant::from(indices));

    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}

#[cfg(test)]
mod tests;
