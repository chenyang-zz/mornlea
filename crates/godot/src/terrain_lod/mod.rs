pub(crate) mod decode;

use std::collections::BTreeMap;

use ::client::contracts::{FamilyOperation, SessionEpoch};
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use ::client::{PreparedGeometry, PreparedResourceKey, TerrainKey, TerrainVisibility, TilePos};
use domain::Dimension;
use godot::classes::base_material_3d::{CullMode, Flags, ShadingMode};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{ArrayMesh, MeshInstance3D, Node, Node3D, StandardMaterial3D};
use godot::obj::EngineEnum;
use godot::prelude::*;

use crate::abi::boundary::CoreTokenValue;
use crate::bridge::MornleaClientBridge;
use crate::features::frame_admitted;

use decode::{DecodedFarMesh, FarQuad, LOD_TILE_COLUMNS, decode_lod_quads};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct FarTileKey {
    pub(crate) dimension: Dimension,
    pub(crate) tile: TilePos,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FarTileVersion {
    pub(crate) generation: u64,
    pub(crate) content_revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PendingFarUpsert {
    pub(crate) key: FarTileKey,
    pub(crate) version: FarTileVersion,
    pub(crate) resource: PreparedResourceKey,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FarTerrainAction {
    Remove(FarTileKey),
    Upsert(PendingFarUpsert),
}

pub(crate) fn extract_far_actions(frame: &PresentationFrame) -> Vec<FarTerrainAction> {
    let mut actions = Vec::new();
    let epoch = frame.session_epoch();
    for family in frame.families() {
        let FamilyRecords::Terrain(records) = family.records() else {
            continue;
        };
        for record in records {
            let TerrainKey::LodTile(tile) = *record.key() else {
                continue;
            };
            if *record.visibility() != TerrainVisibility::Far {
                continue;
            }
            let key = FarTileKey {
                dimension: record.dimension(),
                tile,
            };
            match (record.header().operation(), record.resource()) {
                (FamilyOperation::Remove, _) => {
                    actions.push(FarTerrainAction::Remove(key));
                }
                (FamilyOperation::Upsert, Some(resource))
                    if resource.epoch() == epoch
                        && resource.dimension() == record.dimension()
                        && *resource.key() == *record.key()
                        && resource.generation() == record.generation()
                        && resource.content_revision() == record.content_revision() =>
                {
                    actions.push(FarTerrainAction::Upsert(PendingFarUpsert {
                        key,
                        version: FarTileVersion {
                            generation: record.generation(),
                            content_revision: record.content_revision(),
                        },
                        resource: *resource,
                    }));
                }
                _ => {}
            }
        }
    }
    actions
}

#[derive(Default)]
pub(crate) struct FarTileBookkeeping {
    active_dimension: Option<Dimension>,
    versions: BTreeMap<FarTileKey, FarTileVersion>,
    pending: BTreeMap<FarTileKey, PendingFarUpsert>,
}

impl FarTileBookkeeping {
    pub(crate) fn clear(&mut self) -> Vec<FarTileKey> {
        self.active_dimension = None;
        self.pending.clear();
        std::mem::take(&mut self.versions).into_keys().collect()
    }

    #[cfg(test)]
    pub(crate) fn active_len(&self) -> usize {
        self.versions.len()
    }

    pub(crate) fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub(crate) fn apply_action(&mut self, action: FarTerrainAction) -> Vec<FarTileKey> {
        let mut evicted = Vec::new();
        match action {
            FarTerrainAction::Remove(key) => {
                self.pending.remove(&key);
                if self.versions.remove(&key).is_some() {
                    evicted.push(key);
                }
            }
            FarTerrainAction::Upsert(upsert) => {
                if self
                    .active_dimension
                    .is_some_and(|dim| dim != upsert.key.dimension)
                {
                    evicted.extend(self.clear());
                }
                self.active_dimension = Some(upsert.key.dimension);
                if self.versions.get(&upsert.key) == Some(&upsert.version) {
                    self.pending.remove(&upsert.key);
                } else {
                    self.pending.insert(upsert.key, upsert);
                }
            }
        }
        evicted
    }

    pub(crate) fn drain_pending(&mut self) -> Vec<PendingFarUpsert> {
        std::mem::take(&mut self.pending).into_values().collect()
    }

    pub(crate) fn mark_uploaded(&mut self, key: FarTileKey, version: FarTileVersion) {
        self.versions.insert(key, version);
    }

    pub(crate) fn mark_empty(&mut self, key: FarTileKey) -> bool {
        self.versions.remove(&key).is_some()
    }
}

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
    material: Option<Gd<StandardMaterial3D>>,
    tiles: BTreeMap<FarTileKey, Gd<MeshInstance3D>>,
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
        let mut material = StandardMaterial3D::new_gd();
        material.set_shading_mode(ShadingMode::UNSHADED);
        material.set_flag(Flags::ALBEDO_FROM_VERTEX_COLOR, true);
        material.set_flag(Flags::SRGB_VERTEX_COLOR, true);
        material.set_cull_mode(CullMode::BACK);

        let mut root = Node3D::new_alloc();
        root.set_name("TerrainFar");
        parent.add_child(&root);

        self.material = Some(material);
        self.root = Some(root);
        self.set_daylight(1.0);
    }

    pub(crate) fn set_software_bridge(&mut self, bridge: Option<Gd<MornleaClientBridge>>) {
        self.software_bridge = bridge;
    }

    pub(crate) fn set_daylight(&mut self, daylight: f32) {
        let brightness = far_daylight_brightness(daylight);
        if (self.last_daylight - brightness).abs() <= 1e-3 {
            return;
        }
        self.last_daylight = brightness;
        if let Some(material) = self.material.as_mut() {
            material.set_albedo(Color::from_rgb(brightness, brightness, brightness));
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
        for action in extract_far_actions(frame) {
            for evicted in self.bookkeeping.apply_action(action) {
                self.remove_tile_node(evicted);
            }
        }
        if let (Some(bridge), Some((token, epoch))) = (bridge, session)
            && epoch == frame.session_epoch()
        {
            self.flush_pending(bridge, token, epoch);
        }
    }

    fn flush_pending(
        &mut self,
        bridge: &Gd<MornleaClientBridge>,
        token: CoreTokenValue,
        epoch: SessionEpoch,
    ) {
        if self.bookkeeping.pending_len() == 0 || self.root.is_none() {
            return;
        }
        let pending = self.bookkeeping.drain_pending();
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
            let decoded = decode_lod_quads(item.key.tile, quads);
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
        for key in self.bookkeeping.clear() {
            self.remove_tile_node(key);
        }
        for (_, mut node) in std::mem::take(&mut self.tiles) {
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
            node.queue_free();
        }
    }

    fn upload_tile_mesh(
        &mut self,
        key: FarTileKey,
        version: FarTileVersion,
        decoded: &DecodedFarMesh,
    ) {
        let (Some(root), Some(material)) = (self.root.as_mut(), self.material.as_ref()) else {
            return;
        };
        let mesh = build_array_mesh(decoded);
        if let Some(existing) = self.tiles.get_mut(&key) {
            existing.set_mesh(&mesh);
            existing.set_position(Vector3::from_array(decoded.origin));
            self.bookkeeping.mark_uploaded(key, version);
            return;
        }
        let mut instance = MeshInstance3D::new_alloc();
        let name = format!("LodTile_{}_{}", key.tile.x(), key.tile.z());
        instance.set_name(name.as_str());
        instance.set_mesh(&mesh);
        instance.set_material_override(material);
        instance.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        instance.set_position(Vector3::from_array(decoded.origin));
        root.add_child(&instance);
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
