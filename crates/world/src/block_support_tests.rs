use super::*;
use crate::ray_shapes::door_box;
use domain::blocks::{
    AIR, ANVIL, Axis, BASALT, BLOCK_ID_MAX, BLUE_ICE, BlockState, CACTUS, CHIPPED_ANVIL, ChestType,
    DAMAGED_ANVIL, DANDELION, DIRT, DRAGON_EGG, DoorHalf, FARMLAND_DRY, FIRE, GLASS, GRASS,
    LAVA_FALLING, LAVA_LEVEL_7, LAVA_SOURCE, LEAVES, MELON, NETHERRACK, OAK_PLANKS, OBSIDIAN,
    POINTED_DRIPSTONE, PUMPKIN, RED_SAND, SAND, SHORT_GRASS, SOUL_FIRE, SOUL_SOIL, STONE,
    SUGAR_CANE, SlabType, WATER_FALLING, WATER_SOURCE, WHITE_CONCRETE, WHITE_CONCRETE_POWDER,
    WoodSpecies,
};

fn slab_covers_face(b: engine::native::contracts::raycast::RayBox, face: SupportFace) -> bool {
    let full_x = b.min[0] == 0.0 && b.max[0] == 1.0;
    let full_y = b.min[1] == 0.0 && b.max[1] == 1.0;
    let full_z = b.min[2] == 0.0 && b.max[2] == 1.0;
    match face {
        SupportFace::Down => b.min[1] == 0.0 && full_x && full_z,
        SupportFace::Up => b.max[1] == 1.0 && full_x && full_z,
        SupportFace::North => b.min[2] == 0.0 && full_x && full_y,
        SupportFace::South => b.max[2] == 1.0 && full_x && full_y,
        SupportFace::West => b.min[0] == 0.0 && full_z && full_y,
        SupportFace::East => b.max[0] == 1.0 && full_z && full_y,
    }
}

#[test]
fn support_face_offsets_and_opposites_are_involutions() {
    for face in SupportFace::ALL {
        let opp = face.opposite();
        assert_eq!(opp.opposite(), face);
        let (x, y, z) = face.offset();
        let (ox, oy, oz) = opp.offset();
        assert_eq!((x + ox, y + oy, z + oz), (0, 0, 0));
    }
}

