use super::{OAK_TREE_CELL_SHIFT, SHORT_GRASS_GENERATION_SALT, WorldgenParams, ore_hash};
use std::ops::RangeInclusive;

const FOREST_CELL_SHIFT: u32 = 2;
const ROOT_INSET: i32 = 1;
pub(super) const BASE_CROWN_RADIUS: i32 = 3;
pub(super) const OVERWORLD_CROWN_RADIUS: i32 = 4;

#[inline]
pub(super) fn density_roll(hash: u64) -> f32 {
    (hash >> 48) as f32 / 65536.
}

impl WorldgenParams {
    #[inline]
    pub(super) fn crown_radius(&self) -> i32 {
        if self.is_overworld() {
            OVERWORLD_CROWN_RADIUS
        } else {
            BASE_CROWN_RADIUS
        }
    }

    pub(super) fn oak_cells(&self, start: i32, width: i32) -> RangeInclusive<i32> {
        if !self.is_overworld() {
            let first = start.wrapping_sub(BASE_CROWN_RADIUS) >> OAK_TREE_CELL_SHIFT;
            let last = start.wrapping_add(width - 1 + BASE_CROWN_RADIUS) >> OAK_TREE_CELL_SHIFT;
            return first..=last;
        }
        let reach = OVERWORLD_CROWN_RADIUS - ROOT_INSET;
        let first = start.saturating_sub(reach) >> FOREST_CELL_SHIFT;
        let last = start.saturating_add(width - 1 + reach) >> FOREST_CELL_SHIFT;
        first..=last
    }

    pub(super) fn tree_root_coords(&self, cx: i32, cz: i32, hash: u64) -> Option<(i32, i32)> {
        if !self.is_overworld() {
            let x = (cx << OAK_TREE_CELL_SHIFT) + ((hash >> 1) & 7) as i32;
            let z = (cz << OAK_TREE_CELL_SHIFT) + ((hash >> 4) & 7) as i32;
            return (hash & 1 == 0).then_some((x, z));
        }
        let x = (cx << FOREST_CELL_SHIFT) + ROOT_INSET + ((hash >> 1) & 1) as i32;
        let z = (cz << FOREST_CELL_SHIFT) + ROOT_INSET + ((hash >> 4) & 1) as i32;
        Some((x, z))
    }

    pub(super) fn short_grass_candidate(&self, x: i32, surface_y: i32, z: i32) -> bool {
        let hash = ore_hash(self.seed, x, 0, z, SHORT_GRASS_GENERATION_SALT);
        if !self.is_overworld() {
            return hash & 3 == 0;
        }
        let density = self
            .overworld_core_biome_at_block_clamped(x, surface_y, z)
            .rule()
            .short_grass_density;
        if density <= 0.0 {
            return false;
        }
        let patch = self.noise_at(f64::from(x) / 6., f64::from(z) / 6.) as f32;
        density_roll(hash) < (density * (1. + 3. * patch)).max(0.0)
    }
}
