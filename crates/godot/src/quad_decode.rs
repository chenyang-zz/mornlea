use crate::abi;

#[cfg(test)]
pub(crate) const SHIFT_X: u32 = 0;
pub(crate) const SHIFT_Y: u32 = 4;
pub(crate) const SHIFT_Z: u32 = 8;
pub(crate) const SHIFT_W: u32 = 12;
pub(crate) const SHIFT_H: u32 = 16;
pub(crate) const SHIFT_FACE: u32 = 20;
pub(crate) const SHIFT_MAT: u32 = 23;
pub(crate) const SHIFT_AO: u32 = 39;
pub(crate) const SHIFT_LIGHT: u32 = 47;
pub(crate) const SHIFT_CORNER2: u32 = 55;
pub(crate) const SHIFT_CORNER3: u32 = 59;
pub(crate) const SHIFT_PLANT_BACK: u32 = SHIFT_W;
pub(crate) const PLANT_RESERVED_MASK: u64 = (0xFF << SHIFT_W) ^ (1 << SHIFT_PLANT_BACK);

pub(crate) const QUAD_BYTES: usize = 8;

pub(crate) const PLANT_MATERIAL_FIRST: u16 = 31;
pub(crate) const PLANT_MATERIAL_LAST: u16 = 54;
pub(crate) const PLANT_MATERIAL_SHORT_GRASS: u16 = 68;
pub(crate) const PLANT_MATERIAL_SAPLING: u16 = 164;
pub(crate) const PLANT_MATERIAL_FLORA_FIRST: u16 = 226;
pub(crate) const PLANT_MATERIAL_FLORA_LAST: u16 = 245;
pub(crate) const PLANT_MATERIAL_FIRE: u16 = 255;
pub(crate) const PLANT_MATERIAL_SOUL_FIRE: u16 = 452;
#[cfg(test)]
pub(crate) const DOOR_MATERIAL: u16 = 55;
pub(crate) const WATER_MATERIAL: u16 = 28;
#[cfg(test)]
pub(crate) const FARMLAND_MATERIAL_FIRST: u16 = 29;
#[cfg(test)]
pub(crate) const FARMLAND_MATERIAL_LAST: u16 = 30;
pub(crate) const TORCH_MATERIAL: u16 = 59;
pub(crate) const REDSTONE_TORCH_MATERIAL: u16 = 459;
pub(crate) const REDSTONE_TORCH_OFF_MATERIAL: u16 = 460;
pub(crate) const SOUL_TORCH_MATERIAL: u16 = 463;
#[cfg(test)]
pub(crate) const BED_MATERIAL_FIRST: u16 = 60;
#[cfg(test)]
pub(crate) const BED_MATERIAL_LAST: u16 = 67;
pub(crate) const CUTOUT_MATERIAL_LEAVES: u16 = 12;
pub(crate) const CUTOUT_MATERIAL_LEAVES_FIRST: u16 = 222;
pub(crate) const CUTOUT_MATERIAL_LEAVES_LAST: u16 = 225;
pub(crate) const CUTOUT_MATERIAL_GLASS: u16 = 13;
pub(crate) const CUTOUT_MATERIAL_ARCH_FIRST: u16 = 247;
pub(crate) const CUTOUT_MATERIAL_ARCH_LAST: u16 = 249;

pub(crate) fn plant_material(material: u16) -> bool {
    (PLANT_MATERIAL_FIRST..=PLANT_MATERIAL_LAST).contains(&material)
        || material == PLANT_MATERIAL_SHORT_GRASS
        || material == PLANT_MATERIAL_SAPLING
        || (PLANT_MATERIAL_FLORA_FIRST..=PLANT_MATERIAL_FLORA_LAST).contains(&material)
        || material == PLANT_MATERIAL_FIRE
        || material == PLANT_MATERIAL_SOUL_FIRE
}

#[cfg(test)]
pub(crate) fn corner_height_material(material: u16) -> bool {
    (FARMLAND_MATERIAL_FIRST..=FARMLAND_MATERIAL_LAST).contains(&material)
        || material == TORCH_MATERIAL
        || material == REDSTONE_TORCH_MATERIAL
        || material == REDSTONE_TORCH_OFF_MATERIAL
        || material == SOUL_TORCH_MATERIAL
        || (BED_MATERIAL_FIRST..=BED_MATERIAL_LAST).contains(&material)
}

