//! World-aware target classification shared by authoritative interaction rays.
use super::state::AuthorityReadView;
use domain::{BlockPos, Dimension};
pub use engine::native::raycast::{look_direction, normalized_direction};

/// Classify an already observed cell. The caller owns observation/readiness
/// errors; a target is not proof of collision, support or harvestability.
pub fn target_block(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
    block: u16,
) -> bool {
    domain::mining::interaction_target(block, || {
        view.block(
            dimension,
            BlockPos::new(pos.x(), pos.y().saturating_sub(1), pos.z()),
        )
    })
}
