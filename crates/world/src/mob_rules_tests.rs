use super::*;
use domain::blocks::{
    AIR, ANVIL, Axis, BARRIER, BASALT, BEDROCK, BLOCK_ID_MAX, BLUE_ICE, BROWN_MUSHROOM, BlockState,
    CACTUS, CRYING_OBSIDIAN, ChestType, DANDELION, DOOR_LOWER_LAST, DOOR_UPPER, DRAGON_EGG,
    FARMLAND_DRY, FARMLAND_WET, FERN, FIRE, GLASS, HorizontalFacing, JACK_O_LANTERN, LAVA_FALLING,
    LAVA_LEVEL_7, LAVA_SOURCE, LEAVES, LIGHT_BLOCK, MAGMA_BLOCK, MELON, NETHERRACK, OBSIDIAN,
    POINTED_DRIPSTONE, PUMPKIN, RED_SAND, REDSTONE_LAMP, REDSTONE_TORCH, SEA_LANTERN, SHROOMLIGHT,
    SOUL_CAMPFIRE, SOUL_FIRE, SOUL_LANTERN, SOUL_SOIL, SOUL_TORCH, STONE, SUGAR_CANE, SlabType,
    TALL_GRASS_LOWER, TNT, TORCH_STANDING, TorchMount, WATER_FALLING, WATER_SOURCE, WHITE_CONCRETE,
    WHITE_CONCRETE_POWDER, WoodSpecies,
};

#[test]
fn emission_and_attenuation_cover_all_registered_blocks() {
    for id in 0..=BLOCK_ID_MAX {
        let state = state_of(id);
        let expected_emission = match state.map(BlockState::block) {
            Some(
                BlockId::LightBlock
                | BlockId::Lava
                | BlockId::Fire
                | BlockId::Glowstone
                | BlockId::Lantern
                | BlockId::SeaLantern
                | BlockId::JackOLantern
                | BlockId::Shroomlight,
            ) => 15,
            Some(BlockId::Campfire | BlockId::RedstoneLamp)
                if state.and_then(BlockState::lit) == Some(true) =>
            {
                15
            }
            Some(BlockId::Torch) => 14,
            Some(BlockId::Furnace) if state.and_then(BlockState::lit) == Some(true) => 13,
            Some(
                BlockId::SoulFire
                | BlockId::SoulTorch
                | BlockId::SoulLantern
                | BlockId::CryingObsidian,
            ) => 10,
            Some(BlockId::SoulCampfire) if state.and_then(BlockState::lit) == Some(true) => 10,
            Some(BlockId::EnchantingTable) => 7,
            Some(BlockId::RedstoneTorch) if state.and_then(BlockState::lit) == Some(true) => 7,
            Some(BlockId::MagmaBlock) => 3,
            _ => 0,
        };
        assert_eq!(block_emission(id), expected_emission, "emission {id}");

        let expected_atten =
            u8::from(state.is_some_and(|s| s.block() == BlockId::Water || s.is_waterlogged()));
        assert_eq!(
            block_light_attenuation(id),
            expected_atten,
            "attenuation {id}"
        );
    }
    for lava in [LAVA_SOURCE, LAVA_FALLING, LAVA_LEVEL_7] {
        assert_eq!(block_emission(lava), 15);
    }
    assert_eq!(block_emission(FIRE), 15);
    assert_eq!(block_emission(BlockState::fire(15).unwrap().id()), 15);
    assert_eq!(block_emission(SOUL_FIRE), 10);
    assert_eq!(block_emission(NETHERRACK), 0);
    assert_eq!(block_emission(TNT), 0);
    for facing in HorizontalFacing::ALL {
        assert_eq!(block_emission(BlockState::furnace(facing, true).id()), 13);
        assert_eq!(block_emission(BlockState::furnace(facing, false).id()), 0);
        assert_eq!(block_emission(BlockState::jack_o_lantern(facing).id()), 15);
        assert_eq!(
            block_emission(BlockState::soul_campfire(facing, true, false, false).id()),
            10
        );
        assert_eq!(
            block_emission(BlockState::soul_campfire(facing, false, false, false).id()),
            0
        );
    }
    assert_eq!(block_emission(SEA_LANTERN), 15);
    assert_eq!(block_emission(JACK_O_LANTERN), 15);
    assert_eq!(block_emission(SHROOMLIGHT), 15);
    assert_eq!(block_emission(REDSTONE_LAMP), 0);
    assert_eq!(block_emission(BlockState::redstone_lamp(true).id()), 15);
    assert_eq!(block_emission(SOUL_TORCH), 10);
    assert_eq!(block_emission(SOUL_LANTERN), 10);
    assert_eq!(block_emission(SOUL_CAMPFIRE), 10);
    assert_eq!(block_emission(CRYING_OBSIDIAN), 10);
    assert_eq!(block_emission(REDSTONE_TORCH), 7);
    assert_eq!(
        block_emission(BlockState::redstone_torch(TorchMount::Standing, false).id()),
        0
    );
    assert_eq!(block_emission(MAGMA_BLOCK), 3);
}

