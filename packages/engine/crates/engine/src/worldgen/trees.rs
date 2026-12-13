use super::*;

/// 候选橡树:根方块世界坐标、树干高度与哈希确定的形态特征。
///
/// `fluffy` 只对普通树有意义(珍异树恒为球状大冠);`branch_count` 为 0
/// 表示无分杈(全部普通树),珍异树取 1..2;`branch_dir` 的两个方向编码按
/// `branch_offset` 解释,第二条分杈不存在时其方向位被忽略。
pub(super) struct OakTree {
    pub(super) root_x: i32,
    pub(super) root_y: i32,
    pub(super) root_z: i32,
    pub(super) height: i32,
    pub(super) fluffy: bool,
    pub(super) rare: bool,
    pub(super) branch_count: u8,
    pub(super) branch_dir: [u8; 2],
}

/// 分杈方向编码的水平偏移:0/+X、1/−X、2/+Z、3/−Z。
///
/// 位域外的取值不可能出现(调用方只传入哈希低两位);`& 3` 是防御性收敛,
/// 保证越界输入仍映射到合法水平方向而不是 panic。
pub(super) fn branch_offset(dir: u8) -> (i32, i32) {
    match dir & 3 {
        0 => (1, 0),
        1 => (-1, 0),
        2 => (0, 1),
        _ => (0, -1),
    }
}

/// 树形在指定世界坐标的方块,树干优先于树叶,与 Go `oakTreeBlockAt` 一致。
///
/// 普通树冠是冻结的四层:顶下两层去角 5×5、顶层满 3×3、顶上一层十字;
/// 蓬松档在顶上再加一层去角 3×3(3×3 去角后恰为十字,形状与顶上层同)。
/// 珍异大冠是以树干顶为中心的多层去角方形叠加:底宽层去角 7×7、中层满
/// 5×5、上层满 3×3、顶十字,旁侧突出主干 3 格。分杈是横向原木段,第 `i`
/// 条长在顶下 `4 + i` 层、从主干向 `branch_dir[i]` 方向伸 3 格;分杈与树干
/// 同为原木优先级,但是否落笔由调用方按原始空气过滤(见 `apply_oak_trees`
/// 与 `base_block_at`),本函数只做形状判定。
pub(super) fn oak_tree_block_at(tree: &OakTree, m: &Materials, x: i32, y: i32, z: i32) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return m.air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return m.oak_log;
    }
    for i in 0..tree.branch_count {
        // 第 `i` 条分杈长在顶下 `4 + i` 层:顺轴投影 1..=3、侧偏为零才命中,
        // 对角格天然被排除,分杈是严格的横向单列。
        let (dx, dz) = branch_offset(tree.branch_dir[i as usize]);
        if y != top_y - 4 - i32::from(i) {
            continue;
        }
        let along = x
            .wrapping_sub(tree.root_x)
            .wrapping_mul(dx)
            .wrapping_add(z.wrapping_sub(tree.root_z).wrapping_mul(dz));
        let side = z
            .wrapping_sub(tree.root_z)
            .wrapping_mul(dx)
            .wrapping_sub(x.wrapping_sub(tree.root_x).wrapping_mul(dz));
        if (1..=3).contains(&along) && side == 0 {
            return m.oak_log;
        }
    }
    let dx = x.wrapping_sub(tree.root_x).abs();
    let dz = z.wrapping_sub(tree.root_z).abs();
    // Pointwise probe queries may hand in a Y outside the world range before
    // any layer guard runs; wrapping subtraction keeps debug overflow checks
    // quiet and mirrors Go int32 wrap semantics, so extreme Y simply misses
    // every crown layer and resolves to air.
    if tree.rare {
        return match y.wrapping_sub(top_y) {
            -3 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => m.leaves,
            -2 | -1 if dx <= 3 && dz <= 3 && !(dx == 3 && dz == 3) => m.leaves,
            0 if dx <= 2 && dz <= 2 => m.leaves,
            1 if dx <= 1 && dz <= 1 => m.leaves,
            2 if dx + dz <= 1 => m.leaves,
            _ => m.air,
        };
    }
    match y.wrapping_sub(top_y) {
        -2 | -1 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => m.leaves,
        0 if dx <= 1 && dz <= 1 => m.leaves,
        1 if dx + dz <= 1 => m.leaves,
        2 if tree.fluffy && dx + dz <= 1 => m.leaves,
        _ => m.air,
    }
}

