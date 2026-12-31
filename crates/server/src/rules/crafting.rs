use domain::items::{
    ITEM_ARROW, ITEM_BED, ITEM_BONE, ITEM_BONE_MEAL, ITEM_BOW, ITEM_BREAD, ITEM_CHEST, ITEM_COAL,
    ITEM_COBBLESTONE, ITEM_DOOR, ITEM_EMPTY_BUCKET, ITEM_FEATHER, ITEM_FLINT, ITEM_FURNACE,
    ITEM_GLASS, ITEM_IRON_BLOCK, ITEM_IRON_BOOTS, ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET,
    ITEM_IRON_HOE, ITEM_IRON_INGOT, ITEM_IRON_LEGGINGS, ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL,
    ITEM_IRON_SWORD, ITEM_LIGHT_BLOCK, ITEM_NONE, ITEM_OAK_LOG, ITEM_OAK_PLANKS, ITEM_SHEARS,
    ITEM_STICK, ITEM_STONE, ITEM_STONE_BRICK, ITEM_STONE_HOE, ITEM_STONE_PICKAXE,
    ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_TORCH, ITEM_WHEAT, ITEM_WOODEN_SWORD, ITEM_WORKBENCH,
};
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CraftingSize, Dimension, LookAngles, RejectReason,
};
use storage::ItemStack;

use crate::contracts::{
    ActorAux, ActorKey, ActorLifecycle, BlockObservation, ChunkKey, InventoryPatch, PhaseReport,
    RuleCall, RuleEffect, RulePhase, ServerError, SessionKey,
};
use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::core::interaction::{TargetRayError, cast_target_ray, look_direction};
use crate::state::{AuthorityReadView, TickContext};

const CRAFTING_GRID_SLOTS: usize = 9;
const TAG_ANY_LOG: u16 = u16::MAX;
const TAG_ANY_SAND: u16 = u16::MAX - 1;

const WORKBENCH_BLOCK: u16 = domain::blocks::WORKBENCH;

#[derive(Clone, Copy)]
struct RecipeOutput {
    item: u16,
    count: u8,
    durability: u16,
}

impl RecipeOutput {
    const fn plain(item: u16, count: u8, durability: u16) -> Self {
        Self {
            item,
            count,
            durability,
        }
    }

    fn stack(self) -> ItemStack {
        ItemStack::plain(self.item, self.count, self.durability)
    }
}

#[derive(Clone, Copy)]
struct RecipePattern {
    width: usize,
    height: usize,
    cells: [u16; CRAFTING_GRID_SLOTS],
    output: RecipeOutput,
    mirror: bool,
}

#[derive(Clone, Copy)]
struct ShapelessRecipe {
    ingredients: &'static [(u16, u8)],
    output: RecipeOutput,
}

mod recipes;
mod recipes_arch;
mod recipes_equipment;
mod recipes_survival;
use self::recipes::{RECIPES, SHAPELESS_RECIPES};
mod matching;
pub(crate) use self::matching::{consume_grid_any, grid_extent, match_grid_any};
mod views;
use self::views::applied_report;
#[cfg(test)]
use self::views::stage_patch;
pub(crate) use self::views::{add_stack, can_repack};
mod commands;
pub use self::commands::run;
mod bench;
#[cfg(test)]
use self::bench::repack_all;
#[cfg(test)]
use self::bench::stage_bench_effects;
use self::bench::{CloseOutcome, anchor_valid, close_bench};
pub(crate) use self::bench::{OpenOutcome, admit_bench_open, settle_bench_open};
#[cfg(test)]
mod tests;