#[test]
fn light_optical_table_and_properties_differ_match_mob_rules() {
    let table = light_optical_table();
    assert_eq!(table.len(), usize::from(BLOCK_ID_MAX));
    for id in 0..BLOCK_ID_MAX {
        let cell = table.get(id);
        assert_eq!(cell.emission(), block_emission(id), "table emission {id}");
        assert_eq!(cell.is_opaque(), is_block_opaque(id), "table opaque {id}");
        assert_eq!(
            cell.block_step_cost(),
            1 + block_light_attenuation(id),
            "table step cost {id}"
        );
        assert_eq!(
            cell.blocks_direct_sky(),
            blocks_direct_sky(id),
            "table direct sky {id}"
        );
    }
    assert_eq!(
        table.get(BLOCK_ID_MAX),
        engine::native::contracts::light::LightOpticalCell::TRANSPARENT
    );

    assert!(!light_properties_differ(AIR, GLASS));
    assert!(light_properties_differ(AIR, STONE));
    assert!(light_properties_differ(AIR, LEAVES));
    assert!(light_properties_differ(AIR, WATER_SOURCE));
    assert!(light_properties_differ(
        REDSTONE_LAMP,
        BlockState::redstone_lamp(true).id()
    ));
    assert!(light_properties_differ(
        REDSTONE_TORCH,
        BlockState::redstone_torch(TorchMount::Standing, false).id()
    ));
    assert!(light_properties_differ(
        SOUL_LANTERN,
        BlockState::soul_lantern(false, true).id()
    ));
    assert!(!light_properties_differ(SEA_LANTERN, SHROOMLIGHT));
    assert!(light_properties_differ(TORCH_STANDING, SOUL_TORCH));
}

