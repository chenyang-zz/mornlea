use std::collections::{HashMap, VecDeque};

use domain::blocks::{AIR, BlockId, WoodSpecies, block_id, state_of};
use domain::{BlockPos, Dimension};
use engine::native::{
    contracts::world::{SpeciesTreeRequest, TreeBlock, TreeOp, TreeRequest, TreeSpecies},
    tree::NativeTree,
};

use crate::core::{
    contracts::{BlockObservation, BlockWrite, SystemRule},
    state::{AuthorityReadView, TickContext},
};

const OAK_MAX_ROOT_Y: i32 = 311;
const SPECIES_MAX_ROOT_Y: i32 = 305;
const COLUMN_PLANT_MAX_HEIGHT: u8 = 3;
const HORIZONTAL_OFFSETS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

const fn engine_tree_species(species: WoodSpecies) -> TreeSpecies {
    match species {
        WoodSpecies::Oak => TreeSpecies::Oak,
        WoodSpecies::Birch => TreeSpecies::Birch,
        WoodSpecies::Spruce => TreeSpecies::Spruce,
        WoodSpecies::Jungle => TreeSpecies::Jungle,
        WoodSpecies::Acacia => TreeSpecies::Acacia,
    }
}

pub(crate) const fn sapling_max_root_y(sapling_block: u16) -> Option<i32> {
    let Some(id) = block_id(sapling_block) else {
        return None;
    };
    let Some(species) = WoodSpecies::from_sapling_block(id) else {
        return None;
    };
    Some(match species {
        WoodSpecies::Oak => OAK_MAX_ROOT_Y,
        WoodSpecies::Birch | WoodSpecies::Spruce | WoodSpecies::Jungle | WoodSpecies::Acacia => {
            SPECIES_MAX_ROOT_Y
        }
    })
}

fn tree_replaceable(block: u16) -> bool {
    let Some(id) = block_id(block) else {
        return false;
    };
    matches!(
        id,
        BlockId::Air
            | BlockId::ShortGrass
            | BlockId::Fern
            | BlockId::TallGrass
            | BlockId::LargeFern
    ) || id.is_flower()
}

fn tree_leaf_distances(records: &[TreeBlock]) -> Vec<u8> {
    const MAX_LEAF_DISTANCE: u8 = 7;
    const CARDINAL: [[i8; 3]; 6] = [
        [1, 0, 0],
        [-1, 0, 0],
        [0, 1, 0],
        [0, -1, 0],
        [0, 0, 1],
        [0, 0, -1],
    ];
    let mut index_by_offset = HashMap::with_capacity(records.len());
    let mut distances = vec![MAX_LEAF_DISTANCE; records.len()];
    let mut queue = VecDeque::new();
    for (idx, record) in records.iter().enumerate() {
        index_by_offset.insert(record.offset, idx);
        if state_of(record.block).is_some_and(|state| state.block().is_log()) {
            distances[idx] = 0;
            queue.push_back(idx);
        }
    }
    while let Some(idx) = queue.pop_front() {
        let next = distances[idx] + 1;
        if next >= MAX_LEAF_DISTANCE {
            continue;
        }
        let [ox, oy, oz] = records[idx].offset;
        for [dx, dy, dz] in CARDINAL {
            let (Some(nx), Some(ny), Some(nz)) =
                (ox.checked_add(dx), oy.checked_add(dy), oz.checked_add(dz))
            else {
                continue;
            };
            let Some(&nidx) = index_by_offset.get(&[nx, ny, nz]) else {
                continue;
            };
            if distances[nidx] != MAX_LEAF_DISTANCE {
                continue;
            }
            if state_of(records[nidx].block).is_some_and(|state| state.block().is_leaves()) {
                distances[nidx] = next;
                if next + 1 < MAX_LEAF_DISTANCE {
                    queue.push_back(nidx);
                }
            }
        }
    }
    distances
}

