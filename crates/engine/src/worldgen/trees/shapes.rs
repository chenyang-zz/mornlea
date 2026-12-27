use super::super::biomes::TreeArchetype;
use super::super::{Materials, WORLD_MAX_Y, WORLD_MIN_Y, vegetation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::worldgen) struct TreeWood {
    pub(in crate::worldgen) log: u16,
    pub(in crate::worldgen) leaves: u16,
}

pub(in crate::worldgen) struct OakTree {
    pub(in crate::worldgen) root_x: i32,
    pub(in crate::worldgen) root_y: i32,
    pub(in crate::worldgen) root_z: i32,
    pub(in crate::worldgen) height: i32,
    pub(in crate::worldgen) fluffy: bool,
    pub(in crate::worldgen) rare: bool,
    pub(in crate::worldgen) branch_count: u8,
    pub(in crate::worldgen) branch_dir: [u8; 2],
}

pub(in crate::worldgen) struct GeneratedTree {
    pub(in crate::worldgen) archetype: TreeArchetype,
    pub(in crate::worldgen) wood: TreeWood,
    pub(in crate::worldgen) oak: OakTree,
}

pub(in crate::worldgen) fn branch_offset(dir: u8) -> (i32, i32) {
    match dir & 3 {
        0 => (1, 0),
        1 => (-1, 0),
        2 => (0, 1),
        _ => (0, -1),
    }
}

pub(in crate::worldgen) fn oak_tree_block_at(
    tree: &OakTree,
    m: &Materials,
    x: i32,
    y: i32,
    z: i32,
) -> u16 {
    oak_tree_block_with_wood(
        tree,
        TreeWood {
            log: m.oak_log,
            leaves: m.leaves,
        },
        m.air,
        x,
        y,
        z,
    )
}

fn oak_tree_block_with_wood(
    tree: &OakTree,
    wood: TreeWood,
    air: u16,
    x: i32,
    y: i32,
    z: i32,
) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return wood.log;
    }
    for i in 0..tree.branch_count {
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
            return wood.log;
        }
    }
    let dx = x.wrapping_sub(tree.root_x).abs();
    let dz = z.wrapping_sub(tree.root_z).abs();
    if tree.rare {
        return match y.wrapping_sub(top_y) {
            -3 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => wood.leaves,
            -2 | -1 if dx <= 3 && dz <= 3 && !(dx == 3 && dz == 3) => wood.leaves,
            0 if dx <= 2 && dz <= 2 => wood.leaves,
            1 if dx <= 1 && dz <= 1 => wood.leaves,
            2 if dx + dz <= 1 => wood.leaves,
            _ => air,
        };
    }
    match y.wrapping_sub(top_y) {
        -2 | -1 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => wood.leaves,
        0 if dx <= 1 && dz <= 1 => wood.leaves,
        1 if dx + dz <= 1 => wood.leaves,
        2 if tree.fluffy && dx + dz <= 1 => wood.leaves,
        _ => air,
    }
}

fn birch_tree_block_at(tree: &OakTree, wood: TreeWood, air: u16, x: i32, y: i32, z: i32) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return wood.log;
    }
    let dx = x.wrapping_sub(tree.root_x).abs();
    let dz = z.wrapping_sub(tree.root_z).abs();
    match y.wrapping_sub(top_y) {
        -2 if dx + dz <= 2 => wood.leaves,
        -1 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => wood.leaves,
        0 if dx <= 1 && dz <= 1 => wood.leaves,
        1 if dx + dz <= 1 => wood.leaves,
        2 if dx == 0 && dz == 0 => wood.leaves,
        _ => air,
    }
}

fn conifer_tree_block_at(tree: &OakTree, wood: TreeWood, air: u16, x: i32, y: i32, z: i32) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return wood.log;
    }
    if y < tree.root_y + 2 {
        return air;
    }
    let dx = x.wrapping_sub(tree.root_x).abs();
    let dz = z.wrapping_sub(tree.root_z).abs();
    match y.wrapping_sub(top_y) {
        2 | 1 if dx == 0 && dz == 0 => wood.leaves,
        0 if dx + dz <= 1 => wood.leaves,
        -1 if dx <= 1 && dz <= 1 => wood.leaves,
        -2 if dx + dz <= 1 => wood.leaves,
        -3 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => wood.leaves,
        -4 if dx <= 1 && dz <= 1 => wood.leaves,
        -5 if dx <= 3 && dz <= 3 && dx + dz <= 4 => wood.leaves,
        -6 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => wood.leaves,
        -7 if dx <= 3 && dz <= 3 && dx + dz <= 4 => wood.leaves,
        _ => air,
    }
}

fn swamp_oak_tree_block_at(
    tree: &OakTree,
    wood: TreeWood,
    air: u16,
    x: i32,
    y: i32,
    z: i32,
) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return wood.log;
    }
    if y < tree.root_y + 2 {
        return air;
    }
    let dx = x.wrapping_sub(tree.root_x).abs();
    let dz = z.wrapping_sub(tree.root_z).abs();
    if dx > vegetation::BASE_CROWN_RADIUS || dz > vegetation::BASE_CROWN_RADIUS {
        return air;
    }
    match y.wrapping_sub(top_y) {
        1 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => wood.leaves,
        0 | -1 if dx <= 3 && dz <= 3 && !(dx == 3 && dz == 3) => wood.leaves,
        -2 if (dx == 3 || dz == 3)
            && !(dx == 3 && dz == 3)
            && ((x.wrapping_mul(31) ^ z.wrapping_mul(17) ^ tree.root_x) & 1 == 0) =>
        {
            wood.leaves
        }
        _ => air,
    }
}

