mod renderer;
mod server;
mod software;

use std::collections::BTreeMap;
use std::rc::Rc;

use godot::classes::mesh::ArrayType;
use godot::classes::rendering_server::{ArrayCustomFormat, ArrayFormat, PrimitiveType};
use godot::classes::{RenderingServer, ShaderMaterial};
use godot::obj::{EngineBitfield, EngineEnum};
use godot::prelude::*;

use crate::abi;
use crate::bridge::TerrainAtlas;
use crate::features::environment::sky::SkyAtmosphere;
use crate::mesh_worker::SectionId;
use crate::quad_decode::{SectionGeometry, SurfaceGeometry};
use crate::terrain_lod::FarTileKey;
use crate::terrain_lod::decode::FarQuad;

pub(crate) use software::backdrop::{
    SOFTWARE_BACKDROP_CANVAS_LAYER, clear_cached_resources as clear_software_resources,
    make_software_color_material, make_software_textured_material,
    register_external_depth_material,
};

pub(crate) const SECTION_EDGE_BLOCKS: i32 = abi::SECTION_EDGE_BLOCKS as i32;

#[cfg(test)]
pub(crate) const SECTION_SURFACE_CLASSES: usize = 3;

#[derive(Clone, Copy, Debug)]
pub(crate) struct TerrainMaterials {
    pub(crate) opaque: Rid,
    pub(crate) cutout: Rid,
    pub(crate) water: Rid,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SectionCoord {
    pub(crate) dimension: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) z: i32,
}

impl SectionCoord {
    pub(crate) fn of(id: SectionId) -> Self {
        Self {
            dimension: id.dimension,
            x: id.x,
            y: id.y,
            z: id.z,
        }
    }
}

pub(crate) trait RenderBackend {
    fn mesh_create(&self) -> Result<Rid, u32>;

    fn mesh_add_surface(
        &self,
        mesh: Rid,
        surface: &SurfaceGeometry,
        material: Rid,
    ) -> Result<(), u32>;

    fn instance_create(&self, mesh: Rid, scenario: Rid, transform: Transform3D)
    -> Result<Rid, u32>;

    fn free_rid(&self, rid: Rid);

    fn is_software(&self) -> bool {
        false
    }

    fn set_daylight(&self, _daylight: f32) {}

    fn set_atmosphere(&self, atmosphere: SkyAtmosphere) {
        self.set_daylight(atmosphere.daylight);
        self.set_sky_light_floor(atmosphere.sky_light_floor);
    }

    fn set_sky_light_floor(&self, _sky_light_floor: f32) {}

    fn upsert_far_tile(&self, _key: FarTileKey, _origin: [f32; 3], _quads: &[FarQuad]) {}

    fn remove_far_tile(&self, _key: FarTileKey) {}

    fn clear_far_tiles(&self) {}
}

pub(crate) struct TerrainMaterialResources {
    pub(crate) opaque: Gd<ShaderMaterial>,
    pub(crate) cutout: Gd<ShaderMaterial>,
    pub(crate) water: Gd<ShaderMaterial>,
}

impl TerrainMaterialResources {
    pub(crate) fn rids(&self) -> TerrainMaterials {
        TerrainMaterials {
            opaque: self.opaque.get_rid(),
            cutout: self.cutout.get_rid(),
            water: self.water.get_rid(),
        }
    }
}

struct ServerRenderBackend {
    // RenderingServer borrows the RIDs. ResourceLoader releases its reference
    // after loading, so the renderer keeps the resources alive for its meshes.
    materials: TerrainMaterialResources,
    _atlas: Rc<TerrainAtlas>,
    software: Option<software::TerrainPass>,
}

fn uses_software_terrain(target_os: &str, adapter: &str) -> bool {
    match target_os {
        "macos" => adapter == "Apple Software Renderer",
        "linux" => adapter.to_ascii_lowercase().contains("llvmpipe"),
        _ => false,
    }
}

pub(crate) fn production_render_backend(
    materials: TerrainMaterialResources,
    node: &Gd<godot::classes::Node3D>,
    _scenario: Rid,
    atlas: Rc<TerrainAtlas>,
) -> Result<Box<dyn RenderBackend>, (u32, String)> {
    let adapter = RenderingServer::singleton()
        .get_video_adapter_name()
        .to_string();
    let software = if uses_software_terrain(std::env::consts::OS, &adapter) {
        let viewport = node.get_viewport().ok_or_else(|| {
            (
                abi::STATUS_INPUT_REJECTED,
                "the terrain viewport is missing".to_owned(),
            )
        })?;
        let parent = node.clone().upcast::<Node>();
        Some(
            software::TerrainPass::new(viewport, &parent, Rc::clone(&atlas.pixels))
                .map_err(|message| (abi::STATUS_INTERNAL, message.to_owned()))?,
        )
    } else {
        None
    };
    Ok(Box::new(ServerRenderBackend {
        materials,
        _atlas: atlas,
        software,
    }))
}

