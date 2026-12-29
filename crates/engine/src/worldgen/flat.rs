use super::*;

pub(crate) const FLAT_SURFACE_Y: i32 = WORLD_MIN_Y + 3;

impl WorldgenParams {
    #[inline]
    pub(crate) fn flat_block_at(&self, y: i32) -> u16 {
        let m = self.materials;
        match y {
            y if y == WORLD_MIN_Y => m.bedrock,
            y if (WORLD_MIN_Y + 1..FLAT_SURFACE_Y).contains(&y) => m.dirt,
            y if y == FLAT_SURFACE_Y => m.grass,
            _ => m.air,
        }
    }

    pub(super) fn generate_flat_chunk(&self, dense: &mut [u16]) {
        const LAYER_CELLS: usize = (SECTION_SIZE as usize) * (SECTION_SIZE as usize);
        dense.fill(self.materials.air);
        for y in WORLD_MIN_Y..=FLAT_SURFACE_Y {
            let start = (y - WORLD_MIN_Y) as usize * LAYER_CELLS;
            dense[start..start + LAYER_CELLS].fill(self.flat_block_at(y));
        }
    }
}
