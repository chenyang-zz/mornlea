use crate::input::MeshInput;
use crate::light::LightScratch;
use crate::native::contracts::{KernelError, MeshQuad, MeshRegistryEntry, MeshView};
use crate::quad::{FULL_FLUID_HEIGHT, Face, Quad, plant_material};

mod bed;
mod torch;

use torch::mesh_models;
#[cfg(test)]
pub(crate) use torch::{TORCH_QUADS_PER_STANDING_CELL, TORCH_QUADS_PER_WALL_CELL};
mod shapes;
use shapes::*;

/// Direct-write lane failure: the caller slice is short.
/// Test-only since the ABI publishes from the staged typed stream, whose
/// short destination reports the exact count instead.
#[cfg(test)]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum MeshError {
    OutputOverflow,
}

/// Read capability the shared geometry core needs from one section lane.
///
/// The byte ABI lane (`MeshInput` plus its borrowed `RegistryView`) and the
/// typed lane (`MeshView` plus its validated contract registry) answer the
/// same geometry questions, so emission runs once for both lanes and neither
/// can drift from the other's face order, merge rules or finite-model dispatch.
pub(crate) trait MeshAccess {
    fn block(&self, x: i32, y: i32, z: i32) -> u16;
    fn air_id(&self) -> u16;
    fn face_visible(&self, id: u16, adjacent: u16) -> bool;
    fn material(&self, id: u16, face: usize) -> Option<u16>;
    fn model(&self, id: u16) -> u8;
    fn fluid_height(&self, id: u16) -> Option<u8>;
    fn block_top_raw(&self, id: u16) -> Option<u8>;
    fn opaque(&self, id: u16) -> bool;
}

impl MeshAccess for MeshInput<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        MeshInput::block(self, x, y, z)
    }

    fn air_id(&self) -> u16 {
        self.air_id
    }

    fn face_visible(&self, id: u16, adjacent: u16) -> bool {
        self.registry.face_visible(id, adjacent)
    }

    fn material(&self, id: u16, face: usize) -> Option<u16> {
        self.registry.material(id, face)
    }

    fn model(&self, id: u16) -> u8 {
        self.registry.model(id)
    }

    fn fluid_height(&self, id: u16) -> Option<u8> {
        self.registry.fluid_height(id)
    }

    fn block_top_raw(&self, id: u16) -> Option<u8> {
        self.registry.block_top_raw(id)
    }

    fn opaque(&self, id: u16) -> bool {
        self.registry.opaque(id)
    }
}

/// Read access over one validated typed section view.
///
/// Mirrors the byte lane's query surface exactly: ids resolve through the
/// strictly sorted entry table, an absent id answers the same neutral values
/// `RegistryView` returns, a face outside `0..6` has no material, and the `0`
/// sentinel in the fluid/top height fields means "not that geometry" just like
/// the wire fields.
pub(crate) struct TypedMeshAccess<'a> {
    view: MeshView<'a>,
    entries: &'a [MeshRegistryEntry],
    visibility: &'a [u64],
    words_per_row: usize,
}

impl<'a> TypedMeshAccess<'a> {
    pub(crate) fn new(view: &MeshView<'a>) -> Self {
        let entries = view.registry.entries();
        Self {
            view: *view,
            entries,
            visibility: view.registry.visibility(),
            words_per_row: entries.len().div_ceil(64),
        }
    }

    fn index(&self, id: u16) -> Option<usize> {
        self.entries
            .binary_search_by(|entry| entry.id.cmp(&id))
            .ok()
    }
}