fn collect_tree_writes(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    records: &[TreeBlock],
) -> Option<Vec<BlockWrite>> {
    let distances = tree_leaf_distances(records);
    let mut writes = Vec::with_capacity(records.len());
    for (idx, record) in records.iter().enumerate() {
        let (Some(x), Some(y), Some(z)) = (
            pos.x().checked_add(i32::from(record.offset[0])),
            pos.y().checked_add(i32::from(record.offset[1])),
            pos.z().checked_add(i32::from(record.offset[2])),
        ) else {
            return None;
        };
        if !(-64..320).contains(&y) {
            return None;
        }
        let target = BlockPos::new(x, y, z);
        let existing = view.observation(dim, target)?;
        if target != pos && !tree_replaceable(existing.block) {
            return None;
        }
        let block = if let Some(state) = state_of(record.block)
            && state.block().is_leaves()
        {
            state
                .with_leaf_distance(distances[idx])
                .expect("valid leaf distance")
                .id()
        } else {
            record.block
        };
        writes.push(BlockWrite::try_new(existing, block).ok()?);
    }
    Some(writes)
}

pub(crate) fn try_build_species_tree_writes(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    seed: i64,
    sapling_block: u16,
) -> Option<Vec<BlockWrite>> {
    let species = block_id(sapling_block).and_then(WoodSpecies::from_sapling_block)?;
    if species == WoodSpecies::Oak {
        let tree = NativeTree
            .tree_blocks(&TreeRequest {
                seed,
                root: [pos.x(), pos.y(), pos.z()],
            })
            .ok()?;
        return collect_tree_writes(view, dim, pos, tree.records());
    }
    let tree = NativeTree
        .species_tree_blocks(&SpeciesTreeRequest {
            seed,
            root: [pos.x(), pos.y(), pos.z()],
            species: engine_tree_species(species),
            log_block: species.log_block().default_state_id(),
            leaves_block: species.leaves_block().default_state_id(),
        })
        .ok()?;
    collect_tree_writes(view, dim, pos, tree.records())
}

fn column_height_below(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    kind: BlockId,
) -> u8 {
    let mut height = 1u8;
    while height < COLUMN_PLANT_MAX_HEIGHT {
        let Some(y) = pos.y().checked_sub(i32::from(height)) else {
            break;
        };
        if !(-64..320).contains(&y) {
            break;
        }
        if view
            .block(dim, BlockPos::new(pos.x(), y, pos.z()))
            .and_then(block_id)
            == Some(kind)
        {
            height += 1;
        } else {
            break;
        }
    }
    height
}

fn cactus_above_clear(view: &AuthorityReadView<'_>, dim: Dimension, above: BlockPos) -> bool {
    for (dx, dz) in HORIZONTAL_OFFSETS {
        let (Some(nx), Some(nz)) = (above.x().checked_add(dx), above.z().checked_add(dz)) else {
            return false;
        };
        let Some(neighbor) = view.block(dim, BlockPos::new(nx, above.y(), nz)) else {
            return false;
        };
        if world::blocks_cactus_neighbor(neighbor) {
            return false;
        }
    }
    true
}

pub(super) fn settle_column_plant(
    ctx: &mut TickContext<'_>,
    dim: Dimension,
    old: BlockObservation,
    above: BlockPos,
) -> Option<usize> {
    let state = state_of(old.block)?;
    let kind = state.block();
    if !matches!(kind, BlockId::SugarCane | BlockId::Cactus) {
        return None;
    }
    let pos = old.pos;
    if pos.y() >= 319 {
        return Some(0);
    }
    let Some(above_obs) = ctx.read().observation(dim, above) else {
        return Some(0);
    };
    if above_obs.block != AIR {
        return Some(0);
    }
    if column_height_below(&ctx.read(), dim, pos, kind) >= COLUMN_PLANT_MAX_HEIGHT {
        return Some(0);
    }
    let age = state.age().unwrap_or(0);
    if age < 15 {
        let next = state.with_age(age + 1)?.id();
        return Some(usize::from(super::write(ctx, old, next)));
    }
    let reset = state.with_age(0)?.id();
    if kind == BlockId::Cactus && !cactus_above_clear(&ctx.read(), dim, above) {
        return Some(usize::from(super::write(ctx, old, reset)));
    }
    let (Ok(cur_write), Ok(above_write)) = (
        BlockWrite::try_new(old, reset),
        BlockWrite::try_new(above_obs, reset),
    ) else {
        return Some(0);
    };
    Some(usize::from(
        ctx.transaction()
            .try_system(SystemRule::RandomBlock, vec![cur_write, above_write])
            .is_ok(),
    ))
}
