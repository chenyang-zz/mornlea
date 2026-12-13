use super::*;

/// The height and two horizontal noise decisions belong to one world column.
/// Point probes and distant terrain can skip noise for layers they never visit.
pub(crate) struct TerrainColumn<'a> {
    params: &'a WorldgenParams,
    x: i32,
    z: i32,
    pub(crate) height: i32,
    clay: Option<bool>,
    gravel: Option<bool>,
}

impl WorldgenParams {
    pub(crate) fn height_at(&self, wx: i32, wz: i32) -> i32 {
        let n = self.fbm(f64::from(wx) * TERRAIN_SCALE, f64::from(wz) * TERRAIN_SCALE);
        (SEA_LEVEL + n * TERRAIN_AMP) as i32
    }

    pub(crate) fn column_at(&self, x: i32, z: i32) -> TerrainColumn<'_> {
        TerrainColumn {
            params: self,
            x,
            z,
            height: self.height_at(x, z).min(WORLD_MAX_Y - 1),
            clay: None,
            gravel: None,
        }
    }

    pub(super) fn terrain_layer(&self, y: i32, height: i32) -> u16 {
        let m = &self.materials;
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y) || y > height {
            m.air
        } else if y == WORLD_MIN_Y {
            m.bedrock
        } else if y == height {
            m.grass
        } else if y > height - SOIL_DEPTH {
            m.dirt
        } else {
            m.stone
        }
    }

    pub(crate) fn terrain_block_at(&self, x: i32, y: i32, z: i32) -> u16 {
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y) {
            return self.materials.air;
        }
        self.column_at(x, z).block_at(y)
    }
}

impl TerrainColumn<'_> {
    #[inline]
    pub(super) fn write_into(mut self, lx: i32, lz: i32, dense: &mut [u16]) {
        if self.height < WORLD_MIN_Y {
            return;
        }
        // Below the deepest surface rule, only ore can replace stone.
        let depth = GRAVEL_MAX_DEPTH.max(SOIL_DEPTH - 1);
        let shallow = (self.height - depth).max(WORLD_MIN_Y + 1);
        dense[dense_index(lx, WORLD_MIN_Y, lz)] = self.params.materials.bedrock;
        for y in WORLD_MIN_Y + 1..shallow {
            dense[dense_index(lx, y, lz)] = self.stone_at(y);
        }
        for y in shallow..=self.height {
            dense[dense_index(lx, y, lz)] = self.block_at(y);
        }
    }

    #[inline]
    pub(crate) fn surface_block(&mut self) -> u16 {
        self.block_at(self.height)
    }

    #[inline]
    pub(super) fn block_at(&mut self, y: i32) -> u16 {
        let p = self.params;
        let m = &p.materials;
        let base = p.terrain_layer(y, self.height);
        if base == m.air || base == m.bedrock {
            return base;
        }

        let depth = self.height - y;
        // In dimensions without precipitation the mountain cap is solid terrain.
        if depth == 0 && p.snow_layer.is_none() && self.height >= SNOW_LINE {
            return m.snow;
        }
        if self.height <= SAND_LINE && depth < SOIL_DEPTH {
            if depth >= 2
                && *self.clay.get_or_insert_with(|| {
                    p.noise_at(
                        f64::from(self.x.wrapping_add(CLAY_NOISE_OFFSET_X)) * CLAY_NOISE_SCALE,
                        f64::from(self.z.wrapping_add(CLAY_NOISE_OFFSET_Z)) * CLAY_NOISE_SCALE,
                    ) > CLAY_NOISE_THRESHOLD
                })
            {
                return m.clay;
            }
            return m.sand;
        }
        if base != m.stone {
            return base;
        }
        if depth <= GRAVEL_MAX_DEPTH
            && *self.gravel.get_or_insert_with(|| {
                p.noise_at(
                    f64::from(self.x.wrapping_add(GRAVEL_NOISE_OFFSET_X)) * GRAVEL_NOISE_SCALE,
                    f64::from(self.z.wrapping_add(GRAVEL_NOISE_OFFSET_Z)) * GRAVEL_NOISE_SCALE,
                ) > GRAVEL_NOISE_THRESHOLD
            })
        {
            return m.gravel;
        }
        self.stone_at(y)
    }

    #[inline]
    fn stone_at(&self, y: i32) -> u16 {
        let p = self.params;
        let m = &p.materials;
        if y < IRON_MAX_Y
            && ore_hash(p.seed, self.x, y, self.z, IRON_SALT).is_multiple_of(IRON_ODDS)
        {
            return m.iron_ore;
        }
        if y < COAL_MAX_Y
            && ore_hash(p.seed, self.x, y, self.z, COAL_SALT).is_multiple_of(COAL_ODDS)
        {
            return m.coal_ore;
        }
        m.stone
    }
}
