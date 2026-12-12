//! CPU decode and expansion of the engine's 8-byte packed terrain quad.
//!
//! Ownership: the pilot Godot terrain path (design decision 5 of the Godot
//! client migration). The engine mesher emits one packed `u64` per quad and
//! the wgpu client expands it on the GPU (`terrain.wgsl` / `water.wgsl`);
//! Godot's standard `ArrayMesh` path needs real vertex attributes, so this
//! module performs the same expansion on the CPU inside the GDExtension.
//! The module is pure computation over an owned copy of the pulled bytes:
//! no unsafe code, no Godot objects, no workers and no RIDs, which land with
//! the later terrain tasks.
//!
//! Producer contract: the bit layout is owned by `packages/client/mesh/
//! quad.go` (`Pack`/`UnpackQuad`) and restated bit-for-bit by the engine's
//! `quad.rs` packer; the expansion semantics mirrored here are
//! `terrain.wgsl`, `water.wgsl` (corner heights, UV projection, face
//! shading) and `cull.wgsl` (face normals, plant back-face flags). The
//! pinning tests below parse those sources so a change on any side fails
//! here first.
//!
//! Fail-closed contract: decoding one packed quad rejects, with
//! [`abi::STATUS_INTERNAL`], exactly the patterns the producer contract
//! forbids and Go's own trust boundary (`UnpackQuad`) treats as panics:
//! bit 63 set (the layout's only spare bit and it must stay clear), a
//! plant-set material on an axial face, and a cross-diagonal quad (face
//! 6/7) with nonzero reserved bits 13..19. Through one section decode
//! (either entry point below), one
//! invalid quad rejects the whole section, mirroring the all-or-nothing
//! presentation batch. Violations that the 4-bit field widths make
//! structurally impossible (x/y/z beyond 15, w/h beyond 16, ao/light beyond
//! 255, material beyond u16) are not checked because no bit pattern can
//! express them. Two tolerances are deliberate: a cross-diagonal quad may
//! carry nonzero bits 55..62 (the producer writes zero there, but Go's
//! boundary ignores those bits for face 6/7, and this decode keeps an
//! identical acceptance domain), and a corner-height quad with corner 2
//! equal to zero is indistinguishable from a merged quad (the format
//! cannot express that rejection; the corner-2 structural discriminator is
//! the shared boundary rule).
//!
//! UV convention: the wgpu convention is pinned here on purpose. v = 0 is
//! the image top row, so side faces and the plant diagonals use -y as the
//! longitudinal component; top and bottom faces project (z, x). Section
//! origins are integer block coordinates and the atlas repeats once per
//! block, so computing UVs from section-local positions samples exactly
//! the same texels as the shader's world-space UVs. Godot's texture
//! coordinate convention differs; flipping is a presentation concern owned
//! by the later Godot material tasks, not this decode.
//!
//! Lighting split: the shader multiplies `face_shade * ao_factor *
//! hemi_factor * base * night_expo`, where `base` and the night gating
//! depend on the per-frame daylight uniform. This decode emits the
//! daylight-independent product plus the raw sky and block light nibbles;
//! completing the blend is the Godot material's job.

use crate::abi;

/// Bit offset of the section-local X cell coordinate (4 bits). The
/// production decode masks X literally (`& 0xF`, the zero-shift field), so
/// the named offset is fixture vocabulary for the test packer.
#[cfg(test)]
pub(crate) const SHIFT_X: u32 = 0;
/// Bit offset of the section-local Y cell coordinate (4 bits).
pub(crate) const SHIFT_Y: u32 = 4;
/// Bit offset of the section-local Z cell coordinate (4 bits).
pub(crate) const SHIFT_Z: u32 = 8;
/// Bit offset of the merged-quad width minus one (4 bits) or corner 0's
/// raw height on corner-height quads and the plant back flag's byte.
pub(crate) const SHIFT_W: u32 = 12;
/// Bit offset of the merged-quad height minus one (4 bits) or corner 1's
/// raw height on corner-height quads.
pub(crate) const SHIFT_H: u32 = 16;
/// Bit offset of the 3-bit face field.
pub(crate) const SHIFT_FACE: u32 = 20;
/// Bit offset of the 16-bit atlas material layer, spanning the low word's
/// top 9 bits and the high word's bottom 7 bits.
pub(crate) const SHIFT_MAT: u32 = 23;
/// Bit offset of the packed ambient-occlusion byte (four 2-bit levels).
pub(crate) const SHIFT_AO: u32 = 39;
/// Bit offset of the packed light byte (high nibble sky, low block).
pub(crate) const SHIFT_LIGHT: u32 = 47;
/// Bit offset of corner 2's raw height (4 bits) on corner-height quads.
pub(crate) const SHIFT_CORNER2: u32 = 55;
/// Bit offset of corner 3's raw height (4 bits) on corner-height quads.
pub(crate) const SHIFT_CORNER3: u32 = 59;
/// Bit offset of the plant cross-diagonal front/back flag, borrowed from
/// the always-one width field. Equal to [`SHIFT_W`].
pub(crate) const SHIFT_PLANT_BACK: u32 = SHIFT_W;
/// Reserved bits 13..19 of a cross-diagonal quad: the width/height byte
/// minus the plant back flag. Must be zero; both packers reject it.
pub(crate) const PLANT_RESERVED_MASK: u64 = (0xFF << SHIFT_W) ^ (1 << SHIFT_PLANT_BACK);

