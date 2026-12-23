//! Checked player drop commands, Ready drop aging and atomic pickup settlement.
//!
//! The reducer owns the bounded active-interest set and item producers. This
//! provider debits authoritative player stacks and transfers existing world
//! quantities into active inventories through the accepted staging contract.

use crate::core::actor_motion::actor_body_height;
use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::core::contracts::{
    ActorKey, ActorLifecycle, ChunkKey, DropBatch, DropSource, InventoryPatch, MAX_PLAYERS,
    PhaseReport, Resource, RuleCall, RuleEffect, RulePhase, RuleReject, ServerError, SessionKey,
};
use crate::core::state::TickContext;
use crate::rules::combat;
use crate::rules::crafting::{add_stack, can_repack};
use domain::{ChunkPos, Command, CommandEnvelope, Dimension, RejectReason};
use storage::ItemStack;

const MAX_ACTIVE_KEYS: usize = 200;
const MAX_DROP_BATCH_STACKS: usize = 36;
/// Pickup candidates are the Active players, at most one per online player.
const MAX_ACTIVE_PLAYERS: usize = MAX_PLAYERS as usize;

#[derive(Clone, Copy)]
struct PickupCandidate {
    session: SessionKey,
    dimension: Dimension,
    position: [f32; 3],
    height: f32,
}

/// The batch call validates its shape; the reducer passes active Ready keys
/// separately because the frozen call record has no interest-set field.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.actor.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    match (call.phase, call.command) {
        (RulePhase::Interaction, Some(command)) => {
            settle_command(ctx, command).map_err(|_| ServerError::InvalidInput {
                field: "drop_command",
            })
        }
        (RulePhase::DropStep, None) => Ok(PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0,
        }),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}

