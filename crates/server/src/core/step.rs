use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandOrderScratch, Dimension, RejectReason,
    order_commands,
};

use super::command_outcome::{CommandDisposition, RejectionStage};
use super::contracts::{
    ActorKey, ActorLifecycle, AuthorityInteraction, ChunkKey, FinalReducer, InteractionKind,
    MAX_PLAYERS, PhaseReport, Resource, RuleCall, RulePhase, ServerError, ServerPhase, SessionKey,
    SessionPhase, TickBudget, TickCounters, TickPublication,
};
use super::source_acquisition::SourceGoals;
use super::source_companion_restore::{self, SourceCompanionBook};
use super::source_player_restore::{self, SourcePlayerBook};
use super::state::{AuthorityState, TickContext};
use crate::rules::{
    companions, containers, crafting, crops, drops, eating, environment, explosions,
    falling_blocks, fire, fluids, furnaces, hostile_actions, hostile_actors, hostile_outcomes,
    inventory, menu, mining, passives, player_motion, player_survival, projectiles, random_blocks,
    sleep, supports, tools, world_acquisition, world_mutation,
};

mod schedules;
pub use schedules::{feed_fire_schedule, feed_fluid_schedule, feed_gravity_schedule};
mod mailbox;
use mailbox::drain_mailbox;
mod dispatch;
use dispatch::{DispatchRows, dispatch_rows};
mod commands;
use commands::admit_command;
mod interaction;
use interaction::{per_actor, route_door, route_interaction};
mod interest;
use interest::{active_keys, active_players, dimension_counters, mining_actors, projectile_scopes};

const COMPANION_FEED: usize = 4;
const ACTIVE_KEY_RADIUS: i32 = 2;
const PROJECTILE_SCOPE_RADIUS: u64 = 2;
const MAX_SCOPES: usize = MAX_PLAYERS as usize;

const SIX_NEIGHBORS: [(i32, i32, i32); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
];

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

pub(crate) fn tick_fence<T>(
    state: &mut AuthorityState,
    action: impl FnOnce(&mut AuthorityState) -> Result<T, ServerError>,
) -> Result<T, ServerError> {
    match catch_unwind(AssertUnwindSafe(|| action(state))) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(state.fail_tick(error)),
        Err(_) => Err(state.fail_tick(ServerError::Internal {
            invariant: "authoritative tick panic",
        })),
    }
}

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
    state.prepare_companion_chat()?;
    let drained = drain_mailbox(state, tick, budget.commands())?;
    let companions = state.drain_companions(COMPANION_FEED);
    let logins = state.login_seeds();
    let mut fluid_schedule = std::mem::take(state.fluid_schedule_mut());
    let mut gravity_schedule = std::mem::take(state.gravity_schedule_mut());
    let mut fire_schedule = std::mem::take(state.fire_schedule_mut());
    let mut source_players = std::mem::take(state.source_players_mut());
    let mut source_companions = std::mem::take(state.source_companions_mut());
    let mut passive_snow = std::mem::take(state.passive_snow_mut());
    let mut context = TickContext::for_tick(state, budget);
    let result = catch_unwind(AssertUnwindSafe(|| {
        context.begin_command_rejections(drained.dispatched.len())?;
        for seeded in logins {
            context.stage_login(seeded);
        }
        context.freeze_environment(tick);
        for action in companions {
            context.push_companion_action(action);
        }
        dispatch_rows(DispatchRows {
            context: &mut context,
            tick,
            dispatched: &drained.dispatched,
            fluid_schedule: &mut fluid_schedule,
            gravity_schedule: &mut gravity_schedule,
            fire_schedule: &mut fire_schedule,
            source_companions: &mut source_companions,
            source_players: &mut source_players,
            passive_snow: &mut passive_snow,
            goals: &mut goals,
        })?;
        let overlay = context.viewer_leases();
        let (hits, events): (Vec<_>, Vec<_>) = context
            .drain_events()
            .filter(|event| !matches!(event.event(), domain::Event::PlayerState(_)))
            .partition(|event| matches!(event.event(), domain::Event::CombatHit(_)));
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
            carried: drained.carried,
            stale: drained.stale,
        };
        let outcome = context.capture_publication_outcome();
        context.commit_carried();
        Ok::<_, ServerError>((overlay, hits, events, counters, outcome))
    }));
    drop(context);
    *state.fluid_schedule_mut() = fluid_schedule;
    *state.gravity_schedule_mut() = gravity_schedule;
    *state.fire_schedule_mut() = fire_schedule;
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
    state.finish_source_companion_resets();
    let publication = match mode {
        TickMode::Running => {
            state.publish_prepared_source(batch, before_snapshots, refused_sessions)?
        }
        TickMode::Final => batch.into_publication(),
    };
    if let Some(goals) = goals {
        goals.finish_tick(state)?;
    }
    state.capture_companion_saves()?;
    state.capture_mob_saves()?;
    state.capture_player_saves()?;
    Ok(publication)
}

#[cfg(test)]
mod routing_tests;
