use super::arch_table::arch_facing_ord;
use super::props::{HorizontalFacing, PropertyKey, TorchMount};
use super::state::{BlockProps, BlockState};
use super::types::BlockId;
use super::{
    BLOCK_ID_MAX, CRYING_OBSIDIAN, JACK_O_LANTERN, MAGMA_BLOCK, REDSTONE_LAMP, REDSTONE_TORCH,
    SEA_LANTERN, SHROOMLIGHT, SOUL_CAMPFIRE, SOUL_LANTERN, SOUL_TORCH,
};

const LUMINOUS_FACINGS: [HorizontalFacing; 4] = [
    HorizontalFacing::North,
    HorizontalFacing::East,
    HorizontalFacing::South,
    HorizontalFacing::West,
];

const fn torch_mount_ord(mount: TorchMount) -> u16 {
    match mount {
        TorchMount::Standing => 0,
        TorchMount::WallPosX => 1,
        TorchMount::WallNegX => 2,
        TorchMount::WallPosZ => 3,
        TorchMount::WallNegZ => 4,
    }
}

impl BlockId {
    pub(super) const fn is_luminous_block(self) -> bool {
        let idx = self.index();
        idx >= Self::RedstoneTorch.index() && idx <= Self::CryingObsidian.index()
    }
}

impl BlockState {
    pub const fn redstone_torch(mount: TorchMount, lit: bool) -> Self {
        Self {
            block: BlockId::RedstoneTorch,
            props: BlockProps::RedstoneTorch(mount, lit),
        }
    }

    pub const fn jack_o_lantern(facing: HorizontalFacing) -> Self {
        Self {
            block: BlockId::JackOLantern,
            props: BlockProps::JackOLantern(facing),
        }
    }

    pub const fn soul_torch(mount: TorchMount) -> Self {
        Self {
            block: BlockId::SoulTorch,
            props: BlockProps::Torch(mount),
        }
    }

    pub const fn soul_lantern(hanging: bool, waterlogged: bool) -> Self {
        Self {
            block: BlockId::SoulLantern,
            props: BlockProps::Lantern(hanging, waterlogged),
        }
    }

    pub const fn soul_campfire(
        facing: HorizontalFacing,
        lit: bool,
        signal_fire: bool,
        waterlogged: bool,
    ) -> Self {
        Self {
            block: BlockId::SoulCampfire,
            props: BlockProps::Campfire(facing, lit, signal_fire, waterlogged),
        }
    }

    pub const fn redstone_lamp(lit: bool) -> Self {
        Self {
            block: BlockId::RedstoneLamp,
            props: BlockProps::RedstoneLamp(lit),
        }
    }
}

pub(super) const fn luminous_default_state(block: BlockId) -> Option<BlockState> {
    match block {
        BlockId::RedstoneTorch => Some(BlockState::redstone_torch(TorchMount::Standing, true)),
        BlockId::JackOLantern => Some(BlockState::jack_o_lantern(HorizontalFacing::North)),
        BlockId::SoulTorch => Some(BlockState::soul_torch(TorchMount::Standing)),
        BlockId::SoulLantern => Some(BlockState::soul_lantern(false, false)),
        BlockId::SoulCampfire => Some(BlockState::soul_campfire(
            HorizontalFacing::North,
            true,
            false,
            false,
        )),
        BlockId::RedstoneLamp => Some(BlockState::redstone_lamp(false)),
        _ => None,
    }
}

pub(super) const fn luminous_property_keys(block: BlockId) -> Option<&'static [PropertyKey]> {
    match block {
        BlockId::RedstoneTorch => Some(&[PropertyKey::Mount, PropertyKey::Lit]),
        BlockId::JackOLantern => Some(&[PropertyKey::Facing]),
        BlockId::SoulTorch => Some(&[PropertyKey::Mount]),
        BlockId::SoulLantern => Some(&[PropertyKey::Hanging, PropertyKey::Waterlogged]),
        BlockId::SoulCampfire => Some(&[
            PropertyKey::Facing,
            PropertyKey::Lit,
            PropertyKey::SignalFire,
            PropertyKey::Waterlogged,
        ]),
        BlockId::RedstoneLamp => Some(&[PropertyKey::Lit]),
        _ => None,
    }
}

pub(super) const fn luminous_state_count(block: BlockId) -> Option<usize> {
    match block {
        BlockId::RedstoneTorch => Some(10),
        BlockId::JackOLantern | BlockId::SoulLantern => Some(4),
        BlockId::SoulTorch => Some(5),
        BlockId::SoulCampfire => Some(32),
        BlockId::RedstoneLamp => Some(2),
        _ => None,
    }
}