/// Advance each initially active physical slot once. Counter changes are
/// deliberately non-durable until a later dirty chunk save includes them.
pub fn advance(ctx: &mut TickContext<'_>, active: &[ChunkKey]) -> Result<PhaseReport, ServerError> {
    if active.len() > MAX_ACTIVE_KEYS {
        return Err(ServerError::Capacity {
            resource: Resource::ChunkResults,
            limit: MAX_ACTIVE_KEYS,
            observed: active.len(),
        });
    }
    if active.is_empty() {
        return Ok(PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0,
        });
    }
    let (lifetime, mut players, player_count) = {
        let view = ctx.read();
        let environment = view
            .environment()
            .ok_or(ServerError::InvalidInput { field: "drop_step" })?;
        let online_count = view.online_players().count();
        if online_count > MAX_ACTIVE_PLAYERS {
            return Err(ServerError::Capacity {
                resource: Resource::Players,
                limit: MAX_ACTIVE_PLAYERS,
                observed: online_count,
            });
        }
        let has_drops = active
            .iter()
            .any(|&key| view.ready_chunk(key) && !view.drops(key).is_empty());
        if !has_drops {
            return Ok(PhaseReport {
                examined: 0,
                applied: 0,
                carried: 0,
                rejected: 0,
            });
        }
        let mut players: [Option<PickupCandidate>; MAX_ACTIVE_PLAYERS] = [None; MAX_ACTIVE_PLAYERS];
        let mut count = 0usize;
        for actor in view.online_players() {
            if let ActorKey::Player(session) = actor.key {
                players[count] = Some(PickupCandidate {
                    session,
                    dimension: actor.dimension,
                    position: actor.motion.position().get(),
                    height: actor_body_height(&view, actor.key),
                });
                count += 1;
            }
        }
        (environment.tunables.drop_lifetime_ticks(), players, count)
    };
    players[..player_count].sort_unstable_by_key(|entry| entry.expect("populated player").session);
    let mut keys = active.to_vec();
    keys.sort_unstable();
    keys.dedup();
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    for key in keys {
        let records = {
            let view = ctx.read();
            if !view.ready_chunk(key) {
                continue;
            }
            let drops = view.drops(key);
            if drops.is_empty() {
                continue;
            }
            drops.to_vec()
        };
        for initial in records {
            report.examined += 1;
            let mut aged = initial.clone();
            aged.pickup_delay = aged.pickup_delay.saturating_sub(1);
            aged.age = aged.age.wrapping_add(1);
            if aged.age >= lifetime {
                ctx.stage(RuleEffect::DropPatch {
                    before: initial,
                    after: None,
                })
                .map_err(|_| ServerError::InvalidInput { field: "drop_step" })?;
                report.applied += 1;
                continue;
            }
            ctx.stage(RuleEffect::DropPatch {
                before: initial,
                after: Some(aged.clone()),
            })
            .map_err(|_| ServerError::InvalidInput { field: "drop_step" })?;
            if aged.pickup_delay != 0 {
                continue;
            }
            let center = aged.position.get();
            let mut changed = false;
            for candidate in players[..player_count].iter().flatten() {
                let PickupCandidate {
                    session,
                    dimension,
                    position,
                    height,
                } = *candidate;
                if dimension != key.dimension {
                    continue;
                }
                if !combat::drop_in_pickup_area(center, position, height) {
                    continue;
                }
                let actor = ActorKey::Player(session);
                let before = match ctx.read().inventory(actor) {
                    Some(record) => *record,
                    None => continue,
                };
                let (slots, remainder) = add_stack(&before.slots, aged.stack);
                let taken = aged.stack.count - remainder.count;
                if taken == 0 || !can_repack(&slots, &before.crafting) {
                    continue;
                }
                let mut after = before;
                after.slots = slots;
                let patch = InventoryPatch::try_new(actor, before, after)
                    .map_err(|_| ServerError::InvalidInput { field: "drop_step" })?;
                let next = if remainder.count == 0 {
                    None
                } else {
                    let mut reduced = aged.clone();
                    reduced.stack = remainder;
                    Some(reduced)
                };
                ctx.stage(RuleEffect::Compound(vec![
                    RuleEffect::Inventory(patch),
                    RuleEffect::DropPatch {
                        before: aged.clone(),
                        after: next.clone(),
                    },
                ]))
                .map_err(|_| ServerError::InvalidInput { field: "drop_step" })?;
                // Publication observes the final inventory even if an earlier bite cancels its diff.
                ctx.record_inventory_publication_dirty(session);
                changed = true;
                match next {
                    Some(reduced) => aged = reduced,
                    None => break,
                }
            }
            if changed {
                report.applied += 1;
            }
        }
    }
    Ok(report)
}

/// Keep physical capacity refusals distinct from invalid trusted preparation.
/// Raw callers recover their original typed error; live callers retain provenance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayerDropFailure {
    Refused(RejectReason),
    Trusted(RuleReject),
}