/// Wire bytes of one packed quad.
pub(crate) const QUAD_BYTES: usize = 8;

/// First material layer of the contiguous crop (plant) range, pinned
/// against `quad.go` and the engine's `quad.rs` by the source tests below.
pub(crate) const PLANT_MATERIAL_FIRST: u16 = 31;
/// Last material layer of the contiguous crop (plant) range.
pub(crate) const PLANT_MATERIAL_LAST: u16 = 54;
/// Discrete short-grass material layer of the plant set.
pub(crate) const PLANT_MATERIAL_SHORT_GRASS: u16 = 68;
/// Discrete sapling material layer of the plant set.
pub(crate) const PLANT_MATERIAL_SAPLING: u16 = 164;
/// Door material layer. Named by the mesh contract because it is the
/// first non-plant layer after the crop range; its texture is fully
/// opaque, so it classifies as opaque, not cutout. Test-pinned contract
/// vocabulary: no production path classifies by the door layer yet, so it
/// stays test-only until the Godot material routing consumes it.
#[cfg(test)]
pub(crate) const DOOR_MATERIAL: u16 = 55;
/// Water material layer. The one layer the producer routes into the
/// translucent water stream; the pilot's combined per-section payload is
/// re-split on exactly this value (see [`stream_of`]).
pub(crate) const WATER_MATERIAL: u16 = 28;
/// Dry-farmland material layer; farmland is a constant-corner short block.
/// Consumed by the test-only routing alarm set below.
#[cfg(test)]
pub(crate) const FARMLAND_MATERIAL_FIRST: u16 = 29;
/// Wet-farmland material layer. Consumed by the test-only routing alarm
/// set below.
#[cfg(test)]
pub(crate) const FARMLAND_MATERIAL_LAST: u16 = 30;
/// Torch material layer; wall-torch slants are corner-height quads.
pub(crate) const TORCH_MATERIAL: u16 = 59;
/// First bed-surface material layer; beds are corner-height short blocks.
/// Consumed by the test-only routing alarm set below.
#[cfg(test)]
pub(crate) const BED_MATERIAL_FIRST: u16 = 60;
/// Last bed-surface material layer. Consumed by the test-only routing
/// alarm set below.
#[cfg(test)]
pub(crate) const BED_MATERIAL_LAST: u16 = 67;
/// Leaves material layer; a cutout-class terrain material.
pub(crate) const CUTOUT_MATERIAL_LEAVES: u16 = 12;
/// Glass material layer; a cutout-class terrain material.
pub(crate) const CUTOUT_MATERIAL_GLASS: u16 = 13;

/// Membership of the plant material set (crops, short grass, sapling).
pub(crate) fn plant_material(material: u16) -> bool {
    (PLANT_MATERIAL_FIRST..=PLANT_MATERIAL_LAST).contains(&material)
        || material == PLANT_MATERIAL_SHORT_GRASS
        || material == PLANT_MATERIAL_SAPLING
}

/// Membership of the corner-height material routing set: the short-block
/// and torch-slab layers the shader routes by material. Routing is
/// completed by the corner-2 structural discriminator, so a short block
/// outside these sets still expands correctly (the bed side boards rely on
/// exactly that catch). Test-pinned routing alarm: the production decode
/// discriminates structurally (corner 2), so this set exists to detect
/// cross-language layer drift and no production path calls it yet.
#[cfg(test)]
pub(crate) fn corner_height_material(material: u16) -> bool {
    (FARMLAND_MATERIAL_FIRST..=FARMLAND_MATERIAL_LAST).contains(&material)
        || material == TORCH_MATERIAL
        || (BED_MATERIAL_FIRST..=BED_MATERIAL_LAST).contains(&material)
}

