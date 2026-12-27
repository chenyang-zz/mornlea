//! Windowless numerical kernels and C ABI exports.
//!
//! Owns meshing, lighting, collision, raycast, physics, world generation, fluids, and
//! pathfinding over caller-provided buffers with no filesystem or network I/O. Callers own
//! gameplay rules, tick order, and authoritative state.
//!
//! # Boundaries
//! - Safe Rust callers use [`native`]. External C ABI callers bind `include/mornlea_engine.h`.
//! - C entry points contain panics and validate pointers, lengths, alignment, overlap, and
//!   output capacity before dereferencing or writing. Failed calls leave caller output intact.
//! - ABI changes must update `ffi`, `include/mornlea_engine.h`, and boundary tests together.

mod collision;
mod ffi;
mod fluid_eval;
mod fluid_rescan;
mod greedy;
mod input;
mod light;
mod lod;
mod pathfind;
mod quad;
mod raycast;
mod step;
mod worldgen;

pub mod native;
