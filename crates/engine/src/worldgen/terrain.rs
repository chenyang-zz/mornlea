use super::*;

pub(crate) struct TerrainColumn<'a> {
    params: &'a WorldgenParams,
    x: i32,
    z: i32,
    pub(crate) height: i32,
    cover: u16,
    clay: Option<bool>,
    gravel: Option<bool>,
}

impl WorldgenParams {
    pub(crate) fn height_at(&self, x: i32, z: i32) -> i32 {
        self.column_at(x, z).height
    }

    pub(crate) fn column_at(&self, x: i32, z: i32) -> TerrainColumn<'_> {
        let surface = if self.is_overworld() {
            Some(climate::surface(self.seed, x, z))
        } else {
            None
        };
        self.column_with_surface(x, z, surface)
    }

    pub(crate) fn overworld_quart_corners(&self, x: i32, z: i32) -> climate::QuartCorners {
        climate::quart_corners(self.seed, x, z)
    }

    #[inline]
    pub(crate) fn overworld_column_at(
        &self,
        x: i32,
        z: i32,
        corners: climate::QuartCorners,
    ) -> TerrainColumn<'_> {
        self.column_with_surface(x, z, Some(corners.sample(x, z)))
    }

    #[inline]
    fn column_with_surface(
        &self,
        x: i32,
        z: i32,
        overworld_surface: Option<climate::Surface>,
    ) -> TerrainColumn<'_> {
        let (wx, wz) = (f64::from(x), f64::from(z));
        let m = &self.materials;
        let (height, cover) = match self.preset {
            TerrainPreset::Overworld { .. } => {
                let surface =
                    overworld_surface.unwrap_or_else(|| climate::surface(self.seed, x, z));
                let height = self.overworld_height(surface, wx, wz);
                let coast = surface.continents < -0.11;
                let steep = surface.erosion < -0.2225;
                let ridge = surface.ridge.abs();
                let cover = if height < OVERWORLD_WATER_TOP - SOIL_DEPTH {
                    m.gravel
                } else if coast && steep && !(0.4..=0.9333).contains(&ridge) {
                    m.stone
                } else if height <= OVERWORLD_WATER_TOP
                    || coast && !steep && surface.temperature >= -0.45
                    || surface.temperature >= 0.55 && surface.humidity < 0.3
                {
                    m.sand
                } else {
                    m.grass
                };
                (height, cover)
            }
            TerrainPreset::Base => {
                let n = self.fbm(wx * TERRAIN_SCALE, wz * TERRAIN_SCALE);
                let height = (SEA_LEVEL + n * TERRAIN_AMP) as i32;
                let cover = if height >= SNOW_LINE {
                    m.snow
                } else if height <= SAND_LINE {
                    m.sand
                } else {
                    m.grass
                };
                (height, cover)
            }
            TerrainPreset::Depths => (WORLD_MAX_Y - 1, m.bedrock),
        };
        TerrainColumn {
            params: self,
            x,
            z,
            height,
            cover,
            clay: None,
            gravel: None,
        }
    }

    fn overworld_height(&self, surface: climate::Surface, x: f64, z: f64) -> i32 {
        let inland_lift = 4. * ((surface.continents + 0.19) / 0.22).clamp(0., 1.);
        let ground = surface.reference_y() + inland_lift;
        let relief = (-surface.erosion * 1.5).clamp(0., 1.);
        let detail = self.noise_at(x / 32. + 0.5, z / 32. + 0.25)
            + 0.35 * self.noise_at(x / 11. - 0.25, z / 11. + 0.5);
        let height = (ground + (3. + 14. * relief) * detail as f32).round() as i32;
        height.clamp(WORLD_MIN_Y + 1, WORLD_MAX_Y - 1)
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
        if self.preset == TerrainPreset::Depths {
            return self.depths_block_at(x, y, z);
        }
        self.column_at(x, z).block_at(y)
    }

    pub(super) fn write_terrain(
        &self,
        base_x: i32,
        base_z: i32,
        heights: &mut HeightMap,
        dense: &mut [u16],
    ) {
        let overworld_quarts = self.is_overworld().then(|| {
            std::array::from_fn::<_, 4, _>(|qx| {
                std::array::from_fn::<_, 4, _>(|qz| {
                    self.overworld_quart_corners(
                        base_x.wrapping_add((qx as i32) * 4),
                        base_z.wrapping_add((qz as i32) * 4),
                    )
                })
            })
        });
        for lx in 0..SECTION_SIZE {
            let x = base_x.wrapping_add(lx);
            let columns: [_; SECTION_SIZE as usize] = std::array::from_fn(|lz| {
                let z = base_z.wrapping_add(lz as i32);
                let column = match &overworld_quarts {
                    Some(quarts) => {
                        self.overworld_column_at(x, z, quarts[(lx as usize) >> 2][lz >> 2])
                    }
                    None => self.column_at(x, z),
                };
                heights[lz][lx as usize] = column.height;
                column
            });
            let lowest = columns.iter().map(|c| c.height).min().unwrap();
            let surface_depth = GRAVEL_MAX_DEPTH.max(SOIL_DEPTH - 1);
            let surface_start = (lowest - surface_depth).max(WORLD_MIN_Y + 1);
            for y in WORLD_MIN_Y + 1..surface_start {
                for lz in 0..SECTION_SIZE {
                    dense[dense_index(lx, y, lz)] = self.stone_at(x, y, base_z.wrapping_add(lz));
                }
            }
            for (lz, mut column) in columns.into_iter().enumerate() {
                if column.height < WORLD_MIN_Y {
                    continue;
                }
                let lz = lz as i32;
                dense[dense_index(lx, WORLD_MIN_Y, lz)] = self.materials.bedrock;
                for y in surface_start..=column.height {
                    dense[dense_index(lx, y, lz)] = column.block_at(y);
                }
            }
        }
    }

    #[inline]
    pub(super) fn stone_at(&self, x: i32, y: i32, z: i32) -> u16 {
        let m = &self.materials;
        if y < IRON_MAX_Y && ore_hash(self.seed, x, y, z, IRON_SALT).is_multiple_of(IRON_ODDS) {
            return m.iron_ore;
        }
        if y < COAL_MAX_Y && ore_hash(self.seed, x, y, z, COAL_SALT).is_multiple_of(COAL_ODDS) {
            return m.coal_ore;
        }
        m.stone
    }
}

impl TerrainColumn<'_> {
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
        if depth == 0 || (self.cover == m.stone && depth < SOIL_DEPTH) {
            return self.cover;
        }
        if (self.cover == m.sand || self.cover == m.gravel) && depth < SOIL_DEPTH {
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
            return self.cover;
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
        p.stone_at(self.x, y, self.z)
    }
}
