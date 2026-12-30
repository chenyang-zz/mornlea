use super::*;
use crate::contracts::{ServerLimits, TickBudget};
use crate::state::{AuthorityState, TickContext};
use domain::blocks::{
    AIR, BED_FOOT_SOUTH, DOOR_LOWER_EAST_OPEN, DOOR_LOWER_SOUTH_CLOSED, DOOR_LOWER_SOUTH_OPEN,
    DOOR_UPPER, FARMLAND_DRY, FARMLAND_WET, GLASS, LEAVES, STONE, TORCH_STANDING, TORCH_WALL_NEG_X,
    TORCH_WALL_NEG_Z, TORCH_WALL_POS_X, TORCH_WALL_POS_Z,
};

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

#[test]
fn torch_standing_support_follows_face_sturdiness() {
    for (block, expected) in [
        (AIR, Err(RuleReject::Wire(RejectReason::InvalidBlock))),
        (27, Err(RuleReject::Wire(RejectReason::InvalidBlock))),
        (34, Err(RuleReject::Wire(RejectReason::InvalidBlock))),
        (LEAVES, Err(RuleReject::Wire(RejectReason::InvalidBlock))),
        (
            FARMLAND_DRY,
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        (
            FARMLAND_WET,
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        (
            BED_FOOT_SOUTH,
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        (
            DOOR_LOWER_SOUTH_CLOSED,
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        (
            DOOR_LOWER_SOUTH_OPEN,
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        (
            DOOR_LOWER_EAST_OPEN,
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        (
            DOOR_UPPER,
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        (GLASS, Ok(())),
        (STONE, Ok(())),
    ] {
        let mut state = authority();
        let mut context = TickContext::harness(&mut state, TickBudget::full());
        let support = BlockPos::new(0, 64, 0);
        let key = chunk_key(Dimension::OVERWORLD, support);
        let observed = BlockObservation::try_new(key, 1, 1, support, block).unwrap();
        context.preload_block(observed);
        assert_eq!(
            require_single_cell_support(
                &context.read(),
                Dimension::OVERWORLD,
                BlockPos::new(0, 65, 0),
                TORCH_STANDING
            ),
            expected,
            "standing torch support block {block}"
        );
        assert_eq!(
            context.read().observation(Dimension::OVERWORLD, support),
            Some(observed)
        );
        assert!(context.events().is_empty());
    }
}

#[test]
fn wall_torch_support_checks_door_slab_face_including_upper_half() {
    let mut state = authority();
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let lower = BlockPos::new(0, 64, 0);
    let upper = BlockPos::new(0, 65, 0);
    let key = chunk_key(Dimension::OVERWORLD, lower);
    context.preload_block(
        BlockObservation::try_new(key, 1, 1, lower, DOOR_LOWER_SOUTH_CLOSED).unwrap(),
    );
    context.preload_block(BlockObservation::try_new(key, 1, 1, upper, DOOR_UPPER).unwrap());

    assert_eq!(
        require_single_cell_support(
            &context.read(),
            Dimension::OVERWORLD,
            BlockPos::new(0, 64, 1),
            TORCH_WALL_POS_Z
        ),
        Ok(())
    );
    assert_eq!(
        require_single_cell_support(
            &context.read(),
            Dimension::OVERWORLD,
            BlockPos::new(0, 65, 1),
            TORCH_WALL_POS_Z
        ),
        Ok(())
    );
    for (target, form) in [
        (BlockPos::new(1, 64, 0), TORCH_WALL_POS_X),
        (BlockPos::new(-1, 64, 0), TORCH_WALL_NEG_X),
        (BlockPos::new(0, 64, -1), TORCH_WALL_NEG_Z),
        (BlockPos::new(1, 65, 0), TORCH_WALL_POS_X),
        (BlockPos::new(-1, 65, 0), TORCH_WALL_NEG_X),
        (BlockPos::new(0, 65, -1), TORCH_WALL_NEG_Z),
    ] {
        assert_eq!(
            require_single_cell_support(&context.read(), Dimension::OVERWORLD, target, form),
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
            "target {target:?} form {form}"
        );
    }
}

#[test]
fn torch_unreachable_missing_or_unrepresentable_support_rows() {
    let mut state = authority();
    let context = TickContext::harness(&mut state, TickBudget::full());
    for (target, form, reason) in [
        (
            BlockPos::new(0, 65, 0),
            TORCH_STANDING,
            RejectReason::ChunkNotReady,
        ),
        (
            BlockPos::new(0, -64, 0),
            TORCH_STANDING,
            RejectReason::InvalidBlock,
        ),
        (
            BlockPos::new(0, i32::MIN, 0),
            TORCH_STANDING,
            RejectReason::ChunkNotReady,
        ),
        (
            BlockPos::new(i32::MIN, 65, 0),
            TORCH_WALL_POS_X,
            RejectReason::ChunkNotReady,
        ),
        (
            BlockPos::new(i32::MAX, 65, 0),
            TORCH_WALL_NEG_X,
            RejectReason::ChunkNotReady,
        ),
        (
            BlockPos::new(0, 65, i32::MIN),
            TORCH_WALL_POS_Z,
            RejectReason::ChunkNotReady,
        ),
        (
            BlockPos::new(0, 65, i32::MAX),
            TORCH_WALL_NEG_Z,
            RejectReason::ChunkNotReady,
        ),
    ] {
        assert_eq!(
            require_single_cell_support(&context.read(), Dimension::OVERWORLD, target, form),
            Err(RuleReject::Wire(reason))
        );
        assert!(context.events().is_empty());
    }
}
