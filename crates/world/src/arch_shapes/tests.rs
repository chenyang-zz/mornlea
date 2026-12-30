use domain::blocks::{
    AIR, BLOCK_ID_MAX, BlockId, BlockState, COBBLESTONE, ChestType, Connect4, DRAGON_EGG,
    DripstoneThickness, GLASS, HorizontalFacing, LADDER, OAK_FENCE, OAK_PLANKS, SlabType,
    StairShape, VerticalDirection, VerticalHalf, WHITE_CARPET, WallSide, state_of,
};
use engine::native::contracts::collision::CellBoxes;
use engine::native::contracts::raycast::{RayBlockMode, RayBox, RayShape};

use super::*;
use crate::block_support::{
    SupportFace, SupportType, is_face_sturdy, ladder_attachment, supports_carpet,
};
use crate::fluid_rules::block_fluid_info;
use crate::mob_rules::is_block_opaque;
use crate::ray_shapes::block_ray_shape;

#[test]
fn architectural_shapes_cover_all_families_collision_outline_and_mesh() {
    for half in VerticalHalf::ALL {
        for shape in StairShape::ALL {
            let stair =
                BlockState::stairs(BlockId::OakStairs, HorizontalFacing::North, half, shape)
                    .unwrap()
                    .id();
            let mesh = block_mesh_sub_boxes(stair);
            let expected_boxes = match shape {
                StairShape::InnerLeft | StairShape::InnerRight => 3,
                _ => 2,
            };
            assert_eq!(mesh.len(), expected_boxes, "stair {half:?} {shape:?}");
            assert!(mesh.iter().all(|b| b.is_valid()));
            assert!(!is_block_opaque(stair));
        }
    }

    let bottom = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let top = BlockState::slab(BlockId::OakSlab, SlabType::Top)
        .unwrap()
        .id();
    let double = BlockState::slab(BlockId::OakSlab, SlabType::Double)
        .unwrap()
        .id();
    assert_eq!(block_mesh_sub_boxes(bottom).len(), 1);
    assert_eq!(block_mesh_sub_boxes(top).len(), 1);
    assert!(block_mesh_sub_boxes(double).is_empty());
    assert!(!is_block_opaque(bottom));
    assert!(!is_block_opaque(top));
    assert!(is_block_opaque(double));
    assert!(is_face_sturdy(bottom, SupportFace::Down, SupportType::Full));
    assert!(!is_face_sturdy(bottom, SupportFace::Up, SupportType::Full));
    assert!(is_face_sturdy(top, SupportFace::Up, SupportType::Full));
    assert!(is_face_sturdy(
        double,
        SupportFace::North,
        SupportType::Full
    ));

    let all_conn = Connect4::from_dirs(true, true, true, true);
    let fence_full = BlockState::fence(all_conn).id();
    assert_eq!(block_mesh_sub_boxes(fence_full).len(), 9);
    let Some(CellBoxes::Slice(fence_col)) = arch_collision_boxes(fence_full) else {
        panic!("expected multi-box fence collision");
    };
    assert_eq!(fence_col.len(), 5);
    assert!(fence_col.iter().all(|b| (b.maximum[1] - 1.5).abs() < 1e-6));
    let RayShape::Boxes(fence_out) = block_ray_shape(fence_full, RayBlockMode::Outline) else {
        panic!("expected multi-box fence outline");
    };
    assert!(fence_out.iter().all(|b| (b.max[1] - 1.0).abs() < 1e-6));

    let gate_closed = BlockState::fence_gate(HorizontalFacing::North, false, false).id();
    let gate_open = BlockState::fence_gate(HorizontalFacing::North, true, false).id();
    let Some(CellBoxes::One(gc)) = arch_collision_boxes(gate_closed) else {
        panic!("expected single closed gate box");
    };
    assert!((gc.maximum[1] - 1.5).abs() < 1e-6);
    assert_eq!(arch_collision_boxes(gate_open), Some(CellBoxes::Empty));
    assert!(!block_ray_shape(gate_open, RayBlockMode::Outline).is_empty());
    assert_eq!(block_mesh_sub_boxes(gate_closed).len(), 3);
    assert_eq!(block_mesh_sub_boxes(gate_open).len(), 4);

    let td_bottom = BlockState::trapdoor(HorizontalFacing::North, VerticalHalf::Bottom, false).id();
    let td_open = BlockState::trapdoor(HorizontalFacing::North, VerticalHalf::Bottom, true).id();
    assert!(is_face_sturdy(
        td_bottom,
        SupportFace::Down,
        SupportType::Full
    ));
    assert!(is_face_sturdy(
        td_open,
        SupportFace::South,
        SupportType::Full
    ));
    assert_eq!(block_mesh_sub_boxes(td_bottom).len(), 1);
    assert_eq!(block_mesh_sub_boxes(td_open).len(), 1);

    let ladder_n = BlockState::ladder(HorizontalFacing::North).id();
    let ladder_s = BlockState::ladder(HorizontalFacing::South).id();
    let td_open_n = BlockState::trapdoor(HorizontalFacing::North, VerticalHalf::Bottom, true).id();
    assert!(is_climbable_at(ladder_n, AIR));
    assert!(is_climbable_at(td_open_n, ladder_n));
    assert!(!is_climbable_at(td_open_n, ladder_s));
    assert!(!is_climbable_at(td_bottom, ladder_n));
    assert_eq!(
        ladder_attachment(ladder_n).unwrap().support_offset,
        (0, 0, 1)
    );

    let straight_ns = BlockState::wall(
        false,
        WallSide::Low,
        WallSide::None,
        WallSide::Low,
        WallSide::None,
    )
    .id();
    let wall_mesh = block_mesh_sub_boxes(straight_ns);
    assert_eq!(wall_mesh.len(), 2);
    assert_eq!(wall_mesh[0].min, [5, 0, 0]);
    assert_eq!(wall_mesh[0].max, [11, 14, 8]);
    assert_eq!(wall_mesh[1].min, [5, 0, 8]);
    assert_eq!(wall_mesh[1].max, [11, 14, 16]);
    let Some(CellBoxes::Slice(wall_col)) = arch_collision_boxes(straight_ns) else {
        panic!("expected multi-box wall collision");
    };
    assert!(wall_col.iter().all(|b| (b.maximum[1] - 1.5).abs() < 1e-6));

    let post_wall = BlockState::wall(
        true,
        WallSide::Tall,
        WallSide::None,
        WallSide::Low,
        WallSide::None,
    )
    .id();
    let pw_mesh = block_mesh_sub_boxes(post_wall);
    assert_eq!(pw_mesh[0].min, [4, 0, 4]);
    assert_eq!(pw_mesh[0].max, [12, 16, 12]);
    assert_eq!(pw_mesh[1].max[2], 4);
    assert_eq!(pw_mesh[1].max[1], 16);
    assert_eq!(pw_mesh[2].min[2], 12);
    assert_eq!(pw_mesh[2].max[1], 14);

    let pane = BlockState::glass_pane(Connect4::NONE).id();
    let bars = BlockState::iron_bars(Connect4::NONE).id();
    assert!(block_ray_shape(pane, RayBlockMode::Visual).is_empty());
    assert!(!block_ray_shape(pane, RayBlockMode::Outline).is_empty());
    assert!(!block_ray_shape(bars, RayBlockMode::Visual).is_empty());

    assert_eq!(
        block_ray_shape(WHITE_CARPET, RayBlockMode::Outline),
        RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 1.0 / 16.0, 1.0]))
    );
    assert!(block_fluid_info(WHITE_CARPET).is_spread_target());
    assert!(!block_fluid_info(LADDER).is_spread_target());
    assert!(supports_carpet(OAK_PLANKS));
    assert!(!supports_carpet(AIR));
}

