//! Serial authoritative tick reducer.
//!
//! One tick owns one ordered dispatch. The endpoint claims the tick, then
//! this reducer drains the mailbox, seeds residents and logins into the
//! overlay, feeds every accepted provider in the frozen Go order, commits
//! the viewer and resident overlays with retired-session pruning on the
//! viewer leg, and delivers successful normal ticks once. Final execution
//! uses the same engine without delivery. The replay order suite pins the
//! dispatch call sequence per function below, so a swapped row fails loudly;
//! keep provider call sites spelled as plain provider paths.
//!
//! The context holds the only mutable authority borrow for the whole
//! dispatch, so authority writes happen exclusively before construction
//! (mailbox drain, companion feed, login scan) and after the context drops
//! (viewer and resident commits, publication delivery). The context also owns
//! input-acknowledgment bookkeeping before semantic control validation.
//! A mid-tick viewer commit would be
//! observationally void: providers read the staged overlay, and the closing
//! commit replaces the full set. A hard failure fences the authority and
//! stops successful advancement. Accepted partial writes retain ownership
//! without claiming whole-tick rollback or a fresh durable capture.

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandOrderScratch, ContainerRef, Dimension,
    RejectReason, order_commands,
};

use super::command_outcome::{CommandDisposition, RejectionStage};
use super::contracts::{
    ActorKey, ActorLifecycle, AuthorityInteraction, ChunkKey, ContainerSlots, FinalReducer,
    InteractionKind, MAX_PLAYERS, PhaseReport, Resource, RuleCall, RulePhase, ServerError,
    ServerPhase, SessionKey, SessionPhase, TickBudget, TickCounters, TickPublication,
};
use super::source_acquisition::SourceGoals;
use super::source_companion_restore::{self, SourceCompanionBook};
use super::source_player_restore::{self, SourcePlayerBook};
use super::state::{AuthorityState, TickContext};
use crate::rules::{
    companions, containers, crafting, crops, drops, eating, environment, farmland, fluids,
    furnaces, hostile_actions, hostile_actors, hostile_outcomes, inventory, mining, passives,
    player_motion, player_survival, projectiles, random_blocks, sleep, supports, tools,
    world_acquisition, world_mutation,
};

mod schedules;
pub use schedules::{feed_farmland_schedule, feed_fluid_schedule};
mod mailbox;
use mailbox::drain_mailbox;
mod dispatch;
use dispatch::dispatch_rows;
mod commands;
use commands::admit_command;
mod interaction;
use interaction::{per_actor, route_door, route_interaction};
mod interest;
use interest::{
    active_keys, active_players, dimension_counters, furnace_interest, mining_actors,
    projectile_scopes,
};

/// Companion intake drained per tick. The ingress ceiling owns the bound;
/// this names the reducer's share of it.
const COMPANION_FEED: usize = 4;
/// Chunk-column radius around each active player for the shared active-key
/// set. Eight players cap the set at two hundred columns structurally.
const ACTIVE_KEY_RADIUS: i32 = 2;
/// Projectile scope radius per active player. This fixed simulation radius is
/// independent of per-session subscription wanted: flights use this bound
/// while publication uses each session's declared view distance clamped to
/// the server view bound.
const PROJECTILE_SCOPE_RADIUS: u64 = 2;
/// One flight scope per online player.
const MAX_SCOPES: usize = MAX_PLAYERS as usize;

/// Six face neighbors in kernel slot order, mirroring the source fluid
/// neighbor table (`fluidNeighbors` in `packages/server/fluid/queue.go`).
const SIX_NEIGHBORS: [(i32, i32, i32); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
];

/// One frozen provider call: the context plus its exact call record.
type ProviderCall = fn(&mut TickContext<'_>, RuleCall<'_>) -> Result<PhaseReport, ServerError>;

