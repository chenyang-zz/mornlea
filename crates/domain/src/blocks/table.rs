//! Bijective `BlockState <-> u16` lookup table and compile-time bijection proof.

use super::types::{
    Axis, BedPart, BlockId, BlockState, ChestType, DoorHalf, DoorHinge, HorizontalFacing,
    TorchMount,
};
use super::{
    AIR, BARRIER, BED_FOOT_SOUTH, BED_HEAD_SOUTH, BEDROCK, BLOCK_ID_MAX, BRICK, CARROT_FIRST,
    CHEST, CLAY, COAL_ORE, COBBLED_DEEPSLATE, COBBLESTONE, COPPER_ORE, DEEPSLATE,
    DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE,
    DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, DIRT,
    DOOR_LOWER_SOUTH_CLOSED, DOOR_UPPER, FARMLAND_DRY, FURNACE, GLASS, GOLD_ORE, GRASS, GRAVEL,
    IRON_BLOCK, IRON_ORE, LAPIS_ORE, LAVA_SOURCE, LEAVES, LIGHT_BLOCK, MOSSY_COBBLESTONE, OAK_LOG,
    OAK_PLANKS, POTATO_FIRST, REDSTONE_ORE, ROOF_TILE, SAND, SAPLING, SHORT_GRASS, SMOOTH_STONE,
    SNOW_BLOCK, SNOW_LAYER_1, STONE, STONE_BRICK, TORCH_STANDING, WATER_SOURCE, WHEAT_FIRST,
    WHITE_WOOL, WORKBENCH,
};

const OAK_LOG_EXTRA_BASE: u16 = 105;
const FURNACE_EXTRA_BASE: u16 = 107;
const CHEST_EXTRA_BASE: u16 = 114;
const LEAVES_EXTRA_BASE: u16 = 125;
const DOOR_EXTRA_BASE: u16 = 138;

pub const ALL_STATES: [BlockState; BLOCK_ID_MAX as usize] = build_all_states();

pub const fn all_states() -> &'static [BlockState] {
    &ALL_STATES
}

pub const fn state_of(id: u16) -> Option<BlockState> {
    if (id as usize) < ALL_STATES.len() {
        Some(ALL_STATES[id as usize])
    } else {
        None
    }
}

pub const fn block_id(id: u16) -> Option<BlockId> {
    match state_of(id) {
        Some(state) => Some(state.block()),
        None => None,
    }
}

