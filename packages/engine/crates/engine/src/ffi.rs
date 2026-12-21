use std::mem::{align_of, size_of};

use crate::greedy::{MeshStage, TypedMeshAccess, center_is_air, mesh_geometry};
use crate::input::{InputError, MeshInput};
use crate::light::{LIGHT_VOLUME, LightScratch, MeshError as LightError, build_light};
use crate::lod::{LOD_SHELL_QUAD_BYTES, LodFace, LodQuad, encode_shell, parse_lod_input};
use crate::native::contracts::world::{
    LodOp, LodQuad as NativeQuad, LodRequest, LodScratch, LodStep,
};
use crate::native::contracts::{
    KernelError, Materials as NativeMaterials, MeshScratch, MeshView,
    WorldgenParams as NativeParams,
};
use crate::native::lod::NativeLod;
use crate::native::mesh::try_new_registry;
use crate::worldgen::{
    CHUNK_VOLUME, TREE_BLOCKS_COUNT_BYTES, TREE_BLOCKS_MAX_OUTPUT_BYTES, TREE_BLOCKS_RECORD_BYTES,
    WORLDGEN_CHUNK_OUTPUT_BYTES, WORLDGEN_PROBE_OUTPUT_RECORD_BYTES, encode_tree_blocks,
    parse_chunk_input, parse_probe_input, parse_tree_blocks_input, run_probe, tree_blocks,
};
mod mesh;
#[cfg(test)]
use mesh::*;
mod worldgen;
#[cfg(test)]
use worldgen::*;
mod lod;
#[cfg(test)]
use lod::*;

mod common;
use common::*;

pub(crate) const MORNLEA_STATUS_OK: u32 = 0;
pub(crate) const MORNLEA_STATUS_INVALID_ARGUMENT: u32 = 2;
pub(crate) const MORNLEA_STATUS_INPUT: u32 = 3;
pub(crate) const MORNLEA_STATUS_SCRATCH: u32 = 4;
pub(crate) const MORNLEA_STATUS_REGISTRY: u32 = 5;
pub(crate) const MORNLEA_STATUS_EMISSION: u32 = 6;
pub(crate) const MORNLEA_STATUS_OUTPUT_OVERFLOW: u32 = 7;
pub(crate) const MORNLEA_STATUS_QUEUE_OVERFLOW: u32 = 8;
pub(crate) const MORNLEA_STATUS_PANIC: u32 = 9;

#[cfg(test)]
#[path = "ffi/tests.rs"]
mod tests;
