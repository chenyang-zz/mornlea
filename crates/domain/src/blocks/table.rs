pub use super::encode::state_id;
use super::encode::{
    CHEST_EXTRA_BASE, DOOR_EXTRA_BASE, FURNACE_EXTRA_BASE, LEAVES_EXTRA_BASE, OAK_LOG_EXTRA_BASE,
};
use super::types::{
    Axis, BedPart, BlockId, BlockState, ChestType, DoorHalf, DoorHinge, HorizontalFacing,
    PlantHalf, SlabType, TorchMount, WoodSpecies,
};
use super::waterlog::{WATERLOGGED_END, WATERLOGGED_FIRST, is_waterlogged_state_id};
use super::{
    AIR, BARRIER, BASALT, BED_FOOT_SOUTH, BED_HEAD_SOUTH, BEDROCK, BIRCH_LEAVES, BIRCH_LOG,
    BIRCH_PLANKS, BIRCH_SAPLING, BLOCK_ID_MAX, BLUE_ICE, BRICK, BROWN_MUSHROOM, CACTUS,
    CARROT_FIRST, CHEST, CLAY, COAL_ORE, COBBLED_DEEPSLATE, COBBLESTONE, COPPER_ORE, DANDELION,
    DEEPSLATE, DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE,
    DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, DIRT,
    DOOR_LOWER_SOUTH_CLOSED, DOOR_UPPER, FARMLAND_DRY, FERN, FIRE, FURNACE, GLASS, GOLD_ORE, GRASS,
    GRAVEL, IRON_BLOCK, IRON_ORE, LAPIS_ORE, LARGE_FERN_LOWER, LAVA_FALLING, LAVA_SOURCE, LEAVES,
    LIGHT_BLOCK, MELON, MOSSY_COBBLESTONE, OAK_LOG, OAK_PLANKS, OBSIDIAN, POINTED_DRIPSTONE,
    POINTED_DRIPSTONE_WATERLOGGED_END, POINTED_DRIPSTONE_WATERLOGGED_FIRST, POTATO_FIRST, PUMPKIN,
    RED_MUSHROOM, REDSTONE_ORE, ROOF_TILE, SAND, SAPLING, SHORT_GRASS, SMOOTH_STONE, SNOW_BLOCK,
    SNOW_LAYER_1, SOUL_SOIL, STONE, STONE_BRICK, SUGAR_CANE, TALL_GRASS_LOWER, TNT, TORCH_STANDING,
    WATER_SOURCE, WHEAT_FIRST, WHITE_WOOL, WORKBENCH,
};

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

const fn must_state(state: Option<BlockState>) -> BlockState {
    match state {
        Some(state) => state,
        None => panic!("invalid block state in compile-time table"),
    }
}

const NON_OAK_SPECIES: [WoodSpecies; 4] = [
    WoodSpecies::Birch,
    WoodSpecies::Spruce,
    WoodSpecies::Jungle,
    WoodSpecies::Acacia,
];

const FLOWERS: [BlockId; 8] = [
    BlockId::Dandelion,
    BlockId::Poppy,
    BlockId::BlueOrchid,
    BlockId::Allium,
    BlockId::AzureBluet,
    BlockId::OxeyeDaisy,
    BlockId::Cornflower,
    BlockId::LilyOfTheValley,
];

const fn fill_log_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    cursor: usize,
    species: WoodSpecies,
) -> usize {
    table[cursor] = BlockState::wood_log(species, Axis::Y);
    table[cursor + 1] = BlockState::wood_log(species, Axis::X);
    table[cursor + 2] = BlockState::wood_log(species, Axis::Z);
    cursor + 3
}

const fn fill_leaves_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
    species: WoodSpecies,
) -> usize {
    let mut distance = 1u8;
    while distance <= 7 {
        table[cursor] = must_state(BlockState::wood_leaves(species, distance, false));
        table[cursor + 1] = must_state(BlockState::wood_leaves(species, distance, true));
        cursor += 2;
        distance += 1;
    }
    cursor
}

const fn fill_aged16_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
    block: BlockId,
) -> usize {
    let mut age = 0u8;
    while age <= 15 {
        table[cursor] = must_state(match block {
            BlockId::SugarCane => BlockState::sugar_cane(age),
            BlockId::Cactus => BlockState::cactus(age),
            _ => None,
        });
        cursor += 1;
        age += 1;
    }
    cursor
}