pub const fn state_id(state: BlockState) -> u16 {
    match state.block() {
        BlockId::Air => AIR,
        BlockId::Barrier => BARRIER,
        BlockId::Stone => STONE,
        BlockId::Dirt => DIRT,
        BlockId::Grass => GRASS,
        BlockId::Bedrock => BEDROCK,
        BlockId::StoneBrick => STONE_BRICK,
        BlockId::CoalOre => COAL_ORE,
        BlockId::IronOre => IRON_ORE,
        BlockId::Furnace => {
            let (Some(facing), Some(lit)) = (state.facing(), state.lit()) else {
                unreachable!()
            };
            let raw = (facing as u16) * 2 + lit as u16;
            if raw == 4 {
                FURNACE
            } else if raw < 4 {
                FURNACE_EXTRA_BASE + raw
            } else {
                FURNACE_EXTRA_BASE + raw - 1
            }
        }
        BlockId::IronBlock => IRON_BLOCK,
        BlockId::Chest => {
            let (Some(facing), Some(chest_type)) = (state.facing(), state.chest_type()) else {
                unreachable!()
            };
            let kind = match chest_type {
                ChestType::Single => 0,
                ChestType::Left => 1,
                ChestType::Right => 2,
            };
            let raw = (facing as u16) * 3 + kind;
            if raw == 6 {
                CHEST
            } else if raw < 6 {
                CHEST_EXTRA_BASE + raw
            } else {
                CHEST_EXTRA_BASE + raw - 1
            }
        }
        BlockId::LightBlock => LIGHT_BLOCK,
        BlockId::Cobblestone => COBBLESTONE,
        BlockId::SmoothStone => SMOOTH_STONE,
        BlockId::Sand => SAND,
        BlockId::Gravel => GRAVEL,
        BlockId::OakLog => match state.axis() {
            Some(Axis::Y) => OAK_LOG,
            Some(Axis::X) => OAK_LOG_EXTRA_BASE,
            Some(Axis::Z) => OAK_LOG_EXTRA_BASE + 1,
            None => unreachable!(),
        },
        BlockId::OakPlanks => OAK_PLANKS,
        BlockId::Leaves => {
            let (Some(distance), Some(persistent)) = (state.leaf_distance(), state.persistent())
            else {
                unreachable!()
            };
            if distance == 1 && !persistent {
                LEAVES
            } else {
                LEAVES_EXTRA_BASE + (distance as u16 - 1) * 2 + persistent as u16 - 1
            }
        }
        BlockId::Glass => GLASS,
        BlockId::Brick => BRICK,
        BlockId::WhiteWool => WHITE_WOOL,
        BlockId::RoofTile => ROOF_TILE,
        BlockId::Clay => CLAY,
        BlockId::SnowBlock => SNOW_BLOCK,
        BlockId::MossyCobblestone => MOSSY_COBBLESTONE,
        BlockId::Water => match state.water_level() {
            Some(level) => WATER_SOURCE + level as u16,
            None => unreachable!(),
        },
        BlockId::Farmland => match state.moisture() {
            Some(moisture) => FARMLAND_DRY + moisture as u16,
            None => unreachable!(),
        },
        BlockId::Wheat => match state.age() {
            Some(age) => WHEAT_FIRST + age as u16,
            None => unreachable!(),
        },
        BlockId::Workbench => WORKBENCH,
        BlockId::Potato => match state.age() {
            Some(age) => POTATO_FIRST + age as u16,
            None => unreachable!(),
        },
        BlockId::Carrot => match state.age() {
            Some(age) => CARROT_FIRST + age as u16,
            None => unreachable!(),
        },
        BlockId::Door => {
            let (Some(facing), Some(half), Some(hinge), Some(open)) = (
                state.facing(),
                state.door_half(),
                state.door_hinge(),
                state.open(),
            ) else {
                unreachable!()
            };
            if matches!(half, DoorHalf::Lower) && matches!(hinge, DoorHinge::Left) {
                DOOR_LOWER_SOUTH_CLOSED + (facing as u16) * 2 + open as u16
            } else if matches!(facing, HorizontalFacing::South)
                && matches!(half, DoorHalf::Upper)
                && matches!(hinge, DoorHinge::Left)
                && !open
            {
                DOOR_UPPER
            } else {
                let half_idx = match half {
                    DoorHalf::Lower => 0,
                    DoorHalf::Upper => 1,
                };
                let hinge_idx = match hinge {
                    DoorHinge::Left => 0,
                    DoorHinge::Right => 1,
                };
                let within_facing = half_idx * 4 + hinge_idx * 2 + open as u16 - 2;
                let facing_idx = facing as u16;
                if facing_idx == 0 {
                    if within_facing < 2 {
                        DOOR_EXTRA_BASE + within_facing
                    } else {
                        DOOR_EXTRA_BASE + within_facing - 1
                    }
                } else {
                    DOOR_EXTRA_BASE + 5 + (facing_idx - 1) * 6 + within_facing
                }
            }
        }
        BlockId::Torch => match state.torch_mount() {
            Some(TorchMount::Standing) => TORCH_STANDING,
            Some(TorchMount::WallPosX) => TORCH_STANDING + 1,
            Some(TorchMount::WallNegX) => TORCH_STANDING + 2,
            Some(TorchMount::WallPosZ) => TORCH_STANDING + 3,
            Some(TorchMount::WallNegZ) => TORCH_STANDING + 4,
            None => unreachable!(),
        },
        BlockId::Bed => {
            let (Some(part), Some(facing)) = (state.bed_part(), state.facing()) else {
                unreachable!()
            };
            let base = match part {
                BedPart::Foot => BED_FOOT_SOUTH,
                BedPart::Head => BED_HEAD_SOUTH,
            };
            base + facing as u16
        }
        BlockId::ShortGrass => SHORT_GRASS,
        BlockId::SnowLayer => match state.snow_layers() {
            Some(layers) => SNOW_LAYER_1 + (layers as u16 - 1),
            None => unreachable!(),
        },
        BlockId::Sapling => SAPLING,
        BlockId::LavaSource => LAVA_SOURCE,
        BlockId::Deepslate => DEEPSLATE,
        BlockId::CobbledDeepslate => COBBLED_DEEPSLATE,
        BlockId::CopperOre => COPPER_ORE,
        BlockId::GoldOre => GOLD_ORE,
        BlockId::RedstoneOre => REDSTONE_ORE,
        BlockId::LapisOre => LAPIS_ORE,
        BlockId::DiamondOre => DIAMOND_ORE,
        BlockId::DeepslateCoalOre => DEEPSLATE_COAL_ORE,
        BlockId::DeepslateIronOre => DEEPSLATE_IRON_ORE,
        BlockId::DeepslateCopperOre => DEEPSLATE_COPPER_ORE,
        BlockId::DeepslateGoldOre => DEEPSLATE_GOLD_ORE,
        BlockId::DeepslateRedstoneOre => DEEPSLATE_REDSTONE_ORE,
        BlockId::DeepslateLapisOre => DEEPSLATE_LAPIS_ORE,
        BlockId::DeepslateDiamondOre => DEEPSLATE_DIAMOND_ORE,
    }
}

