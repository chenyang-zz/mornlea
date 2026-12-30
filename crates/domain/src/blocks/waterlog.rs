use super::BLOCK_ID_MAX;
use super::arch::SlabType;
use super::arch_table::{
    arch_facing_ord, fill_connect4, fill_ladders, fill_stairs, fill_trapdoors, fill_walls,
    stairs_offset, trapdoor_offset, wall_offset,
};
use super::encode::leaves_offset;
use super::props::{ChestType, HorizontalFacing};
use super::state::{BlockProps, BlockState};
use super::types::BlockId;
use super::wood::WoodSpecies;

pub const WATERLOGGED_FIRST: u16 = 619;
pub const WATERLOGGED_END: u16 = 1015;

pub const fn is_waterlogged_state_id(id: u16) -> bool {
    match super::table::state_of(id) {
        Some(state) => state.is_waterlogged(),
        None => false,
    }
}
pub(super) const CHEST_WATERLOGGED_BASE: u16 = 619;
pub(super) const LEAVES_WATERLOGGED_BASE: u16 = 631;
pub(super) const OAK_STAIRS_WATERLOGGED_BASE: u16 = 701;
pub(super) const COBBLESTONE_STAIRS_WATERLOGGED_BASE: u16 = 741;
pub(super) const OAK_SLAB_WATERLOGGED_BASE: u16 = 781;
pub(super) const COBBLESTONE_SLAB_WATERLOGGED_BASE: u16 = 783;
pub(super) const OAK_FENCE_WATERLOGGED_BASE: u16 = 785;
pub(super) const OAK_TRAPDOOR_WATERLOGGED_BASE: u16 = 801;
pub(super) const LADDER_WATERLOGGED_BASE: u16 = 817;
pub(super) const COBBLESTONE_WALL_WATERLOGGED_BASE: u16 = 821;
pub(super) const GLASS_PANE_WATERLOGGED_BASE: u16 = 983;
pub(super) const IRON_BARS_WATERLOGGED_BASE: u16 = 999;

impl BlockId {
    pub const fn is_waterloggable(self) -> bool {
        self.is_leaves()
            || self.is_stairs()
            || self.is_slab()
            || self.is_pane_or_bars()
            || matches!(
                self,
                Self::Chest
                    | Self::OakFence
                    | Self::OakTrapdoor
                    | Self::Ladder
                    | Self::CobblestoneWall
                    | Self::Lantern
                    | Self::SoulLantern
                    | Self::Campfire
                    | Self::SoulCampfire
                    | Self::OakSign
                    | Self::OakWallSign
                    | Self::PointedDripstone
            )
    }
}

impl BlockState {
    pub const fn waterlogged(self) -> Option<bool> {
        match self.props {
            BlockProps::Chest(_, _, waterlogged)
            | BlockProps::Leaves(_, _, waterlogged)
            | BlockProps::Stairs(_, _, _, waterlogged)
            | BlockProps::Slab(_, waterlogged)
            | BlockProps::Connect4(_, waterlogged)
            | BlockProps::Trapdoor(_, _, _, waterlogged)
            | BlockProps::Ladder(_, waterlogged)
            | BlockProps::Wall(_, _, _, _, _, waterlogged)
            | BlockProps::Lantern(_, waterlogged)
            | BlockProps::Campfire(_, _, _, waterlogged)
            | BlockProps::OakSign(_, waterlogged)
            | BlockProps::OakWallSign(_, waterlogged)
            | BlockProps::PointedDripstone(_, _, waterlogged) => Some(waterlogged),
            _ => None,
        }
    }

    pub const fn is_waterlogged(self) -> bool {
        matches!(self.waterlogged(), Some(true))
    }

    pub const fn can_waterlog(self) -> bool {
        self.with_waterlogged(true).is_some()
    }