#[test]
fn connection_helpers_match_horizon_rules() {
    let pane_conn = compute_pane_connections(|dir| match dir {
        HorizontalFacing::North => GLASS,
        HorizontalFacing::East => COBBLESTONE,
        _ => AIR,
    });
    assert_eq!(pane_conn, Connect4::from_dirs(true, true, false, false));

    let gate_ns = BlockState::fence_gate(HorizontalFacing::North, false, false).id();
    let fence_conn = compute_fence_connections(|dir| match dir {
        HorizontalFacing::East => gate_ns,
        HorizontalFacing::West => OAK_FENCE,
        HorizontalFacing::South => GLASS,
        HorizontalFacing::North => AIR,
    });
    assert_eq!(fence_conn, Connect4::from_dirs(false, true, true, true));

    let wall_n = BlockState::wall(
        true,
        WallSide::None,
        WallSide::None,
        WallSide::None,
        WallSide::None,
    )
    .id();
    assert!(compute_fence_gate_in_wall(HorizontalFacing::North, |dir| {
        if dir == HorizontalFacing::East {
            wall_n
        } else {
            AIR
        }
    }));

    let (up_open, sides_open) = compute_wall_state(
        |dir| match dir {
            HorizontalFacing::North | HorizontalFacing::South => COBBLESTONE,
            _ => AIR,
        },
        AIR,
    );
    assert!(!up_open);
    assert_eq!(
        sides_open,
        [WallSide::Low, WallSide::None, WallSide::Low, WallSide::None]
    );
    let (up_covered, sides_covered) = compute_wall_state(
        |dir| match dir {
            HorizontalFacing::North | HorizontalFacing::South => COBBLESTONE,
            _ => AIR,
        },
        COBBLESTONE,
    );
    assert!(!up_covered);
    assert_eq!(
        sides_covered,
        [
            WallSide::Tall,
            WallSide::None,
            WallSide::Tall,
            WallSide::None
        ]
    );
    let (up_under_post, _) = compute_wall_state(
        |dir| match dir {
            HorizontalFacing::North | HorizontalFacing::South => COBBLESTONE,
            _ => AIR,
        },
        wall_n,
    );
    assert!(up_under_post);

    let gate_closed = BlockState::fence_gate(HorizontalFacing::North, false, false).id();
    let gate_in_wall = BlockState::fence_gate(HorizontalFacing::North, false, true).id();
    assert_eq!(
        block_ray_shape(gate_in_wall, RayBlockMode::Outline),
        RayShape::Box(RayBox::new(
            [0.0, 0.0, 6.0 / 16.0],
            [1.0, 13.0 / 16.0, 10.0 / 16.0]
        ))
    );
    assert_eq!(
        block_ray_shape(gate_closed, RayBlockMode::Outline),
        RayShape::Box(RayBox::new([0.0, 0.0, 6.0 / 16.0], [1.0, 1.0, 10.0 / 16.0]))
    );

    let (up_torch, sides_torch) = compute_wall_state(
        |dir| match dir {
            HorizontalFacing::North | HorizontalFacing::South => COBBLESTONE,
            _ => AIR,
        },
        domain::blocks::TORCH_STANDING,
    );
    assert!(up_torch);
    assert_eq!(
        sides_torch,
        [WallSide::Low, WallSide::None, WallSide::Low, WallSide::None]
    );
    let (up_cross, sides_cross) = compute_wall_state(|_| COBBLESTONE, AIR);
    assert!(!up_cross);
    assert_eq!(sides_cross, [WallSide::Low; 4]);
    let gate_closed_ew = BlockState::fence_gate(HorizontalFacing::North, false, false).id();
    let (up_gate, sides_gate) = compute_wall_state(
        |dir| match dir {
            HorizontalFacing::East | HorizontalFacing::West => COBBLESTONE,
            _ => AIR,
        },
        gate_closed_ew,
    );
    assert!(!up_gate);
    assert_eq!(
        sides_gate,
        [
            WallSide::None,
            WallSide::Tall,
            WallSide::None,
            WallSide::Tall
        ]
    );
    let fence_ns = BlockState::fence(Connect4::from_dirs(true, false, true, false)).id();
    let (up_fence, sides_fence) = compute_wall_state(
        |dir| match dir {
            HorizontalFacing::North | HorizontalFacing::South => COBBLESTONE,
            _ => AIR,
        },
        fence_ns,
    );
    assert!(!up_fence);
    assert_eq!(
        sides_fence,
        [
            WallSide::Tall,
            WallSide::None,
            WallSide::Tall,
            WallSide::None
        ]
    );

    let inner_left = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::North,
        VerticalHalf::Bottom,
        StairShape::InnerLeft,
    )
    .unwrap()
    .id();
    let inner_right = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::North,
        VerticalHalf::Bottom,
        StairShape::InnerRight,
    )
    .unwrap()
    .id();
    assert!(is_face_sturdy(
        inner_left,
        SupportFace::North,
        SupportType::Full
    ));
    assert!(is_face_sturdy(
        inner_left,
        SupportFace::West,
        SupportType::Full
    ));
    assert!(!is_face_sturdy(
        inner_left,
        SupportFace::East,
        SupportType::Full
    ));
    assert!(is_face_sturdy(
        inner_right,
        SupportFace::North,
        SupportType::Full
    ));
    assert!(is_face_sturdy(
        inner_right,
        SupportFace::East,
        SupportType::Full
    ));
    assert!(!is_face_sturdy(
        inner_right,
        SupportFace::West,
        SupportType::Full
    ));

    let stair_west = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::West,
        VerticalHalf::Bottom,
        StairShape::Straight,
    )
    .unwrap()
    .id();
    assert_eq!(
        compute_stair_shape(HorizontalFacing::North, VerticalHalf::Bottom, |dir| {
            if dir == HorizontalFacing::North {
                stair_west
            } else {
                AIR
            }
        }),
        StairShape::OuterLeft
    );
    assert_eq!(
        compute_stair_shape(HorizontalFacing::North, VerticalHalf::Bottom, |dir| {
            if dir == HorizontalFacing::South {
                stair_west
            } else {
                AIR
            }
        }),
        StairShape::InnerLeft
    );
}