/// Membership of the cutout set for terrain-stream quads: binary-alpha
/// layers drawn through the terrain pass's discard. Pinned against the Go
/// asset registry's `isCutoutLayer` (the layers it lists that can appear
/// as quad materials): leaves, glass, the plant set, and torch. Crack,
/// beef, and item-icon layers are also cutout in Go but never appear as
/// quad materials, so they are not repeated here.
pub(crate) fn cutout_material(material: u16) -> bool {
    material == CUTOUT_MATERIAL_LEAVES
        || material == CUTOUT_MATERIAL_GLASS
        || material == TORCH_MATERIAL
        || plant_material(material)
}

/// One of the six axis faces or the two plant cross diagonals, mirroring
/// `mesh.Face` and the engine's `quad.rs` `Face`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Face {
    NegX = 0,
    PosX,
    NegY,
    PosY,
    NegZ,
    PosZ,
    /// Cross diagonal from in-cell `(x, z)` to `(x+1, z+1)`.
    PlantDiagA,
    /// Cross diagonal from in-cell `(x+1, z)` to `(x, z+1)`.
    PlantDiagB,
}

impl Face {
    /// Whether this face is one of the two cross diagonals; they carry no
    /// axis semantics.
    pub(crate) fn plant(self) -> bool {
        matches!(self, Face::PlantDiagA | Face::PlantDiagB)
    }

    /// Normal axis of an axial face: 0 = X, 1 = Y, 2 = Z. Only meaningful
    /// for faces 0..=5; `decode_quad` guarantees cross diagonals never
    /// reach axial-only consumers.
    pub(crate) fn axis(self) -> usize {
        (self as usize) >> 1
    }

    /// Whether an axial face's normal points at the positive axis end.
    pub(crate) fn positive(self) -> bool {
        (self as usize & 1) == 1
    }
}

/// The geometry routing of one decoded quad, decided by the same three-way
/// discriminator as `UnpackQuad` and the shader's vertex construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Shape {
    /// Plain greedily merged axis-face quad; width and height in 1..=16.
    Merged { w: u8, h: u8 },
    /// Corner-height quad (fluids, short blocks, torch slants): always
    /// 1x1, carrying four 4-bit raw corner heights. Real height is
    /// `(raw + 1) / 16`; zero means the vertex sits on the block base.
    CornerHeights { corners: [u8; 4] },
    /// In-cell cross diagonal (plants, standing torch): always 1x1; the
    /// back flag flips the normal used for back-face culling while the
    /// geometry stays identical.
    PlantDiagonal { back: bool },
}

/// The typed, validated view of one packed quad. Decode guarantees the
/// face/shape pairing: cross diagonals only appear as
/// [`Shape::PlantDiagonal`] and axial faces only as [`Shape::Merged`] or
/// [`Shape::CornerHeights`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DecodedQuad {
    /// Section-local cell coordinates, each 0..=15.
    pub(crate) x: u8,
    pub(crate) y: u8,
    pub(crate) z: u8,
    pub(crate) face: Face,
    /// Atlas material layer; the full u16 domain is legal because the quad
    /// contract does not bound the layer by the atlas size.
    pub(crate) material: u16,
    /// Four 2-bit ambient-occlusion levels, one per corner in corner order.
    pub(crate) ao: u8,
    /// Packed light: high nibble sky, low nibble block.
    pub(crate) light: u8,
    pub(crate) shape: Shape,
}

/// Which producer stream a quad arrived on. The engine-facing client ABI
/// uploads sections as two streams (opaque+cutout and water); the pilot's
/// world family carries one combined payload per section that this module
/// re-splits by material (see [`stream_of`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum QuadStream {
    /// The opaque-plus-cutout stream of the two-stream producer contract.
    Terrain,
    /// The translucent water-surface stream.
    Water,
}

/// The Godot surface a quad belongs to, mirroring design decision 5's
/// separate opaque/cutout/water surfaces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum QuadClass {
    Opaque,
    Cutout,
    Water,
}

/// One expanded vertex in section-local coordinates. `shade` is the
/// daylight-independent lighting product `face_shade * ao_factor *
/// hemi_factor`; `sky` and `block` are the raw light nibbles the Godot
/// material blends with the per-frame daylight uniform. Normals are unit
/// length: `cull.wgsl` only consumes their sign, so normalizing the
/// diagonal normals preserves its semantics while giving Godot well-formed
/// normal attributes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ExpandedVertex {
    pub(crate) position: [f32; 3],
    pub(crate) normal: [f32; 3],
    pub(crate) uv: [f32; 2],
    pub(crate) layer: u16,
    pub(crate) ao_factor: f32,
    pub(crate) sky: u8,
    pub(crate) block: u8,
    pub(crate) shade: f32,
}

/// One decoded quad expanded to its four vertices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ExpandedQuad {
    pub(crate) vertices: [ExpandedVertex; 4],
}