impl MeshAccess for TypedMeshAccess<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        match crate::input::typed_cell_index(x, y, z) {
            Some(index) => self.view.blocks[index],
            None => self.view.registry.barrier(),
        }
    }

    fn air_id(&self) -> u16 {
        self.view.registry.air()
    }

    fn face_visible(&self, id: u16, adjacent: u16) -> bool {
        let (Some(row), Some(column)) = (self.index(id), self.index(adjacent)) else {
            return false;
        };
        self.visibility[row * self.words_per_row + column / 64] & (1_u64 << (column % 64)) != 0
    }

    fn material(&self, id: u16, face: usize) -> Option<u16> {
        if face >= 6 {
            return None;
        }
        self.index(id)
            .map(|index| self.entries[index].material[face])
    }

    fn model(&self, id: u16) -> u8 {
        self.index(id)
            .map_or(0, |index| self.entries[index].model as u8)
    }

    fn fluid_height(&self, id: u16) -> Option<u8> {
        let index = self.index(id)?;
        match self.entries[index].fluid_height {
            0 => None,
            raw => Some(raw),
        }
    }

    fn block_top_raw(&self, id: u16) -> Option<u8> {
        let index = self.index(id)?;
        match self.entries[index].block_top_raw {
            0 => None,
            raw => Some(raw),
        }
    }

    fn opaque(&self, id: u16) -> bool {
        self.index(id)
            .is_some_and(|index| self.entries[index].opaque)
    }
}

/// Destination the shared geometry core writes emitted records into.
///
/// The byte ABI lane packs each record into the caller's `u64` destination as
/// it goes; that write-as-you-go behavior is pinned by the existing ABI tests.
/// The typed lane stores checked contract records in the fixed scratch stage
/// and publishes only after the exact count is known. The associated error
/// keeps each lane's failure vocabulary: `MeshError::OutputOverflow` for the
/// raw destination and `KernelError` for the typed entry.
pub(crate) trait QuadStage {
    type Error;

    fn push(&mut self, quad: Quad) -> Result<(), Self::Error>;
}

/// Byte-lane stage: packs straight into the caller's `u64` destination.
/// Test-only since the ABI publishes from the staged typed stream; the
/// `greedy` unit suite keeps it as the direct-write vehicle.
#[cfg(test)]
struct PackedStage<'a> {
    output: &'a mut [u64],
    written: usize,
}

#[cfg(test)]
impl QuadStage for PackedStage<'_> {
    type Error = MeshError;

    fn push(&mut self, quad: Quad) -> Result<(), MeshError> {
        let index = self.written;
        let Some(slot) = self.output.get_mut(index) else {
            return Err(MeshError::OutputOverflow);
        };
        *slot = quad.pack();
        self.written += 1;
        Ok(())
    }
}

/// Typed stage: stores checked contract records in the caller's fixed staging
/// array.
///
/// Both a field-domain violation in one emission and exhaustion of the static
/// stage bound are invariant failures, not caller-capacity failures: the
/// conservative bound covers every structurally and semantically accepted
/// registry, so reaching past it means the geometry contract itself broke.
/// Either way no destination slot is published.
pub(crate) struct MeshStage<'a> {
    stage: &'a mut [MeshQuad],
    written: usize,
}

impl<'a> MeshStage<'a> {
    pub(crate) fn new(stage: &'a mut [MeshQuad]) -> Self {
        Self { stage, written: 0 }
    }

    /// Published prefix of the staged records.
    pub(crate) fn output(self) -> &'a [MeshQuad] {
        &self.stage[..self.written]
    }
}

impl QuadStage for MeshStage<'_> {
    type Error = KernelError;

    fn push(&mut self, quad: Quad) -> Result<(), KernelError> {
        let index = self.written;
        let Some(slot) = self.stage.get_mut(index) else {
            return Err(KernelError::OutputInvariant);
        };
        *slot = quad.staged().map_err(|_| KernelError::OutputInvariant)?;
        self.written += 1;
        Ok(())
    }
}

#[derive(Copy, Clone, Default, Eq, PartialEq)]
struct MaskCell {
    used: bool,
    material: u16,
    ao: u8,
    light: u8,
    /// 该面所属方块是否是流体：为真时禁止贪心合并（见 mesh_section 的说明）。
    fluid: bool,
    /// 该面所属方块是否是非满格短方块（registry `block_top_raw` 非零）：
    /// 同样禁止贪心合并——常量角高度与流体共用 w/h 那 8 bit，且相邻格的
    /// 下沉上缘必须逐格保持，合并会抹成一张跨格平面。
    short: bool,
    /// 四个顶点的 4-bit 高度原值，顺序见 `Quad::corners`。
    corners: [u8; 4],
}