    pub const fn with_waterlogged(self, waterlogged: bool) -> Option<Self> {
        let props = match self.props {
            BlockProps::Chest(facing, chest_type, _) => {
                BlockProps::Chest(facing, chest_type, waterlogged)
            }
            BlockProps::Leaves(distance, persistent, _) => {
                BlockProps::Leaves(distance, persistent, waterlogged)
            }
            BlockProps::Stairs(facing, half, shape, _) => {
                BlockProps::Stairs(facing, half, shape, waterlogged)
            }
            BlockProps::Slab(SlabType::Double, _) if waterlogged => return None,
            BlockProps::Slab(slab, _) => BlockProps::Slab(slab, waterlogged),
            BlockProps::Connect4(mask, _) => BlockProps::Connect4(mask, waterlogged),
            BlockProps::Trapdoor(facing, half, open, _) => {
                BlockProps::Trapdoor(facing, half, open, waterlogged)
            }
            BlockProps::Ladder(facing, _) => BlockProps::Ladder(facing, waterlogged),
            BlockProps::Wall(up, n, e, s, w, _) => BlockProps::Wall(up, n, e, s, w, waterlogged),
            BlockProps::Lantern(hanging, _) => BlockProps::Lantern(hanging, waterlogged),
            BlockProps::Campfire(facing, lit, signal_fire, _) => {
                BlockProps::Campfire(facing, lit, signal_fire, waterlogged)
            }
            BlockProps::OakSign(rotation, _) => BlockProps::OakSign(rotation, waterlogged),
            BlockProps::OakWallSign(facing, _) => BlockProps::OakWallSign(facing, waterlogged),
            BlockProps::PointedDripstone(direction, thickness, _) => {
                BlockProps::PointedDripstone(direction, thickness, waterlogged)
            }
            _ => return None,
        };
        Some(Self {
            block: self.block,
            props,
        })
    }

    /// Applies in-world waterlogging to a waterloggable block, extinguishing lit campfires.
    pub const fn flood_with_water(self) -> Option<Self> {
        let Some(wet) = self.with_waterlogged(true) else {
            return None;
        };
        match wet.props {
            BlockProps::Campfire(facing, _, signal_fire, true) => Some(Self {
                block: self.block,
                props: BlockProps::Campfire(facing, false, signal_fire, true),
            }),
            _ => Some(wet),
        }
    }
}

pub(super) const fn encode_waterlogged_state(state: BlockState) -> u16 {
    match state.block() {
        BlockId::Chest => {
            let (Some(facing), Some(chest_type)) = (state.facing(), state.chest_type()) else {
                unreachable!()
            };
            let kind = match chest_type {
                ChestType::Single => 0,
                ChestType::Left => 1,
                ChestType::Right => 2,
            };
            CHEST_WATERLOGGED_BASE + (facing as u16) * 3 + kind
        }
        block if block.is_leaves() => {
            let Some(species) = WoodSpecies::from_leaves_block(block) else {
                unreachable!()
            };
            let (Some(distance), Some(persistent)) = (state.leaf_distance(), state.persistent())
            else {
                unreachable!()
            };
            LEAVES_WATERLOGGED_BASE + (species as u16) * 14 + leaves_offset(distance, persistent)
        }
        BlockId::OakStairs => OAK_STAIRS_WATERLOGGED_BASE + stairs_offset(state),
        BlockId::CobblestoneStairs => COBBLESTONE_STAIRS_WATERLOGGED_BASE + stairs_offset(state),
        BlockId::OakSlab | BlockId::CobblestoneSlab => {
            let base = if matches!(state.block(), BlockId::OakSlab) {
                OAK_SLAB_WATERLOGGED_BASE
            } else {
                COBBLESTONE_SLAB_WATERLOGGED_BASE
            };
            match state.slab_type() {
                Some(SlabType::Bottom) => base,
                Some(SlabType::Top) => base + 1,
                Some(SlabType::Double) | None => unreachable!(),
            }
        }
        BlockId::OakFence => OAK_FENCE_WATERLOGGED_BASE + state.connect4_mask_unchecked() as u16,
        BlockId::OakTrapdoor => OAK_TRAPDOOR_WATERLOGGED_BASE + trapdoor_offset(state),
        BlockId::Ladder => {
            let Some(facing) = state.facing() else {
                unreachable!()
            };
            LADDER_WATERLOGGED_BASE + arch_facing_ord(facing)
        }
        BlockId::CobblestoneWall => COBBLESTONE_WALL_WATERLOGGED_BASE + wall_offset(state),
        BlockId::GlassPane => GLASS_PANE_WATERLOGGED_BASE + state.connect4_mask_unchecked() as u16,
        BlockId::IronBars => IRON_BARS_WATERLOGGED_BASE + state.connect4_mask_unchecked() as u16,
        BlockId::PointedDripstone => {
            super::POINTED_DRIPSTONE_WATERLOGGED_FIRST
                + super::gravity::pointed_dripstone_offset(state)
        }
        _ => unreachable!(),
    }
}

