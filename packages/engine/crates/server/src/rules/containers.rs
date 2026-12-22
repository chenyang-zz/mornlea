//! Container views: open, close, and deferred MenuClick routing.

use domain::{
    Command, CommandEnvelope, ContainerKind, CraftingSize, Dimension, LookAngles, MenuTarget,
    RejectReason,
};

use crate::contracts::{
    ActorKey, ActorLifecycle, ActorRecord, BlockObservation, InventoryPatch, PhaseReport, RuleCall,
    RuleEffect, RulePhase, RuleReject, ServerError, SessionKey, ViewLease,
};
use crate::core::command_outcome::{CommandDisposition, CommandResult, RejectionStage};
use crate::core::interaction::{TargetRayError, cast_target_ray, look_direction};
use crate::rules::{crafting, drops, menu};
use crate::state::{AuthorityReadView, TickContext};

const FURNACE_BLOCK: u16 = 9;
const CHEST_BLOCK: u16 = 11;

mod commands;
pub(crate) use self::commands::drain_commands;
pub use self::commands::{run, settle_command};
mod lifecycle;
pub(crate) use self::lifecycle::admit_lifecycle;
use self::lifecycle::{settle_close, settle_open};
mod ray;
use self::ray::{RayFailure, actor_basis, cast_ray};