#[test]
fn chest_geometry_sturdiness_and_waterlogged_sub_box_parity() {
    let px = 1.0 / 16.0;
    let cases = [
        (
            HorizontalFacing::North,
            ChestType::Single,
            [1, 0, 1],
            [15, 14, 15],
        ),
        (
            HorizontalFacing::North,
            ChestType::Left,
            [1, 0, 1],
            [16, 14, 15],
        ),
        (
            HorizontalFacing::North,
            ChestType::Right,
            [0, 0, 1],
            [15, 14, 15],
        ),
        (
            HorizontalFacing::East,
            ChestType::Single,
            [1, 0, 1],
            [15, 14, 15],
        ),
        (
            HorizontalFacing::East,
            ChestType::Left,
            [1, 0, 1],
            [15, 14, 16],
        ),
        (
            HorizontalFacing::East,
            ChestType::Right,
            [1, 0, 0],
            [15, 14, 15],
        ),
        (
            HorizontalFacing::South,
            ChestType::Single,
            [1, 0, 1],
            [15, 14, 15],
        ),
        (
            HorizontalFacing::South,
            ChestType::Left,
            [0, 0, 1],
            [15, 14, 15],
        ),
        (
            HorizontalFacing::South,
            ChestType::Right,
            [1, 0, 1],
            [16, 14, 15],
        ),
        (
            HorizontalFacing::West,
            ChestType::Single,
            [1, 0, 1],
            [15, 14, 15],
        ),
        (
            HorizontalFacing::West,
            ChestType::Left,
            [1, 0, 0],
            [15, 14, 15],
        ),
        (
            HorizontalFacing::West,
            ChestType::Right,
            [1, 0, 1],
            [15, 14, 16],
        ),
    ];

    for (facing, chest_type, min, max) in cases {
        let dry = BlockState::chest(facing, chest_type);
        let wl = dry.with_waterlogged(true).expect("waterlogged chest");
        let expected_ray = RayShape::Box(RayBox::new(
            min.map(|v| f64::from(v) * px),
            max.map(|v| f64::from(v) * px),
        ));
        for state in [dry, wl] {
            let id = state.id();
            assert!(is_non_full_arch_block(id));
            assert!(!is_block_opaque(id));
            let mesh = block_mesh_sub_boxes(id);
            assert_eq!(mesh.len(), 1);
            assert_eq!(mesh[0].min, min, "chest {state:?}");
            assert_eq!(mesh[0].max, max, "chest {state:?}");
            assert!(mesh[0].is_valid());
            assert_eq!(block_ray_shape(id, RayBlockMode::Outline), expected_ray);
            assert_eq!(block_ray_shape(id, RayBlockMode::Collider), expected_ray);
            assert_eq!(block_ray_shape(id, RayBlockMode::Visual), expected_ray);
            for face in SupportFace::ALL {
                assert!(!is_face_sturdy(id, face, SupportType::Full));
                assert!(!is_face_sturdy(id, face, SupportType::Center));
            }
        }
    }

    let chest = BlockState::chest(HorizontalFacing::North, ChestType::Single).id();
    assert_eq!(compute_fence_connections(|_| chest), Connect4::NONE);
    assert_eq!(compute_pane_connections(|_| chest), Connect4::NONE);
    let (_, wall_sides) = compute_wall_state(|_| chest, AIR);
    assert_eq!(wall_sides, [WallSide::None; 4]);

    for id in 0..BLOCK_ID_MAX {
        let state = state_of(id).expect("registered state");
        if !state.is_waterlogged() {
            continue;
        }
        let dry = state.with_waterlogged(false).expect("dry counterpart").id();
        assert_eq!(
            is_non_full_arch_block(id),
            is_non_full_arch_block(dry),
            "non-full parity {id}"
        );
        assert_eq!(
            block_mesh_sub_boxes(id),
            block_mesh_sub_boxes(dry),
            "mesh parity {id}"
        );
        assert_eq!(
            arch_collision_boxes(id),
            arch_collision_boxes(dry),
            "collision parity {id}"
        );
        assert_eq!(
            arch_outline_shape(id),
            arch_outline_shape(dry),
            "outline parity {id}"
        );
        assert_eq!(
            arch_collider_ray_shape(id),
            arch_collider_ray_shape(dry),
            "collider ray parity {id}"
        );
    }
}