const FACES: [Face; 6] = [
    Face::NegX,
    Face::PosX,
    Face::NegY,
    Face::PosY,
    Face::NegZ,
    Face::PosZ,
];

/// 单个植物格产生的面实例数**固定上界**。
///
/// 两条对角线 × 正反两面 = 4，`plant-visual-presentation` 把「每格面实例数 MUST
/// 有固定上界」写成 MUST。4 小于普通方块的 6，所以整段的输出上界不变，Go 侧的
/// `maxNativeQuads = 6 * BlocksPerSection` 依旧覆盖最坏情况。
///
/// **上界由 `a_section_full_of_plants_stays_within_the_fixed_bound` 守**：它把整段
/// 塞满作物、断言总数恰好 `4 * 4096`，常量一旦被改大就变红。此前这里还有一条
/// 就地的 `assert_eq!(count - before, PLANT_QUADS_PER_CELL)`，但 `PLANT_QUADS` 的
/// 长度与本常量编译期绑定、循环每轮 `+1`，那条断言恒真、挡不住任何东西，已删。
const PLANT_QUADS_PER_CELL: usize = 4;

/// 植物格的四条 quad：对角线 A 正/背，对角线 B 正/背。次序固定，Go oracle 逐条对齐。
const PLANT_QUADS: [(Face, bool); PLANT_QUADS_PER_CELL] = [
    (Face::PlantDiagA, false),
    (Face::PlantDiagA, true),
    (Face::PlantDiagB, false),
    (Face::PlantDiagB, true),
];

/// Direct-write byte-lane entry: packs straight into the caller slice.
/// Test-only since the ABI publishes from the staged typed stream; the
/// `greedy` unit suite keeps it as the direct-write vehicle.
#[cfg(test)]
pub(crate) fn mesh_section(
    input: &MeshInput<'_>,
    light: &LightScratch<'_>,
    output: &mut [u64],
) -> Result<usize, MeshError> {
    if center_is_air(input) {
        return Ok(0);
    }

    let mut stage = PackedStage { output, written: 0 };
    mesh_geometry(input, light, &mut stage)?;
    Ok(stage.written)
}

