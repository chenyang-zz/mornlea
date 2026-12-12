//! Container views: open, whole and partial moves, quick moves and close.
//!
//! This provider settles the unified container views against the accepted
//! inventory debit and credit policy: inventory `0..35`, furnace input `36`,
//! fuel `37` and output `38`, chest cells `36..62`. Crafting views (grid
//! `0..8`, inventory `9..44`) belong to the crafting provider, which also
//! owns workbench opens; this provider owns container panel drops.
//!
//! Mirrored Go rows, each cited at its site:
//!
//! - `packages/server/sim/entity/container.go` (`openContainer`): the open
//!   ray classifies the hit block, furnace and chest opens establish the
//!   single viewed container. Workbench anchor and view mutual exclusion
//!   belong to the crafting lifecycle integration.
//! - `packages/server/sim/entity/container.go` (`applyContainerMove`) and
//!   `packages/server/sim/entity/furnace.go` (`moveFurnaceStack`,
//!   `moveFurnaceStackAmount`, `setFurnaceViewSlot`): view and exact reference
//!   validation, whole and partial transfer semantics, the furnace slot
//!   constraints (smeltable input with progress reset on kind change, coal
//!   fuel, output whitelist), and the output slot refused as a whole or
//!   partial destination.
//! - `packages/server/sim/entity/quick_move.go` (`quickMoveChestStack`,
//!   `quickMoveFurnaceStack`): container sources credit through the pickup
//!   order with the remainder kept at the source, backpack sources land in
//!   the first fitting chest cell in ascending order, and furnace backpack
//!   sources land smeltable input before coal fuel, never the output.
//! - `packages/shared/core/inventory.go` (`Inventory.AddStack`): the
//!   four-phase pickup order the container-to-backpack credit and the bench
//!   repack preview share.
//! - `packages/server/sim/entity/crafting.go` (`canRepackCrafting`,
//!   `closeWorkbench`): the repack preview every commit runs, and the close
//!   gate that invalidates the view only after the bench still repacks.
//! - `packages/server/sim/entity/tick.go` (`CommandCloseFurnace`): closing a
//!   viewed container clears the view.
//!
/// The context owns the complete net viewer set. Open binds the exact Ready
/// record immediately, and close removes it; the reducer commits the set and
/// prunes retired sessions. Publication owns later reach invalidation.
use domain::items::{INVENTORY_SLOTS, ITEM_COAL, ITEM_NONE, MAX_STACK_COUNT};
use domain::{
    BlockPos, Command, CommandEnvelope, ContainerKind, ContainerMove, ContainerRef, CraftingSize,
    Dimension, LookAngles, PartialMove, RejectReason, StackSource, StackView,
};
use engine::native::contracts::raycast::{Ray, RayCursor, RaycastOp};
use engine::native::raycast::NativeRaycast;
use storage::ItemStack;

use crate::contracts::{
    ActorKey, ActorLifecycle, ActorRecord, BlockObservation, ContainerRecord, ContainerSlots,
    InventoryPatch, InventoryRecord, PhaseReport, RuleCall, RuleEffect, RulePhase, RuleReject,
    ServerError, SessionKey, ViewLease,
};
use crate::core::command_outcome::{CommandDisposition, CommandResult, RejectionStage};
use crate::core::interaction::{look_direction, normalized_direction, target_block};
use crate::rules::{crafting, drops, stack_transfer};
use crate::state::{AuthorityReadView, TickContext};

/// First chest cell in the unified chest view (`core.ChestFirstSlot`,
/// `packages/shared/core/chest.go`).
const CHEST_FIRST: usize = 36;

/// Chest cell count (`core.ChestSlots`, `packages/shared/core/chest.go`).
const CHEST_SLOTS: usize = 27;

/// Unified chest view length (`core.ChestViewSlots`).
const CHEST_VIEW_SLOTS: usize = 63;

/// Furnace input cell (`core.FurnaceInputSlot`,
/// `packages/shared/core/furnace.go`).
const FURNACE_INPUT: usize = 36;

/// Furnace fuel cell (`core.FurnaceFuelSlot`).
const FURNACE_FUEL: usize = 37;

/// Furnace output cell (`core.FurnaceOutputSlot`): taking only, never a move
/// destination.
const FURNACE_OUTPUT: usize = 38;

/// Unified furnace view length (`core.FurnaceViewSlots`).
const FURNACE_VIEW_SLOTS: usize = 39;

/// Furnace block (`core.FurnaceID`).
const FURNACE_BLOCK: u16 = 9;

/// Chest block (`core.ChestID`).
const CHEST_BLOCK: u16 = 11;

mod commands;
use self::commands::TransferFailure;
pub(crate) use self::commands::drain_commands;
pub use self::commands::{run, settle_command};
mod lifecycle;
pub(crate) use self::lifecycle::admit_lifecycle;
use self::lifecycle::{ViewerBasis, move_basis, settle_close, settle_open};
mod moves;
use self::moves::{
    merge_into, merge_stacks, merge_stacks_amount, move_amount, move_whole, settle_drop,
    settle_partial, settle_quick, settle_whole, split_amount,
};
mod chest;
use self::chest::{chest_slot, move_chest_amount, move_chest_whole, quick_chest, set_chest_slot};
mod furnace;
use self::furnace::{
    FurnaceView, furnace_slot, move_furnace_amount, move_furnace_whole, quick_furnace,
    set_furnace_slot,
};
mod ray;
use self::ray::{RayFailure, actor_basis, cast_ray};