#[test]
fn opacity_and_direct_sky_blocking_cover_all_registered_and_waterlogged_blocks() {
    for id in 0..=BLOCK_ID_MAX {
        let state = state_of(id);
        let kind = state.map(BlockState::block);
        let transparent = kind.is_none_or(|block| {
            block.is_leaves()
                || block.is_sapling()
                || block.is_flower()
                || block.is_mushroom()
                || block.is_double_plant()
                || block.is_bed()
                || crate::arch_shapes::is_non_full_arch_block(id)
                || matches!(
                    block,
                    BlockId::Air
                        | BlockId::Glass
                        | BlockId::Water
                        | BlockId::Lava
                        | BlockId::Fire
                        | BlockId::SoulFire
                        | BlockId::Wheat
                        | BlockId::Potato
                        | BlockId::Carrot
                        | BlockId::ShortGrass
                        | BlockId::Door
                        | BlockId::Torch
                        | BlockId::RedstoneTorch
                        | BlockId::SoulTorch
                        | BlockId::SnowLayer
                        | BlockId::Fern
                        | BlockId::SugarCane
                        | BlockId::Cactus
                )
        });
        assert_eq!(is_block_opaque(id), !transparent, "opaque {id}");
        let waterlogged = state.is_some_and(BlockState::is_waterlogged);
        if waterlogged {
            assert!(
                !is_block_opaque(id),
                "waterlogged block {id} must not be opaque"
            );
            assert_eq!(
                block_light_attenuation(id),
                1,
                "waterlogged attenuation {id}"
            );
            assert!(blocks_direct_sky(id), "waterlogged direct sky {id}");
        }

        let expected_sky_block = !transparent
            || waterlogged
            || kind.is_some_and(|block| {
                block.is_leaves() || matches!(block, BlockId::Water | BlockId::Lava)
            });
        assert_eq!(blocks_direct_sky(id), expected_sky_block, "direct sky {id}");
    }

    for id in 0..BLOCK_ID_MAX {
        if state_of(id).is_some_and(BlockState::is_waterlogged) {
            assert!(!is_block_opaque(id));
            assert!(blocks_direct_sky(id));
            assert_eq!(block_light_attenuation(id), 1);
        }
    }

    for species in WoodSpecies::ALL {
        for distance in 1..=7u8 {
            for persistent in [false, true] {
                let leaf = BlockState::wood_leaves(species, distance, persistent).expect("leaf");
                assert!(!is_block_opaque(leaf.id()));
                assert!(blocks_direct_sky(leaf.id()));
                assert_eq!(block_light_attenuation(leaf.id()), 0);
                let wl_leaf = leaf.with_waterlogged(true).expect("waterlogged leaf").id();
                assert!(!is_block_opaque(wl_leaf));
                assert!(blocks_direct_sky(wl_leaf));
                assert_eq!(block_light_attenuation(wl_leaf), 1);
            }
        }
        for axis in Axis::ALL {
            assert!(is_block_opaque(BlockState::wood_log(species, axis).id()));
        }
        assert!(is_block_opaque(species.planks_block().default_state_id()));
        assert!(!is_block_opaque(species.sapling_block().default_state_id()));
        assert!(!blocks_direct_sky(
            species.sapling_block().default_state_id()
        ));
    }

    for facing in HorizontalFacing::ALL {
        for lit in [false, true] {
            assert!(is_block_opaque(BlockState::furnace(facing, lit).id()));
        }
        for chest_type in ChestType::ALL {
            let dry = BlockState::chest(facing, chest_type);
            let wl = dry.with_waterlogged(true).expect("waterlogged chest");
            assert!(!is_block_opaque(dry.id()));
            assert!(!blocks_direct_sky(dry.id()));
            assert_eq!(block_light_attenuation(dry.id()), 0);
            assert!(!is_block_opaque(wl.id()));
            assert!(blocks_direct_sky(wl.id()));
            assert_eq!(block_light_attenuation(wl.id()), 1);
        }
    }

    let dry_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom).unwrap();
    let wl_slab = dry_slab.with_waterlogged(true).unwrap();
    assert!(!is_block_opaque(dry_slab.id()));
    assert!(!blocks_direct_sky(dry_slab.id()));
    assert_eq!(block_light_attenuation(dry_slab.id()), 0);
    assert!(!is_block_opaque(wl_slab.id()));
    assert!(blocks_direct_sky(wl_slab.id()));
    assert_eq!(block_light_attenuation(wl_slab.id()), 1);

    assert!(is_block_opaque(STONE));
    assert!(is_block_opaque(LIGHT_BLOCK));
    assert!(is_block_opaque(FARMLAND_DRY));
    assert!(is_block_opaque(FARMLAND_WET));
    assert!(is_block_opaque(PUMPKIN));
    assert!(is_block_opaque(MELON));
    for solid in [
        OBSIDIAN,
        BASALT,
        SOUL_SOIL,
        BLUE_ICE,
        NETHERRACK,
        TNT,
        RED_SAND,
        WHITE_CONCRETE_POWDER,
        WHITE_CONCRETE,
        SEA_LANTERN,
        JACK_O_LANTERN,
        REDSTONE_LAMP,
        SHROOMLIGHT,
        MAGMA_BLOCK,
        CRYING_OBSIDIAN,
    ] {
        assert!(is_block_opaque(solid));
        assert!(blocks_direct_sky(solid));
    }
    for non_opaque in [
        ANVIL,
        DRAGON_EGG,
        POINTED_DRIPSTONE,
        REDSTONE_TORCH,
        SOUL_TORCH,
        SOUL_LANTERN,
        SOUL_CAMPFIRE,
    ] {
        assert!(!is_block_opaque(non_opaque));
        assert!(!blocks_direct_sky(non_opaque));
    }
    assert!(!is_block_opaque(CACTUS));
    assert!(!blocks_direct_sky(CACTUS));
    assert!(!is_block_opaque(SUGAR_CANE));
    assert!(!is_block_opaque(DANDELION));
    assert!(!is_block_opaque(GLASS));
    assert!(!blocks_direct_sky(GLASS));
    assert!(!is_block_opaque(LEAVES));
    assert!(blocks_direct_sky(LEAVES));
    assert!(!is_block_opaque(WATER_SOURCE));
    assert!(blocks_direct_sky(WATER_FALLING));
    assert!(!is_block_opaque(LAVA_SOURCE));
    assert!(blocks_direct_sky(LAVA_SOURCE));
    assert!(!is_block_opaque(LAVA_FALLING));
    assert!(blocks_direct_sky(LAVA_FALLING));
    assert!(!is_block_opaque(FIRE));
    assert!(!blocks_direct_sky(FIRE));
    assert!(!is_block_opaque(SOUL_FIRE));
    assert!(!blocks_direct_sky(SOUL_FIRE));
    assert!(!is_block_opaque(BLOCK_ID_MAX));
}