impl PlayerDropFailure {
    fn into_raw(self) -> RuleReject {
        match self {
            Self::Refused(reason) => RuleReject::Wire(reason),
            Self::Trusted(error) => error,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropActorGate {
    RequireActive,
    AnyLifecycle,
}

/// Prepare one foot-position output without debiting its source. Container
/// settlement reuses this check, then atomically stages its own source debit.
#[cfg(test)]
pub(crate) fn prepare_player_drop_checked(
    ctx: &TickContext<'_>,
    session: SessionKey,
    sequence: u64,
    stack: ItemStack,
) -> Result<DropBatch, PlayerDropFailure> {
    prepare_player_drop_inner(ctx, session, sequence, stack, DropActorGate::RequireActive)
}

pub(crate) fn prepare_player_drops_checked(
    ctx: &TickContext<'_>,
    session: SessionKey,
    base_sequence: u64,
    stacks: &[ItemStack],
    actor_gate: DropActorGate,
) -> Result<Vec<DropBatch>, PlayerDropFailure> {
    if stacks.is_empty() {
        return Ok(Vec::new());
    }
    let view = ctx.read();
    let (actor_dim, origin, pickup_delay) = player_drop_context(&view, session, actor_gate)?;
    let mut rehearsal = view.drop_rehearsal();
    let mut batches = Vec::with_capacity(stacks.len().div_ceil(MAX_DROP_BATCH_STACKS));
    for (index, chunk) in stacks.chunks(MAX_DROP_BATCH_STACKS).enumerate() {
        let batch = DropBatch::try_new(
            DropSource::Panel {
                session,
                sequence: base_sequence.wrapping_add(index as u64),
            },
            actor_dim,
            origin,
            chunk.to_vec(),
            pickup_delay,
        )
        .map_err(PlayerDropFailure::Trusted)?;
        rehearsal.try_insert(&batch).map_err(|error| match error {
            RuleReject::Wire(RejectReason::DropCapacity) => {
                PlayerDropFailure::Refused(RejectReason::DropCapacity)
            }
            other => PlayerDropFailure::Trusted(other),
        })?;
        batches.push(batch);
    }
    Ok(batches)
}

fn player_drop_context(
    view: &crate::core::state::AuthorityReadView<'_>,
    session: SessionKey,
    actor_gate: DropActorGate,
) -> Result<(Dimension, domain::FiniteVec3, u8), PlayerDropFailure> {
    let actor = view
        .actor(ActorKey::Player(session))
        .filter(|actor| {
            actor_gate == DropActorGate::AnyLifecycle || actor.lifecycle == ActorLifecycle::Active
        })
        .ok_or(PlayerDropFailure::Refused(RejectReason::PlayerNotReady))?;
    let origin = actor.motion.position();
    // Check in f64 before narrowing: the f32 representation of i32::MAX
    // rounds outside the integer range and must never saturate into a chunk.
    let feet = origin.get().map(|value| f64::from(value).floor());
    if feet
        .iter()
        .any(|value| *value < f64::from(i32::MIN) || *value > f64::from(i32::MAX))
        || !(-64.0..320.0).contains(&feet[1])
    {
        return Err(PlayerDropFailure::Refused(RejectReason::ChunkNotReady));
    }
    let key = ChunkKey {
        dimension: actor.dimension,
        pos: ChunkPos::new((feet[0] as i32) >> 4, (feet[2] as i32) >> 4),
    };
    if !view.ready_chunk(key) {
        return Err(PlayerDropFailure::Refused(RejectReason::ChunkNotReady));
    }
    let environment = view
        .environment()
        .ok_or(PlayerDropFailure::Trusted(RuleReject::Wire(
            RejectReason::InvalidInput,
        )))?;
    Ok((
        actor.dimension,
        origin,
        environment.tunables.player_drop_pickup_delay_ticks(),
    ))
}

fn prepare_player_drop_inner(
    ctx: &TickContext<'_>,
    session: SessionKey,
    sequence: u64,
    stack: ItemStack,
    actor_gate: DropActorGate,
) -> Result<DropBatch, PlayerDropFailure> {
    let mut batches = prepare_player_drops_checked(ctx, session, sequence, &[stack], actor_gate)?;
    Ok(batches.pop().expect("single stack yields one batch"))
}

/// Preserve the typed raw drop contract while the live adapter retains provenance.
pub fn settle_command(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> Result<PhaseReport, RuleReject> {
    settle_owned(ctx, envelope, true).map_err(PlayerDropFailure::into_raw)
}

fn owns_inline(command: Command) -> bool {
    matches!(command, Command::DropSelectedItem)
}

/// Live owner absence is an invariant; lifecycle refusal remains ordinary.
fn check_inline_owner(
    ctx: &TickContext<'_>,
    envelope: &CommandEnvelope,
    require_active: bool,
) -> Result<bool, ServerError> {
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "inline drop session",
    })?;
    let actor = ActorKey::Player(session);
    let view = ctx.read();
    let Some(record) = view.actor(actor) else {
        return if require_active {
            Ok(false)
        } else {
            Err(ServerError::Internal {
                invariant: "inline drop owner",
            })
        };
    };
    if require_active && record.lifecycle != ActorLifecycle::Active {
        return Ok(false);
    }
    if view.inventory(actor).is_none() {
        return Err(ServerError::Internal {
            invariant: "inline drop owner",
        });
    }
    Ok(true)
}

/// Cheap grid extent validation precedes actors; debits wait for Interaction.
pub(crate) fn admit_inline(ctx: &mut TickContext<'_>, envelope: &CommandEnvelope) -> CommandResult {
    if !owns_inline(envelope.command()) {
        return Ok(CommandDisposition::Unowned);
    }
    if !check_inline_owner(ctx, envelope, true)? {
        return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
    }
    ctx.defer(*envelope, RulePhase::Interaction)?;
    Ok(CommandDisposition::Settled(PhaseReport {
        examined: 1,
        applied: 0,
        carried: 1,
        rejected: 0,
    }))
}

/// Only this provider owns inline drops; trusted preparation never becomes refusal.
pub(crate) fn settle_inline_command(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    if !owns_inline(envelope.command()) {
        return Ok(CommandDisposition::Unowned);
    }
    let require_active = matches!(envelope.command(), Command::DropSelectedItem);
    if !check_inline_owner(ctx, envelope, require_active)? {
        return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
    }
    match settle_owned(ctx, envelope, require_active) {
        Ok(report) => Ok(CommandDisposition::Settled(report)),
        Err(PlayerDropFailure::Refused(reason)) => Ok(CommandDisposition::Refused(reason)),
        Err(PlayerDropFailure::Trusted(_)) => Err(ServerError::Internal {
            invariant: "inline drop staging",
        }),
    }
}

/// Settle one admitted player's selected or inline panel drop. The current
/// source is read at settlement, so preceding commands cannot mint stale items.
fn settle_owned(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
    require_active: bool,
) -> Result<PhaseReport, PlayerDropFailure> {
    let session = SessionKey::from_raw(envelope.session()).ok_or(PlayerDropFailure::Trusted(
        RuleReject::Wire(RejectReason::InvalidInput),
    ))?;
    let actor = ActorKey::Player(session);
    let view = ctx.read();
    if !view
        .actor(actor)
        .is_some_and(|record| !require_active || record.lifecycle == ActorLifecycle::Active)
    {
        return Err(PlayerDropFailure::Refused(RejectReason::PlayerNotReady));
    }
    let before = *view
        .inventory(actor)
        .ok_or(PlayerDropFailure::Trusted(RuleReject::Wire(
            RejectReason::PlayerNotReady,
        )))?;
    let mut after = before;
    let source = match envelope.command() {
        Command::DropSelectedItem => {
            let slot = usize::from(before.selected.get());
            let mut source = before.slots[slot];
            if source.count == 0 {
                return Err(PlayerDropFailure::Refused(RejectReason::InvalidSlot));
            }
            after.slots[slot].count -= 1;
            if after.slots[slot].count == 0 {
                after.slots[slot] = ItemStack::default();
            }
            source.count = 1;
            source
        }
        _ => return Err(PlayerDropFailure::Refused(RejectReason::InvalidInput)),
    };
    if source.count == 0 {
        return Err(PlayerDropFailure::Refused(RejectReason::InvalidSlot));
    }
    let actor_gate = if require_active {
        DropActorGate::RequireActive
    } else {
        DropActorGate::AnyLifecycle
    };
    let batch = prepare_player_drop_inner(ctx, session, envelope.sequence(), source, actor_gate)?;
    ctx.stage(RuleEffect::Compound(vec![
        RuleEffect::Inventory(
            InventoryPatch::try_new(actor, before, after).map_err(PlayerDropFailure::Trusted)?,
        ),
        RuleEffect::Drops(batch),
    ]))
    .map_err(PlayerDropFailure::Trusted)?;
    ctx.record_inventory_publication_dirty(session);
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}

#[cfg(test)]
mod tests;
