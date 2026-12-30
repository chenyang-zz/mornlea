use super::biomes::{CoreBiome, SurfaceStyle, swamp_blend};
use super::*;

#[derive(Clone, Copy)]
enum ColumnSurface {
    LegacyBase,
    Overworld(SurfaceStyle),
    Flat,
}

pub(crate) struct TerrainColumn<'a> {
    params: &'a WorldgenParams,
    x: i32,
    z: i32,
    pub(crate) height: i32,
    pub(crate) biome: CoreBiome,
    surface: ColumnSurface,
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
        let (height, biome, surface, cover) = match self.preset {
            TerrainPreset::Overworld { .. } => {
                let surface =
                    overworld_surface.unwrap_or_else(|| climate::surface(self.seed, x, z));
                let height = self.overworld_height(surface, wx, wz);
                let biome = self.overworld_core_biome_at_block_clamped(x, height, z);
                let style = biome.rule().surface;
                let cover = self.overworld_cover(style, surface, height, x, z);
                (height, biome, ColumnSurface::Overworld(style), cover)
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
                (height, CoreBiome::Plains, ColumnSurface::LegacyBase, cover)
            }
            TerrainPreset::Depths { .. } => (
                WORLD_MAX_Y - 1,
                CoreBiome::Plains,
                ColumnSurface::LegacyBase,
                m.bedrock,
            ),
            TerrainPreset::Flat { .. } => (
                flat::FLAT_SURFACE_Y,
                CoreBiome::Plains,
                ColumnSurface::Flat,
                m.grass,
            ),
        };
        TerrainColumn {
            params: self,
            x,
            z,
            height,
            biome,
            surface,
            cover,
            clay: None,
            gravel: None,
        }
    }

    fn overworld_cover(
        &self,
        style: SurfaceStyle,
        surface: climate::Surface,
        height: i32,
        x: i32,
        z: i32,
    ) -> u16 {
        let m = &self.materials;
        let (wx, wz) = (f64::from(x), f64::from(z));
        let submerged_bed = || {
            if height < OVERWORLD_WATER_TOP - SOIL_DEPTH {
                m.gravel
            } else {
                m.sand
            }
        };
        match style {
            SurfaceStyle::DesertSand | SurfaceStyle::BeachSand => m.sand,
            SurfaceStyle::OceanBed => submerged_bed(),
            SurfaceStyle::Mountains => {
                if height >= 108 {
                    m.snow
                } else if height >= 92 || surface.erosion < -0.32 {
                    let scree = self.noise_at(
                        f64::from(x.wrapping_add(GRAVEL_NOISE_OFFSET_X)) * GRAVEL_NOISE_SCALE,
                        f64::from(z.wrapping_add(GRAVEL_NOISE_OFFSET_Z)) * GRAVEL_NOISE_SCALE,
                    );
                    if scree > 0.12 { m.gravel } else { m.stone }
                } else if height <= OVERWORLD_WATER_TOP {
                    submerged_bed()
                } else {
                    m.grass
                }
            }
            SurfaceStyle::SnowyPlains => {
                if height <= OVERWORLD_WATER_TOP {
                    submerged_bed()
                } else if height >= 76 && self.noise_at(wx / 24.0 + 1.3, wz / 24.0 - 0.7) > 0.0 {
                    m.snow
                } else {
                    m.grass
                }
            }
            SurfaceStyle::Taiga => {
                if height <= OVERWORLD_WATER_TOP {
                    submerged_bed()
                } else {
                    let floor = self.noise_at(wx / 18.0 + 3.1, wz / 18.0 - 2.7);
                    if floor > 0.34 {
                        m.gravel
                    } else if floor < -0.34 {
                        m.dirt
                    } else {
                        m.grass
                    }
                }
            }
            SurfaceStyle::Swamp => {
                if height <= OVERWORLD_WATER_TOP {
                    let clay = self.noise_at(
                        f64::from(x.wrapping_add(CLAY_NOISE_OFFSET_X)) * CLAY_NOISE_SCALE,
                        f64::from(z.wrapping_add(CLAY_NOISE_OFFSET_Z)) * CLAY_NOISE_SCALE,
                    );
                    if clay > 0.05 { m.clay } else { m.dirt }
                } else {
                    m.grass
                }
            }
            SurfaceStyle::Grass => {
                if height <= OVERWORLD_WATER_TOP {
                    submerged_bed()
                } else {
                    m.grass
                }
            }
        }
    }

    fn overworld_height(&self, surface: climate::Surface, x: f64, z: f64) -> i32 {
        let inland_lift = 4. * ((surface.continents + 0.19) / 0.22).clamp(0., 1.);
        let ground = surface.reference_y() + inland_lift;
        let relief = (-surface.erosion * 1.5).clamp(0., 1.);
        let detail = self.noise_at(x / 32. + 0.5, z / 32. + 0.25)
            + 0.35 * self.noise_at(x / 11. - 0.25, z / 11. + 0.5);
        let base_height = ground + (3. + 14. * relief) * detail as f32;
        let blend = swamp_blend(surface);
        let height = if blend > 0.0 {
            let pool = self.noise_at(x / 20. - 0.3, z / 20. + 0.7) as f32;
            let swamp_height = (62.3 + 3.6 * pool).clamp(61.0, 65.0);
            base_height + blend * (swamp_height - base_height)
        } else {
            base_height
        };
        (height.round() as i32).clamp(WORLD_MIN_Y + 1, WORLD_MAX_Y - 1)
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
        match self.preset {
            TerrainPreset::Depths { .. } => self.depths_block_at(x, y, z),
            TerrainPreset::Flat { .. } => self.flat_block_at(y),
            TerrainPreset::Overworld {
                lava, underground, ..
            } => self.overworld_terrain_block_at(x, y, z, lava, underground),
            TerrainPreset::Base => self.column_at(x, z).block_at(y),
        }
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
        if let TerrainPreset::Overworld { underground, .. } = self.preset {
            return ores::overworld_rock_at(self.seed, x, y, z, m.stone, underground.deepslate);
        }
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
    fn has_clay(&mut self) -> bool {
        let p = self.params;
        let x = self.x;
        let z = self.z;
        *self.clay.get_or_insert_with(|| {
            p.noise_at(
                f64::from(x.wrapping_add(CLAY_NOISE_OFFSET_X)) * CLAY_NOISE_SCALE,
                f64::from(z.wrapping_add(CLAY_NOISE_OFFSET_Z)) * CLAY_NOISE_SCALE,
            ) > CLAY_NOISE_THRESHOLD
        })
    }

    #[inline]
    fn has_gravel(&mut self) -> bool {
        let p = self.params;
        let x = self.x;
        let z = self.z;
        *self.gravel.get_or_insert_with(|| {
            p.noise_at(
                f64::from(x.wrapping_add(GRAVEL_NOISE_OFFSET_X)) * GRAVEL_NOISE_SCALE,
                f64::from(z.wrapping_add(GRAVEL_NOISE_OFFSET_Z)) * GRAVEL_NOISE_SCALE,
            ) > GRAVEL_NOISE_THRESHOLD
        })
    }

    #[inline]
    fn legacy_base_block_at(&mut self, y: i32, base: u16, depth: i32) -> u16 {
        let p = self.params;
        let m = &p.materials;
        if depth == 0 || (self.cover == m.stone && depth < SOIL_DEPTH) {
            return self.cover;
        }
        if (self.cover == m.sand || self.cover == m.gravel) && depth < SOIL_DEPTH {
            if depth >= 2 && self.has_clay() {
                return m.clay;
            }
            return self.cover;
        }
        if base != m.stone {
            return base;
        }
        if depth <= GRAVEL_MAX_DEPTH && self.has_gravel() {
            return m.gravel;
        }
        p.stone_at(self.x, y, self.z)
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
        let style = match self.surface {
            ColumnSurface::Flat => return p.flat_block_at(y),
            ColumnSurface::LegacyBase => return self.legacy_base_block_at(y, base, depth),
            ColumnSurface::Overworld(style) => style,
        };

        if depth == 0 {
            return self.cover;
        }
        if depth < SOIL_DEPTH {
            return match style {
                SurfaceStyle::DesertSand => m.sand,
                SurfaceStyle::BeachSand => {
                    if depth >= 2 && self.has_clay() {
                        m.clay
                    } else {
                        m.sand
                    }
                }
                SurfaceStyle::OceanBed => {
                    if self.cover == m.sand && depth >= 2 && self.has_clay() {
                        m.clay
                    } else {
                        self.cover
                    }
                }
                SurfaceStyle::Mountains => {
                    if self.cover == m.snow || self.cover == m.stone {
                        m.stone
                    } else if self.cover == m.gravel {
                        m.gravel
                    } else if self.cover == m.sand {
                        if depth >= 2 && self.has_clay() {
                            m.clay
                        } else {
                            m.sand
                        }
                    } else {
                        m.dirt
                    }
                }
                SurfaceStyle::Swamp => {
                    if self.cover == m.clay || (depth >= 2 && self.has_clay()) {
                        m.clay
                    } else {
                        m.dirt
                    }
                }
                SurfaceStyle::SnowyPlains | SurfaceStyle::Taiga | SurfaceStyle::Grass => {
                    if self.height <= OVERWORLD_WATER_TOP {
                        if self.cover == m.sand && depth >= 2 && self.has_clay() {
                            m.clay
                        } else {
                            self.cover
                        }
                    } else {
                        m.dirt
                    }
                }
            };
        }

        if style == SurfaceStyle::DesertSand
            && depth < SOIL_DEPTH + 4
            && let TerrainPreset::Overworld { underground, .. } = p.preset
        {
            return underground.sandstone;
        }
        if style != SurfaceStyle::DesertSand && depth <= GRAVEL_MAX_DEPTH && self.has_gravel() {
            return m.gravel;
        }
        p.stone_at(self.x, y, self.z)
    }
}
