use super::*;

/// Settles one companion actor tick: the first valid selected `MineHold`
/// holds until a selected `MineRelease`, the authority ray must hit exactly the
/// proposed cell, and the companion target registry gates accumulation.
/// Saturation completes exactly once through the accepted companion resolver;
/// only a full inventory keeps the saturated record for retry.
pub(super) fn run_companion(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    id: CompanionId,
) -> Result<PhaseReport, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput { field: "mining" };
    let Some(target) = companion_mining_target(ctx, actor, id)? else {
        let prior = ctx.read().mining(actor).cloned();
        return stage_clear(ctx, actor, prior);
    };
    let view = ctx.read();
    let basis = match actor_basis(&view, actor) {
        Some(basis) => basis,
        None => {
            let prior = view.mining(actor).cloned();
            return stage_clear(ctx, actor, prior);
        }
    };
    let prior = view.mining(actor).cloned();
    let tick = view.tick();
    let center = [
        target.x() as f32 + 0.5,
        target.y() as f32 + 0.5,
        target.z() as f32 + 0.5,
    ];
    let outcome = walk_target(
        &view,
        basis.dimension,
        basis.eye,
        [
            center[0] - basis.eye[0],
            center[1] - basis.eye[1],
            center[2] - basis.eye[2],
        ],
        basis.reach,
    );
    let observed = match outcome {
        // A blocked, out-of-reach or superseded ray clears: only the exact
        // proposed cell may accumulate.
        TargetOutcome::Hit(observed) if observed.pos == target => observed,
        TargetOutcome::Hit(_) | TargetOutcome::Empty | TargetOutcome::Unready => {
            return stage_clear(ctx, actor, prior);
        }
    };
    // The companion target registry (`companionMineableBlock`): crops,
    // farmland, torches, wild grass, snow layers and fluids are explicitly
    // refused before any progress accumulates. The drop-table half of that
    // registry is subsumed here because every block with required ticks above
    // zero outside this list carries a registered drop.
    if is_crop(observed.block)
        || is_farmland(observed.block)
        || is_torch(observed.block)
        || is_wild_grass(observed.block)
        || is_snow_layer(observed.block)
        || is_fluid(observed.block)
    {
        return stage_clear(ctx, actor, prior);
    }
    let slot = basis.inventory.selected;
    let stack = basis.inventory.slots[usize::from(slot.get())];
    let (required, _harvestable) = mining_rule(observed.block, stack.item);
    if required == 0 {
        return stage_clear(ctx, actor, prior);
    }
    let (record, completable) = advance_progress(
        actor,
        basis.dimension,
        KeyTick {
            target: observed.pos,
            block: observed.block,
            slot,
            stack,
            required,
        },
        prior.clone(),
        tick,
    );
    if !completable {
        return stage_progress(ctx, record, prior);
    }
    let outcome = resolve_companion_mine(id, target, &ctx.read());
    let resolved = match outcome {
        Ok(resolved) => resolved,
        Err(RuleReject::Wire(RejectReason::HotbarFull)) => {
            // A full companion inventory keeps saturated progress for retry:
            // the block, the wear and the backpack are all untouched. The
            // output preflight lives in the resolver, so its refusal surfaces
            // here rather than at commit.
            stage_progress(ctx, record, prior)?;
            return Err(REFUSAL);
        }
        Err(_) => {
            stage_clear(ctx, actor, prior)?;
            return Err(REFUSAL);
        }
    };
    match ctx.transaction().try_mine(resolved) {
        Ok(_) => {
            stage_clear(ctx, actor, prior)?;
            Ok(PhaseReport {
                examined: 1,
                applied: 1,
                carried: 0,
                rejected: 0,
            })
        }
        Err(_) => {
            stage_clear(ctx, actor, prior)?;
            Err(REFUSAL)
        }
    }
}
/// Shares arrival-order selection with motion and placement while retaining
/// mining intent separately from the fallible progress/settlement lane.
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
            aux: crate::core::contracts::ActorAux::Companion {
                generation: 0,
                attempt: 0,
                task: Default::default(),
                mining_target: None,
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
