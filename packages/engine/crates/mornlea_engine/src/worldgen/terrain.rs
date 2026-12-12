use super::*;

impl WorldgenParams {
    /// 世界坐标 (wx,wz) 处最高实心方块的 Y,与 Go `HeightAt` 一致(不截断上限)。
    pub(crate) fn height_at(&self, wx: i32, wz: i32) -> i32 {
        let n = self.fbm(f64::from(wx) * TERRAIN_SCALE, f64::from(wz) * TERRAIN_SCALE);
        // Go 为 int32(seaLevel + n*terrainAmp):f64 截断向零;高度域远离 i32 界,
        // 截断不饱和。
        (SEA_LEVEL + n * TERRAIN_AMP) as i32
    }

    /// 基础地层判定,与 Go `terrainBlockAt`(自由函数)一致。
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

    /// 自然材料分层(雪/沙/黏土/砂砾),与 Go `naturalBlockAt` 一致。
    ///
    /// 坐标加偏移按 Go int32 补码回绕语义使用 wrapping_add。
    pub(super) fn natural_block_at(&self, x: i32, y: i32, z: i32, height: i32) -> u16 {
        let m = self.materials;
        let base = self.terrain_layer(y, height);
        if base == m.air || base == m.bedrock {
            return base;
        }

        let depth = height - y;
        if depth == 0 && height >= SNOW_LINE {
            return m.snow;
        }
        if height <= SAND_LINE && (0..SOIL_DEPTH).contains(&depth) {
            if depth >= 2
                && self.noise_at(
                    f64::from(x.wrapping_add(CLAY_NOISE_OFFSET_X)) * CLAY_NOISE_SCALE,
                    f64::from(z.wrapping_add(CLAY_NOISE_OFFSET_Z)) * CLAY_NOISE_SCALE,
                ) > CLAY_NOISE_THRESHOLD
            {
                return m.clay;
            }
            return m.sand;
        }
        if base == m.stone
            && depth <= GRAVEL_MAX_DEPTH
            && self.noise_at(
                f64::from(x.wrapping_add(GRAVEL_NOISE_OFFSET_X)) * GRAVEL_NOISE_SCALE,
                f64::from(z.wrapping_add(GRAVEL_NOISE_OFFSET_Z)) * GRAVEL_NOISE_SCALE,
            ) > GRAVEL_NOISE_THRESHOLD
        {
            return m.gravel;
        }
        base
    }

    /// 地层 + 矿石替换,与 Go `generatedBlockAt` 一致:矿石只替换石头,铁优先于煤。
    pub(super) fn generated_block_at(&self, x: i32, y: i32, z: i32, height: i32) -> u16 {
        let m = self.materials;
        let base = self.natural_block_at(x, y, z, height);
        if base != m.stone {
            return base;
        }
        if y < IRON_MAX_Y && ore_hash(self.seed, x, y, z, IRON_SALT).is_multiple_of(IRON_ODDS) {
            return m.iron_ore;
        }
        if y < COAL_MAX_Y && ore_hash(self.seed, x, y, z, COAL_SALT).is_multiple_of(COAL_ODDS) {
            return m.coal_ore;
        }
        base
    }

    /// 单点地形查询,与 Go `TerrainBlockAt` 一致:Y 界外为 air,高度截断到 MaxY−1。
    pub(crate) fn terrain_block_at(&self, x: i32, y: i32, z: i32) -> u16 {
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y) {
            return self.materials.air;
        }
        let mut height = self.height_at(x, z);
        if height >= WORLD_MAX_Y {
            height = WORLD_MAX_Y - 1;
        }
        self.generated_block_at(x, y, z, height)
    }
}
