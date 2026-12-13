//! Native numerical engine entry points and shared contracts.

pub mod contracts;

mod go_random;

#[allow(dead_code)]
pub mod collision;
pub mod fluid_eval;
pub mod fluid_rescan;
pub mod lod;
#[allow(dead_code)]
pub mod mesh;
pub mod pathfind;
#[allow(dead_code)]
pub mod physics;
#[allow(dead_code)]
pub mod raycast;
pub mod tree;
pub mod world_probe;
#[allow(dead_code)]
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
