use super::support::torch_support_has_collision;
use super::*;
use crate::contracts::{ServerLimits, TickBudget};
use crate::state::{AuthorityState, TickContext};

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

// Torch support is its ray hit. Transparent air, fluids and open lower
// doors cannot become that hit, so these rows exercise the same private
// support helper directly without constructing a resolved transaction.
#[test]
fn torch_unreachable_transparent_support_rows() {
    for block in [0, 27, 28, 29, 30, 31, 32, 33, 34, 63, 65, 67, 69] {
        let mut state = authority();
        let mut context = TickContext::harness(&mut state, TickBudget::full());
        let support = BlockPos::new(0, 64, 0);
        let key = chunk_key(Dimension::OVERWORLD, support);
        let observed = BlockObservation::try_new(key, 1, 1, support, block).unwrap();
        context.preload_block(observed);
        let expected = if matches!(block, 63 | 65 | 67 | 69) {
            Ok(())
        } else {
            Err(RuleReject::Wire(RejectReason::InvalidBlock))
        };
        assert_eq!(
            require_single_cell_support(
                &context.read(),
                Dimension::OVERWORLD,
                BlockPos::new(0, 65, 0),
                TORCH_STANDING
            ),
            expected
        );
        assert_eq!(
            context.read().observation(Dimension::OVERWORLD, support),
            Some(observed)
        );
        assert!(context.events().is_empty());
    }
    assert!(!torch_support_has_collision(u16::MAX));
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
