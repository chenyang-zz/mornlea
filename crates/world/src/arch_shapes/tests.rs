use domain::blocks::{
    AIR, BlockId, BlockState, COBBLESTONE, Connect4, GLASS, HorizontalFacing, LADDER, OAK_FENCE,
    OAK_PLANKS, SlabType, StairShape, VerticalHalf, WHITE_CARPET, WallSide,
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
    // Stairs (straight, inner/outer, bottom & inverted top).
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

    // Slabs: bottom, top, double.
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

    // Fence: 1.5-block tall collision, 1.0-block outline, mesh post + 2 rails per arm.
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

    // Fence gate: closed blocks at 1.5 height; open has empty collision but clickable outline.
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

    // Trapdoor: open vs closed, flush sturdy faces.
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

    // Ladder & open trapdoor climbing.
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

    // Straight wall (up=false) has zero center gap along Z (0..8 and 8..16).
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

    // Post wall (up=true) arms meet post cleanly at 4 and 12 with zero overlap.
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

    // Glass pane visual ray is empty; iron bars visual ray is non-empty.
    let pane = BlockState::glass_pane(Connect4::NONE).id();
    let bars = BlockState::iron_bars(Connect4::NONE).id();
    assert!(block_ray_shape(pane, RayBlockMode::Visual).is_empty());
    assert!(!block_ray_shape(pane, RayBlockMode::Outline).is_empty());
    assert!(!block_ray_shape(bars, RayBlockMode::Visual).is_empty());

    // Carpet is 1/16 tall and washable by water.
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
    // Glass connects to panes, bars, fences, and walls.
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

    // Straight NS wall has up=false; adding a block above raises sides to Tall and sets up=true.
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

    // Fence gate outline sinks to 13/16 when in_wall=true.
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

    // Wall post rules: torch raises straight post, bare 4-way cross does not,
    // and closed gate / fence above covers matching sides as Tall.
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

    // Inner-corner stairs report both solid side faces as sturdy.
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

    // Stairs outer corner & inner corner.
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
