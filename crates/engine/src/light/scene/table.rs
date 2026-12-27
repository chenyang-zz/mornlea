use super::super::{LIGHT_SIDE, LightCell, MAX_REGISTRY_ENTRIES};
use crate::native::contracts::{KernelError, MeshModel, MeshRegistryEntry, MeshView};

const FLAG_DIRECT: u8 = 1 << 0;
const FLAG_SKY: u8 = 1 << 1;
const FLAG_BLOCK: u8 = 1 << 2;
const FLAG_BOTTOM: u8 = 1 << 3;

const X_PART: [usize; LIGHT_SIDE] = build_x_part();
const Y_PART: [usize; LIGHT_SIDE] = build_y_part();
const Z_PART: [usize; LIGHT_SIDE] = build_z_part();

const fn build_x_part() -> [usize; LIGHT_SIDE] {
    let mut table = [0; LIGHT_SIDE];
    let mut i = 0;
    while i < LIGHT_SIDE {
        table[i] = (i / 16) * 9 * 4096 + (i % 16);
        i += 1;
    }
    table
}

const fn build_y_part() -> [usize; LIGHT_SIDE] {
    let mut table = [0; LIGHT_SIDE];
    let mut i = 0;
    while i < LIGHT_SIDE {
        table[i] = (i / 16) * 3 * 4096 + (i % 16) * 256;
        i += 1;
    }
    table
}

const fn build_z_part() -> [usize; LIGHT_SIDE] {
    let mut table = [0; LIGHT_SIDE];
    let mut i = 0;
    while i < LIGHT_SIDE {
        table[i] = (i / 16) * 4096 + (i % 16) * 16;
        i += 1;
    }
    table
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct SceneLightCell(u8);

impl SceneLightCell {
    fn new(entry: MeshRegistryEntry, air: u16) -> Self {
        let base = LightCell::new(entry, air);
        let bottom =
            !entry.opaque && (entry.block_top_raw != 0 || matches!(entry.model, MeshModel::Bed));
        let mut flags = 0_u8;
        if base.direct || (bottom && entry.light_attenuation == 0) {
            flags |= FLAG_DIRECT;
        }
        if base.sky {
            flags |= FLAG_SKY;
        }
        if base.block || bottom {
            flags |= FLAG_BLOCK;
        }
        if bottom {
            flags |= FLAG_BOTTOM;
        }
        Self(flags | (base.emission << 4))
    }

    #[inline]
    pub(crate) const fn emission(self) -> u8 {
        self.0 >> 4
    }

    #[inline]
    const fn col_mask(self) -> u64 {
        (self.0 & 1) as u64
            | (((self.0 >> 1) & 1) as u64) << 16
            | (((self.0 >> 2) & 1) as u64) << 32
            | (((self.0 >> 3) & 1) as u64) << 48
    }

    #[inline]
    const fn emit_bit(self) -> u16 {
        let em = self.emission();
        if em > 0 { 1_u16 << em } else { 0 }
    }

    #[inline]
    pub(crate) const fn allows(self, to: Self, dy: i32, sky: bool) -> bool {
        let enters = if sky {
            to.0 & FLAG_SKY != 0
        } else {
            to.0 & FLAG_BLOCK != 0
        };
        enters && !(dy < 0 && self.0 & FLAG_BOTTOM != 0 || dy > 0 && to.0 & FLAG_BOTTOM != 0)
    }

    #[inline]
    pub(crate) const fn sunlit(self, above: Self, sun: bool, y: i32, height: i32) -> bool {
        (self.0 & FLAG_DIRECT != 0) && (y > height || sun && above.allows(self, -1, true))
    }
}

pub(crate) struct SceneLightTable {
    cells: [SceneLightCell; MAX_REGISTRY_ENTRIES],
    ids: [u16; MAX_REGISTRY_ENTRIES],
    len: usize,
    pub(super) dense_zero_based: bool,
}

impl SceneLightTable {
    #[inline]
    pub(crate) const fn block_index(x: usize, y: usize, z: usize) -> usize {
        X_PART[x] + Y_PART[y] + Z_PART[z]
    }

    #[inline]
    pub(super) const fn x_offset(x: usize) -> usize {
        X_PART[x]
    }

    #[inline]
    pub(super) const fn y_offset(y: usize) -> usize {
        Y_PART[y]
    }

    #[inline]
    pub(super) const fn z_offset(z: usize) -> usize {
        Z_PART[z]
    }

    pub(crate) fn new(view: &MeshView<'_>) -> Result<Self, KernelError> {
        let entries = view.registry.entries();
        let mut cells = [SceneLightCell::default(); MAX_REGISTRY_ENTRIES];
        let mut ids = [0_u16; MAX_REGISTRY_ENTRIES];
        for (i, &entry) in entries.iter().enumerate() {
            if entry.emission > 15 {
                return Err(KernelError::EmissionOutOfRange);
            }
            cells[i] = SceneLightCell::new(entry, view.registry.air());
            ids[i] = entry.id;
        }
        Ok(Self {
            cells,
            ids,
            len: entries.len(),
            dense_zero_based: view.registry.dense_zero_based,
        })
    }

    #[inline]
    pub(crate) fn get(&self, id: u16) -> SceneLightCell {
        if self.dense_zero_based {
            let idx = usize::from(id);
            if idx < self.len {
                return self.cells[idx];
            }
            return SceneLightCell::default();
        }
        self.ids[..self.len]
            .binary_search(&id)
            .map(|i| self.cells[i])
            .unwrap_or_default()
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn build_column_tables(
        &self,
    ) -> ([u64; MAX_REGISTRY_ENTRIES], [u16; MAX_REGISTRY_ENTRIES]) {
        let mut masks = [0_u64; MAX_REGISTRY_ENTRIES];
        let mut emits = [0_u16; MAX_REGISTRY_ENTRIES];
        for i in 0..self.len {
            let cell = self.cells[i];
            masks[i] = cell.col_mask();
            emits[i] = cell.emit_bit();
        }
        (masks, emits)
    }

    #[inline]
    pub(super) fn mask_and_emit(
        &self,
        id: u16,
        masks: &[u64; MAX_REGISTRY_ENTRIES],
        emits: &[u16; MAX_REGISTRY_ENTRIES],
    ) -> (u64, u16) {
        if self.dense_zero_based {
            let idx = usize::from(id);
            if idx < self.len {
                return (masks[idx], emits[idx]);
            }
            return (0, 0);
        }
        match self.ids[..self.len].binary_search(&id) {
            Ok(idx) => (masks[idx], emits[idx]),
            Err(_) => (0, 0),
        }
    }
}