#[test]
fn survival_sub_box_shapes_cover_mesh_collision_and_outline() {
    let px = 1.0 / 16.0;

    let standing_lantern = BlockState::lantern(false, false).id();
    let hanging_lantern = BlockState::lantern(true, true).id();
    assert_eq!(block_mesh_sub_boxes(standing_lantern).len(), 2);
    assert_eq!(block_mesh_sub_boxes(hanging_lantern).len(), 3);
    assert_eq!(block_mesh_sub_boxes(hanging_lantern)[2].min, [7, 10, 7]);
    assert_eq!(block_mesh_sub_boxes(hanging_lantern)[2].max, [9, 16, 9]);
    assert!(matches!(
        arch_collision_boxes(hanging_lantern),
        Some(CellBoxes::Slice(boxes)) if boxes.len() == 2
    ));

    let campfire = BlockState::campfire(HorizontalFacing::North, true, false, false).id();
    assert_eq!(block_mesh_sub_boxes(campfire).len(), 1);
    assert_eq!(block_mesh_sub_boxes(campfire)[0].max, [16, 7, 16]);

    let soul_standing = BlockState::soul_lantern(false, false).id();
    let soul_hanging = BlockState::soul_lantern(true, true).id();
    assert_eq!(
        block_mesh_sub_boxes(soul_standing),
        block_mesh_sub_boxes(standing_lantern)
    );
    assert_eq!(
        block_mesh_sub_boxes(soul_hanging),
        block_mesh_sub_boxes(hanging_lantern)
    );
    assert_eq!(
        arch_collision_boxes(soul_hanging),
        arch_collision_boxes(hanging_lantern)
    );
    let soul_campfire = BlockState::soul_campfire(HorizontalFacing::North, true, false, false).id();
    assert_eq!(
        block_mesh_sub_boxes(soul_campfire),
        block_mesh_sub_boxes(campfire)
    );
    assert_eq!(
        arch_collision_boxes(soul_campfire),
        arch_collision_boxes(campfire)
    );

    let ench = domain::blocks::ENCHANTING_TABLE;
    assert_eq!(block_mesh_sub_boxes(ench).len(), 1);
    assert_eq!(block_mesh_sub_boxes(ench)[0].max, [16, 12, 16]);

    for anvil_block in [BlockId::Anvil, BlockId::ChippedAnvil, BlockId::DamagedAnvil] {
        let ns = BlockState::anvil(anvil_block, HorizontalFacing::North)
            .unwrap()
            .id();
        let ew = BlockState::anvil(anvil_block, HorizontalFacing::East)
            .unwrap()
            .id();
        assert_eq!(block_mesh_sub_boxes(ns).len(), 4);
        assert_eq!(block_mesh_sub_boxes(ew).len(), 4);
        assert!(matches!(
            arch_collision_boxes(ns),
            Some(CellBoxes::Slice(boxes)) if boxes.len() == 4
        ));
        assert!(matches!(
            arch_collision_boxes(ew),
            Some(CellBoxes::Slice(boxes)) if boxes.len() == 4
        ));
        assert_eq!(block_mesh_sub_boxes(ns)[3].min, [0, 10, 3]);
        assert_eq!(block_mesh_sub_boxes(ns)[3].max, [16, 16, 13]);
        assert_eq!(block_mesh_sub_boxes(ew)[3].min, [3, 10, 0]);
        assert_eq!(block_mesh_sub_boxes(ew)[3].max, [13, 16, 16]);
    }

    let empty_composter = BlockState::composter(0).unwrap().id();
    assert_eq!(block_mesh_sub_boxes(empty_composter).len(), 5);
    assert_eq!(
        arch_outline_shape(empty_composter),
        Some(RayShape::Box(RayBox::UNIT))
    );
    for level in 1..=8u8 {
        let id = BlockState::composter(level).unwrap().id();
        let mesh = block_mesh_sub_boxes(id);
        assert_eq!(mesh.len(), 6);
        assert_eq!(mesh[5].min, [2, 2, 2]);
        assert_eq!(mesh[5].max, [14, (1 + 2 * level).min(15), 14]);
        assert_eq!(arch_outline_shape(id), Some(RayShape::Box(RayBox::UNIT)));
    }

    for rot in 0..=15u8 {
        let sign = BlockState::oak_sign(rot, false).unwrap().id();
        assert_eq!(arch_collision_boxes(sign), Some(CellBoxes::Empty));
        assert_eq!(
            arch_outline_shape(sign),
            Some(RayShape::Box(RayBox::new(
                [4.0 * px, 0.0, 4.0 * px],
                [12.0 * px, 1.0, 12.0 * px]
            )))
        );
        let mesh = block_mesh_sub_boxes(sign);
        assert_eq!(mesh.len(), 2);
        assert_eq!(mesh[0].min, [7, 0, 7]);
        assert_eq!(mesh[0].max, [9, 9, 9]);
        if matches!(rot, 0 | 1 | 2 | 7 | 8 | 9 | 14 | 15) {
            assert_eq!(mesh[1].min, [1, 9, 7]);
            assert_eq!(mesh[1].max, [15, 16, 9]);
        } else {
            assert_eq!(mesh[1].min, [7, 9, 1]);
            assert_eq!(mesh[1].max, [9, 16, 15]);
        }
    }

    for (facing, min, max) in [
        (HorizontalFacing::North, [0u8, 4, 14], [16u8, 12, 16]),
        (HorizontalFacing::South, [0, 4, 0], [16, 12, 2]),
        (HorizontalFacing::West, [14, 4, 0], [16, 12, 16]),
        (HorizontalFacing::East, [0, 4, 0], [2, 12, 16]),
    ] {
        let ws = BlockState::oak_wall_sign(facing, false).id();
        assert_eq!(arch_collision_boxes(ws), Some(CellBoxes::Empty));
        let mesh = block_mesh_sub_boxes(ws);
        assert_eq!(mesh.len(), 1);
        assert_eq!(mesh[0].min, min);
        assert_eq!(mesh[0].max, max);
        assert_eq!(
            arch_outline_shape(ws),
            Some(RayShape::Box(RayBox::new(
                min.map(|v| f64::from(v) * px),
                max.map(|v| f64::from(v) * px)
            )))
        );
    }
}

