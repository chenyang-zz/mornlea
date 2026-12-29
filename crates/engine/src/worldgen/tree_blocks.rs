use super::biomes::TreeArchetype;
use super::*;
use crate::native::contracts::world::TreeSpecies;

pub(crate) const TREE_BLOCKS_INPUT_BYTES: usize = 28;
pub(crate) const TREE_BLOCKS_LAYOUT: u32 = 1;
pub(crate) const TREE_BLOCKS_RECORD_BYTES: usize = 8;
pub(crate) const TREE_BLOCKS_COUNT_BYTES: usize = 4;
pub(crate) const TREE_BLOCKS_MAX_OUTPUT_BYTES: usize =
    TREE_BLOCKS_COUNT_BYTES + TREE_BLOCKS_MAX_RECORDS * TREE_BLOCKS_RECORD_BYTES;
const TREE_BLOCKS_MAX_ROOT_Y: i32 = WORLD_MAX_Y - 9;

pub(crate) const SPECIES_TREE_MAX_ROOT_Y: i32 = WORLD_MAX_Y - 15;
pub(crate) const SPECIES_TREE_RADIUS: i32 = 4;
pub(crate) const SPECIES_TREE_MAX_RECORDS: usize = 256;
const SPECIES_TREE_SALT: u64 = 0x5350_4543_5452_4545;

