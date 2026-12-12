//! Workbench crafting: the bench open, whole/partial/quick crafting-view moves, recipe matching
//! and the atomic output take.
//!
//! This provider owns the crafting view and its lifecycle. The view is
//! grid `0..8` over backpack `9..44` and is counted separately from every
//! `ContainerRef`: a crafting view is never a container, holds no viewer
//! lease and never stages a container delta. Ordinary inventory moves
//! (`MoveInventory` and pack-internal partial moves) stay with the inventory
//! provider, container views stay with the container provider, and this
//! module refuses every shape it does not own without effect.
//!
//! Mirrored Go rows, each cited at its site:
//!
//! - `packages/shared/core/recipe.go` (`recipePattern`, `MatchCraftingGrid`):
//!   the 25 fixed trimmed shapes with their exact output triples, the
//!   outer-empty trim that keeps interior holes, the horizontal mirror retry
//!   only where the recipe flag allows it, and the never-matching vertical
//!   flip and rotation. The same values are sealed in
//!   `testdata/runtime-migration/server/capability-inventory.json` under
//!   `recipes` (source `recipe.go#recipePattern`).
//! - `packages/shared/core/inventory.go` (`Inventory.AddStack`,
//!   `ConsumeRecipe`): the four-phase stable insertion order the output
//!   credit and every repack rehearsal share, and the stricter consume pass
//!   that refuses residue and durability materials on top of the match.
//! - `packages/server/sim/entity/crafting.go` (`applyMoveCraftingStack`,
//!   `applyTakeCraftingOutput`, `canRepackCrafting`,
//!   `tryAddPreservingCrafting`, `repackCraftingSlots`, `closeWorkbench`,
//!   `craftingMoveCommandReasons`, `craftingViewSlot`): the whole-stack view
//!   move with its unlike-target refusal, the take that matches, consumes
//!   and credits in one atomic settlement, the repack invariant every
//!   settlement rehearses, and the close that reclaims the extended cells
//!   before the grid returns to the personal size.
//! - `packages/server/sim/entity/tick.go` (`CommandMoveCraftingStack`,
//!   `CommandTakeCraftingOutput`): the player-command settlement rows whose
//!   typed admission refusals preserve exact reasons at the actual tick boundary.
//! - `packages/server/sim/entity/container.go` (`openContainer`): the bench
//!   arm of the authoritative open ray. The bench is an ordinary block, not
//!   a container: a settled open widens that player's grid, anchors the hit
//!   block on the runtime lane and ends any container lease in one atomic
//!   staging, and the lifecycle pass revalidates the anchor every tick.
//!
//! Staging is a whole-record inventory patch, so output insertion, every
//! input debit and the grid side of a settlement are one atomic staging: a
//! refused rehearsal stages nothing and the whole view is unchanged.
use domain::items::{
    INVENTORY_SLOTS, ITEM_ARROW, ITEM_BED, ITEM_BREAD, ITEM_CHEST, ITEM_COAL, ITEM_DOOR,
    ITEM_EMPTY_BUCKET, ITEM_FURNACE, ITEM_GLASS, ITEM_GRAVEL, ITEM_IRON_BLOCK, ITEM_IRON_BOOTS,
    ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET, ITEM_IRON_HOE, ITEM_IRON_INGOT, ITEM_IRON_LEGGINGS,
    ITEM_IRON_PICKAXE, ITEM_IRON_SWORD, ITEM_LIGHT_BLOCK, ITEM_NONE, ITEM_OAK_LOG, ITEM_OAK_PLANKS,
    ITEM_STICK, ITEM_STONE, ITEM_STONE_BRICK, ITEM_STONE_HOE, ITEM_STONE_PICKAXE, ITEM_STONE_SWORD,
    ITEM_TORCH, ITEM_WHEAT, ITEM_WOODEN_SWORD, ITEM_WORKBENCH,
};
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CraftingSize, Dimension, LookAngles,
    RejectReason, StackView,
};
use engine::native::contracts::raycast::{Ray, RayCursor, RaycastOp};
use engine::native::raycast::NativeRaycast;
use storage::ItemStack;

use crate::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRuntime, BlockObservation, ChunkKey,
    InventoryPatch, InventoryRecord, PhaseReport, RuleCall, RuleEffect, RulePhase, ServerError,
    SessionKey,
};
use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::core::interaction::{look_direction, normalized_direction, target_block};
use crate::rules::stack_transfer;
use crate::state::{AuthorityReadView, TickContext};

/// Crafting grid cells (`core.CraftingGridSlots`,
/// `packages/shared/core/recipe.go`).
const CRAFTING_GRID_SLOTS: usize = 9;

/// Personal grid extent: the 2x2 cells a personal grid owns
/// (`CraftingGridSizePersonal`, `packages/server/sim/entity/crafting.go`).
const PERSONAL_GRID_EXTENT: usize = 4;

/// First pack slot of the unified crafting view: grid `0..8`, backpack
/// `9..44` (`craftingViewSlots`, `packages/server/sim/entity/crafting.go`).
const CRAFT_VIEW_PACK_FIRST: usize = CRAFTING_GRID_SLOTS;

/// Workbench block (`core.WorkbenchID`).
const WORKBENCH_BLOCK: u16 = 45;

/// One trimmed fixed-shape recipe (`core.RecipePattern`,
/// `packages/shared/core/recipe.go`). Cells stay in the stride-3 layout: the
/// shape occupies the top-left `width x height` block and the rest is
/// `ITEM_NONE`, so cell 4 is always the center cell. `mirror` declares the
/// horizontal-mirror retry; a vertical flip or rotation never matches.
struct RecipePattern {
    width: usize,
    height: usize,
    cells: [u16; CRAFTING_GRID_SLOTS],
    output: ItemStack,
    mirror: bool,
}

mod recipes;
use self::recipes::RECIPES;
mod matching;
use self::matching::consume_grid;
pub(crate) use self::matching::{grid_extent, match_grid};
mod views;
pub(crate) use self::views::{add_stack, can_repack, set_view_slot, view_slot};
use self::views::{applied_report, move_view_stack, quick_move_view, stage_patch};
mod commands;
pub(crate) use self::commands::admit_command;
pub use self::commands::run;
mod bench;
#[cfg(test)]
use self::bench::stage_bench_effects;
pub(crate) use self::bench::{
    OpenOutcome, admit_bench_open, closed_inventory, repack_all, settle_bench_open,
};
use self::bench::{anchor_valid, close_bench};
#[cfg(test)]
mod tests;
