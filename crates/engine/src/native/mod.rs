//! Native numerical engine entry points and shared contracts.
//!
//! [`contracts`] defines checked requests, results, errors, and operation traits for Rust
//! callers; provider modules implement individual kernels without owning authority or host state.
//! External C callers use the separate C ABI in `crate::ffi`.
//!
//! `go_random` provides the fixed seed permutation, and `worldgen::seeded_params` validates
//! caller-supplied materials while callers retain ownership of block IDs and dimension policy.

pub mod contracts;

mod go_random;

pub mod collision;
pub mod fluid_eval;
pub mod fluid_rescan;
pub mod light;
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