const fn fill_waterlogged_slabs(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    cursor: usize,
    block: BlockId,
) -> usize {
    table[cursor] = BlockState {
        block,
        props: BlockProps::Slab(SlabType::Bottom, true),
    };
    table[cursor + 1] = BlockState {
        block,
        props: BlockProps::Slab(SlabType::Top, true),
    };
    cursor + 2
}

pub(super) const fn fill_waterlogged_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
) -> usize {
    assert!(cursor == WATERLOGGED_FIRST as usize);
    assert!(cursor == CHEST_WATERLOGGED_BASE as usize);
    let mut fi = 0usize;
    while fi < HorizontalFacing::ALL.len() {
        let mut ci = 0usize;
        while ci < ChestType::ALL.len() {
            table[cursor] = BlockState {
                block: BlockId::Chest,
                props: BlockProps::Chest(HorizontalFacing::ALL[fi], ChestType::ALL[ci], true),
            };
            cursor += 1;
            ci += 1;
        }
        fi += 1;
    }

    assert!(cursor == LEAVES_WATERLOGGED_BASE as usize);
    let mut si = 0usize;
    while si < WoodSpecies::ALL.len() {
        let block = WoodSpecies::ALL[si].leaves_block();
        let mut distance = 1u8;
        while distance <= 7 {
            table[cursor] = BlockState {
                block,
                props: BlockProps::Leaves(distance, false, true),
            };
            table[cursor + 1] = BlockState {
                block,
                props: BlockProps::Leaves(distance, true, true),
            };
            cursor += 2;
            distance += 1;
        }
        si += 1;
    }

    assert!(cursor == OAK_STAIRS_WATERLOGGED_BASE as usize);
    cursor = fill_stairs(table, cursor, BlockId::OakStairs, true);
    assert!(cursor == COBBLESTONE_STAIRS_WATERLOGGED_BASE as usize);
    cursor = fill_stairs(table, cursor, BlockId::CobblestoneStairs, true);

    assert!(cursor == OAK_SLAB_WATERLOGGED_BASE as usize);
    cursor = fill_waterlogged_slabs(table, cursor, BlockId::OakSlab);
    assert!(cursor == COBBLESTONE_SLAB_WATERLOGGED_BASE as usize);
    cursor = fill_waterlogged_slabs(table, cursor, BlockId::CobblestoneSlab);

    assert!(cursor == OAK_FENCE_WATERLOGGED_BASE as usize);
    cursor = fill_connect4(table, cursor, BlockId::OakFence, true);

    assert!(cursor == OAK_TRAPDOOR_WATERLOGGED_BASE as usize);
    cursor = fill_trapdoors(table, cursor, true);

    assert!(cursor == LADDER_WATERLOGGED_BASE as usize);
    cursor = fill_ladders(table, cursor, true);

    assert!(cursor == COBBLESTONE_WALL_WATERLOGGED_BASE as usize);
    cursor = fill_walls(table, cursor, true);

    assert!(cursor == GLASS_PANE_WATERLOGGED_BASE as usize);
    cursor = fill_connect4(table, cursor, BlockId::GlassPane, true);

    assert!(cursor == IRON_BARS_WATERLOGGED_BASE as usize);
    cursor = fill_connect4(table, cursor, BlockId::IronBars, true);
    assert!(cursor == WATERLOGGED_END as usize);
    cursor
}