#[cfg(test)]
type DispatchHook = fn(&mut TickContext<'_>) -> Result<(), ServerError>;

#[cfg(test)]
thread_local! {
    static DISPATCH_HOOK: std::cell::Cell<Option<DispatchHook>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_dispatch_hook(hook: Option<DispatchHook>) {
    DISPATCH_HOOK.with(|slot| slot.set(hook));
}

/// Executes a running tick with checked budgets, retaining any trusted failure.
/// The endpoint advances its counter only after successful reduction.
pub fn reduce_tick(
    state: &mut AuthorityState,
    budget: TickBudget,
) -> Result<TickPublication, ServerError> {
    reduce_tick_inner(state, budget, TickMode::Running)
}

/// Runs the actual full phase engine once without appending publication frames.
/// `AuthorityState::run_final` owns the successful endpoint counter and consumption.
pub struct AuthoritativeFinalReducer;

impl FinalReducer for AuthoritativeFinalReducer {
    fn reduce_final(&mut self, state: &mut AuthorityState) -> Result<u64, ServerError> {
        Ok(reduce_tick_inner(state, TickBudget::full(), TickMode::Final)?.tick)
    }
}

/// Runs the final authoritative tick with the host's frozen configured budget.
pub(crate) struct ConfiguredFinalReducer(pub(crate) TickBudget);

impl FinalReducer for ConfiguredFinalReducer {
    fn reduce_final(&mut self, state: &mut AuthorityState) -> Result<u64, ServerError> {
        Ok(reduce_tick_inner(state, self.0, TickMode::Final)?.tick)
    }
}

#[derive(Clone, Copy)]
pub(super) enum TickMode {
    Running,
    Final,
}

impl TickMode {
    pub(super) fn validate(
        self,
        state: &AuthorityState,
        budget: TickBudget,
    ) -> Result<(), ServerError> {
        if let Some(error) = state.tick_failure() {
            return Err(error);
        }
        let phase = state.phase();
        match (self, phase) {
            (_, ServerPhase::Running) | (Self::Final, ServerPhase::Closing) => budget.validate(),
            _ => Err(ServerError::InvalidState { phase }),
        }
    }
}

enum TickCompletion<'a> {
    Direct(TickMode),
    Source {
        goals: &'a mut SourceGoals,
        encoded: Option<super::publication_project::EncodedSourceProjection>,
    },
}

/// Trusted errors and unwinds retain the same authority failure across both halves.
pub(crate) fn tick_fence<T>(
    state: &mut AuthorityState,
    action: impl FnOnce(&mut AuthorityState) -> Result<T, ServerError>,
) -> Result<T, ServerError> {
    // Native aborts and undefined behavior remain outside the Rust unwind boundary.
    match catch_unwind(AssertUnwindSafe(|| action(state))) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(state.fail_tick(error)),
        Err(_) => Err(state.fail_tick(ServerError::Internal {
            invariant: "authoritative tick panic",
        })),
    }
}

/// Original settled reducer output, before projection, delivery and save observation.
pub(crate) struct ReducedTick {
    pub(crate) tick: u64,
    hits: Vec<domain::RoutedEvent>,
    events: Vec<domain::RoutedEvent>,
    counters: TickCounters,
    pub(crate) outcome: super::publication_project::TickOutcome,
}

pub(crate) fn prepare_source_tick(
    state: &mut AuthorityState,
    budget: TickBudget,
    goals: &mut SourceGoals,
) -> Result<ReducedTick, ServerError> {
    tick_fence(state, |state| {
        reduce_tick_to_commit(state, budget, Some(goals))
    })
}

pub(crate) fn finish_source_tick(
    state: &mut AuthorityState,
    reduced: ReducedTick,
    goals: &mut SourceGoals,
) -> Result<TickPublication, ServerError> {
    tick_fence(state, |state| {
        finish_reduced_tick(
            state,
            reduced,
            TickCompletion::Source {
                goals,
                encoded: None,
            },
        )
    })
}

