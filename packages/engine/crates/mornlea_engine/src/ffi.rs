use std::mem::{align_of, size_of};

use crate::collision::{COLLISION_STEP_HEIGHT_OFFSET, resolve_collision};
use crate::fluid_eval::{
    EVAL_ITEM_OUTPUT_BYTES, EVAL_SLOTS_PER_ITEM, SLOT_NO_WRITE, parse_eval_input, read_eval_item,
};
use crate::fluid_rescan::{fluid_rescan, parse_rescan_input};
use crate::greedy::{MeshStage, TypedMeshAccess, center_is_air, mesh_geometry};
use crate::input::{InputError, MeshInput};
use crate::light::{LIGHT_VOLUME, LightScratch, MeshError as LightError, build_light};
use crate::lod::{LOD_SHELL_QUAD_BYTES, LodFace, LodQuad, encode_shell, parse_lod_input};
use crate::native::contracts::fluid::{FluidEvalOp, FluidWrites};
use crate::native::contracts::world::{
    LodOp, LodQuad as NativeQuad, LodRequest, LodScratch, LodStep,
};
use crate::native::contracts::{
    KernelError, Materials as NativeMaterials, MeshModel, MeshRegistryEntry, MeshScratch, MeshView,
    WorldgenParams as NativeParams,
};
use crate::native::fluid_eval::NativeFluidEval;
use crate::native::lod::NativeLod;
use crate::native::mesh::try_new_registry;
use crate::raycast::{
    RAYCAST_CURSOR_BYTES, RAYCAST_INPUT_BYTES, RAYCAST_OUTPUT_BYTES, RaycastBatch, raycast_batch,
    raycast_cursor_overflow_is_valid,
};
use crate::step::{STEP_HEADER_BYTES, STEP_OUTPUT_BYTES, physics_step};
use crate::worldgen::{
    CHUNK_VOLUME, TREE_BLOCKS_COUNT_BYTES, TREE_BLOCKS_MAX_OUTPUT_BYTES, TREE_BLOCKS_RECORD_BYTES,
    WORLDGEN_CHUNK_OUTPUT_BYTES, WORLDGEN_PROBE_OUTPUT_RECORD_BYTES, encode_tree_blocks,
    parse_chunk_input, parse_probe_input, parse_tree_blocks_input, run_probe, tree_blocks,
};
mod mesh;
#[cfg(test)]
use mesh::*;
mod collision;
#[cfg(test)]
use collision::*;
mod worldgen;
#[cfg(test)]
use worldgen::*;
mod lod;
#[cfg(test)]
use lod::*;
mod raycast;
#[cfg(test)]
use raycast::*;
mod fluid;
#[cfg(test)]
pub(crate) use fluid::encode_eval_writes;
#[cfg(test)]
use fluid::*;

mod common;
use common::*;

/// engine ABI v11:v10(自然短草)之上新增运行时树形几何出口
/// `mornlea_tree_blocks`——输入 28 字节(`MTB1` magic + layout u32 + 世界
/// 种子 i64 + 根坐标 x/y/z i32),输出 `count u32` 加每条 8 字节记录
/// (dx/dy/dz i8、保留 u8、block u16 LE、保留 u16),记录上限 128;几何由
/// 独立冻结 salt 从 (世界种子, 根坐标) 派生,限定为普通橡树家族,不依赖
/// 世界生成的 8×8 候选格网格,因此 `GenerateChunk`/`BaseBlockAt` 逐格不变
/// ——oak-sapling-regrowth 变更。既有入口签名与语义不变;旧 dylib 与新
/// 二进制混装被版本握手拒绝(二者本就是同一不可跨版本混装的 release
/// unit)。
/// engine ABI v10:v9(流体双内核)之上把 worldgen `MGW1` 请求材料表由
/// 14 项扩为 15 项(末项 `short_grass`,位于偏移 52,perm 后移到偏移 54):
/// 带内 layout 2 → 3、公共 header 564 → 566 字节、chunk 输入 572 → 574
/// 字节、probe 输入 570 + 16×N、LOD 壳输入 580 → 582 字节;自然短草在
/// 树与海水之后按 `ore_hash(seed, wx, 0, wz, salt) & 3 == 0` 的确定性
/// 判定写入草地表面——natural-grass-seeds 变更。三个输出格式与长度契约
/// 均不因新材料改变;既有入口签名不变;旧 dylib 与新二进制混装被版本握手
/// 拒绝(二者本就是同一不可跨版本混装的 release unit)。
/// engine ABI v9:v8(mesh registry 条目 20 字节布局)之上新增流体双内核
/// `mornlea_fluid_eval_batch`(批量单格流体规则求值:输入布局 v1 = 8 字节头 +
/// 每项 14 字节 7×u16,输出每项定长 12 字节;输出尺寸是输入的确定函数,
/// 容量不足按参数违约拒绝,无两段式探测)与 `mornlea_fluid_rescan`(确定性
/// 流体重扫扫描:输入 MFL1 布局 v1,输出世界坐标流 + summary,两段式输出
/// 容量探测)——rust-engine-fluid 变更。既有入口签名与语义不变;旧 dylib
/// 与新二进制混装被版本握手拒绝(二者本就是同一不可跨版本混装的 release
/// unit)。
/// engine ABI v8:v7(`block_top_raw` 短方块几何)之上把 mesh `MGM1` 输入的
/// 单条 registry 条目从 19 字节扩到 20 字节——末尾追加 `model`(有限模型 tag
/// 的封闭集合:0=默认、1..=5=火把五形态、6=床保留即拒绝、其余未知拒绝),
/// 由 greedy 的 model dispatcher 消费。条目上限 64→80 已在 v7 期内提前完成,
/// 不随本次升版重复记账。既有入口签名与语义不变;旧 dylib 与新二进制混装被
/// 版本握手拒绝(二者本就是同一不可跨版本混装的 release unit)。
pub(crate) const ABI_VERSION: u32 = 11;

pub(crate) const MORNLEA_STATUS_OK: u32 = 0;
pub(crate) const MORNLEA_STATUS_ABI_VERSION: u32 = 1;
pub(crate) const MORNLEA_STATUS_INVALID_ARGUMENT: u32 = 2;
pub(crate) const MORNLEA_STATUS_INPUT: u32 = 3;
pub(crate) const MORNLEA_STATUS_SCRATCH: u32 = 4;
pub(crate) const MORNLEA_STATUS_REGISTRY: u32 = 5;
pub(crate) const MORNLEA_STATUS_EMISSION: u32 = 6;
pub(crate) const MORNLEA_STATUS_OUTPUT_OVERFLOW: u32 = 7;
pub(crate) const MORNLEA_STATUS_QUEUE_OVERFLOW: u32 = 8;
pub(crate) const MORNLEA_STATUS_PANIC: u32 = 9;

#[unsafe(no_mangle)]
pub extern "C" fn mornlea_engine_abi_version() -> u32 {
    ABI_VERSION
}

#[cfg(test)]
#[path = "ffi/mesh_tests.rs"]
mod mesh_tests;
#[cfg(test)]
#[path = "ffi/tests.rs"]
mod tests;