#[test]
fn lightmap_brightness_matches_horizon_curve_and_clamps_above_fifteen() {
    assert_eq!(lightmap_brightness(0), 0.0);
    assert_eq!(lightmap_brightness(15), 1.0);
    assert_eq!(lightmap_brightness(20), 1.0);
    assert!((lightmap_brightness(12) - 0.5).abs() < 1e-6);
    let mut prev = -1.0_f32;
    for level in 0..=15 {
        let value = lightmap_brightness(level);
        assert!(value > prev, "strictly increasing at {level}");
        prev = value;
    }
}

#[test]
fn daylight_and_sky_darken_follow_horizon_thresholds() {
    assert!(is_daylight(0));
    assert!(is_daylight(11_999));
    assert!(!is_daylight(12_000));
    assert!(!is_daylight(23_999));

    assert_eq!(sky_darken(0, false), 0);
    assert_eq!(sky_darken(11_999, false), 0);
    assert_eq!(sky_darken(12_000, false), 11);
    assert_eq!(sky_darken(18_000, false), 11);
    assert_eq!(sky_darken(6_000, true), 10);
    assert_eq!(sky_darken(18_000, true), 10);
}

#[test]
fn spawn_surfaces_and_clearance_cover_all_registered_blocks() {
    for id in 0..=BLOCK_ID_MAX {
        let kind = block_id(id);
        let expected_monster = kind.is_some_and(|block| {
            block.is_log()
                || block.is_planks()
                || block.is_wool()
                || matches!(
                    block,
                    BlockId::Stone
                        | BlockId::Dirt
                        | BlockId::Grass
                        | BlockId::StoneBrick
                        | BlockId::CoalOre
                        | BlockId::IronOre
                        | BlockId::Furnace
                        | BlockId::IronBlock
                        | BlockId::LightBlock
                        | BlockId::Cobblestone
                        | BlockId::SmoothStone
                        | BlockId::Sand
                        | BlockId::Gravel
                        | BlockId::Brick
                        | BlockId::RoofTile
                        | BlockId::Clay
                        | BlockId::SnowBlock
                        | BlockId::MossyCobblestone
                        | BlockId::Workbench
                        | BlockId::Deepslate
                        | BlockId::CobbledDeepslate
                        | BlockId::CopperOre
                        | BlockId::GoldOre
                        | BlockId::RedstoneOre
                        | BlockId::LapisOre
                        | BlockId::DiamondOre
                        | BlockId::DeepslateCoalOre
                        | BlockId::DeepslateIronOre
                        | BlockId::DeepslateCopperOre
                        | BlockId::DeepslateGoldOre
                        | BlockId::DeepslateRedstoneOre
                        | BlockId::DeepslateLapisOre
                        | BlockId::DeepslateDiamondOre
                        | BlockId::Pumpkin
                        | BlockId::Melon
                        | BlockId::OakSlab
                        | BlockId::CobblestoneSlab
                        | BlockId::OakStairs
                        | BlockId::CobblestoneStairs
                        | BlockId::OakTrapdoor
                        | BlockId::Obsidian
                        | BlockId::Basalt
                        | BlockId::SoulSoil
                        | BlockId::BlueIce
                        | BlockId::Sandstone
                        | BlockId::CoalBlock
                        | BlockId::CopperBlock
                        | BlockId::GoldBlock
                        | BlockId::RedstoneBlock
                        | BlockId::LapisBlock
                        | BlockId::DiamondBlock
                        | BlockId::Glowstone
                        | BlockId::Bookshelf
                        | BlockId::Barrel
                        | BlockId::RedSand
                        | BlockId::WhiteConcretePowder
                        | BlockId::WhiteConcrete
                        | BlockId::Netherrack
                        | BlockId::Tnt
                        | BlockId::SeaLantern
                        | BlockId::JackOLantern
                        | BlockId::RedstoneLamp
                        | BlockId::Shroomlight
                        | BlockId::MagmaBlock
                        | BlockId::CryingObsidian
                )
        }) && is_face_sturdy(id, SupportFace::Up, SupportType::Full);
        assert_eq!(
            is_monster_spawn_surface(id),
            expected_monster,
            "monster surface {id}"
        );
        assert_eq!(
            is_animal_spawn_surface(id),
            kind == Some(BlockId::Grass),
            "animal surface {id}"
        );
        let expected_clearance = !state_of(id).is_some_and(BlockState::is_waterlogged)
            && kind.is_some_and(|block| {
                block.is_sapling()
                    || block.is_flower()
                    || block.is_mushroom()
                    || block.is_double_plant()
                    || matches!(
                        block,
                        BlockId::Air
                            | BlockId::Wheat
                            | BlockId::Potato
                            | BlockId::Carrot
                            | BlockId::Torch
                            | BlockId::RedstoneTorch
                            | BlockId::SoulTorch
                            | BlockId::ShortGrass
                            | BlockId::SnowLayer
                            | BlockId::Fern
                            | BlockId::SugarCane
                            | BlockId::OakSign
                            | BlockId::OakWallSign
                    )
            });
        assert_eq!(
            is_valid_mob_spawn_clearance(id),
            expected_clearance,
            "clearance {id}"
        );
    }
    for species in WoodSpecies::ALL {
        for axis in Axis::ALL {
            assert!(is_monster_spawn_surface(
                BlockState::wood_log(species, axis).id()
            ));
        }
        assert!(is_monster_spawn_surface(
            species.planks_block().default_state_id()
        ));
        assert!(!is_monster_spawn_surface(
            species.leaves_block().default_state_id()
        ));
        assert!(!is_monster_spawn_surface(
            species.sapling_block().default_state_id()
        ));
        assert!(is_valid_mob_spawn_clearance(
            species.sapling_block().default_state_id()
        ));
    }
    assert!(is_monster_spawn_surface(PUMPKIN));
    assert!(is_monster_spawn_surface(MELON));
    assert!(is_monster_spawn_surface(OBSIDIAN));
    assert!(is_monster_spawn_surface(BASALT));
    assert!(is_monster_spawn_surface(SOUL_SOIL));
    assert!(is_monster_spawn_surface(BLUE_ICE));
    assert!(is_monster_spawn_surface(NETHERRACK));
    assert!(is_monster_spawn_surface(TNT));
    assert!(!is_monster_spawn_surface(CACTUS));
    assert!(!is_valid_mob_spawn_clearance(CACTUS));
    assert!(is_valid_mob_spawn_clearance(DANDELION));
    assert!(is_valid_mob_spawn_clearance(FERN));
    assert!(is_valid_mob_spawn_clearance(TALL_GRASS_LOWER));
    assert!(is_valid_mob_spawn_clearance(SUGAR_CANE));
    assert!(is_valid_mob_spawn_clearance(BROWN_MUSHROOM));
    for facing in HorizontalFacing::ALL {
        for lit in [false, true] {
            assert!(is_monster_spawn_surface(
                BlockState::furnace(facing, lit).id()
            ));
        }
        for chest_type in ChestType::ALL {
            let dry = BlockState::chest(facing, chest_type);
            let wl = dry.with_waterlogged(true).unwrap();
            assert!(!is_monster_spawn_surface(dry.id()));
            assert!(!is_monster_spawn_surface(wl.id()));
        }
    }
    assert!(!is_monster_spawn_surface(BEDROCK));
    assert!(!is_monster_spawn_surface(BARRIER));
    assert!(!is_monster_spawn_surface(GLASS));
    assert!(!is_monster_spawn_surface(LEAVES));
    assert!(!is_monster_spawn_surface(WATER_SOURCE));
    assert!(!is_monster_spawn_surface(LAVA_SOURCE));
    assert!(!is_monster_spawn_surface(LAVA_FALLING));
    assert!(!is_monster_spawn_surface(FIRE));
    assert!(!is_monster_spawn_surface(SOUL_FIRE));
    assert!(!is_monster_spawn_surface(FARMLAND_DRY));
    assert!(!is_monster_spawn_surface(DOOR_LOWER_LAST));
    assert!(!is_monster_spawn_surface(DOOR_UPPER));
    assert!(!is_valid_mob_spawn_clearance(WATER_SOURCE));
    assert!(!is_valid_mob_spawn_clearance(LAVA_SOURCE));
    assert!(!is_valid_mob_spawn_clearance(LAVA_FALLING));
    assert!(!is_valid_mob_spawn_clearance(FIRE));
    assert!(!is_valid_mob_spawn_clearance(SOUL_FIRE));
    assert!(!is_valid_mob_spawn_clearance(DOOR_UPPER));
}

#[test]
fn monster_darkness_and_animal_brightness_boundaries() {
    assert!(!is_dark_enough_for_monster(0, 1, 11, 31, 7));
    assert!(is_dark_enough_for_monster(0, 0, 0, 0, 0));

    assert!(!is_dark_enough_for_monster(15, 0, 11, 14, 7));
    assert!(is_dark_enough_for_monster(15, 0, 11, 15, 4));
    assert!(!is_dark_enough_for_monster(15, 0, 11, 15, 3));
    assert!(is_dark_enough_for_monster(15, 0, 11, 32 + 15, 8 + 4));

    assert!(!is_dark_enough_for_monster(15, 0, 0, 31, 7));
    assert!(is_dark_enough_for_monster(15, 0, 10, 31, 5));
    assert!(!is_dark_enough_for_monster(15, 0, 10, 31, 4));
    assert!(is_dark_enough_for_monster(4, 0, 11, 4, 0));

    assert!(!is_bright_for_animal(8, 8));
    assert!(is_bright_for_animal(9, 0));
    assert!(is_bright_for_animal(0, 9));
    assert!(is_bright_for_animal(15, 0));
}
