use super::KernelError;

pub const MAX_SUB_BOXES_PER_ENTRY: usize = 12;

/// Axis-aligned sub-block box in 1/16 voxel units (`0..=16`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubBox {
    pub min: [u8; 3],
    pub max: [u8; 3],
}

impl SubBox {
    pub const fn new(min: [u8; 3], max: [u8; 3]) -> Self {
        Self { min, max }
    }

    pub const fn is_valid(self) -> bool {
        self.min[0] < self.max[0]
            && self.max[0] <= 16
            && self.min[1] < self.max[1]
            && self.max[1] <= 16
            && self.min[2] < self.max[2]
            && self.max[2] <= 16
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MeshModel {
    Default = 0,
    StandingTorch = 1,
    WallTorchPosX = 2,
    WallTorchNegX = 3,
    WallTorchPosZ = 4,
    WallTorchNegZ = 5,
    Bed = 6,
    SubBoxes = 7,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshRegistryEntry {
    pub id: u16,
    pub opaque: bool,
    pub emission: u8,
    pub material: [u16; 6],
    pub fluid_height: u8,
    /// Unit dampening stops direct sky in water. Propagated light loses one level.
    pub light_attenuation: u8,
    pub block_top_raw: u8,
    pub model: MeshModel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshRegistry {
    pub(crate) entries: Vec<MeshRegistryEntry>,
    pub(crate) visibility: Vec<u64>,
    pub(crate) sub_boxes: Vec<SubBox>,
    pub(crate) sub_box_ranges: Vec<(u32, u8)>,
    pub(crate) water_overlay_material: Option<u16>,
    pub(crate) waterlogged_rows: Vec<bool>,
    pub(crate) air: u16,
    pub(crate) barrier: u16,
    pub(crate) words_per_row: usize,
    pub(crate) dense_zero_based: bool,
}

impl MeshRegistry {
    pub fn try_new(
        entries: &[MeshRegistryEntry],
        visibility: &[u64],
        air: u16,
        barrier: u16,
    ) -> Result<Self, KernelError> {
        Self::try_new_checked(entries, visibility, &[], &[], air, barrier, 6)
    }

    /// Builds a registry that may attach 1..=12 `SubBox`es per `MeshModel::SubBoxes` entry.
    pub fn try_new_with_boxes(
        entries: &[MeshRegistryEntry],
        visibility: &[u64],
        sub_boxes: &[SubBox],
        sub_box_ranges: &[(u32, u8)],
        air: u16,
        barrier: u16,
    ) -> Result<Self, KernelError> {
        Self::try_new_checked(
            entries,
            visibility,
            sub_boxes,
            sub_box_ranges,
            air,
            barrier,
            7,
        )
    }

    fn try_new_checked(
        entries: &[MeshRegistryEntry],
        visibility: &[u64],
        sub_boxes: &[SubBox],
        sub_box_ranges: &[(u32, u8)],
        air: u16,
        barrier: u16,
        max_model: u8,
    ) -> Result<Self, KernelError> {
        let r = entries.len();
        let words_needed = crate::input::check_registry_shape(r)?;
        if visibility.len() != words_needed || air == barrier {
            return Err(KernelError::InvalidRegistry);
        }
        if !sub_box_ranges.is_empty() && sub_box_ranges.len() != r {
            return Err(KernelError::InvalidRegistry);
        }
        if sub_boxes.iter().any(|b| !b.is_valid()) {
            return Err(KernelError::InvalidRegistry);
        }
        let mut previous = None;
        let mut has_air = false;
        let mut has_barrier = false;
        let mut dense_zero_based = true;
        for (idx, entry) in entries.iter().enumerate() {
            crate::input::check_registry_entry_with_model_limit(
                previous,
                crate::input::RegistryEntrySpec {
                    id: entry.id,
                    opaque: u8::from(entry.opaque),
                    emission: entry.emission,
                    fluid_height: entry.fluid_height,
                    light_attenuation: entry.light_attenuation,
                    block_top_raw: entry.block_top_raw,
                    model: entry.model as u8,
                },
                true,
                max_model,
            )?;
            let range = sub_box_ranges.get(idx).copied().unwrap_or((0, 0));
            if entry.model == MeshModel::SubBoxes {
                let count = usize::from(range.1);
                let start = range.0 as usize;
                let end = start
                    .checked_add(count)
                    .ok_or(KernelError::InvalidRegistry)?;
                if count == 0 || count > MAX_SUB_BOXES_PER_ENTRY || end > sub_boxes.len() {
                    return Err(KernelError::InvalidRegistry);
                }
            } else if range.1 != 0 {
                return Err(KernelError::InvalidRegistry);
            }
            dense_zero_based &= usize::from(entry.id) == idx;
            has_air |= entry.id == air;
            has_barrier |= entry.id == barrier;
            previous = Some(entry.id);
        }
        if !has_air || !has_barrier {
            return Err(KernelError::InvalidRegistry);
        }
        Ok(Self {
            entries: entries.to_vec(),
            visibility: visibility.to_vec(),
            sub_boxes: sub_boxes.to_vec(),
            sub_box_ranges: sub_box_ranges.to_vec(),
            water_overlay_material: None,
            waterlogged_rows: Vec::new(),
            air,
            barrier,
            words_per_row: r.div_ceil(64),
            dense_zero_based,
        })
    }

    /// Configures dual-pass water overlay meshing for the listed waterlogged block IDs.
    pub fn with_water_overlay(
        mut self,
        water_material: u16,
        waterlogged_ids: &[u16],
    ) -> Result<Self, KernelError> {
        let mut rows = vec![false; self.entries.len()];
        for &id in waterlogged_ids {
            if id == self.air || id == self.barrier {
                return Err(KernelError::InvalidRegistry);
            }
            let row = self.index(id).ok_or(KernelError::InvalidRegistry)?;
            let entry = &self.entries[row];
            if entry.opaque || entry.fluid_height == 0 || entry.light_attenuation != 1 {
                return Err(KernelError::InvalidRegistry);
            }
            if rows[row] {
                return Err(KernelError::InvalidRegistry);
            }
            rows[row] = true;
        }
        self.water_overlay_material = Some(water_material);
        self.waterlogged_rows = rows;
        Ok(self)
    }

    pub fn water_overlay_material(&self) -> Option<u16> {
        self.water_overlay_material
    }

    pub fn is_waterlogged(&self, id: u16) -> bool {
        self.index(id)
            .is_some_and(|row| self.is_waterlogged_row(row))
    }

    #[inline]
    pub(crate) fn is_waterlogged_row(&self, row: usize) -> bool {
        self.waterlogged_rows.get(row).copied().unwrap_or(false)
    }

    pub fn sub_boxes(&self, id: u16) -> &[SubBox] {
        self.index(id).map_or(&[], |row| self.sub_boxes_by_row(row))
    }

    #[inline]
    pub(crate) fn sub_boxes_by_row(&self, row: usize) -> &[SubBox] {
        let Some(&(start, count)) = self.sub_box_ranges.get(row) else {
            return &[];
        };
        if count == 0 {
            return &[];
        }
        let s = start as usize;
        &self.sub_boxes[s..s + usize::from(count)]
    }

    pub fn entries(&self) -> &[MeshRegistryEntry] {
        &self.entries
    }

    pub fn visibility(&self) -> &[u64] {
        &self.visibility
    }

    pub fn air(&self) -> u16 {
        self.air
    }

    pub fn barrier(&self) -> u16 {
        self.barrier
    }

    #[inline]
    pub fn entry(&self, id: u16) -> Option<&MeshRegistryEntry> {
        self.index(id).map(|idx| &self.entries[idx])
    }

    #[inline]
    pub(crate) fn index(&self, id: u16) -> Option<usize> {
        if self.dense_zero_based {
            let idx = usize::from(id);
            (idx < self.entries.len()).then_some(idx)
        } else {
            self.entries
                .binary_search_by_key(&id, |entry| entry.id)
                .ok()
        }
    }

    #[inline]
    pub(crate) fn words_per_row(&self) -> usize {
        self.words_per_row
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshView<'a> {
    pub blocks: &'a [u16; 110592],
    pub heights_present: &'a [bool; 9],
    pub heights: &'a [[i16; 256]; 9],
    pub section_origin_y: i32,
    pub registry: &'a MeshRegistry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshQuad {
    pub(crate) x: u8,
    pub(crate) y: u8,
    pub(crate) z: u8,
    pub(crate) w: u8,
    pub(crate) h: u8,
    pub(crate) face: u8,
    pub(crate) material: u16,
    pub(crate) ao: u8,
    pub(crate) light: u8,
    pub(crate) corners: [u8; 4],
    pub(crate) back: bool,
    pub(crate) sub_bounds: Option<[u8; 5]>,
}

impl Default for MeshQuad {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            z: 0,
            w: 1,
            h: 1,
            face: 0,
            material: 0,
            ao: 0,
            light: 0,
            corners: [0; 4],
            back: false,
            sub_bounds: None,
        }
    }
}

impl MeshQuad {
    pub fn x(&self) -> u8 {
        self.x
    }
    pub fn y(&self) -> u8 {
        self.y
    }
    pub fn z(&self) -> u8 {
        self.z
    }
    pub fn w(&self) -> u8 {
        self.w
    }
    pub fn h(&self) -> u8 {
        self.h
    }
    pub fn face(&self) -> u8 {
        self.face
    }
    pub fn material(&self) -> u16 {
        self.material
    }
    pub fn ao(&self) -> u8 {
        self.ao
    }
    pub fn light(&self) -> u8 {
        self.light
    }
    pub fn corners(&self) -> [u8; 4] {
        self.corners
    }
    pub fn back(&self) -> bool {
        self.back
    }
    /// Sub-block quad bounds `[u0, v0, u1, v1, depth]` in 1/16 voxel units, or `None` for standard quads.
    pub fn sub_bounds(&self) -> Option<[u8; 5]> {
        self.sub_bounds
    }

    pub fn packed(&self) -> u64 {
        debug_assert!(
            self.sub_bounds.is_none(),
            "sub-box quads cannot be packed into the 64-bit legacy format"
        );
        let face = match self.face {
            0 => crate::quad::Face::NegX,
            1 => crate::quad::Face::PosX,
            2 => crate::quad::Face::NegY,
            3 => crate::quad::Face::PosY,
            4 => crate::quad::Face::NegZ,
            5 => crate::quad::Face::PosZ,
            6 => crate::quad::Face::PlantDiagA,
            _ => crate::quad::Face::PlantDiagB,
        };
        crate::quad::Quad {
            x: self.x,
            y: self.y,
            z: self.z,
            w: self.w,
            h: self.h,
            face,
            material: self.material,
            ao: self.ao,
            light: self.light,
            corners: self.corners,
            back: self.back,
        }
        .pack()
    }
}

pub struct MeshScratch {
    pub(crate) levels: Box<[u8; 110592]>,
    pub(crate) queue: Box<[u32; 110592]>,
    pub(crate) stage: Box<[MeshQuad; 40960]>,
}

impl MeshScratch {
    pub fn try_new() -> Result<Self, KernelError> {
        let levels = vec![0u8; 110592].into_boxed_slice();
        let levels = match levels.try_into() {
            Ok(b) => b,
            Err(_) => return Err(KernelError::Allocation),
        };
        let queue = vec![0u32; 110592].into_boxed_slice();
        let queue = match queue.try_into() {
            Ok(b) => b,
            Err(_) => return Err(KernelError::Allocation),
        };
        let stage = vec![MeshQuad::default(); 40960].into_boxed_slice();
        let stage = match stage.try_into() {
            Ok(b) => b,
            Err(_) => return Err(KernelError::Allocation),
        };
        Ok(Self {
            levels,
            queue,
            stage,
        })
    }
}

pub trait MeshOp {
    fn mesh(
        &self,
        view: &MeshView<'_>,
        scratch: &mut MeshScratch,
        dst: &mut [MeshQuad],
    ) -> Result<usize, KernelError>;
}
