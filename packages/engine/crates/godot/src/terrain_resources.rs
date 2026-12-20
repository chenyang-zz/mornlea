// This module's `#![allow(dead_code)]` era ended when the bridge terrain
// surface became its production consumer: every item below is either
// production code (the table, the backend, the constructors the bridge
// assembles through) or test-only through an explicit `#[cfg(test)]`.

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
use crate::mesh_worker::SectionId;
use crate::quad_decode::{SectionGeometry, SurfaceGeometry};

/// Blocks along one section edge. The mesher's frozen worst case is six
/// quads per block, so `abi::MAX_SECTION_MESH_QUADS` equals six times this
/// constant cubed; the pinning tests assert that relationship.
pub(crate) const SECTION_EDGE_BLOCKS: i32 = abi::SECTION_EDGE_BLOCKS as i32;

/// Surface classes one section can carry: opaque, cutout, and water, in
/// submission order. Surface submission order is stable (opaque, cutout,
/// water) because the surface index inside the Godot mesh — and the
/// failure-injection points of the tests — depend on it. The production
/// paths decide order through `surface_plan`; the named count is the
/// accounting bound the tests pin against.
#[cfg(test)]
pub(crate) const SECTION_SURFACE_CLASSES: usize = 3;

/// The three per-surface-class material RIDs the terrain shaders of the
/// pilot world feature define. Borrowed inputs: the renderer assigns them
/// to mesh surfaces but never creates or frees them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TerrainMaterials {
    pub(crate) opaque: Rid,
    pub(crate) cutout: Rid,
    pub(crate) water: Rid,
}

/// The revision-free identity of one world section: dimension, signed X/Z
/// coordinates, and a zero-based storage Y index, the world-family vocabulary of
/// `core.SectionKey`. The table keys its map on this coordinate; the
/// presentation revision that rides along in [`SectionId`] is tracked per
/// entry instead.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SectionCoord {
    pub(crate) dimension: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) z: i32,
}

impl SectionCoord {
    /// The map key of one operation record's identity.
    pub(crate) fn of(id: SectionId) -> Self {
        Self {
            dimension: id.dimension,
            x: id.x,
            y: id.y,
            z: id.z,
        }
    }
}

/// The render backend operations the RID table needs, in the crate's
/// core-call seam style: production calls the real `RenderingServer`
/// singleton (main-thread only), tests run a scripted table that
/// allocates fake RIDs and injects failures. Every method either fails
/// without leaving a resource the caller must free, or hands the caller
/// the allocated RID — the table's rollback frees exactly the RIDs it
/// received.
pub(crate) trait RenderBackend {
    /// Allocate one empty mesh RID.
    fn mesh_create(&self) -> Result<Rid, u32>;

    /// Append one surface built from the per-surface arrays, with the
    /// per-surface material RID assigned to the new surface index.
    /// Failing must not grow the mesh.
    fn mesh_add_surface(
        &self,
        mesh: Rid,
        surface: &SurfaceGeometry,
        material: Rid,
    ) -> Result<(), u32>;

    /// Create one instance, point it at `mesh`, register it into
    /// `scenario`, and place it at `transform`. The instance RID is the
    /// only step that makes a mesh visible, so callers submit every
    /// surface before calling this.
    fn instance_create(&self, mesh: Rid, scenario: Rid, transform: Transform3D)
    -> Result<Rid, u32>;

    /// Free one table-owned RID. Materials and the scenario are never
    /// passed here.
    fn free_rid(&self, rid: Rid);
}

/// The production backend over the real `RenderingServer` singleton.
///
/// Main-thread discipline: Godot servers are main-thread-only, so every
/// method answers off-thread calls with `abi::STATUS_INTERNAL` without
/// touching the engine — mirroring the bridge's `on_main_thread` guard.
/// Failure detection is postcondition-based because the low-level calls
/// report misuse through Godot's error log instead of return values: a
/// returned mesh or instance RID must be valid, and a surface submission
/// must grow the mesh's surface count.
pub(crate) struct TerrainMaterialResources {
    pub(crate) opaque: Gd<ShaderMaterial>,
    pub(crate) cutout: Gd<ShaderMaterial>,
    pub(crate) water: Gd<ShaderMaterial>,
}

struct ServerRenderBackend {
    // RenderingServer borrows the RIDs. ResourceLoader releases its reference
    // after loading, so the renderer keeps the resources alive for its meshes.
    materials: TerrainMaterialResources,
    _atlas: Rc<TerrainAtlas>,
    software: Option<software::TerrainPass>,
}