pub(super) const fn encode_luminous_state(state: BlockState) -> u16 {
    match state.block() {
        BlockId::RedstoneTorch => {
            let (Some(mount), Some(lit)) = (state.torch_mount(), state.lit()) else {
                unreachable!()
            };
            REDSTONE_TORCH + ((!lit) as u16) * 5 + torch_mount_ord(mount)
        }
        BlockId::SeaLantern => SEA_LANTERN,
        BlockId::JackOLantern => match state.facing() {
            Some(facing) => JACK_O_LANTERN + arch_facing_ord(facing),
            None => unreachable!(),
        },
        BlockId::SoulTorch => match state.torch_mount() {
            Some(mount) => SOUL_TORCH + torch_mount_ord(mount),
            None => unreachable!(),
        },
        BlockId::SoulLantern => {
            let (Some(hanging), Some(waterlogged)) = (state.hanging(), state.waterlogged()) else {
                unreachable!()
            };
            SOUL_LANTERN + (hanging as u16) * 2 + waterlogged as u16
        }
        BlockId::SoulCampfire => {
            let (Some(facing), Some(lit), Some(signal), Some(waterlogged)) = (
                state.facing(),
                state.lit(),
                state.signal_fire(),
                state.waterlogged(),
            ) else {
                unreachable!()
            };
            SOUL_CAMPFIRE
                + arch_facing_ord(facing) * 8
                + ((!lit) as u16) * 4
                + (signal as u16) * 2
                + waterlogged as u16
        }
        BlockId::RedstoneLamp => match state.lit() {
            Some(lit) => REDSTONE_LAMP + lit as u16,
            None => unreachable!(),
        },
        BlockId::Shroomlight => SHROOMLIGHT,
        BlockId::MagmaBlock => MAGMA_BLOCK,
        BlockId::CryingObsidian => CRYING_OBSIDIAN,
        _ => unreachable!(),
    }
}

pub(super) const fn fill_luminous_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
) -> usize {
    assert!(cursor == REDSTONE_TORCH as usize);
    let mut li = 0usize;
    while li < 2 {
        let lit = li == 0;
        let mut mi = 0usize;
        while mi < TorchMount::ALL.len() {
            table[cursor] = BlockState::redstone_torch(TorchMount::ALL[mi], lit);
            cursor += 1;
            mi += 1;
        }
        li += 1;
    }

    assert!(cursor == SEA_LANTERN as usize);
    table[cursor] = BlockState::default_of(BlockId::SeaLantern);
    cursor += 1;

    assert!(cursor == JACK_O_LANTERN as usize);
    let mut fi = 0usize;
    while fi < LUMINOUS_FACINGS.len() {
        table[cursor] = BlockState::jack_o_lantern(LUMINOUS_FACINGS[fi]);
        cursor += 1;
        fi += 1;
    }

    assert!(cursor == SOUL_TORCH as usize);
    let mut mi = 0usize;
    while mi < TorchMount::ALL.len() {
        table[cursor] = BlockState::soul_torch(TorchMount::ALL[mi]);
        cursor += 1;
        mi += 1;
    }

    assert!(cursor == SOUL_LANTERN as usize);
    let mut h = 0usize;
    while h < 2 {
        let mut w = 0usize;
        while w < 2 {
            table[cursor] = BlockState::soul_lantern(h == 1, w == 1);
            cursor += 1;
            w += 1;
        }
        h += 1;
    }

    assert!(cursor == SOUL_CAMPFIRE as usize);
    let mut fi = 0usize;
    while fi < LUMINOUS_FACINGS.len() {
        let mut li = 0usize;
        while li < 2 {
            let mut si = 0usize;
            while si < 2 {
                let mut wi = 0usize;
                while wi < 2 {
                    table[cursor] =
                        BlockState::soul_campfire(LUMINOUS_FACINGS[fi], li == 0, si == 1, wi == 1);
                    cursor += 1;
                    wi += 1;
                }
                si += 1;
            }
            li += 1;
        }
        fi += 1;
    }

    assert!(cursor == REDSTONE_LAMP as usize);
    table[cursor] = BlockState::redstone_lamp(false);
    table[cursor + 1] = BlockState::redstone_lamp(true);
    cursor += 2;

    assert!(cursor == SHROOMLIGHT as usize);
    table[cursor] = BlockState::default_of(BlockId::Shroomlight);
    cursor += 1;

    assert!(cursor == MAGMA_BLOCK as usize);
    table[cursor] = BlockState::default_of(BlockId::MagmaBlock);
    cursor += 1;

    assert!(cursor == CRYING_OBSIDIAN as usize);
    table[cursor] = BlockState::default_of(BlockId::CryingObsidian);
    cursor + 1
}
