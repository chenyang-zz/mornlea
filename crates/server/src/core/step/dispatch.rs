use super::*;

pub(super) struct DispatchRows<'a, 'ctx, 'goals> {
    pub(super) context: &'a mut TickContext<'ctx>,
    pub(super) tick: u64,
    pub(super) dispatched: &'a [CommandEnvelope],
    pub(super) fluid_schedule: &'a mut fluids::FluidSchedule,
    pub(super) gravity_schedule: &'a mut falling_blocks::GravitySchedule,
    pub(super) fire_schedule: &'a mut fire::FireSchedule,
    pub(super) source_companions: &'a mut SourceCompanionBook,
    pub(super) source_players: &'a mut SourcePlayerBook,
    pub(super) passive_snow: &'a mut passives::PassiveSnowBook,
    pub(super) goals: &'a mut Option<&'goals mut SourceGoals>,
}

#[allow(clippy::too_many_lines)]
pub(super) fn dispatch_rows(rows: DispatchRows<'_, '_, '_>) -> Result<(), ServerError> {
    let DispatchRows {
        context,
        tick,
        dispatched,
        fluid_schedule,
        gravity_schedule,
        fire_schedule,
        source_companions,
        source_players,
        passive_snow,
        goals,
    } = rows;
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
        crate::rules::cooldowns::tick_player(context, session)?;
        per_actor(context, RulePhase::Eating, actor, eating::run)?;
        per_actor(context, RulePhase::BowDraw, actor, projectiles::run)?;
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
        source_player_restore::capture_trample(source_players, context, session)?;
        source_player_restore::capture_snow(source_players, context, session)?;
        source_player_restore::checkpoint_safe(source_players, context, session)?;
    }
    companions::run(context, batch_call(RulePhase::CompanionMotion))?;
    let inputs = if let Some(goals) = goals.as_deref_mut() {
        goals.reconcile(context, source_players, source_companions)?
    } else {
        context.source_inputs(source_players, source_companions)?
    };
    context.retain_publication_inputs(inputs);
    let plan = hostile_actions::plan(context)?;
    let melee = plan.melee_batch().clone();
    let (_, creeper_damaged_players) = hostile_actions::apply_with_damaged(context, plan)?;
    hostile_actors::run(context, batch_call(RulePhase::HostileMotion))?;
    let combat = hostile_outcomes::advance(context, &melee)?;
    hostile_actors::run(context, batch_call(RulePhase::HostileBurnDistant))?;
    let scopes = projectile_scopes(context)?;
    let flight = projectiles::advance(context, &scopes)?;
    let falling = falling_blocks::advance(context, tick, gravity_schedule)?;
    let tnt = explosions::advance_primed_tnt(context, tick)?;
    hostile_outcomes::run(context, batch_call(RulePhase::HostilePlayerDeaths))?;
    source_player_restore::settle_deaths(source_players, context)?;
    let mut victims: Vec<SessionKey> = combat
        .damaged_players
        .iter()
        .chain(creeper_damaged_players.iter())
        .chain(flight.damaged_players.iter())
        .chain(falling.damaged_players.iter())
        .chain(tnt.damaged_players.iter())
        .copied()
        .chain(context.damaged_players())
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
    source_player_restore::settle_action_costs(source_players, context)?;
    world_mutation::advance_composter_ready(context, tick)?;
    for interaction in context.read().interactions().to_vec() {
        if interaction.kind != InteractionKind::Door {
            continue;
        }
        route_door(context, &interaction)?;
    }
    bed_entries.sort_by_key(|interaction| interaction.sequence);
    let mut any_bed_exploded = false;
    for interaction in &bed_entries {
        let record = context.sleep_record().clone();
        match sleep::enter_classified(context, &record, interaction) {
            Ok(sleep::SleepEnterOutcome::Settled(report, entered)) => {
                context.set_sleep_record(entered);
                if report.applied == 1 {
                    let mut sleeping = context.sleeping();
                    if !sleeping.contains(&interaction.session) {
                        sleeping.push(interaction.session);
                        context.set_sleeping(sleeping);
                    }
                }
            }
            Ok(sleep::SleepEnterOutcome::Exploded(_, bed_victims)) => {
                victims.extend(bed_victims);
                victims.sort_unstable();
                victims.dedup();
                any_bed_exploded = true;
            }
            Ok(sleep::SleepEnterOutcome::Refused(reason)) => {
                context.push_system_chat(interaction.session, reason.message())?;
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
    if any_bed_exploded {
        hostile_outcomes::run(context, batch_call(RulePhase::HostilePlayerDeaths))?;
        source_player_restore::settle_deaths(source_players, context)?;
        passives::settle_deaths_only(context, Some(&mut *passive_snow))?;
    }
    drops::run(context, batch_call(RulePhase::DropStep))?;
    let active_keys = active_keys(context);
    drops::advance(context, &active_keys)?;
    furnaces::run(context, batch_call(RulePhase::FurnaceStep))?;
    furnaces::advance_active(context, &active_keys)?;
    fluids::run(context, batch_call(RulePhase::FluidRescan))?;
    let scope: BTreeSet<ChunkKey> = active_keys.iter().copied().collect();
    let fluid_delay = context
        .read()
        .environment()
        .ok_or(ServerError::Internal {
            invariant: "tick environment snapshot",
        })?
        .tunables
        .fluid_delay();
    fluids::rescan_active_chunks(fluid_schedule, context, &scope, tick, fluid_delay)?;
    fluids::run(context, batch_call(RulePhase::FluidUpdate))?;
    fluids::update(fluid_schedule, context, tick, fluid_delay)?;
    crops::run(context, batch_call(RulePhase::Trample))?;
    source_player_restore::settle_tramples(source_players, context)?;
    let mut footprints = crops::FootprintSchedule::new();
    crops::settle_tramples(&mut footprints, context)?;
    crops::run(context, batch_call(RulePhase::SnowFootprint))?;
    source_player_restore::settle_snow(source_players, context)?;
    passives::settle_snow(passive_snow, context)?;
    crops::settle_snow_footprints(&mut footprints, context)?;
    random_blocks::run(context, batch_call(RulePhase::RandomBlock))?;
    random_blocks::advance(context, &active_keys)?;
    fire::advance(context, tick, fire_schedule, &active_keys)?;
    containers::drain_commands(context)?;
    containers::sync_barrel_open_states(context)?;
    for actor in mining_actors(context) {
        per_actor(context, RulePhase::MiningStep, actor, mining::run)?;
    }
    source_player_restore::settle_action_costs(source_players, context)?;
    crafting::run(context, batch_call(RulePhase::WorkbenchLifecycle))?;
    fluids::settle_changed_reactions(context, fluid_schedule.active_scope())?;
    falling_blocks::settle_changed_concrete_reactions(context, fluid_schedule.active_scope())?;
    supports::run(context, batch_call(RulePhase::Support))?;
    world_mutation::record_composter_ready(context, tick);
    feed_fluid_schedule(fluid_schedule, context, tick, fluid_delay);
    feed_gravity_schedule(gravity_schedule, context, tick);
    feed_fire_schedule(fire_schedule, context, tick);
    environment::run(context, batch_call(RulePhase::EnvironmentEnd))?;
    Ok(())
}

fn batch_call(phase: RulePhase) -> RuleCall<'static> {
    RuleCall {
        phase,
        actor: None,
        command: None,
        internal: None,
    }
}
