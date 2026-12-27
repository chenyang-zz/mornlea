use super::{OAK_TREE_CELL_SHIFT, SHORT_GRASS_GENERATION_SALT, WorldgenParams, climate, ore_hash};
use std::ops::RangeInclusive;

const FOREST_CELL_SHIFT: u32 = 2;
const ROOT_INSET: i32 = 1;
pub(super) const CROWN_RADIUS: i32 = 3;

struct Density {
    oak: f32,
    grass: f32,
}

impl Density {
    const FLOWER_FOREST: Self = Self {
        oak: 0.25,
        grass: 0.02,
    };

    fn from_surface(s: climate::Surface) -> Self {
        if (-0.15..0.2).contains(&s.temperature) && s.humidity < -0.35 && s.ridge < -0.05 {
            return Self::FLOWER_FOREST;
        }
        let cold = ((-0.3 - s.temperature) / 0.2).clamp(0., 1.);
        let moisture = s.humidity - 0.15 * cold;
        let woods = ((moisture + 0.2) / 0.3).clamp(0., 1.);
        let wet = ((moisture - 0.2) / 0.45).clamp(0., 1.);
        Self {
            oak: 0.55 * woods + 0.35 * wet,
            grass: 0.015 + 0.18 * (1. - cold) * (1. - woods).powi(2),
        }
    }
}

fn density_roll(hash: u64) -> f32 {
    (hash >> 48) as f32 / 65536.
}

impl WorldgenParams {
    pub(super) fn oak_cells(&self, start: i32, width: i32) -> RangeInclusive<i32> {
        if !self.is_overworld() {
            let first = start.wrapping_sub(CROWN_RADIUS) >> OAK_TREE_CELL_SHIFT;
            let last = start.wrapping_add(width - 1 + CROWN_RADIUS) >> OAK_TREE_CELL_SHIFT;
            return first..=last;
        }
        let reach = CROWN_RADIUS - ROOT_INSET;
        let first = start.saturating_sub(reach) >> FOREST_CELL_SHIFT;
        let last = start.saturating_add(width - 1 + reach) >> FOREST_CELL_SHIFT;
        first..=last
    }

    pub(super) fn oak_root(&self, cx: i32, cz: i32, hash: u64) -> Option<(i32, i32)> {
        if !self.is_overworld() {
            let x = (cx << OAK_TREE_CELL_SHIFT) + ((hash >> 1) & 7) as i32;
            let z = (cz << OAK_TREE_CELL_SHIFT) + ((hash >> 4) & 7) as i32;
            return (hash & 1 == 0).then_some((x, z));
        }
        let x = (cx << FOREST_CELL_SHIFT) + ROOT_INSET + ((hash >> 1) & 1) as i32;
        let z = (cz << FOREST_CELL_SHIFT) + ROOT_INSET + ((hash >> 4) & 1) as i32;
        let density = Density::from_surface(climate::surface(self.seed, x, z));
        (density_roll(hash) < density.oak).then_some((x, z))
    }

    pub(super) fn short_grass_candidate(&self, x: i32, z: i32) -> bool {
        let hash = ore_hash(self.seed, x, 0, z, SHORT_GRASS_GENERATION_SALT);
        if !self.is_overworld() {
            return hash & 3 == 0;
        }
        let density = Density::from_surface(climate::surface(self.seed, x, z));
        let patch = self.noise_at(f64::from(x) / 6., f64::from(z) / 6.) as f32;
        density_roll(hash) < density.grass * (1. + 3. * patch)
    }
}