const fn fill_flora_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
) -> usize {
    assert!(cursor == BIRCH_LOG as usize);
    let mut si = 0usize;
    while si < NON_OAK_SPECIES.len() {
        cursor = fill_log_states(table, cursor, NON_OAK_SPECIES[si]);
        si += 1;
    }

    assert!(cursor == BIRCH_PLANKS as usize);
    let mut si = 0usize;
    while si < NON_OAK_SPECIES.len() {
        table[cursor] = BlockState::default_of(NON_OAK_SPECIES[si].planks_block());
        cursor += 1;
        si += 1;
    }

    assert!(cursor == BIRCH_LEAVES as usize);
    let mut si = 0usize;
    while si < NON_OAK_SPECIES.len() {
        cursor = fill_leaves_states(table, cursor, NON_OAK_SPECIES[si]);
        si += 1;
    }

    assert!(cursor == BIRCH_SAPLING as usize);
    let mut si = 0usize;
    while si < NON_OAK_SPECIES.len() {
        table[cursor] = BlockState::default_of(NON_OAK_SPECIES[si].sapling_block());
        cursor += 1;
        si += 1;
    }

    assert!(cursor == DANDELION as usize);
    let mut fi = 0usize;
    while fi < FLOWERS.len() {
        table[cursor] = BlockState::default_of(FLOWERS[fi]);
        cursor += 1;
        fi += 1;
    }

    assert!(cursor == FERN as usize);
    table[cursor] = BlockState::default_of(BlockId::Fern);
    cursor += 1;

    assert!(cursor == TALL_GRASS_LOWER as usize);
    table[cursor] = BlockState::tall_grass(PlantHalf::Lower);
    table[cursor + 1] = BlockState::tall_grass(PlantHalf::Upper);
    cursor += 2;

    assert!(cursor == LARGE_FERN_LOWER as usize);
    table[cursor] = BlockState::large_fern(PlantHalf::Lower);
    table[cursor + 1] = BlockState::large_fern(PlantHalf::Upper);
    cursor += 2;

    assert!(cursor == SUGAR_CANE as usize);
    cursor = fill_aged16_states(table, cursor, BlockId::SugarCane);

    assert!(cursor == CACTUS as usize);
    cursor = fill_aged16_states(table, cursor, BlockId::Cactus);

    assert!(cursor == BROWN_MUSHROOM as usize);
    table[cursor] = BlockState::default_of(BlockId::BrownMushroom);
    cursor += 1;

    assert!(cursor == RED_MUSHROOM as usize);
    table[cursor] = BlockState::default_of(BlockId::RedMushroom);
    cursor += 1;

    assert!(cursor == PUMPKIN as usize);
    table[cursor] = BlockState::default_of(BlockId::Pumpkin);
    cursor += 1;

    assert!(cursor == MELON as usize);
    table[cursor] = BlockState::default_of(BlockId::Melon);
    cursor + 1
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
    table[LAVA_SOURCE as usize] = must_state(BlockState::lava(0));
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

    cursor = fill_flora_states(&mut table, cursor);
    cursor = super::arch_table::fill_arch_states(&mut table, cursor);
    cursor = super::waterlog::fill_waterlogged_states(&mut table, cursor);

    assert!(cursor == LAVA_FALLING as usize);
    let mut lava_level = 1u8;
    while lava_level <= 7 {
        table[cursor] = must_state(BlockState::lava(lava_level));
        cursor += 1;
        lava_level += 1;
    }

    assert!(cursor == OBSIDIAN as usize);
    table[cursor] = BlockState::default_of(BlockId::Obsidian);
    cursor += 1;

    assert!(cursor == BASALT as usize);
    table[cursor] = BlockState::basalt(Axis::Y);
    table[cursor + 1] = BlockState::basalt(Axis::X);
    table[cursor + 2] = BlockState::basalt(Axis::Z);
    cursor += 3;

    assert!(cursor == SOUL_SOIL as usize);
    table[cursor] = BlockState::default_of(BlockId::SoulSoil);
    cursor += 1;

    assert!(cursor == BLUE_ICE as usize);
    table[cursor] = BlockState::default_of(BlockId::BlueIce);
    cursor += 1;

    assert!(cursor == FIRE as usize);
    table[cursor] = BlockState::default_of(BlockId::Fire);
    cursor += 1;

    cursor = super::survival_table::fill_survival_states(&mut table, cursor);
    cursor = super::gravity::fill_gravity_states(&mut table, cursor);
    cursor = super::fire::fill_fire_states(&mut table, cursor);

    assert!(cursor == TNT as usize);
    table[cursor] = BlockState::default_of(BlockId::Tnt);
    cursor += 1;

    cursor = super::luminous::fill_luminous_states(&mut table, cursor);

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
        assert!(is_waterlogged_state_id(id as u16) == state.is_waterlogged());
        if id < WATERLOGGED_FIRST as usize {
            assert!(!state.is_waterlogged());
        } else if id < WATERLOGGED_END as usize {
            assert!(state.is_waterlogged());
            assert!(state.block().is_waterloggable());
        } else if id >= POINTED_DRIPSTONE as usize
            && id < POINTED_DRIPSTONE_WATERLOGGED_FIRST as usize
        {
            assert!(!state.is_waterlogged());
        } else if id >= POINTED_DRIPSTONE_WATERLOGGED_FIRST as usize
            && id < POINTED_DRIPSTONE_WATERLOGGED_END as usize
        {
            assert!(state.is_waterlogged());
            assert!(state.block().is_waterloggable());
        } else if id >= POINTED_DRIPSTONE_WATERLOGGED_END as usize
            && !matches!(state.block(), BlockId::SoulLantern | BlockId::SoulCampfire)
        {
            assert!(!state.is_waterlogged());
        }
        if state.is_waterlogged() {
            assert!(state.block().is_waterloggable());
            let dry = must_state(state.with_waterlogged(false));
            assert!(!dry.is_waterlogged());
            let rewet = must_state(dry.with_waterlogged(true));
            assert!(state_id(rewet) as usize == id);
        }
        assert!(state.waterlogged().is_some() == state.block().is_waterloggable());
        assert!(!(matches!(state.slab_type(), Some(SlabType::Double)) && state.is_waterlogged()));
        assert!(state.can_waterlog() == state.with_waterlogged(true).is_some());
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