/// Completes the retained projection without invoking the synchronous snapshot selector.
pub(crate) fn finish_encoded_source_tick(
    state: &mut AuthorityState,
    reduced: ReducedTick,
    goals: &mut SourceGoals,
    projection: super::publication_project::EncodedSourceProjection,
) -> Result<TickPublication, ServerError> {
    tick_fence(state, |state| {
        finish_reduced_tick(
            state,
            reduced,
            TickCompletion::Source {
                goals,
                encoded: Some(projection),
            },
        )
    })
}

fn reduce_tick_inner(
    state: &mut AuthorityState,
    budget: TickBudget,
    mode: TickMode,
) -> Result<TickPublication, ServerError> {
    mode.validate(state, budget)?;
    tick_fence(state, |state| {
        let reduced = reduce_tick_to_commit(state, budget, None)?;
        finish_reduced_tick(state, reduced, TickCompletion::Direct(mode))
    })
}

fn reduce_tick_to_commit(
    state: &mut AuthorityState,
    budget: TickBudget,
    mut goals: Option<&mut SourceGoals>,
) -> Result<ReducedTick, ServerError> {
    state.preflight_mob_persistence()?;
    state.preflight_companion_persistence()?;
    let tick = state.next_tick();
    // Staged chat ingress runs before the mailbox/companion drain: admission,
    // stop handling, and promotion decide facts once, and a successful stop
    // purges this companion's queued envelopes before they are drained.
    state.prepare_companion_chat()?;
    let drained = drain_mailbox(state, tick, budget.commands())?;
    let companions = state.drain_companions(COMPANION_FEED);
    // The login scan runs before the context borrows the authority: Active
    // sessions with a save body and no player actor seed initial actors.
    let logins = state.login_seeds();
    // The carried schedules leave authority ownership for the tick: the
    // context holds the only mutable authority borrow during dispatch, so
    // they travel as locals and return after the context drops.
    let mut fluid_schedule =
        std::mem::replace(state.fluid_schedule_mut(), fluids::FluidSchedule::new());
    let mut farmland_schedule = std::mem::replace(
        state.farmland_schedule_mut(),
        farmland::FarmlandSchedule::new(),
    );
    let mut source_players = std::mem::take(state.source_players_mut());
    let mut source_companions = std::mem::take(state.source_companions_mut());
    let mut passive_snow = std::mem::take(state.passive_snow_mut());
    let mut context = TickContext::for_tick(state, budget);
    let result = catch_unwind(AssertUnwindSafe(|| {
        // Initialization stays inside the owner-restoration fence.
        context.begin_command_rejections(drained.dispatched.len())?;
        // Seeded logins land before the first provider row, so this tick's own
        // dispatch already observes freshly joined players.
        for seeded in logins {
            context.stage_login(seeded);
        }
        context.freeze_environment(tick);
        for action in companions {
            context.push_companion_action(action);
        }
        dispatch_rows(
            &mut context,
            tick,
            &drained.dispatched,
            &mut fluid_schedule,
            &mut farmland_schedule,
            &mut source_companions,
            &mut source_players,
            &mut passive_snow,
            &mut goals,
        )?;
        let overlay = context.viewer_leases();
        // Private observations are projected after every settlement. Provider
        // observations remain useful to fixtures but cannot publish an early pose.
        let (hits, events): (Vec<_>, Vec<_>) = context
            .drain_events()
            .filter(|event| !matches!(event.event(), domain::Event::PlayerState(_)))
            .partition(|event| matches!(event.event(), domain::Event::CombatHit(_)));
        // Source refusals precede every success and final state family.
        let mut refusals = context.take_command_rejections()?;
        refusals.extend(events);
        let events = refusals;
        let counters = TickCounters {
            executed_tick: tick,
            commands: drained.commands,
            fluid_by_dimension: dimension_counters(&context, |context, dimension| {
                context.spent_fluid(dimension)
            }),
            rescan_by_dimension: dimension_counters(&context, |context, dimension| {
                context.spent_rescan(dimension)
            }),
            farmland_checks: context.spent_farmland_checks(),
            farmland_reads: context.spent_farmland_reads(),
            carried: drained.carried,
            stale: drained.stale,
        };
        // The publication outcome leaves the context before the carried
        // commit: its block batches pair each chunk's committed revision with
        // the pending one the commit is about to finalize.
        let outcome = context.capture_publication_outcome();
        context.commit_carried();
        Ok::<_, ServerError>((overlay, hits, events, counters, outcome))
    }));
    // Context recovery precedes restoration of all five exclusively moved owners.
    drop(context);
    *state.fluid_schedule_mut() = fluid_schedule;
    *state.farmland_schedule_mut() = farmland_schedule;
    *state.source_players_mut() = source_players;
    *state.source_companions_mut() = source_companions;
    *state.passive_snow_mut() = passive_snow;
    state.prune_source_players();
    let (mut overlay, hits, events, counters, outcome) = match result {
        Ok(result) => result?,
        Err(panic) => std::panic::resume_unwind(panic),
    };
    overlay.retain(
        |key, _| matches!(state.session(*key), Some(facts) if facts.phase == SessionPhase::Active),
    );
    state.commit_viewers(overlay);
    Ok(ReducedTick {
        tick,
        hits,
        events,
        counters,
        outcome,
    })
}