/// Triangle indices of one expanded quad, matching the wgpu client's
/// shared quad index buffer (triangle list, counter-clockwise front face,
/// no face culling in the terrain and water pipelines).
pub(crate) const QUAD_INDICES: [u32; 6] = [0, 1, 2, 0, 2, 3];

/// Corner parameter table shared by the shader family: vertex index `i`
/// maps to local `(u, v)` corner `(CU[i], CV[i])`, which is also the
/// ambient-occlusion and corner-height corner order.
const CU: [f32; 4] = [0.0, 1.0, 1.0, 0.0];
const CV: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

mod geometry;
pub(crate) use geometry::{classify, decode_quad, expand, stream_of};

/// The expanded geometry of one surface class of one section.
#[derive(Default, Debug, PartialEq)]
pub(crate) struct SurfaceGeometry {
    pub(crate) vertices: Vec<ExpandedVertex>,
    pub(crate) indices: Vec<u32>,
}

/// The three-surface expansion of one section mesh payload.
#[derive(Default, Debug, PartialEq)]
pub(crate) struct SectionGeometry {
    pub(crate) opaque: SurfaceGeometry,
    pub(crate) cutout: SurfaceGeometry,
    pub(crate) water: SurfaceGeometry,
}

/// Decode and expand one section payload from one explicit producer
/// stream. Fail-closed: an empty payload (the presentation contract
/// requires at least one quad per upsert), a payload above the frozen
/// per-section quad limit, or any single invalid quad rejects the whole
/// section without producing partial geometry. Test-pinned entry: the
/// pilot's combined payload goes through `decode_pilot_section`, so this
/// two-stream entry stays test-only until a pre-split consumer arrives.
#[cfg(test)]
pub(crate) fn decode_section(stream: QuadStream, quads: &[u64]) -> Result<SectionGeometry, u32> {
    decode_split(quads, |_| stream)
}

/// Decode and expand one section payload of the pilot's combined world
/// family layout, splitting each quad to its producer stream with
/// [`stream_of`] before classification. This is the entry point the
/// mesh-prepare worker uses for the pulled per-section payloads.
pub(crate) fn decode_pilot_section(quads: &[u64]) -> Result<SectionGeometry, u32> {
    decode_split(quads, stream_of)
}

/// Shared per-section decode loop: every quad is decoded fail-closed,
/// classified through the caller's stream router, and expanded into the
/// matching surface. Indices restart per surface, so each surface is an
/// independent Godot mesh; the whole section decodes or none of it does.
fn decode_split(quads: &[u64], route: impl Fn(u64) -> QuadStream) -> Result<SectionGeometry, u32> {
    if quads.is_empty() {
        return Err(abi::STATUS_INTERNAL);
    }
    if quads.len() > abi::MAX_SECTION_MESH_QUADS as usize {
        return Err(abi::STATUS_INTERNAL);
    }
    let mut geometry = SectionGeometry::default();
    for &packed in quads {
        let quad = decode_quad(packed)?;
        let expanded = expand(&quad);
        let surface = match classify(&quad, route(packed)) {
            QuadClass::Opaque => &mut geometry.opaque,
            QuadClass::Cutout => &mut geometry.cutout,
            QuadClass::Water => &mut geometry.water,
        };
        let base = surface.vertices.len() as u32;
        surface.vertices.extend(expanded.vertices);
        surface
            .indices
            .extend(QUAD_INDICES.map(|index| index + base));
    }
    Ok(geometry)
}

/// Check one world batch's operation and packed-quad totals against the
/// frozen presentation limits before any per-section decode spends work:
/// at least one and at most [`abi::MAX_WORLD_BATCH_OPERATIONS`] operations
/// (upserts plus drops), and at most [`abi::MAX_WORLD_BATCH_QUADS`] packed
/// quads in total.
pub(crate) fn check_world_batch(operations: usize, packed_quads: usize) -> Result<(), u32> {
    if operations == 0 || operations > abi::MAX_WORLD_BATCH_OPERATIONS as usize {
        return Err(abi::STATUS_INTERNAL);
    }
    if packed_quads > abi::MAX_WORLD_BATCH_QUADS as usize {
        return Err(abi::STATUS_INTERNAL);
    }
    Ok(())
}

/// The all-zero vertex used to initialize `expand`'s output array before
/// every slot is overwritten in the corner loop.
fn zero_vertex() -> ExpandedVertex {
    ExpandedVertex {
        position: [0.0; 3],
        normal: [0.0; 3],
        uv: [0.0; 2],
        layer: 0,
        ao_factor: 0.0,
        sky: 0,
        block: 0,
        shade: 0.0,
    }
}

#[cfg(test)]
#[path = "quad_decode/test_support_tests.rs"]
mod test_support;
#[cfg(test)]
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use test_support::TestQuad;