pub(crate) fn cutout_material(material: u16) -> bool {
    material == CUTOUT_MATERIAL_LEAVES
        || (CUTOUT_MATERIAL_LEAVES_FIRST..=CUTOUT_MATERIAL_LEAVES_LAST).contains(&material)
        || material == CUTOUT_MATERIAL_GLASS
        || material == TORCH_MATERIAL
        || material == REDSTONE_TORCH_MATERIAL
        || material == REDSTONE_TORCH_OFF_MATERIAL
        || material == SOUL_TORCH_MATERIAL
        || (CUTOUT_MATERIAL_ARCH_FIRST..=CUTOUT_MATERIAL_ARCH_LAST).contains(&material)
        || plant_material(material)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Face {
    NegX = 0,
    PosX,
    NegY,
    PosY,
    NegZ,
    PosZ,
    PlantDiagA,
    PlantDiagB,
}

impl Face {
    pub(crate) fn plant(self) -> bool {
        matches!(self, Face::PlantDiagA | Face::PlantDiagB)
    }

    pub(crate) fn axis(self) -> usize {
        (self as usize) >> 1
    }

    pub(crate) fn positive(self) -> bool {
        (self as usize & 1) == 1
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Shape {
    Merged {
        w: u8,
        h: u8,
    },
    CornerHeights {
        corners: [u8; 4],
    },
    PlantDiagonal,
    SubBox {
        u0: u8,
        v0: u8,
        u1: u8,
        v1: u8,
        depth: u8,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SubBoxQuad {
    pub(crate) x: u8,
    pub(crate) y: u8,
    pub(crate) z: u8,
    pub(crate) face: u8,
    pub(crate) material: u16,
    pub(crate) ao: u8,
    pub(crate) light: u8,
    pub(crate) bounds: [u8; 5],
}

pub(crate) const SUB_BOX_QUAD_BYTES: usize = std::mem::size_of::<SubBoxQuad>();

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct SectionQuadBatch {
    pub(crate) packed: Vec<u64>,
    pub(crate) sub_boxes: Vec<SubBoxQuad>,
}

impl SectionQuadBatch {
    pub(crate) fn len(&self) -> usize {
        self.packed.len() + self.sub_boxes.len()
    }

    pub(crate) fn byte_len(&self) -> usize {
        self.packed.len() * QUAD_BYTES + self.sub_boxes.len() * SUB_BOX_QUAD_BYTES
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.packed.is_empty() && self.sub_boxes.is_empty()
    }
}

impl From<Vec<u64>> for SectionQuadBatch {
    fn from(packed: Vec<u64>) -> Self {
        Self {
            packed,
            sub_boxes: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DecodedQuad {
    pub(crate) x: u8,
    pub(crate) y: u8,
    pub(crate) z: u8,
    pub(crate) face: Face,
    pub(crate) material: u16,
    pub(crate) ao: u8,
    pub(crate) light: u8,
    pub(crate) shape: Shape,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum QuadClass {
    Opaque,
    Cutout,
    Water,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ExpandedVertex {
    pub(crate) position: [f32; 3],
    pub(crate) uv: [f32; 2],
    pub(crate) layer: u16,
    pub(crate) sky: u8,
    pub(crate) block: u8,
    pub(crate) shade: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ExpandedQuad {
    pub(crate) vertices: [ExpandedVertex; 4],
}

pub(crate) const QUAD_INDICES: [u32; 6] = [0, 1, 2, 0, 2, 3];

const CU: [f32; 4] = [0.0, 1.0, 1.0, 0.0];
const CV: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

mod geometry;
pub(crate) use geometry::{classify, decode_quad, decode_sub_box, expand};

#[derive(Default, Debug, PartialEq)]
pub(crate) struct SurfaceGeometry {
    pub(crate) vertices: Vec<ExpandedVertex>,
    pub(crate) indices: Vec<u32>,
    pub(crate) faces: Vec<Face>,
}

#[derive(Default, Debug, PartialEq)]
pub(crate) struct SectionGeometry {
    pub(crate) opaque: SurfaceGeometry,
    pub(crate) cutout: SurfaceGeometry,
    pub(crate) water: SurfaceGeometry,
}

fn append_quad(geometry: &mut SectionGeometry, quad: DecodedQuad) {
    let expanded = expand(&quad);
    let surface = match classify(&quad) {
        QuadClass::Opaque => &mut geometry.opaque,
        QuadClass::Cutout => &mut geometry.cutout,
        QuadClass::Water => &mut geometry.water,
    };
    let base = surface.vertices.len() as u32;
    surface.vertices.extend(expanded.vertices);
    surface
        .indices
        .extend(QUAD_INDICES.map(|index| index + base));
    surface.faces.push(quad.face);
}

#[cfg(test)]
pub(crate) fn decode_section(quads: &[u64]) -> Result<SectionGeometry, u32> {
    if quads.is_empty() || quads.len() > abi::MAX_SECTION_MESH_QUADS as usize {
        return Err(abi::STATUS_INTERNAL);
    }
    let mut geometry = SectionGeometry::default();
    for &packed in quads {
        append_quad(&mut geometry, decode_quad(packed)?);
    }
    Ok(geometry)
}

pub(crate) fn decode_section_batch(batch: &SectionQuadBatch) -> Result<SectionGeometry, u32> {
    if batch.is_empty() || batch.len() > abi::MAX_SECTION_MESH_QUADS as usize {
        return Err(abi::STATUS_INTERNAL);
    }
    let mut geometry = SectionGeometry::default();
    for &packed in &batch.packed {
        append_quad(&mut geometry, decode_quad(packed)?);
    }
    for &sub in &batch.sub_boxes {
        append_quad(&mut geometry, decode_sub_box(sub)?);
    }
    Ok(geometry)
}

#[cfg(test)]
#[path = "quad_decode/test_support_tests.rs"]
mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use test_support::TestQuad;