#[test]
fn gravity_non_full_blocks_expose_expected_mesh_collision_and_outline_shapes() {
    let px = 1.0 / 16.0;
    assert!(is_non_full_arch_block(DRAGON_EGG));
    assert!(!is_block_opaque(DRAGON_EGG));
    let egg_mesh = block_mesh_sub_boxes(DRAGON_EGG);
    assert_eq!(egg_mesh.len(), 3);
    assert!(egg_mesh.iter().all(|b| b.is_valid()));
    let egg_box = RayShape::Box(RayBox::new([px, 0.0, px], [15.0 * px, 1.0, 15.0 * px]));
    assert_eq!(block_ray_shape(DRAGON_EGG, RayBlockMode::Outline), egg_box);
    assert_eq!(block_ray_shape(DRAGON_EGG, RayBlockMode::Collider), egg_box);

    for direction in VerticalDirection::ALL {
        for (thickness, expected_min, expected_max) in [
            (
                DripstoneThickness::Tip,
                if direction == VerticalDirection::Up {
                    [5, 0, 5]
                } else {
                    [5, 5, 5]
                },
                if direction == VerticalDirection::Up {
                    [11, 11, 11]
                } else {
                    [11, 16, 11]
                },
            ),
            (DripstoneThickness::TipMerge, [5, 0, 5], [11, 16, 11]),
            (DripstoneThickness::Frustum, [4, 0, 4], [12, 16, 12]),
            (DripstoneThickness::Middle, [3, 0, 3], [13, 16, 13]),
            (DripstoneThickness::Base, [2, 0, 2], [14, 16, 14]),
        ] {
            for waterlogged in [false, true] {
                let id = BlockState::pointed_dripstone(direction, thickness, waterlogged).id();
                assert!(is_non_full_arch_block(id));
                assert!(!is_block_opaque(id));
                let mesh = block_mesh_sub_boxes(id);
                assert_eq!(mesh.len(), 1);
                assert_eq!(mesh[0].min, expected_min);
                assert_eq!(mesh[0].max, expected_max);
                let expected_ray = RayShape::Box(RayBox::new(
                    expected_min.map(|v| f64::from(v) * px),
                    expected_max.map(|v| f64::from(v) * px),
                ));
                assert_eq!(block_ray_shape(id, RayBlockMode::Outline), expected_ray);
                assert_eq!(block_ray_shape(id, RayBlockMode::Collider), expected_ray);
            }
        }
    }
}