fn finish_reduced_tick(
    state: &mut AuthorityState,
    reduced: ReducedTick,
    completion: TickCompletion<'_>,
) -> Result<TickPublication, ServerError> {
    let (mode, goals, encoded) = match completion {
        TickCompletion::Direct(mode) => (mode, None, None),
        TickCompletion::Source { goals, encoded } => (TickMode::Running, Some(goals), encoded),
    };
    let ReducedTick {
        tick,
        hits,
        events,
        counters,
        outcome,
    } = reduced;
    // The publication families precede the private player observation and the
    // combat confirmations that close the tick.
    let provider_prefix = events.len();
    let mut batch = super::publication::PreparedSourcePublication::for_source_tick(
        TickPublication {
            tick,
            events,
            control: Vec::new(),
            counters,
        },
        state.limits(),
    );
    if state.trusted_observer_count() != 0 {
        batch.include_observer(state.limits());
    }
    let (before_snapshots, refused_sessions) = if let Some(projected) = encoded {
        projected.append_to(&mut batch)?
    } else {
        let projected = state.project_source_publication(tick, &outcome)?;
        let before_snapshots = provider_prefix + projected.before_snapshots;
        for event in projected.events {
            batch.append_event(event);
        }
        for (position, session) in projected.ordered_refusals {
            batch.refuse_at(provider_prefix + position, session)?;
        }
        (before_snapshots, projected.refused_sessions)
    };
    for event in state.project_player_updates(tick) {
        batch.append_event(event);
    }
    for event in hits {
        batch.append_event(event);
    }
    // Reset consumption precedes delivery even with no observer.
    state.finish_source_companion_resets();
    let publication = match mode {
        TickMode::Running => {
            state.publish_prepared_source(batch, before_snapshots, refused_sessions)?
        }
        TickMode::Final => batch.into_publication(),
    };
    // The final small-input capture stays inside the same trusted-error
    // fence: a late refusal or panic keeps the counter unbumped through the
    // ordinary fail_tick path, never after committed publication.
    if let Some(goals) = goals {
        goals.finish_tick(state)?;
    }
    // Complete companion body and task observations follow all settled motion and publication.
    state.capture_companion_saves()?;
    // Publication consumes terminal identities before complete roster retirement and capture.
    state.capture_mob_saves()?;
    // The source cache observes only fully settled current players, including final execution.
    state.capture_player_saves()?;
    Ok(publication)
}

#[cfg(test)]
mod routing_tests;