impl WorldgenParams {
    /// The root must stand on grass and the crown must fit in the world.
    /// Only the trunk needs clear space. Obstructed branches are clipped on placement.
    pub(super) fn oak_tree_for_cell(&self, cell_x: i32, cell_z: i32) -> Option<OakTree> {
        let hash = ore_hash(self.seed, cell_x, 0, cell_z, OAK_TREE_SALT);
        let (x, z) = self.oak_root(cell_x, cell_z, hash)?;
        let rare = ((hash >> 14) & 0xFF) < 21;
        let height = if rare {
            (8 + ((hash >> 23) & 7) % 5) as i32
        } else {
            (5 + ((hash >> 7) & 0x7F) % 3) as i32
        };
        let fluffy = !rare && (hash >> 22) & 1 == 1;
        let branch_count = if rare {
            (1 + ((hash >> 26) & 1)) as u8
        } else {
            0
        };
        let branch_dir = [((hash >> 27) & 3) as u8, ((hash >> 29) & 3) as u8];
        let mut column = self.column_at(x, z);
        let root_y = column.height + 1;
        if column.surface_block() != self.materials.grass || root_y + height + 1 >= WORLD_MAX_Y {
            return None;
        }
        for y in root_y..root_y + height {
            if column.block_at(y) != self.materials.air {
                return None;
            }
        }
        Some(OakTree {
            root_x: x,
            root_y,
            root_z: z,
            height,
            fluffy,
            rare,
            branch_count,
            branch_dir,
        })
    }

    pub(super) fn tree_block_at(&self, x: i32, y: i32, z: i32) -> (u16, i32) {
        let mut top = WORLD_MIN_Y - 1;
        let m = self.materials;
        let mut leaf = false;
        for cell_z in self.oak_cells(z, 1) {
            for cell_x in self.oak_cells(x, 1) {
                let Some(tree) = self.oak_tree_for_cell(cell_x, cell_z) else {
                    continue;
                };
                let block = oak_tree_block_at(&tree, &self.materials, x, y, z);
                if block == m.oak_log {
                    return (m.oak_log, y);
                }
                if block == m.leaves {
                    leaf = true;
                }
                if self.is_overworld() {
                    // A point probe needs the highest canopy at this X/Z even
                    // when the requested cell is in a gap below the leaves.
                    let last = tree.root_y + tree.height + 1;
                    for ty in (tree.root_y.max(top + 1)..=last).rev() {
                        if oak_tree_block_at(&tree, &m, x, ty, z) != m.air {
                            top = ty;
                            break;
                        }
                    }
                }
            }
        }
        (if leaf { m.leaves } else { m.air }, top)
    }

    pub(super) fn apply_oak_trees(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        dense: &mut [u16],
        tops: &mut HeightMap,
    ) {
        let m = self.materials;
        let base_x = chunk_x.wrapping_shl(SECTION_SHIFT);
        let base_z = chunk_z.wrapping_shl(SECTION_SHIFT);
        for cell_z in self.oak_cells(base_z, SECTION_SIZE) {
            for cell_x in self.oak_cells(base_x, SECTION_SIZE) {
                let Some(tree) = self.oak_tree_for_cell(cell_x, cell_z) else {
                    continue;
                };
                let span = |root: i32, base: i32| {
                    let local = root - base;
                    (local - vegetation::CROWN_RADIUS).max(0)
                        ..=(local + vegetation::CROWN_RADIUS).min(SECTION_SIZE - 1)
                };
                for y in tree.root_y..=tree.root_y + tree.height + 1 {
                    for lz in span(tree.root_z, base_z) {
                        for lx in span(tree.root_x, base_x) {
                            let block = oak_tree_block_at(&tree, &m, base_x + lx, y, base_z + lz);
                            if block == m.air {
                                continue;
                            }
                            let index = dense_index(lx, y, lz);
                            let current = dense[index];
                            if current == m.air || (current == m.leaves && block == m.oak_log) {
                                dense[index] = block;
                                let top = &mut tops[lz as usize][lx as usize];
                                *top = (*top).max(y);
                            }
                        }
                    }
                }
            }
        }
    }
}