/// Shared emission core for both section lanes.
///
/// Face, slice, row and cell order, the greedy merge rules, the plant cross
/// quads and the finite-model dispatch all live here once, so the typed lane
/// publishes exactly the stream the byte ABI lane packs for the same section.
pub(crate) fn mesh_geometry<A: MeshAccess, S: QuadStage>(
    access: &A,
    light: &LightScratch<'_>,
    stage: &mut S,
) -> Result<(), S::Error> {
    for face in FACES {
        let axis = (face as usize) >> 1;
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        let step = if (face as u8) & 1 == 1 { 1 } else { -1 };

        for slice in 0..16 {
            let mut mask = [MaskCell::default(); 256];
            let mut any = false;
            for vi in 0..16 {
                for ui in 0..16 {
                    let mut p = [0; 3];
                    p[axis] = slice;
                    p[u] = ui;
                    p[v] = vi;
                    let id = access.block(p[0], p[1], p[2]);
                    let mut q = p;
                    q[axis] += step;
                    if !access.face_visible(id, access.block(q[0], q[1], q[2])) {
                        continue;
                    }
                    let Some(material) = access.material(id, face as usize) else {
                        continue;
                    };
                    // Axial faces of a finite-model block are exempt: torch
                    // forms 1..=5 and bed 6 publish their geometry through
                    // `mesh_models` alone. Plants reach the same exemption by
                    // having an all-zero visibility row; torch and bed rows may
                    // be nonzero (Go's `FaceVisible` answers true for a
                    // non-opaque neighbor), so the skip must be explicit here.
                    // Unknown tags from 7 up were already rejected by the
                    // registry validation, so they never reach this point.
                    if access.model(id) != 0 {
                        continue;
                    }
                    let fluid = access.fluid_height(id).is_some();
                    let top_raw = access.block_top_raw(id);
                    mask[(vi * 16 + ui) as usize] = MaskCell {
                        used: true,
                        material,
                        ao: compute_ao(access, p, axis, u, v, step),
                        light: light.at(q[0], q[1], q[2]),
                        fluid,
                        short: !fluid && top_raw.is_some(),
                        corners: if fluid {
                            fluid_corners(access, p, face, axis, u, v)
                        } else if let Some(raw) = top_raw {
                            short_block_corners(p, face, axis, u, v, raw)
                        } else {
                            [0; 4]
                        },
                    };
                    any = true;
                }
            }
            if !any {
                continue;
            }

            for vi in 0..16 {
                let mut ui = 0;
                while ui < 16 {
                    let cell = mask[vi * 16 + ui];
                    if !cell.used {
                        ui += 1;
                        continue;
                    }

                    // 流体与非满格短方块都按 1×1 出面，不贪心合并：两者的角
                    // 高度都借走了 w/h 那 8 bit（见 Quad::corners 的位布局），
                    // 合并后尺寸再也无法表达；而且短方块的下沉上缘是逐格属性，
                    // 合并会把相邻格抹成一张跨格平面。
                    let mut width = 1;
                    let mut height = 1;
                    if !cell.fluid && !cell.short {
                        while ui + width < 16 && mask[vi * 16 + ui + width] == cell {
                            width += 1;
                        }
                        'grow: while vi + height < 16 {
                            for offset in 0..width {
                                if mask[(vi + height) * 16 + ui + offset] != cell {
                                    break 'grow;
                                }
                            }
                            height += 1;
                        }
                    }
                    for dv in 0..height {
                        for du in 0..width {
                            mask[(vi + dv) * 16 + ui + du] = MaskCell::default();
                        }
                    }

                    let mut p = [0; 3];
                    p[axis] = slice;
                    p[u] = ui as i32;
                    p[v] = vi as i32;
                    stage.push(Quad {
                        x: p[0] as u8,
                        y: p[1] as u8,
                        z: p[2] as u8,
                        w: width as u8,
                        h: height as u8,
                        face,
                        material: cell.material,
                        ao: cell.ao,
                        light: cell.light,
                        corners: cell.corners,
                        back: false,
                    })?;
                    ui += width;
                }
            }
        }
    }

    mesh_plants(access, light, stage)?;
    mesh_models(access, light, stage)?;
    Ok(())
}

pub(crate) fn center_is_air(input: &MeshInput<'_>) -> bool {
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                if input.block(x, y, z) != input.air_id {
                    return false;
                }
            }
        }
    }
    true
}

fn compute_ao<A: MeshAccess>(
    access: &A,
    p: [i32; 3],
    axis: usize,
    u: usize,
    v: usize,
    step: i32,
) -> u8 {
    let mut base = p;
    base[axis] += step;
    let solid = |du: i32, dv: i32| {
        let mut q = base;
        q[u] += du;
        q[v] += dv;
        u8::from(access.opaque(access.block(q[0], q[1], q[2])))
    };

    let mut ao = 0;
    for (index, [du, dv]) in [[-1, -1], [1, -1], [1, 1], [-1, 1]].into_iter().enumerate() {
        let side_u = solid(du, 0);
        let side_v = solid(0, dv);
        let level = if side_u == 1 && side_v == 1 {
            0
        } else {
            3 - side_u - side_v - solid(du, dv)
        };
        ao |= level << (index * 2);
    }
    ao
}

#[cfg(test)]
mod farmland_top_tests;
#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod plant_tests;
#[cfg(test)]
mod section_boundary_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod torch_tests;
#[cfg(test)]
mod water_corner_tests;