#[test]
fn face_sturdiness_covers_all_registered_blocks_and_unregistered_sentinel() {
    for id in 0..=BLOCK_ID_MAX {
        for face in SupportFace::ALL {
            for kind in [SupportType::Full, SupportType::Center] {
                let sturdy = is_face_sturdy(id, face, kind);
                let expected = match state_of(id).map(BlockState::block) {
                    None => false,
                    Some(block)
                        if block.is_leaves()
                            || block.is_sapling()
                            || block.is_flower()
                            || block.is_mushroom()
                            || block.is_double_plant() =>
                    {
                        false
                    }
                    Some(
                        BlockId::Air
                        | BlockId::Water
                        | BlockId::Lava
                        | BlockId::Fire
                        | BlockId::SoulFire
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
                        | BlockId::Cactus
                        | BlockId::OakSign
                        | BlockId::OakWallSign,
                    ) => false,
                    Some(block) if block.is_bed() => face == SupportFace::Down,
                    Some(BlockId::Farmland) => face == SupportFace::Down,
                    Some(BlockId::Composter) => face != SupportFace::Up,
                    Some(BlockId::Door) => door_slab_face(id) == Some(face),
                    Some(BlockId::OakSlab | BlockId::CobblestoneSlab) => {
                        match state_of(id).and_then(|s| s.slab_type()) {
                            Some(domain::blocks::SlabType::Double) => true,
                            Some(domain::blocks::SlabType::Bottom) => face == SupportFace::Down,
                            Some(domain::blocks::SlabType::Top) => face == SupportFace::Up,
                            None => false,
                        }
                    }
                    Some(BlockId::OakStairs | BlockId::CobblestoneStairs) => {
                        let st = state_of(id).unwrap();
                        let half_ok = matches!(
                            (st.vertical_half(), face),
                            (
                                Some(domain::blocks::VerticalHalf::Bottom),
                                SupportFace::Down
                            ) | (Some(domain::blocks::VerticalHalf::Top), SupportFace::Up)
                        );
                        let matches_dir = |dir: HorizontalFacing| {
                            matches!(
                                (dir, face),
                                (HorizontalFacing::North, SupportFace::North)
                                    | (HorizontalFacing::South, SupportFace::South)
                                    | (HorizontalFacing::East, SupportFace::East)
                                    | (HorizontalFacing::West, SupportFace::West)
                            )
                        };
                        let back_ok = match (st.stair_shape(), st.facing()) {
                            (Some(domain::blocks::StairShape::Straight), Some(f)) => matches_dir(f),
                            (Some(domain::blocks::StairShape::InnerLeft), Some(f)) => {
                                matches_dir(f) || matches_dir(f.counter_clockwise())
                            }
                            (Some(domain::blocks::StairShape::InnerRight), Some(f)) => {
                                matches_dir(f) || matches_dir(f.clockwise())
                            }
                            _ => false,
                        };
                        half_ok || back_ok
                    }
                    Some(BlockId::OakTrapdoor) => {
                        let st = state_of(id).unwrap();
                        if st.open() == Some(true) {
                            matches!(
                                (st.facing(), face),
                                (Some(HorizontalFacing::North), SupportFace::South)
                                    | (Some(HorizontalFacing::South), SupportFace::North)
                                    | (Some(HorizontalFacing::West), SupportFace::East)
                                    | (Some(HorizontalFacing::East), SupportFace::West)
                            )
                        } else {
                            matches!(
                                (st.vertical_half(), face),
                                (
                                    Some(domain::blocks::VerticalHalf::Bottom),
                                    SupportFace::Down
                                ) | (Some(domain::blocks::VerticalHalf::Top), SupportFace::Up)
                            )
                        }
                    }
                    Some(BlockId::OakFence | BlockId::CobblestoneWall) => {
                        face == SupportFace::Up && kind == SupportType::Center
                    }
                    Some(
                        BlockId::Chest
                        | BlockId::OakFenceGate
                        | BlockId::Ladder
                        | BlockId::GlassPane
                        | BlockId::IronBars
                        | BlockId::WhiteCarpet
                        | BlockId::Lantern
                        | BlockId::SoulLantern
                        | BlockId::Campfire
                        | BlockId::SoulCampfire
                        | BlockId::Anvil
                        | BlockId::ChippedAnvil
                        | BlockId::DamagedAnvil
                        | BlockId::EnchantingTable
                        | BlockId::DragonEgg
                        | BlockId::PointedDripstone,
                    ) => false,
                    Some(_) => true,
                };
                assert_eq!(sturdy, expected, "block {id} face {face:?} kind {kind:?}");
            }
        }
    }
    for species in WoodSpecies::ALL {
        for face in SupportFace::ALL {
            assert!(is_face_sturdy(
                species.log_block().default_state_id(),
                face,
                SupportType::Full
            ));
            assert!(is_face_sturdy(
                species.planks_block().default_state_id(),
                face,
                SupportType::Full
            ));
            assert!(!is_face_sturdy(
                species.leaves_block().default_state_id(),
                face,
                SupportType::Center
            ));
            assert!(!is_face_sturdy(
                species.sapling_block().default_state_id(),
                face,
                SupportType::Center
            ));
        }
    }
    for face in SupportFace::ALL {
        assert!(is_face_sturdy(PUMPKIN, face, SupportType::Full));
        assert!(is_face_sturdy(MELON, face, SupportType::Full));
        assert!(is_face_sturdy(RED_SAND, face, SupportType::Full));
        assert!(is_face_sturdy(
            WHITE_CONCRETE_POWDER,
            face,
            SupportType::Full
        ));
        assert!(is_face_sturdy(WHITE_CONCRETE, face, SupportType::Full));
        for non_sturdy in [
            ANVIL,
            CHIPPED_ANVIL,
            DAMAGED_ANVIL,
            DRAGON_EGG,
            POINTED_DRIPSTONE,
        ] {
            assert!(!is_face_sturdy(non_sturdy, face, SupportType::Full));
            assert!(!is_face_sturdy(non_sturdy, face, SupportType::Center));
        }
        assert!(!is_face_sturdy(CACTUS, face, SupportType::Center));
        assert!(!is_face_sturdy(SUGAR_CANE, face, SupportType::Center));
        for facing in HorizontalFacing::ALL {
            for chest_type in ChestType::ALL {
                let dry = BlockState::chest(facing, chest_type);
                let wl = dry.with_waterlogged(true).unwrap();
                assert!(!is_face_sturdy(dry.id(), face, SupportType::Full));
                assert!(!is_face_sturdy(dry.id(), face, SupportType::Center));
                assert!(!is_face_sturdy(wl.id(), face, SupportType::Full));
                assert!(!is_face_sturdy(wl.id(), face, SupportType::Center));
            }
        }
    }
}