pub(crate) struct TreeBlocksRequest {
    pub seed: i64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

pub(crate) struct SpeciesTreeBlocksRequest {
    pub seed: i64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub species: TreeSpecies,
    pub log_block: u16,
    pub leaves_block: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TreeBlock {
    pub dx: i8,
    pub dy: i8,
    pub dz: i8,
    pub block: u16,
}

pub(crate) fn parse_tree_blocks_input(bytes: &[u8]) -> Option<TreeBlocksRequest> {
    if bytes.len() != TREE_BLOCKS_INPUT_BYTES
        || &bytes[0..4] != b"MTB1"
        || read_u32(bytes, 4) != TREE_BLOCKS_LAYOUT
    {
        return None;
    }
    let request = TreeBlocksRequest {
        seed: read_i64(bytes, 8),
        x: read_i32(bytes, 16),
        y: read_i32(bytes, 20),
        z: read_i32(bytes, 24),
    };
    let neighborhood_fits = request.x.checked_add(2).is_some()
        && request.x.checked_sub(2).is_some()
        && request.z.checked_add(2).is_some()
        && request.z.checked_sub(2).is_some();
    let fits_world_height = (WORLD_MIN_Y..=TREE_BLOCKS_MAX_ROOT_Y).contains(&request.y);
    (neighborhood_fits && fits_world_height).then_some(request)
}

fn runtime_oak_tree(request: &TreeBlocksRequest) -> OakTree {
    let hash = ore_hash(
        request.seed,
        request.x,
        request.y,
        request.z,
        TREE_BLOCKS_SALT,
    );
    OakTree {
        root_x: request.x,
        root_y: request.y,
        root_z: request.z,
        height: (5 + hash % 3) as i32,
        fluffy: (hash >> 3) & 1 == 1,
        rare: false,
        branch_count: 0,
        branch_dir: [0, 0],
    }
}

pub(crate) fn visit_tree_blocks(
    request: &TreeBlocksRequest,
    mut emit: impl FnMut(TreeBlock) -> bool,
) -> Option<usize> {
    let tree = runtime_oak_tree(request);
    let materials = Materials::RUNTIME_TREE;
    let mut count = 0;
    for dy in 0..=tree.height + 1 {
        for dz in -2..=2 {
            for dx in -2..=2 {
                let block = oak_tree_block_at(
                    &tree,
                    &materials,
                    request.x + dx,
                    request.y + dy,
                    request.z + dz,
                );
                if block == materials.air {
                    continue;
                }
                if count == TREE_BLOCKS_MAX_RECORDS {
                    return None;
                }
                let item = TreeBlock {
                    dx: dx as i8,
                    dy: dy as i8,
                    dz: dz as i8,
                    block,
                };
                if !emit(item) {
                    return None;
                }
                count += 1;
            }
        }
    }
    Some(count)
}

fn runtime_species_tree(request: &SpeciesTreeBlocksRequest) -> GeneratedTree {
    let salt = SPECIES_TREE_SALT ^ (u64::from(request.species as u8).wrapping_mul(0x9E37_79B9));
    let hash = ore_hash(request.seed, request.x, request.y, request.z, salt);
    let (archetype, height, fluffy, branch_count, branch_dir) = match request.species {
        TreeSpecies::Oak => (
            TreeArchetype::Oak,
            (5 + hash % 3) as i32,
            (hash >> 3) & 1 == 1,
            0,
            [0, 0],
        ),
        TreeSpecies::Birch => (
            TreeArchetype::Birch,
            (6 + hash % 3) as i32,
            false,
            0,
            [0, 0],
        ),
        TreeSpecies::Spruce => (
            TreeArchetype::Conifer,
            (7 + hash % 4) as i32,
            false,
            0,
            [0, 0],
        ),
        TreeSpecies::Jungle => (
            TreeArchetype::Jungle,
            (7 + hash % 5) as i32,
            (hash >> 4) & 1 == 1,
            0,
            [0, 0],
        ),
        TreeSpecies::Acacia => {
            let vertical = (3 + ((hash >> 3) & 1)) as i32;
            let lean_dir = ((hash >> 5) & 3) as u8;
            let has_fork = u8::from(((hash >> 7) & 1) == 1);
            let fork_dir = (lean_dir + 1 + (((hash >> 8) % 3) as u8)) & 3;
            (
                TreeArchetype::Acacia,
                vertical + 2,
                false,
                has_fork,
                [lean_dir, fork_dir],
            )
        }
    };
    GeneratedTree {
        archetype,
        wood: TreeWood {
            log: request.log_block,
            leaves: request.leaves_block,
        },
        oak: OakTree {
            root_x: request.x,
            root_y: request.y,
            root_z: request.z,
            height,
            fluffy,
            rare: false,
            branch_count,
            branch_dir,
        },
    }
}

pub(crate) fn visit_species_tree_blocks(
    request: &SpeciesTreeBlocksRequest,
    mut emit: impl FnMut(TreeBlock) -> bool,
) -> Option<usize> {
    let tree = runtime_species_tree(request);
    let mut count = 0;
    for dy in 0..=tree.oak.height + 1 {
        for dz in -SPECIES_TREE_RADIUS..=SPECIES_TREE_RADIUS {
            for dx in -SPECIES_TREE_RADIUS..=SPECIES_TREE_RADIUS {
                let block = tree_block_at(&tree, 0, request.x + dx, request.y + dy, request.z + dz);
                if block == 0 {
                    continue;
                }
                if count == SPECIES_TREE_MAX_RECORDS {
                    return None;
                }
                let item = TreeBlock {
                    dx: dx as i8,
                    dy: dy as i8,
                    dz: dz as i8,
                    block,
                };
                if !emit(item) {
                    return None;
                }
                count += 1;
            }
        }
    }
    Some(count)
}

pub(crate) fn tree_blocks(request: &TreeBlocksRequest) -> Option<Vec<TreeBlock>> {
    let mut records = Vec::with_capacity(TREE_BLOCKS_MAX_RECORDS);
    let count = visit_tree_blocks(request, |record| {
        records.push(record);
        true
    })?;
    debug_assert_eq!(records.len(), count);
    Some(records)
}

pub(crate) fn encode_tree_blocks(records: &[TreeBlock], out: &mut [u8]) {
    debug_assert_eq!(
        out.len(),
        TREE_BLOCKS_COUNT_BYTES + records.len() * TREE_BLOCKS_RECORD_BYTES
    );
    out[0..4].copy_from_slice(&(records.len() as u32).to_le_bytes());
    for (index, record) in records.iter().enumerate() {
        let offset = TREE_BLOCKS_COUNT_BYTES + index * TREE_BLOCKS_RECORD_BYTES;
        out[offset] = record.dx as u8;
        out[offset + 1] = record.dy as u8;
        out[offset + 2] = record.dz as u8;
        out[offset + 3] = 0;
        out[offset + 4..offset + 6].copy_from_slice(&record.block.to_le_bytes());
        out[offset + 6..offset + 8].fill(0);
    }
}
