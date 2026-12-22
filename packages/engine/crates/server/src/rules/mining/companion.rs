use super::*;

pub(super) fn run_companion(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    id: CompanionId,
) -> Result<PhaseReport, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput { field: "mining" };
    let Some(target) = companion_mining_target(ctx, actor, id)? else {
        let prior = ctx.read().mining(actor).copied();
        return Ok(clear_mining(ctx, actor, prior));
    };
    let view = ctx.read();
    let prior = view.mining(actor).copied();
    let Some(basis) = actor_basis(&view, actor) else {
        return Ok(clear_mining(ctx, actor, prior));
    };
    let tick = view.tick();
    let center = [
        target.x() as f32 + 0.5,
        target.y() as f32 + 0.5,
        target.z() as f32 + 0.5,
    ];
    let observed = match walk_target(
        &view,
        basis.dimension,
        basis.eye,
        [
            center[0] - basis.eye[0],
            center[1] - basis.eye[1],
            center[2] - basis.eye[2],
        ],
        basis.reach,
    ) {
        TargetOutcome::Hit(observed) if observed.pos == target => observed,
        TargetOutcome::Hit(_) | TargetOutcome::Empty | TargetOutcome::Unready => {
            return Ok(clear_mining(ctx, actor, prior));
        }
    };
    if is_crop(observed.block)
        || is_farmland(observed.block)
        || is_torch(observed.block)
        || is_wild_grass(observed.block)
        || is_snow_layer(observed.block)
        || is_fluid(observed.block)
        || block_mining_spec(observed.block).hardness < 0.0
    {
        return Ok(clear_mining(ctx, actor, prior));
    }
    let eye_in_water = submersion_state(
        &view,
        basis.dimension,
        basis.position,
        basis.body_height,
        basis.eye_height,
    )?
    .eye_in_water;
    let slot = basis.inventory.selected;
    let stack = basis.inventory.slots[usize::from(slot.get())];
    let (prior_swing, _) = swing_from_prior(prior, basis.dimension);
    match step_mining(
        prior_swing,
        0,
        MiningStepInput {
            active: true,
            target: Some((observed.pos, observed.block)),
            tool_slot: slot,
            tool_item: stack.item,
            on_ground: basis.on_ground,
            eye_in_water,
        },
    ) {
        MiningStepOutcome::Idle { .. } => Ok(clear_mining(ctx, actor, prior)),
        MiningStepOutcome::InProgress(swing) => Ok(write_mining(
            ctx,
            active_record(actor, basis.dimension, tick, stack, swing),
            prior,
        )),
        MiningStepOutcome::Completed { swing, .. } => {
            let record = active_record(actor, basis.dimension, tick, stack, swing);
            let resolved = match resolve_companion_mine(id, target, &ctx.read()) {
                Ok(resolved) => resolved,
                Err(RuleReject::Wire(RejectReason::HotbarFull)) => {
                    write_mining(ctx, record, prior);
                    return Err(REFUSAL);
                }
                Err(_) => {
                    clear_mining(ctx, actor, prior);
                    return Err(REFUSAL);
                }
            };
            match ctx.transaction().try_mine(resolved) {
                Ok(_) => {
                    record_completed_mine(ctx, actor, basis.dimension, target, tick)?;
                    clear_mining(ctx, actor, prior);
                    Ok(idle_report(1))
                }
                Err(_) => {
                    clear_mining(ctx, actor, prior);
                    Err(REFUSAL)
                }
            }
        }
    }
}

pub(super) fn companion_mining_target(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    id: CompanionId,
) -> Result<Option<BlockPos>, ServerError> {
    let view = ctx.read();
    let Some(record) = view
        .actor(actor)
        .filter(|record| record.lifecycle == ActorLifecycle::Active)
    else {
        return Ok(None);
    };
    let selected = crate::rules::companions::select(&view)
        .0
        .into_iter()
        .find(|(selected_id, _)| *selected_id == id)
        .map(|(_, action)| action);
    let previous = view.runtime(actor);
    let held = match previous.map(|runtime| &runtime.aux) {
        Some(crate::core::contracts::ActorAux::Companion { mining_target, .. }) => *mining_target,
        Some(_) => {
            return Err(ServerError::Internal {
                invariant: "companion mining runtime",
            });
        }
        None => None,
    };
    let target = match selected {
        Some(CompanionAction::MineHold { target }) => Some(target),
        Some(CompanionAction::MineRelease) => None,
        _ => return Ok(held),
    };
    if target == held {
        return Ok(target);
    }
    let mut runtime = previous
        .cloned()
        .unwrap_or_else(|| crate::core::contracts::ActorRuntime {
            key: actor,
            controls: None,
            locomotion: domain::LocomotionState::default(),
            has_view: false,
            reset: false,
            attack_cooldown: 0,
            hurt_cooldown: 0,
            burn_cooldown: 0,
            oxygen: record.survival.oxygen(),
            peak_y: record.motion.position().get()[1],
            exhaustion_milli: 0,
            saturation_milli: 0,
            since_damage_ticks: 0,
            drown_ticks: 0,
            starvation_ticks: 0,
            eating: None,
            bow: None,
            path: None,
            drag: None,
            aux: crate::core::contracts::ActorAux::Companion {
                generation: 0,
                attempt: 0,
                task: Default::default(),
                mining_target: None,
                completed_mine: None,
            },
        });
    if let crate::core::contracts::ActorAux::Companion { mining_target, .. } = &mut runtime.aux {
        *mining_target = target;
    }
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "companion mining runtime staging",
        })?;
    Ok(target)
}

fn record_completed_mine(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    dimension: Dimension,
    target: BlockPos,
    tick: u64,
) -> Result<(), ServerError> {
    let mut runtime = ctx
        .read()
        .runtime(actor)
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "companion completed mine runtime",
        })?;
    let crate::core::contracts::ActorAux::Companion { completed_mine, .. } = &mut runtime.aux
    else {
        return Err(ServerError::Internal {
            invariant: "companion completed mine runtime",
        });
    };
    *completed_mine = Some(crate::core::contracts::CompletedCompanionMine {
        dimension,
        target,
        tick,
    });
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "companion completed mine runtime staging",
        })
}