fn jungle_tree_block_at(tree: &OakTree, wood: TreeWood, air: u16, x: i32, y: i32, z: i32) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return wood.log;
    }
    if y < tree.root_y + 3 {
        return air;
    }
    let dx = x.wrapping_sub(tree.root_x).abs();
    let dz = z.wrapping_sub(tree.root_z).abs();
    if tree.fluffy || tree.height >= 9 {
        return match y.wrapping_sub(top_y) {
            -3 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => wood.leaves,
            -2 if dx <= 3 && dz <= 3 && dx + dz <= 4 => wood.leaves,
            -1 if dx <= 3 && dz <= 3 && !(dx == 3 && dz == 3) => wood.leaves,
            0 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => wood.leaves,
            1 if dx <= 2 && dz <= 2 && dx + dz <= 3 => wood.leaves,
            2 if dx <= 1 && dz <= 1 => wood.leaves,
            _ => air,
        };
    }
    match y.wrapping_sub(top_y) {
        -3 if dx + dz <= 2 => wood.leaves,
        -2 | -1 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => wood.leaves,
        0 if dx <= 2 && dz <= 2 && dx + dz <= 3 => wood.leaves,
        1 if dx <= 1 && dz <= 1 => wood.leaves,
        2 if dx + dz <= 1 => wood.leaves,
        _ => air,
    }
}

fn acacia_umbrella_leaf(x: i32, y: i32, z: i32, tip_x: i32, tip_y: i32, tip_z: i32) -> bool {
    let dx = x.wrapping_sub(tip_x).abs();
    let dz = z.wrapping_sub(tip_z).abs();
    match y.wrapping_sub(tip_y) {
        0 => dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2),
        1 => dx <= 1 && dz <= 1,
        _ => false,
    }
}

/// Evaluates an acacia tree adapted from Horizon's forking trunk and flat umbrella canopy.
///
/// The trunk rises `3..=4` vertical blocks and leans 2 diagonal blocks along `branch_dir[0]`,
/// with an optional secondary fork along `branch_dir[1]`. Every block stays within
/// `OVERWORLD_CROWN_RADIUS` (`4`) horizontally from the root.
fn acacia_tree_block_at(tree: &OakTree, wood: TreeWood, air: u16, x: i32, y: i32, z: i32) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return air;
    }
    let vertical = (tree.height - 2).clamp(3, 4);
    let (lx, lz) = branch_offset(tree.branch_dir[0]);
    let tip_x = tree.root_x.wrapping_add(lx * 2);
    let tip_y = tree.root_y + vertical + 1;
    let tip_z = tree.root_z.wrapping_add(lz * 2);

    if x == tree.root_x && z == tree.root_z && (tree.root_y..tree.root_y + vertical).contains(&y) {
        return wood.log;
    }
    if (y == tree.root_y + vertical
        && x == tree.root_x.wrapping_add(lx)
        && z == tree.root_z.wrapping_add(lz))
        || (y == tip_y && x == tip_x && z == tip_z)
    {
        return wood.log;
    }
    let fork = tree.branch_count > 0;
    let (fx, fz) = branch_offset(tree.branch_dir[1]);
    let fork_y = tree.root_y + vertical - 1;
    let ftip_x = tree.root_x.wrapping_add(fx * 2);
    let ftip_y = fork_y + 1;
    let ftip_z = tree.root_z.wrapping_add(fz * 2);
    if fork
        && ((y == fork_y && x == tree.root_x.wrapping_add(fx) && z == tree.root_z.wrapping_add(fz))
            || (y == ftip_y && x == ftip_x && z == ftip_z))
    {
        return wood.log;
    }
    if acacia_umbrella_leaf(x, y, z, tip_x, tip_y, tip_z)
        || (fork && acacia_umbrella_leaf(x, y, z, ftip_x, ftip_y, ftip_z))
    {
        return wood.leaves;
    }
    air
}

pub(in crate::worldgen) fn tree_block_at(
    tree: &GeneratedTree,
    air: u16,
    x: i32,
    y: i32,
    z: i32,
) -> u16 {
    match tree.archetype {
        TreeArchetype::Oak => oak_tree_block_with_wood(&tree.oak, tree.wood, air, x, y, z),
        TreeArchetype::Birch => birch_tree_block_at(&tree.oak, tree.wood, air, x, y, z),
        TreeArchetype::Conifer => conifer_tree_block_at(&tree.oak, tree.wood, air, x, y, z),
        TreeArchetype::SwampOak => swamp_oak_tree_block_at(&tree.oak, tree.wood, air, x, y, z),
        TreeArchetype::Jungle => jungle_tree_block_at(&tree.oak, tree.wood, air, x, y, z),
        TreeArchetype::Acacia => acacia_tree_block_at(&tree.oak, tree.wood, air, x, y, z),
        TreeArchetype::None => air,
    }
}
