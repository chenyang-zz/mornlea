use super::*;

/// The outcome of one settled bench open.
pub(crate) enum OpenOutcome {
    /// The grid, anchor or lease staging changed the view.
    Applied,
    /// The grid already holds the bench size over the same anchor with no
    /// lease to end, so the re-open stages nothing.
    Carried,
    /// The ray hit nothing the bench arm owns.
    Refused,
}
/// The live command owner and raw lifecycle compatibility share this atomic arm.
/// Settles one bench open through the authoritative ray, the
/// `openContainer` workbench arm (`packages/server/sim/entity/container.go`):
/// the same eye position, reach and loaded-cell walk the container opens
/// use, but only a workbench hit settles. The hit stages one atomic
/// compound: the widened grid, the anchor naming the hit block on the
/// runtime lane, and the cleared container lease. A furnace, chest, other
/// block, miss or uncertifiable cell refuses without effect and stays the
/// container provider's or nobody's hit. Re-opening an already bench-sized
/// grid re-anchors to the new hit and clears the lease again without
/// touching the grid or size.
pub(crate) fn settle_bench_open(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
    look: LookAngles,
) -> OpenOutcome {
    match admit_bench_open(ctx, envelope, look) {
        Ok(CommandDisposition::Settled(report)) if report.applied != 0 => OpenOutcome::Applied,
        Ok(CommandDisposition::Settled(_)) => OpenOutcome::Carried,
        _ => OpenOutcome::Refused,
    }
}
/// Live semantic refusals retain their reason; raw lifecycle callers continue
/// to count refusal, while trusted owner and compound errors stop live intake.
pub(crate) fn admit_bench_open(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
    look: LookAngles,
) -> CommandResult {
    if !matches!(envelope.command(), Command::OpenContainer(_)) {
        return Ok(CommandDisposition::Unowned);
    }
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "bench admission session",
    })?;
    let actor = ActorKey::Player(session);
    let record = match ctx.read().actor(actor) {
        Some(record) if record.lifecycle == ActorLifecycle::Active => record.clone(),
        _ => return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady)),
    };
    if record.dimension != Dimension::OVERWORLD {
        return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
    }
    let before = *ctx.read().inventory(actor).ok_or(ServerError::Internal {
        invariant: "bench admission owner",
    })?;
    let hit = {
        let view = ctx.read();
        let environment = view.environment().ok_or(ServerError::Internal {
            invariant: "bench admission environment",
        })?;
        let position = record.motion.position().get();
        let eye = [
            position[0],
            position[1]
                + crate::core::actor_motion::actor_eye_height(
                    &view,
                    actor,
                    environment.tunables.eye_height(),
                ),
            position[2],
        ];
        let direction = look_direction(look.yaw(), look.pitch());
        match cast_ray(
            &view,
            record.dimension,
            eye,
            direction,
            environment.tunables.interaction_reach(),
        ) {
            Ok(Some(hit)) => hit,
            Ok(None) => return Ok(CommandDisposition::Refused(RejectReason::NoTarget)),
            Err(reason) => return Ok(CommandDisposition::Refused(reason)),
        }
    };
    if hit.observed.block != WORKBENCH_BLOCK {
        return Ok(CommandDisposition::Refused(RejectReason::NoTarget));
    }
    // Classify the target first; current held sneaking refuses without
    // ending a prior view or recording a successful grid-open intent.
    if ctx
        .read()
        .runtime(actor)
        .and_then(|runtime| runtime.controls)
        .is_some_and(|controls| controls.actions().sneaking)
    {
        return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
    }
    let mut after = before;
    after.crafting_size = CraftingSize::Workbench;
    let mut runtime = match anchor_base(&ctx.read(), actor) {
        Some(runtime) => runtime,
        None => {
            return Err(ServerError::Internal {
                invariant: "bench runtime owner",
            });
        }
    };
    match &mut runtime.aux {
        ActorAux::Player { workbench, .. } => *workbench = Some(hit.observed.pos),
        _ => {
            return Err(ServerError::Internal {
                invariant: "bench runtime owner",
            });
        }
    }
    let mut effects = Vec::with_capacity(3);
    if after != before {
        let patch =
            InventoryPatch::try_new(actor, before, after).map_err(|_| ServerError::Internal {
                invariant: "bench inventory patch",
            })?;
        effects.push(RuleEffect::Inventory(patch));
    }
    let drag_set = ctx
        .read()
        .runtime(actor)
        .is_some_and(|staged| staged.drag.is_some());
    let anchor_settled = match ctx.read().runtime(actor) {
        Some(staged) => match &staged.aux {
            ActorAux::Player { workbench, .. } => *workbench == Some(hit.observed.pos),
            _ => false,
        },
        None => false,
    };
    if !anchor_settled || drag_set {
        runtime.drag = None;
        effects.push(RuleEffect::Runtime(runtime));
    }
    if ctx.read().viewer(session).is_some() {
        effects.push(RuleEffect::Viewer {
            session,
            view: None,
        });
    }
    if effects.is_empty() {
        // A successful reopen restates the grid even when its anchor is unchanged.
        ctx.record_crafting_publication_dirty(session);
        return Ok(CommandDisposition::Settled(PhaseReport {
            examined: 1,
            applied: 0,
            carried: 1,
            rejected: 0,
        }));
    }
    stage_bench_effects(ctx, effects)?;
    ctx.record_crafting_publication_dirty(session);
    Ok(CommandDisposition::Settled(applied_report()))
}
pub(super) fn stage_bench_effects(
    ctx: &mut TickContext<'_>,
    effects: Vec<RuleEffect>,
) -> Result<(), ServerError> {
    ctx.stage(RuleEffect::Compound(effects))
        .map_err(|_| ServerError::Internal {
            invariant: "bench staging",
        })
}
/// Neutral runtime base for the anchor lane: the staged record wins, and a
/// missing record synthesizes neutral transients from the actor itself, the
/// same fallback the sleep entry and the survival merge use instead of
/// refusing a normal sequencing.
pub(crate) fn anchor_base(view: &AuthorityReadView<'_>, actor: ActorKey) -> Option<ActorRuntime> {
    if let Some(staged) = view.runtime(actor) {
        return Some(staged.clone());
    }
    let record = view.actor(actor)?;
    let ActorBody::Player(save) = &record.body else {
        return None;
    };
    Some(ActorRuntime {
        key: record.key,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        attack_cooldown: 0,
        hurt_cooldown: 0,
        burn_cooldown: 0,
        oxygen: record.survival.oxygen(),
        peak_y: record.motion.position().get()[1],
        exhaustion_milli: u32::from(save.exhaustion_milli),
        saturation_milli: u32::from(save.saturation_milli),
        since_damage_ticks: 0,
        drown_ticks: 0,
        starvation_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        drag: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
    })
}
/// Reports whether the staged anchor still holds, the `workbenchAnchorValid`
/// row (`packages/server/sim/entity/crafting.go`): the anchor chunk is
/// Ready, the anchor cell still holds a workbench, and the eyes stay within
/// `interaction_reach` of the block center. The lookup runs in the actor's
/// current dimension, so a dimension move closes unless the same coordinates
/// hold a workbench there too. A missing observation closes rather than
/// vetoing the check, matching the interaction missing-cell philosophy.
pub(super) fn anchor_valid(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    eye: [f32; 3],
    reach: f32,
    anchor: BlockPos,
) -> bool {
    let key = ChunkKey {
        dimension,
        pos: ChunkPos::new(anchor.x() >> 4, anchor.z() >> 4),
    };
    if !view.ready_chunk(key) {
        return false;
    }
    let Some(observed) = view.observation(dimension, anchor) else {
        return false;
    };
    if observed.block != WORKBENCH_BLOCK {
        return false;
    }
    let center = [
        anchor.x() as f32 + 0.5,
        anchor.y() as f32 + 0.5,
        anchor.z() as f32 + 0.5,
    ];
    let squared =
        (center[0] - eye[0]).powi(2) + (center[1] - eye[1]).powi(2) + (center[2] - eye[2]).powi(2);
    squared <= reach * reach
}
/// Closes one bench-size grid and returns whether closure completed.
/// Reclaims all crafting cells and cursor into the pack, and turns overflow
/// into cumulative world drops. When drop preparation is refused, returns
/// `Ok(false)` without debiting the grid or cursor so the lifecycle retries.
pub(super) fn close_bench(ctx: &mut TickContext<'_>, actor: ActorKey) -> Result<bool, ServerError> {
    let failure = ServerError::Internal {
        invariant: "automatic workbench repack",
    };
    let before = ctx.read().inventory(actor).copied().ok_or(failure)?;
    if before.crafting_size != CraftingSize::Workbench {
        return Err(failure);
    }
    let (after, drops) = crate::rules::menu::clear_inventory_on_close(before, true);
    let drop_batches = if let ActorKey::Player(session) = actor
        && !drops.is_empty()
    {
        match crate::rules::drops::prepare_player_drops_checked(
            ctx,
            session,
            ctx.read().tick(),
            &drops,
            false,
        ) {
            Ok(batches) => batches,
            Err(crate::rules::drops::PlayerDropFailure::Refused(_)) => return Ok(false),
            Err(crate::rules::drops::PlayerDropFailure::Trusted(_)) => return Err(failure),
        }
    } else {
        Vec::new()
    };
    let mut effects = Vec::with_capacity(2 + drop_batches.len());
    if after != before {
        let patch = InventoryPatch::try_new(actor, before, after).map_err(|_| failure)?;
        effects.push(RuleEffect::Inventory(patch));
    }
    for batch in drop_batches {
        effects.push(RuleEffect::Drops(batch));
    }
    if let ActorKey::Player(_) = actor
        && let Some(mut runtime) = ctx.read().runtime(actor).cloned()
        && runtime.drag.take().is_some()
    {
        effects.push(RuleEffect::Runtime(runtime));
    }
    if effects.len() == 1 {
        ctx.stage(effects.pop().expect("len checked"))
            .map_err(|_| failure)?;
    } else if !effects.is_empty() {
        ctx.stage(RuleEffect::Compound(effects))
            .map_err(|_| failure)?;
    }
    if let ActorKey::Player(session) = actor {
        ctx.record_crafting_command_publication_dirty(session);
        ctx.record_inventory_publication_dirty(session);
    }
    Ok(true)
}
#[cfg(test)]
use crate::contracts::InventoryRecord;

#[cfg(test)]
pub(crate) fn repack_all(before: InventoryRecord) -> Option<InventoryRecord> {
    let (after, drops) = crate::rules::menu::clear_inventory_with_crafting(before);
    drops.is_empty().then_some(after)
}
pub(super) struct RayHit {
    observed: BlockObservation,
}
pub(super) fn cast_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Result<Option<RayHit>, RejectReason> {
    match cast_target_ray(view, dimension, origin, direction, reach) {
        Ok(hit) => Ok(hit.map(|hit| RayHit {
            observed: hit.observed,
        })),
        Err(TargetRayError::InvalidRay | TargetRayError::VisitLimit) => {
            Err(RejectReason::InvalidRay)
        }
        Err(TargetRayError::Unobserved) => Err(RejectReason::ChunkNotReady),
    }
}
