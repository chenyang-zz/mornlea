use super::*;
use crate::ray_shapes::door_box;
use domain::blocks::{
    Axis, BLOCK_ID_MAX, BlockState, ChestType, DIRT, DOOR_LOWER_FIRST, GLASS, LEAVES, STONE,
    TORCH_STANDING, WATER_SOURCE,
};
use std::cell::Cell;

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
    let called = Cell::new(false);
    for id in 0..=BLOCK_ID_MAX {
        for face in SupportFace::ALL {
            for kind in [SupportType::Full, SupportType::Center] {
                called.set(false);
                let sturdy = is_face_sturdy(
                    id,
                    || {
                        called.set(true);
                        Some(DOOR_LOWER_FIRST)
                    },
                    face,
                    kind,
                );
                if id != DOOR_UPPER {
                    assert!(!called.get(), "unexpected below query for block {id}");
                }
                let expected = match state_of(id).map(BlockState::block) {
                    None => false,
                    Some(
                        BlockId::Air
                        | BlockId::Leaves
                        | BlockId::Water
                        | BlockId::Wheat
                        | BlockId::Potato
                        | BlockId::Carrot
                        | BlockId::Torch
                        | BlockId::ShortGrass
                        | BlockId::SnowLayer
                        | BlockId::Sapling,
                    ) => false,
                    Some(BlockId::Farmland | BlockId::Bed) => face == SupportFace::Down,
                    Some(BlockId::Door) => {
                        let target = if id == DOOR_UPPER {
                            DOOR_LOWER_FIRST
                        } else {
                            id
                        };
                        door_slab_face(target) == Some(face)
                    }
                    Some(_) => true,
                };
                assert_eq!(sturdy, expected, "block {id} face {face:?} kind {kind:?}");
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
        assert_eq!(door_lower_slab_face(legacy_id), Some(expected_face));
    }

    let called = Cell::new(false);
    for facing in HorizontalFacing::ALL {
        for half in DoorHalf::ALL {
            let left_open = BlockState::door(facing, half, DoorHinge::Left, true).id();
            let right_open = BlockState::door(facing, half, DoorHinge::Right, true).id();
            let left_face = door_slab_face(left_open).expect("left open face");
            let right_face = door_slab_face(right_open).expect("right open face");
            assert_eq!(left_face.opposite(), right_face, "facing {facing:?}");
            for hinge in DoorHinge::ALL {
                for open in [false, true] {
                    let id = BlockState::door(facing, half, hinge, open).id();
                    let expected_face = door_slab_face(id).expect("door slab face");
                    assert_eq!(
                        door_lower_slab_face(id),
                        (half == DoorHalf::Lower).then_some(expected_face)
                    );
                    let b = door_box(id);
                    for face in SupportFace::ALL {
                        let covers = slab_covers_face(b, face);
                        assert_eq!(covers, face == expected_face, "door {id} face {face:?}");
                        called.set(false);
                        let sturdy = is_face_sturdy(
                            id,
                            || {
                                called.set(true);
                                None
                            },
                            face,
                            SupportType::Full,
                        );
                        if id != DOOR_UPPER {
                            assert!(!called.get(), "unexpected below query for {id}");
                        }
                        assert_eq!(sturdy, covers, "door {id} face {face:?}");
                        if half == DoorHalf::Lower {
                            assert_eq!(
                                is_face_sturdy(DOOR_UPPER, || Some(id), face, SupportType::Full),
                                covers,
                                "upper over {id} face {face:?}"
                            );
                        }
                    }
                }
            }
        }
    }
    for face in SupportFace::ALL {
        let expected = face == SupportFace::South;
        assert_eq!(
            is_face_sturdy(DOOR_UPPER, || None, face, SupportType::Full),
            expected
        );
        assert_eq!(
            is_face_sturdy(DOOR_UPPER, || Some(STONE), face, SupportType::Full),
            expected
        );
    }
}

#[test]
fn torch_attachment_and_survival_predicates_match_table() {
    for id in 0..=BLOCK_ID_MAX {
        let state = state_of(id);
        let kind = state.map(BlockState::block);
        if let Some(attachment) = torch_attachment(id) {
            assert_eq!(kind, Some(BlockId::Torch));
            assert_eq!(
                attachment.support_offset,
                attachment.required_support_face.opposite().offset(),
                "torch {id}"
            );
            let expected_kind = if id == TORCH_STANDING {
                SupportType::Center
            } else {
                SupportType::Full
            };
            assert_eq!(attachment.support_type, expected_kind, "torch {id}");
        } else {
            assert_ne!(kind, Some(BlockId::Torch));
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
                        | BlockId::Gravel
                        | BlockId::SnowBlock
                )
            ),
            "snow ground {id}"
        );
        assert_eq!(
            is_snow_canopy_block(id),
            matches!(kind, Some(BlockId::OakLog | BlockId::Leaves)),
            "snow canopy {id}"
        );
        assert_eq!(supports_crop(id), kind == Some(BlockId::Farmland));
        assert_eq!(
            supports_sapling(id),
            matches!(kind, Some(BlockId::Dirt | BlockId::Grass))
        );
        assert_eq!(supports_short_grass(id), kind == Some(BlockId::Grass));
        assert_eq!(
            farmland_survives_under(id),
            matches!(
                kind,
                Some(
                    BlockId::Air
                        | BlockId::Water
                        | BlockId::Wheat
                        | BlockId::Potato
                        | BlockId::Carrot
                        | BlockId::Torch
                        | BlockId::ShortGrass
                        | BlockId::SnowLayer
                        | BlockId::Sapling
                )
            ),
            "farmland survives under {id}"
        );
        let expected_grass_alive = matches!(
            kind,
            Some(
                BlockId::Air
                    | BlockId::Barrier
                    | BlockId::Leaves
                    | BlockId::Glass
                    | BlockId::Farmland
                    | BlockId::Wheat
                    | BlockId::Potato
                    | BlockId::Carrot
                    | BlockId::Door
                    | BlockId::Torch
                    | BlockId::Bed
                    | BlockId::ShortGrass
                    | BlockId::SnowLayer
                    | BlockId::Sapling
            )
        ) || (kind == Some(BlockId::Water) && id != WATER_SOURCE);
        assert_eq!(
            grass_survives_under(id),
            expected_grass_alive,
            "grass survives under {id}"
        );
        let expected_tick = matches!(
            kind,
            Some(
                BlockId::Grass
                    | BlockId::Farmland
                    | BlockId::Wheat
                    | BlockId::Potato
                    | BlockId::Carrot
                    | BlockId::Sapling
            )
        ) || state.is_some_and(|s| {
            s.block() == BlockId::Leaves
                && s.leaf_distance() == Some(7)
                && s.persistent() == Some(false)
        });
        assert_eq!(
            is_core_random_tick_block(id),
            expected_tick,
            "core random tick {id}"
        );
    }
    for distance in 1..=7u8 {
        for persistent in [false, true] {
            let leaf = BlockState::leaves(distance, persistent).expect("leaf").id();
            assert_eq!(
                is_core_random_tick_block(leaf),
                distance == 7 && !persistent
            );
            assert_eq!(snow_support(leaf), Some(SnowSupport::Canopy));
        }
    }
    assert!(!grass_survives_under(BlockState::oak_log(Axis::X).id()));
    assert!(!grass_survives_under(
        BlockState::furnace(HorizontalFacing::South, true).id()
    ));
    assert!(!grass_survives_under(
        BlockState::chest(HorizontalFacing::East, ChestType::Left).id()
    ));
    assert!(!is_core_random_tick_block(DIRT));
    assert!(is_face_sturdy(
        GLASS,
        || None,
        SupportFace::Up,
        SupportType::Full
    ));
    assert!(!is_face_sturdy(
        LEAVES,
        || None,
        SupportFace::Up,
        SupportType::Center
    ));
}