#[test]
fn door_slab_faces_and_sturdiness_cover_all_32_states() {
    for (legacy_id, expected_face) in [
        (62u16, SupportFace::South),
        (63, SupportFace::East),
        (64, SupportFace::West),
        (65, SupportFace::South),
        (66, SupportFace::North),
        (67, SupportFace::West),
        (68, SupportFace::East),
        (69, SupportFace::North),
    ] {
        assert_eq!(door_slab_face(legacy_id), Some(expected_face));
    }

    for facing in HorizontalFacing::ALL {
        for half in DoorHalf::ALL {
            let left_open = BlockState::door(facing, half, DoorHinge::Left, true).id();
            let right_open = BlockState::door(facing, half, DoorHinge::Right, true).id();
            let left_face = door_slab_face(left_open).expect("left open face");
            let right_face = door_slab_face(right_open).expect("right open face");
            assert_eq!(left_face.opposite(), right_face, "facing {facing:?}");
        }
        for hinge in DoorHinge::ALL {
            for open in [false, true] {
                let lower = BlockState::door(facing, DoorHalf::Lower, hinge, open).id();
                let upper = BlockState::door(facing, DoorHalf::Upper, hinge, open).id();
                let expected_face = door_slab_face(lower).expect("door slab face");
                assert_eq!(door_slab_face(upper), Some(expected_face));
                for id in [lower, upper] {
                    let b = door_box(id);
                    for face in SupportFace::ALL {
                        let covers = slab_covers_face(b, face);
                        assert_eq!(covers, face == expected_face, "door {id} face {face:?}");
                        assert_eq!(
                            is_face_sturdy(id, face, SupportType::Full),
                            covers,
                            "door {id} face {face:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn torch_attachment_and_survival_predicates_match_table() {
    for id in 0..=BLOCK_ID_MAX {
        let state = state_of(id);
        let kind = state.map(BlockState::block);
        if let Some(attachment) = torch_attachment(id) {
            assert!(
                matches!(
                    kind,
                    Some(BlockId::Torch | BlockId::RedstoneTorch | BlockId::SoulTorch)
                ),
                "unexpected torch attachment for {id} ({kind:?})"
            );
            assert_eq!(
                attachment.support_offset,
                attachment.required_support_face.opposite().offset(),
                "torch {id}"
            );
            let expected_kind =
                if state.and_then(BlockState::torch_mount) == Some(TorchMount::Standing) {
                    SupportType::Center
                } else {
                    SupportType::Full
                };
            assert_eq!(attachment.support_type, expected_kind, "torch {id}");
        } else {
            assert!(
                !matches!(
                    kind,
                    Some(BlockId::Torch | BlockId::RedstoneTorch | BlockId::SoulTorch)
                ),
                "missing torch attachment for {id} ({kind:?})"
            );
        }
        assert_eq!(
            is_snow_ground_block(id),
            matches!(
                kind,
                Some(
                    BlockId::Grass
                        | BlockId::Dirt
                        | BlockId::Stone
                        | BlockId::Sand
                        | BlockId::Sandstone
                        | BlockId::Gravel
                        | BlockId::SnowBlock
                )
            ),
            "snow ground {id}"
        );
        assert_eq!(
            is_snow_canopy_block(id),
            kind.is_some_and(|block| block.is_log() || block.is_leaves()),
            "snow canopy {id}"
        );
        assert_eq!(supports_crop(id), kind == Some(BlockId::Farmland));
        assert_eq!(
            supports_sapling(id),
            matches!(kind, Some(BlockId::Dirt | BlockId::Grass))
        );
        assert_eq!(supports_short_grass(id), kind == Some(BlockId::Grass));
        assert_eq!(
            supports_ground_flora(id),
            matches!(kind, Some(BlockId::Dirt | BlockId::Grass))
        );
        assert_eq!(
            supports_sugar_cane_base(id),
            matches!(kind, Some(BlockId::Dirt | BlockId::Grass | BlockId::Sand))
        );
        assert_eq!(
            supports_cactus_base(id),
            matches!(kind, Some(BlockId::Sand | BlockId::Cactus))
        );
        let expected_empty_non_lava = kind.is_some_and(|block| {
            matches!(
                block,
                BlockId::Air
                    | BlockId::Water
                    | BlockId::Fire
                    | BlockId::SoulFire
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
            ) || block.is_sapling()
                || block.is_flower()
                || block.is_mushroom()
                || block.is_double_plant()
        });
        assert_eq!(
            blocks_cactus_neighbor(id),
            !expected_empty_non_lava,
            "blocks cactus neighbor {id}"
        );
        assert_eq!(
            supports_mushroom(id),
            is_face_sturdy(id, SupportFace::Up, SupportType::Full),
            "supports mushroom {id}"
        );
        assert_eq!(
            farmland_survives_under(id),
            expected_empty_non_lava,
            "farmland survives under {id}"
        );
        let expected_grass_alive = state.is_some_and(|st| {
            if st.is_waterlogged() {
                return false;
            }
            match st.block() {
                BlockId::Water => !matches!(st.water_level(), Some(0)),
                BlockId::Lava => false,
                BlockId::Air
                | BlockId::Fire
                | BlockId::SoulFire
                | BlockId::Barrier
                | BlockId::Glass
                | BlockId::Farmland
                | BlockId::Wheat
                | BlockId::Potato
                | BlockId::Carrot
                | BlockId::Door
                | BlockId::Torch
                | BlockId::RedstoneTorch
                | BlockId::SoulTorch
                | BlockId::Bed
                | BlockId::ShortGrass
                | BlockId::SnowLayer
                | BlockId::Fern
                | BlockId::SugarCane
                | BlockId::Cactus => true,
                block => {
                    block.is_bed()
                        || block.is_leaves()
                        || block.is_sapling()
                        || block.is_flower()
                        || block.is_mushroom()
                        || block.is_double_plant()
                        || crate::arch_shapes::is_non_full_arch_block(id)
                }
            }
        });
        assert_eq!(
            grass_survives_under(id),
            expected_grass_alive,
            "grass survives under {id}"
        );
        let expected_tick = kind.is_some_and(|block| {
            matches!(
                block,
                BlockId::Grass
                    | BlockId::Farmland
                    | BlockId::Wheat
                    | BlockId::Potato
                    | BlockId::Carrot
                    | BlockId::SugarCane
                    | BlockId::Cactus
                    | BlockId::Lava
            ) || block.is_sapling()
        }) || state.is_some_and(|s| {
            s.block().is_leaves() && s.leaf_distance() == Some(7) && s.persistent() == Some(false)
        });
        assert_eq!(
            is_core_random_tick_block(id),
            expected_tick,
            "core random tick {id}"
        );
    }
    for species in WoodSpecies::ALL {
        for distance in 1..=7u8 {
            for persistent in [false, true] {
                let leaf = BlockState::wood_leaves(species, distance, persistent)
                    .expect("leaf")
                    .id();
                assert_eq!(
                    is_core_random_tick_block(leaf),
                    distance == 7 && !persistent
                );
                assert_eq!(snow_support(leaf), Some(SnowSupport::Canopy));
                assert!(grass_survives_under(leaf));
                assert!(blocks_cactus_neighbor(leaf));
                assert!(!supports_mushroom(leaf));
            }
        }
        for axis in Axis::ALL {
            let log = BlockState::wood_log(species, axis).id();
            assert_eq!(snow_support(log), Some(SnowSupport::Canopy));
            assert!(!grass_survives_under(log));
            assert!(supports_mushroom(log));
        }
        let sapling = species.sapling_block().default_state_id();
        assert!(is_core_random_tick_block(sapling));
        assert!(farmland_survives_under(sapling));
        assert!(grass_survives_under(sapling));
        assert!(!blocks_cactus_neighbor(sapling));
    }
    for age in 0..=15u8 {
        assert!(is_core_random_tick_block(
            BlockState::sugar_cane(age).expect("sugar cane").id()
        ));
        assert!(is_core_random_tick_block(
            BlockState::cactus(age).expect("cactus").id()
        ));
    }
    assert!(supports_ground_flora(DIRT));
    assert!(supports_ground_flora(GRASS));
    assert!(!supports_ground_flora(SAND));
    assert!(supports_sugar_cane_base(DIRT));
    assert!(supports_sugar_cane_base(GRASS));
    assert!(supports_sugar_cane_base(SAND));
    assert!(!supports_sugar_cane_base(STONE));
    assert!(supports_cactus_base(SAND));
    assert!(supports_cactus_base(CACTUS));
    assert!(!supports_cactus_base(DIRT));
    assert!(!blocks_cactus_neighbor(AIR));
    assert!(!blocks_cactus_neighbor(WATER_SOURCE));
    assert!(!blocks_cactus_neighbor(SHORT_GRASS));
    assert!(!blocks_cactus_neighbor(DANDELION));
    assert!(!blocks_cactus_neighbor(SUGAR_CANE));
    assert!(blocks_cactus_neighbor(LAVA_SOURCE));
    assert!(blocks_cactus_neighbor(CACTUS));
    assert!(blocks_cactus_neighbor(STONE));
    assert!(blocks_cactus_neighbor(PUMPKIN));
    assert!(supports_mushroom(STONE));
    assert!(supports_mushroom(PUMPKIN));
    assert!(supports_mushroom(MELON));
    assert!(!supports_mushroom(FARMLAND_DRY));
    assert!(!supports_mushroom(CACTUS));
    assert!(!grass_survives_under(PUMPKIN));
    assert!(!grass_survives_under(MELON));
    assert!(grass_survives_under(CACTUS));
    assert!(!farmland_survives_under(CACTUS));
    assert!(!grass_survives_under(
        BlockState::furnace(HorizontalFacing::South, true).id()
    ));
    let dry_chest = BlockState::chest(HorizontalFacing::East, ChestType::Left);
    let wl_chest = dry_chest.with_waterlogged(true).unwrap();
    assert!(grass_survives_under(dry_chest.id()));
    assert!(!grass_survives_under(wl_chest.id()));
    assert!(!grass_survives_under(WATER_SOURCE));
    assert!(grass_survives_under(WATER_FALLING));
    let dry_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom).unwrap();
    assert!(grass_survives_under(dry_slab.id()));
    assert!(!grass_survives_under(
        dry_slab.with_waterlogged(true).unwrap().id()
    ));
    for id in 0..BLOCK_ID_MAX {
        if state_of(id).is_some_and(BlockState::is_waterlogged) {
            assert!(!grass_survives_under(id), "waterlogged {id} kills grass");
        }
    }
    assert_eq!(
        lantern_attachment(BlockState::lantern(false, false).id()),
        Some(TorchAttachment {
            support_offset: (0, -1, 0),
            required_support_face: SupportFace::Up,
            support_type: SupportType::Center,
        })
    );
    assert_eq!(
        lantern_attachment(BlockState::lantern(true, true).id()),
        Some(TorchAttachment {
            support_offset: (0, 1, 0),
            required_support_face: SupportFace::Down,
            support_type: SupportType::Center,
        })
    );
    assert_eq!(
        lantern_attachment(BlockState::soul_lantern(false, false).id()),
        lantern_attachment(BlockState::lantern(false, false).id())
    );
    assert_eq!(
        lantern_attachment(BlockState::soul_lantern(true, true).id()),
        lantern_attachment(BlockState::lantern(true, true).id())
    );
    assert_eq!(lantern_attachment(STONE), None);
    assert!(supports_standing_sign(STONE));
    assert!(!supports_standing_sign(AIR));
    assert!(!supports_standing_sign(domain::blocks::OAK_SIGN));
    assert!(supports_wall_sign(STONE));
    assert!(!supports_wall_sign(AIR));
    assert!(!supports_wall_sign(domain::blocks::OAK_WALL_SIGN));
    for (facing, offset, face) in [
        (HorizontalFacing::North, (0, 0, 1), SupportFace::North),
        (HorizontalFacing::South, (0, 0, -1), SupportFace::South),
        (HorizontalFacing::West, (1, 0, 0), SupportFace::West),
        (HorizontalFacing::East, (-1, 0, 0), SupportFace::East),
    ] {
        for wl in [false, true] {
            let id = BlockState::oak_wall_sign(facing, wl).id();
            assert_eq!(
                wall_sign_attachment(id),
                Some(TorchAttachment {
                    support_offset: offset,
                    required_support_face: face,
                    support_type: SupportType::Full,
                })
            );
        }
    }
    assert_eq!(wall_sign_attachment(domain::blocks::OAK_SIGN), None);
    assert!(grass_survives_under(domain::blocks::RED_BED));
    assert!(grass_survives_under(domain::blocks::LANTERN));
    assert!(grass_survives_under(domain::blocks::CAMPFIRE));
    assert!(grass_survives_under(domain::blocks::ANVIL));
    assert!(grass_survives_under(domain::blocks::ENCHANTING_TABLE));
    assert!(grass_survives_under(domain::blocks::COMPOSTER));
    assert!(grass_survives_under(domain::blocks::OAK_SIGN));
    let wl_fence = BlockId::OakFence
        .default_state()
        .with_waterlogged(true)
        .unwrap()
        .id();
    assert!(!supports_fire(AIR, [AIR, AIR, wl_fence, AIR, AIR, AIR]));
    assert!(!farmland_survives_under(LAVA_SOURCE));
    assert!(!farmland_survives_under(LAVA_FALLING));
    assert!(!grass_survives_under(LAVA_SOURCE));
    assert!(!grass_survives_under(LAVA_LEVEL_7));
    assert!(grass_survives_under(FIRE));
    assert!(grass_survives_under(SOUL_FIRE));
    assert!(!grass_survives_under(NETHERRACK));
    assert!(is_core_random_tick_block(LAVA_SOURCE));
    assert!(is_core_random_tick_block(LAVA_FALLING));
    assert!(is_core_random_tick_block(LAVA_LEVEL_7));
    assert!(!is_core_random_tick_block(DIRT));
    assert!(!is_core_random_tick_block(FIRE));
    assert!(!is_core_random_tick_block(SOUL_FIRE));
    assert!(!is_core_random_tick_block(NETHERRACK));
    assert!(supports_fire(STONE, [AIR; 6]));
    assert!(supports_fire(OBSIDIAN, [AIR; 6]));
    assert!(supports_fire(BASALT, [AIR; 6]));
    assert!(supports_fire(SOUL_SOIL, [AIR; 6]));
    assert!(supports_fire(BLUE_ICE, [AIR; 6]));
    assert!(supports_fire(NETHERRACK, [AIR; 6]));
    assert!(is_face_sturdy(
        NETHERRACK,
        SupportFace::Up,
        SupportType::Full
    ));
    assert!(!is_face_sturdy(
        SOUL_FIRE,
        SupportFace::Up,
        SupportType::Center
    ));
    assert!(supports_fire(AIR, [AIR, AIR, OAK_PLANKS, AIR, AIR, AIR]));
    assert!(!supports_fire(AIR, [AIR; 6]));
    assert!(!supports_fire(AIR, [STONE; 6]));
    assert!(is_face_sturdy(GLASS, SupportFace::Up, SupportType::Full));
    assert!(!is_face_sturdy(
        LEAVES,
        SupportFace::Up,
        SupportType::Center
    ));
}