const fn must_state(state: Option<BlockState>) -> BlockState {
    match state {
        Some(state) => state,
        None => panic!("invalid block state in compile-time table"),
    }
}

const fn build_all_states() -> [BlockState; BLOCK_ID_MAX as usize] {
    let mut table = [BlockState::default_of(BlockId::Air); BLOCK_ID_MAX as usize];

    table[AIR as usize] = BlockState::default_of(BlockId::Air);
    table[BARRIER as usize] = BlockState::default_of(BlockId::Barrier);
    table[STONE as usize] = BlockState::default_of(BlockId::Stone);
    table[DIRT as usize] = BlockState::default_of(BlockId::Dirt);
    table[GRASS as usize] = BlockState::default_of(BlockId::Grass);
    table[BEDROCK as usize] = BlockState::default_of(BlockId::Bedrock);
    table[STONE_BRICK as usize] = BlockState::default_of(BlockId::StoneBrick);
    table[COAL_ORE as usize] = BlockState::default_of(BlockId::CoalOre);
    table[IRON_ORE as usize] = BlockState::default_of(BlockId::IronOre);
    table[FURNACE as usize] = BlockState::furnace(HorizontalFacing::North, false);
    table[IRON_BLOCK as usize] = BlockState::default_of(BlockId::IronBlock);
    table[CHEST as usize] = BlockState::chest(HorizontalFacing::North, ChestType::Single);
    table[LIGHT_BLOCK as usize] = BlockState::default_of(BlockId::LightBlock);
    table[COBBLESTONE as usize] = BlockState::default_of(BlockId::Cobblestone);
    table[SMOOTH_STONE as usize] = BlockState::default_of(BlockId::SmoothStone);
    table[SAND as usize] = BlockState::default_of(BlockId::Sand);
    table[GRAVEL as usize] = BlockState::default_of(BlockId::Gravel);
    table[OAK_LOG as usize] = BlockState::oak_log(Axis::Y);
    table[OAK_PLANKS as usize] = BlockState::default_of(BlockId::OakPlanks);
    table[LEAVES as usize] = must_state(BlockState::leaves(1, false));
    table[GLASS as usize] = BlockState::default_of(BlockId::Glass);
    table[BRICK as usize] = BlockState::default_of(BlockId::Brick);
    table[WHITE_WOOL as usize] = BlockState::default_of(BlockId::WhiteWool);
    table[ROOF_TILE as usize] = BlockState::default_of(BlockId::RoofTile);
    table[CLAY as usize] = BlockState::default_of(BlockId::Clay);
    table[SNOW_BLOCK as usize] = BlockState::default_of(BlockId::SnowBlock);
    table[MOSSY_COBBLESTONE as usize] = BlockState::default_of(BlockId::MossyCobblestone);

    let mut level = 0u8;
    while level <= 7 {
        table[WATER_SOURCE as usize + level as usize] = must_state(BlockState::water(level));
        level += 1;
    }

    table[FARMLAND_DRY as usize] = must_state(BlockState::farmland(0));
    table[FARMLAND_DRY as usize + 1] = must_state(BlockState::farmland(1));

    let mut age = 0u8;
    while age <= 7 {
        table[WHEAT_FIRST as usize + age as usize] = must_state(BlockState::wheat(age));
        table[POTATO_FIRST as usize + age as usize] = must_state(BlockState::potato(age));
        table[CARROT_FIRST as usize + age as usize] = must_state(BlockState::carrot(age));
        age += 1;
    }

    table[WORKBENCH as usize] = BlockState::default_of(BlockId::Workbench);

    let mut fi = 0usize;
    while fi < HorizontalFacing::ALL.len() {
        let facing = HorizontalFacing::ALL[fi];
        table[DOOR_LOWER_SOUTH_CLOSED as usize + fi * 2] =
            BlockState::door(facing, DoorHalf::Lower, DoorHinge::Left, false);
        table[DOOR_LOWER_SOUTH_CLOSED as usize + fi * 2 + 1] =
            BlockState::door(facing, DoorHalf::Lower, DoorHinge::Left, true);
        table[BED_FOOT_SOUTH as usize + fi] = BlockState::bed(BedPart::Foot, facing);
        table[BED_HEAD_SOUTH as usize + fi] = BlockState::bed(BedPart::Head, facing);
        fi += 1;
    }
    table[DOOR_UPPER as usize] = BlockState::door(
        HorizontalFacing::South,
        DoorHalf::Upper,
        DoorHinge::Left,
        false,
    );

    let mut mi = 0usize;
    while mi < TorchMount::ALL.len() {
        table[TORCH_STANDING as usize + mi] = BlockState::torch(TorchMount::ALL[mi]);
        mi += 1;
    }

    table[SHORT_GRASS as usize] = BlockState::default_of(BlockId::ShortGrass);

    let mut layers = 1u8;
    while layers <= 4 {
        table[SNOW_LAYER_1 as usize + (layers - 1) as usize] =
            must_state(BlockState::snow_layer(layers));
        layers += 1;
    }

    table[SAPLING as usize] = BlockState::default_of(BlockId::Sapling);
    table[LAVA_SOURCE as usize] = BlockState::default_of(BlockId::LavaSource);
    table[DEEPSLATE as usize] = BlockState::default_of(BlockId::Deepslate);
    table[COBBLED_DEEPSLATE as usize] = BlockState::default_of(BlockId::CobbledDeepslate);
    table[COPPER_ORE as usize] = BlockState::default_of(BlockId::CopperOre);
    table[GOLD_ORE as usize] = BlockState::default_of(BlockId::GoldOre);
    table[REDSTONE_ORE as usize] = BlockState::default_of(BlockId::RedstoneOre);
    table[LAPIS_ORE as usize] = BlockState::default_of(BlockId::LapisOre);
    table[DIAMOND_ORE as usize] = BlockState::default_of(BlockId::DiamondOre);
    table[DEEPSLATE_COAL_ORE as usize] = BlockState::default_of(BlockId::DeepslateCoalOre);
    table[DEEPSLATE_IRON_ORE as usize] = BlockState::default_of(BlockId::DeepslateIronOre);
    table[DEEPSLATE_COPPER_ORE as usize] = BlockState::default_of(BlockId::DeepslateCopperOre);
    table[DEEPSLATE_GOLD_ORE as usize] = BlockState::default_of(BlockId::DeepslateGoldOre);
    table[DEEPSLATE_REDSTONE_ORE as usize] = BlockState::default_of(BlockId::DeepslateRedstoneOre);
    table[DEEPSLATE_LAPIS_ORE as usize] = BlockState::default_of(BlockId::DeepslateLapisOre);
    table[DEEPSLATE_DIAMOND_ORE as usize] = BlockState::default_of(BlockId::DeepslateDiamondOre);

    let mut cursor = OAK_LOG_EXTRA_BASE as usize;

    let mut ai = 0usize;
    while ai < Axis::ALL.len() {
        let axis = Axis::ALL[ai];
        if !matches!(axis, Axis::Y) {
            table[cursor] = BlockState::oak_log(axis);
            cursor += 1;
        }
        ai += 1;
    }

    assert!(cursor == FURNACE_EXTRA_BASE as usize);
    let mut fi = 0usize;
    while fi < HorizontalFacing::ALL.len() {
        let facing = HorizontalFacing::ALL[fi];
        let mut li = 0usize;
        while li < 2 {
            let lit = li == 1;
            if !(matches!(facing, HorizontalFacing::North) && !lit) {
                table[cursor] = BlockState::furnace(facing, lit);
                cursor += 1;
            }
            li += 1;
        }
        fi += 1;
    }

    assert!(cursor == CHEST_EXTRA_BASE as usize);
    let mut fi = 0usize;
    while fi < HorizontalFacing::ALL.len() {
        let facing = HorizontalFacing::ALL[fi];
        let mut ci = 0usize;
        while ci < ChestType::ALL.len() {
            let chest_type = ChestType::ALL[ci];
            if !(matches!(facing, HorizontalFacing::North)
                && matches!(chest_type, ChestType::Single))
            {
                table[cursor] = BlockState::chest(facing, chest_type);
                cursor += 1;
            }
            ci += 1;
        }
        fi += 1;
    }

    assert!(cursor == LEAVES_EXTRA_BASE as usize);
    let mut distance = 1u8;
    while distance <= 7 {
        let mut pi = 0usize;
        while pi < 2 {
            let persistent = pi == 1;
            if !(distance == 1 && !persistent) {
                table[cursor] = must_state(BlockState::leaves(distance, persistent));
                cursor += 1;
            }
            pi += 1;
        }
        distance += 1;
    }

    assert!(cursor == DOOR_EXTRA_BASE as usize);
    let mut fi = 0usize;
    while fi < HorizontalFacing::ALL.len() {
        let facing = HorizontalFacing::ALL[fi];
        let mut hi = 0usize;
        while hi < DoorHalf::ALL.len() {
            let half = DoorHalf::ALL[hi];
            let mut hgi = 0usize;
            while hgi < DoorHinge::ALL.len() {
                let hinge = DoorHinge::ALL[hgi];
                let mut oi = 0usize;
                while oi < 2 {
                    let open = oi == 1;
                    let pinned_lower =
                        matches!(half, DoorHalf::Lower) && matches!(hinge, DoorHinge::Left);
                    let pinned_upper = matches!(facing, HorizontalFacing::South)
                        && matches!(half, DoorHalf::Upper)
                        && matches!(hinge, DoorHinge::Left)
                        && !open;
                    if !pinned_lower && !pinned_upper {
                        table[cursor] = BlockState::door(facing, half, hinge, open);
                        cursor += 1;
                    }
                    oi += 1;
                }
                hgi += 1;
            }
            hi += 1;
        }
        fi += 1;
    }

    assert!(cursor == BLOCK_ID_MAX as usize);
    table
}

const _: () = {
    assert!(ALL_STATES.len() == BLOCK_ID_MAX as usize);

    let mut per_block = [0usize; BlockId::COUNT];
    let mut id = 0usize;
    while id < ALL_STATES.len() {
        let state = ALL_STATES[id];
        assert!(state_id(state) as usize == id);
        per_block[state.block().index()] += 1;
        id += 1;
    }

    let mut total_states = 0usize;
    let mut b = 0usize;
    while b < BlockId::COUNT {
        let block = BlockId::ALL[b];
        assert!(block.index() == b);
        assert!(per_block[b] == block.state_count());
        let default_state = block.default_state();
        assert!(default_state.block().index() == b);
        assert!(block.default_state_id() == state_id(default_state));
        total_states += block.state_count();
        b += 1;
    }
    assert!(total_states == BLOCK_ID_MAX as usize);
};
