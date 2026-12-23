//! Shared death-drop ring placement helpers used by hostile, player, and passive deaths.

use domain::{BlockPos, ChunkPos, FiniteVec3};

/// Sort key placing nearer Chebyshev rings first with `(x, z)` breaking ties inside a ring.
pub(crate) fn ring_order_key(center: ChunkPos, pos: ChunkPos) -> (i64, i32, i32) {
    let dx = i64::from(pos.x()) - i64::from(center.x());
    let dz = i64::from(pos.z()) - i64::from(center.z());
    (dx.abs().max(dz.abs()), pos.x(), pos.z())
}

/// Nearest column of a death block inside one candidate chunk.
pub(crate) fn clamp_block_to_chunk(block: BlockPos, chunk: ChunkPos) -> BlockPos {
    let min_x = chunk.x().wrapping_shl(4);
    let min_z = chunk.z().wrapping_shl(4);
    BlockPos::new(
        block.x().clamp(min_x, min_x + 15),
        block.y(),
        block.z().clamp(min_z, min_z + 15),
    )
}

/// Foot block of a death pose, rejecting out-of-`i32` coordinates instead of saturating.
pub(crate) fn death_block(position: [f32; 3]) -> Option<BlockPos> {
    let mut block = [0i32; 3];
    for (index, value) in position.iter().enumerate() {
        let floored = f64::from(*value).floor();
        if !floored.is_finite() || floored < f64::from(i32::MIN) || floored > f64::from(i32::MAX) {
            return None;
        }
        block[index] = floored as i32;
    }
    Some(BlockPos::new(block[0], block[1], block[2]))
}

/// Rehearsal origin steering one drop placement at the clamped column's block center.
pub(crate) fn death_origin(block: BlockPos, chunk: ChunkPos) -> Option<FiniteVec3> {
    let clamped = clamp_block_to_chunk(block, chunk);
    FiniteVec3::try_new([
        clamped.x() as f32 + 0.5,
        clamped.y() as f32 + 0.5,
        clamped.z() as f32 + 0.5,
    ])
    .ok()
}