fn build_surface_arrays(surface: &SurfaceGeometry) -> VarArray {
    let count = surface.vertices.len();
    let mut positions = PackedVector3Array::new();
    let mut uvs = PackedVector2Array::new();
    let mut custom0 = PackedFloat32Array::new();
    positions.resize(count);
    uvs.resize(count);
    custom0.resize(count * 4);
    write_vertex_channels(
        surface,
        positions.as_mut_slice(),
        uvs.as_mut_slice(),
        custom0.as_mut_slice().as_chunks_mut::<4>().0,
    );
    let indices = PackedInt32Array::from_iter(
        surface
            .indices
            .iter()
            .map(|index| i32::try_from(*index).unwrap_or(i32::MAX)),
    );
    let mut arrays = VarArray::new();
    arrays.resize(slot(ArrayType::MAX), &Variant::nil());
    arrays.set(slot(ArrayType::VERTEX), &Variant::from(positions));
    arrays.set(slot(ArrayType::TEX_UV), &Variant::from(uvs));
    arrays.set(slot(ArrayType::CUSTOM0), &Variant::from(custom0));
    arrays.set(slot(ArrayType::INDEX), &Variant::from(indices));
    arrays
}

fn write_vertex_channels(
    surface: &SurfaceGeometry,
    positions: &mut [Vector3],
    uvs: &mut [Vector2],
    custom0: &mut [[f32; 4]],
) {
    for (i, vertex) in surface.vertices.iter().enumerate() {
        positions[i] = Vector3::from_array(vertex.position);
        uvs[i] = Vector2::from_array(vertex.uv);
        custom0[i] = [
            vertex.shade,
            f32::from(vertex.sky),
            f32::from(vertex.block),
            f32::from(vertex.layer),
        ];
    }
}

fn custom0_format_flags() -> ArrayFormat {
    EngineBitfield::from_ord(
        (ArrayCustomFormat::RGBA_FLOAT.ord() as u64) << ArrayFormat::CUSTOM0_SHIFT.ord(),
    )
}

fn slot(array_type: ArrayType) -> usize {
    array_type.ord() as usize
}

fn section_transform(coord: &SectionCoord) -> Transform3D {
    let origin = Vector3::new(
        (coord.x as f32) * (SECTION_EDGE_BLOCKS as f32),
        (coord.y as f32) * (SECTION_EDGE_BLOCKS as f32) - (abi::WORLD_Y_BIAS_BLOCKS as f32),
        (coord.z as f32) * (SECTION_EDGE_BLOCKS as f32),
    );
    Transform3D::new(Basis::IDENTITY, origin)
}

struct SectionEntry {
    revision: u64,
    mesh: Rid,
    instance: Rid,
    surfaces: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RendererFacts {
    pub(crate) sections: usize,
    pub(crate) surfaces: usize,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SectionSummary {
    pub(crate) coord: SectionCoord,
    pub(crate) revision: u64,
    pub(crate) surfaces: usize,
}

pub(crate) struct TerrainRenderer {
    backend: Box<dyn RenderBackend>,
    scenario: Rid,
    materials: TerrainMaterials,
    sections: BTreeMap<SectionCoord, SectionEntry>,
    surfaces: usize,
}

fn validate_geometry(geometry: &SectionGeometry) -> Result<(), u32> {
    let classes = [&geometry.opaque, &geometry.cutout, &geometry.water];
    let mut any_surface = false;
    for surface in classes {
        if surface.vertices.is_empty() {
            continue;
        }
        any_surface = true;
        if surface.indices.is_empty() {
            return Err(abi::STATUS_INPUT_REJECTED);
        }
        if surface.vertices.len() > abi::MAX_SECTION_MESH_QUADS as usize * 4 {
            return Err(abi::STATUS_INPUT_REJECTED);
        }
    }
    if !any_surface {
        return Err(abi::STATUS_INPUT_REJECTED);
    }
    Ok(())
}

#[cfg(test)]
#[path = "terrain_resources/render_script_tests.rs"]
pub(crate) mod render_script;

#[cfg(test)]
mod tests;