/// The production backend constructor, in the `production_core_calls`
/// style. Never call it from cargo tests: without a live Godot engine the
/// first singleton access is not a decodable failure.
pub(crate) fn production_render_backend(
    materials: TerrainMaterialResources,
    node: &Gd<godot::classes::Node3D>,
    scenario: Rid,
    atlas: Rc<TerrainAtlas>,
) -> Result<Box<dyn RenderBackend>, (u32, String)> {
    let software = if cfg!(target_os = "macos")
        && RenderingServer::singleton().get_video_adapter_name() == "Apple Software Renderer"
    {
        let viewport = node.get_viewport().ok_or_else(|| {
            (
                abi::STATUS_INPUT_REJECTED,
                "the terrain viewport is missing".to_owned(),
            )
        })?;
        Some(
            software::TerrainPass::new(viewport, scenario, &materials.opaque, &atlas.pixels)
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

/// All three unshaded materials consume the light and layer values from
/// CUSTOM0. Omit normals to avoid Godot encoding unused face directions.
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

/// Write each expanded vertex directly into Godot-owned slices in one pass.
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

/// The custom-channel encoding cannot be derived from the packed arrays,
/// so the RGBA float contract is passed explicitly through the surface
/// call's flag parameter: the `ArrayCustomFormat` value shifted into the
/// `CUSTOM0` slot.
fn custom0_format_flags() -> ArrayFormat {
    // Bitfield ordinals are already `u64`; the enum ordinal is not.
    EngineBitfield::from_ord(
        (ArrayCustomFormat::RGBA_FLOAT.ord() as u64) << ArrayFormat::CUSTOM0_SHIFT.ord(),
    )
}

fn slot(array_type: ArrayType) -> usize {
    array_type.ord() as usize
}

/// The instance transform of one section: identity basis with the section
/// world origin. Y is a storage index measured from the world's minimum
/// height. Section coordinates are exact integers and the edge is
/// sixteen blocks, so float math stays exact for every representable
/// section coordinate.
fn section_transform(coord: &SectionCoord) -> Transform3D {
    let origin = Vector3::new(
        (coord.x as f32) * (SECTION_EDGE_BLOCKS as f32),
        (coord.y as f32) * (SECTION_EDGE_BLOCKS as f32) - (abi::WORLD_Y_BIAS_BLOCKS as f32),
        (coord.z as f32) * (SECTION_EDGE_BLOCKS as f32),
    );
    Transform3D::new(Basis::IDENTITY, origin)
}

/// The live resources of one held section. `surfaces` counts the
/// non-empty surface classes submitted into the mesh; it never exceeds
/// [`SECTION_SURFACE_CLASSES`].
struct SectionEntry {
    revision: u64,
    mesh: Rid,
    instance: Rid,
    surfaces: usize,
}

/// The decodable accounting snapshot of the table, in the worker-facts
/// style: how many whole sections are live and how many mesh surfaces
/// they hold. The pilot report's RID and mesh counts derive from these
/// (two table-owned RIDs per section, surfaces live inside the mesh).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RendererFacts {
    pub(crate) sections: usize,
    pub(crate) surfaces: usize,
}

/// The structural identity of one live section for the bridge's summary
/// surface: the coordinate, the recorded presentation revision, and how
/// many non-empty surface classes the section's mesh carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SectionSummary {
    pub(crate) coord: SectionCoord,
    pub(crate) revision: u64,
    pub(crate) surfaces: usize,
}

/// The whole-section `RenderingServer` RID table; see the module
/// documentation for the threading, atomicity, revision, and ownership
/// contracts.
pub(crate) struct TerrainRenderer {
    backend: Box<dyn RenderBackend>,
    scenario: Rid,
    materials: TerrainMaterials,
    /// Keyed by section coordinate; the `BTreeMap` order makes reset and
    /// per-dimension enumeration deterministic.
    sections: BTreeMap<SectionCoord, SectionEntry>,
    /// Total live surfaces across all sections (at most
    /// [`SECTION_SURFACE_CLASSES`] per section).
    surfaces: usize,
}

/// The geometry domain the table accepts, checked before any backend
/// call: at least one non-empty surface class (removing a section is a
/// drop), every non-empty surface indexed, and the frozen per-section
/// vertex bound respected. Decode owns the deep per-quad validation;
/// these are the paranoid bounds that keep submission inputs decodable.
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
/// Test-shared scripted render backend, in the bridge's `ScriptedCore`
/// style. Shared by the RID-table tests below and the per-frame budget
/// stage tests: both need the same correctness oracle — a backend that
/// allocates monotonic fake RIDs, records an event and free history,
/// panics on double frees, frees of foreign RIDs, and use-after-free, and
/// injects submission failures. One implementation keeps the oracle
/// knowledge written once.
#[cfg(test)]
#[cfg(test)]
mod tests;
