//! Native numerical engine entry points and shared contracts.

pub mod contracts;

mod go_random;

pub mod collision;
pub mod fluid_eval;
pub mod fluid_rescan;
pub mod lod;
pub mod mesh;
pub mod pathfind;
pub mod physics;
pub mod raycast;
pub mod tree;
pub mod world_probe;
pub mod worldgen;

fn copy_quads<T: Copy>(quads: &[T], dst: &mut [T]) -> Result<usize, contracts::KernelError> {
    if dst.len() < quads.len() {
        return Err(contracts::KernelError::OutputTooSmall {
            needed: quads.len(),
            available: dst.len(),
        });
    }
    dst[..quads.len()].copy_from_slice(quads);
    Ok(quads.len())
}
