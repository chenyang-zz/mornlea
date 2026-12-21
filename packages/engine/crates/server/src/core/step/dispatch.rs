use super::*;

/// Runs every dispatch row in the frozen order. The first error stops later
/// rows and prevents successful commit and delivery. The carried schedules
/// arrive as locals because the context owns the authority borrow.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(super) fn dispatch_rows(
    context: &mut TickContext<'_>,
    tick: u64,
    dispatched: &[CommandEnvelope],
    fluid_schedule: &mut fluids::FluidSchedule,
    farmland_schedule: &mut farmland::FarmlandSchedule,
    source_companions: &mut SourceCompanionBook,
    source_players: &mut SourcePlayerBook,
    passive_snow: &mut passives::PassiveSnowBook,
    goals: &mut Option<&mut SourceGoals>,
) -> Result<(), ServerError> {
    for envelope in dispatched {
        admit_command(context, envelope)?;
    }
    #[cfg(test)]
    DISPATCH_HOOK.with(|slot| {
        if let Some(hook) = slot.take() {
            hook(context)?;
        }
        Ok::<(), ServerError>(())
    })?;
    // Bed-kind internal entries are collected here for the row loop below:
    // intake owns validation and queueing while execution waits for its
    // phase, the two-phase shape Go pins (`ApplyPlayerCommands` validates
    // and queues bed commands, `SettleGameplay` executes them,
    // `packages/server/sim/entity/tick.go`).
    let mut bed_entries: Vec<AuthorityInteraction> = context
        .read()
        .interactions()
        .iter()
        .copied()
        .filter(|interaction| interaction.kind == InteractionKind::Bed)
        .collect();
    companions::run(context, batch_call(RulePhase::CompanionIntent))?;
    if let Some(goals) = goals.as_deref_mut() {
        goals.before_acquire(context, source_players, source_companions)?;
    }
    world_acquisition::run(context, batch_call(RulePhase::Acquire))?;
    if let Some(goals) = goals.as_deref_mut() {
        goals.after_acquire(context)?;
    }
    source_companion_restore::advance(source_companions, context)?;
    source_player_restore::advance(source_players, context)?;
    for session in active_players(context) {
        let actor = ActorKey::Player(session);
        per_actor(
            context,
            RulePhase::PlayerRegenStarvation,
            actor,
            player_survival::run,
        )?;
        per_actor(context, RulePhase::Eating, actor, eating::run)?;
        per_actor(context, RulePhase::BowDraw, actor, projectiles::run)?;
        // Regen and action interruption still run during reset. Physics and
        // its oxygen/exhaustion settlement resume after the reset tick.
        if context
            .read()
            .runtime(actor)
            .is_some_and(|runtime| runtime.reset)
        {
            continue;
        }
        if source_player_restore::recover(source_players, context, session)? {
            continue;
        }
        per_actor(
            context,
            RulePhase::PlayerPrePhysicsOxygen,
            actor,
            player_survival::run,
        )?;
        per_actor(context, RulePhase::PlayerMotion, actor, player_motion::run)?;
        per_actor(
            context,
            RulePhase::PlayerPostPhysics,
            actor,
            player_survival::run,
        )?;
        // Capture coordinates and sample Safe after fall settlement, before later death resets the pose.
        source_player_restore::capture_trample(source_players, context, session)?;
        source_player_restore::capture_snow(source_players, context, session)?;
        source_player_restore::checkpoint_safe(source_players, context, session)?;
    }
    companions::run(context, batch_call(RulePhase::CompanionMotion))?;
    // Keep refreshed subscriptions through late death; the next tick owns the new anchor.
    let inputs = if let Some(goals) = goals.as_deref_mut() {
        goals.reconcile(context, source_players, source_companions)?
    } else {
        context.source_inputs(source_players, source_companions)?
    };
    context.retain_publication_inputs(inputs);
    let plan = hostile_actions::plan(context)?;
    let melee = plan.melee_batch().clone();
    hostile_actions::apply(context, plan)?;
    hostile_actors::run(context, batch_call(RulePhase::HostileMotion))?;
    let combat = hostile_outcomes::advance(context, &melee)?;
    hostile_actors::run(context, batch_call(RulePhase::HostileBurnDistant))?;
    let scopes = projectile_scopes(context)?;
    let flight = projectiles::advance(context, &scopes)?;
    hostile_outcomes::run(context, batch_call(RulePhase::HostilePlayerDeaths))?;
    // The sole source book consumer settles after all damage and defers scan advancement.
    source_player_restore::settle_deaths(source_players, context)?;
    let mut victims: Vec<SessionKey> = combat
        .damaged_players
        .iter()
        .chain(flight.damaged_players.iter())
        .copied()
        .collect();
    victims.sort_unstable();
    victims.dedup();
    passives::run_with_snow(
        context,
        Some(&mut *passive_snow),
        batch_call(RulePhase::PassiveStepDeaths),
    )?;
    companions::run(context, batch_call(RulePhase::CompanionPlacement))?;
    for envelope in context.deferred(RulePhase::Interaction) {
        route_interaction(context, &envelope)?;
    }
    // Late Till costs precede every later interaction-region hunger consumer.
    source_player_restore::settle_action_costs(source_players, context)?;
    for interaction in context.read().interactions().to_vec() {
        if interaction.kind != InteractionKind::Door {
            continue;
        }
        route_door(context, &interaction)?;
    }
    // Bed entries execute here in sequence order, threading the record the
    // settlement batch below consumes. This is the refined table's
    // deferred-loop placement and Go's `SettleGameplay` execution half; the
    // intake collection above is the `ApplyPlayerCommands` half. Ordinary
    // refusals (daytime beds, silent geometry) skip without stopping the
    // row; any other failure stops the tick.
    bed_entries.sort_by_key(|interaction| interaction.sequence);
    for interaction in &bed_entries {
        let record = context.sleep_record().clone();
        match sleep::enter(context, &record, interaction) {
            Ok((report, entered)) => {
                context.set_sleep_record(entered);
                if report.applied == 1 {
                    // A recorded anchor means the session fell asleep: entry
                    // is the only grow path for the reducer-owned sleeping
                    // set.
                    let mut sleeping = context.sleeping();
                    if !sleeping.contains(&interaction.session) {
                        sleeping.push(interaction.session);
                        context.set_sleeping(sleeping);
                    }
                }
            }
            Err(ServerError::InvalidInput { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    let record = context.sleep_record().clone();
    let sleeping = context.sleeping();
    let active = active_players(context);
    let settled = sleep::settle(context, &record, &sleeping, &active, &victims)?;
    context.set_sleep_record(settled.record);
    context.set_sleeping(settled.sleeping);
    drops::run(context, batch_call(RulePhase::DropStep))?;
    let active_keys = active_keys(context);
    drops::advance(context, &active_keys)?;
    furnaces::run(context, batch_call(RulePhase::FurnaceStep))?;
    let furnace_interest = furnace_interest(context, &active_keys);
    furnaces::advance(context, &furnace_interest)?;
    fluids::run(context, batch_call(RulePhase::FluidRescan))?;
    // Rescan reads the carried cursors: sections the scope dropped leave,
    // unstarted ones carry with their cursors for the next tick.
    let mut scope: BTreeSet<ChunkKey> = active_keys.iter().copied().collect();
    let fluid_delay = context
        .read()
        .environment()
        .ok_or(ServerError::Internal {
            invariant: "tick environment snapshot",
        })?
        .tunables
        .fluid_delay();
    fluids::rescan_active_chunks(fluid_schedule, context, &scope, tick, fluid_delay)?;
    // Changed blocks extend farmland interest only. Fluid simulation stays
    // inside the active Ready chunks captured by the rescan.
    for observed in context.changed_blocks() {
        scope.insert(observed.key);
    }
    fluids::run(context, batch_call(RulePhase::FluidUpdate))?;
    fluids::update(fluid_schedule, context, tick, fluid_delay)?;
    farmland::run(context, batch_call(RulePhase::Farmland))?;
    feed_farmland_schedule(farmland_schedule, context, tick);
    farmland::advance(farmland_schedule, context, &scope, tick)?;
    crops::run(context, batch_call(RulePhase::Trample))?;
    source_player_restore::settle_tramples(source_players, context)?;
    // Source candidates settle from captured coordinates; legacy collection stays late.
    // Source Snow retains its own bounded tracker; the generic schedule remains per tick.
    let mut footprints = crops::FootprintSchedule::new();
    crops::settle_tramples(&mut footprints, context)?;
    crops::run(context, batch_call(RulePhase::SnowFootprint))?;
    source_player_restore::settle_snow(source_players, context)?;
    // The retained passive book settles its copied candidates through the
    // same fresh-cell consumer, after the source rows and before the generic
    // single-tick schedule.
    passives::settle_snow(passive_snow, context)?;
    crops::settle_snow_footprints(&mut footprints, context)?;
    random_blocks::run(context, batch_call(RulePhase::RandomBlock))?;
    random_blocks::advance(context, &active_keys)?;
    containers::drain_commands(context)?;
    for actor in mining_actors(context) {
        per_actor(context, RulePhase::MiningStep, actor, mining::run)?;
    }
    // Completed human Mining costs are visible to final player projection.
    source_player_restore::settle_action_costs(source_players, context)?;
    crafting::run(context, batch_call(RulePhase::WorkbenchLifecycle))?;
    supports::run(context, batch_call(RulePhase::Support))?;
    feed_fluid_schedule(fluid_schedule, context, tick.saturating_add(fluid_delay));
    environment::run(context, batch_call(RulePhase::EnvironmentEnd))?;
    Ok(())
}

/// One shape-gated batch call: no actor, command or internal payload.
fn batch_call(phase: RulePhase) -> RuleCall<'static> {
    RuleCall {
        phase,
        actor: None,
        command: None,
        internal: None,
    }
}
