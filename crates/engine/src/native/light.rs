//! Stateless persistent and incremental chunk light-field entry points.

use crate::light::field;
use crate::native::contracts::light::{
    ChunkLightColumn, LightBlockAccess, LightFieldScratch, LightOpticalTable, LightWorldAccess,
};

/// Computes initial sky and block lighting for chunk `(cx, cz)` across its 3x3
/// loaded neighborhood.
pub fn compute_chunk_light<B: LightBlockAccess + ?Sized>(
    blocks: &B,
    table: &LightOpticalTable,
    cx: i32,
    cz: i32,
    has_skylight: bool,
    scratch: &mut LightFieldScratch,
) -> ChunkLightColumn {
    field::compute_chunk_light(blocks, table, cx, cz, has_skylight, scratch)
}

/// Propagates light from newly lit chunk `(cx, cz)` across its four outer faces
/// into any already-lit neighbor chunks.
pub fn propagate_chunk_seams<W: LightWorldAccess + ?Sized>(
    world: &mut W,
    table: &LightOpticalTable,
    cx: i32,
    cz: i32,
    has_skylight: bool,
    scratch: &mut LightFieldScratch,
) {
    field::propagate_chunk_seams(world, table, cx, cz, has_skylight, scratch);
}

/// Incrementally relights block and sky light around edited world `positions`.
pub fn relight_positions<W: LightWorldAccess + ?Sized>(
    world: &mut W,
    table: &LightOpticalTable,
    positions: &[[i32; 3]],
    has_skylight: bool,
    scratch: &mut LightFieldScratch,
) {
    field::relight_positions(world, table, positions, has_skylight, scratch);
}

/// Removes light leaked into surviving neighbor chunks after chunk
/// `(removed_cx, removed_cz)` is removed from `world`.
pub fn relight_removed_chunk_seams<W: LightWorldAccess + ?Sized>(
    world: &mut W,
    table: &LightOpticalTable,
    removed_cx: i32,
    removed_cz: i32,
    removed: &ChunkLightColumn,
    has_skylight: bool,
    scratch: &mut LightFieldScratch,
) {
    field::relight_removed_chunk_seams(
        world,
        table,
        removed_cx,
        removed_cz,
        removed,
        has_skylight,
        scratch,
    );
}
