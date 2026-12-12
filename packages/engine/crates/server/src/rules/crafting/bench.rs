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
            position[1] + environment.tunables.eye_height(),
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
    let anchor_settled = match ctx.read().runtime(actor) {
        Some(staged) => match &staged.aux {
            ActorAux::Player { workbench, .. } => *workbench == Some(hit.observed.pos),
            _ => false,
        },
        None => false,
    };
    if !anchor_settled {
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
pub(super) fn anchor_base(view: &AuthorityReadView<'_>, actor: ActorKey) -> Option<ActorRuntime> {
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
/// Closes one bench-size grid: the extended cells `4..8` reclaim into the
/// pack through the pickup order and the grid returns to the personal size,
/// the exact `closeWorkbench` row over `repackCraftingSlots`
/// (`packages/server/sim/entity/crafting.go`). A cell that cannot fully
/// credit preserves the whole view and propagates a hard invariant failure.
/// The failed-tick owner fences publication and capture instead of allowing
/// the automatic lifecycle to continue with a stranded grid.
pub(super) fn close_bench(ctx: &mut TickContext<'_>, actor: ActorKey) -> Result<(), ServerError> {
    let failure = ServerError::Internal {
        invariant: "automatic workbench repack",
    };
    let before = ctx.read().inventory(actor).copied().ok_or(failure)?;
    if before.crafting_size != CraftingSize::Workbench {
        return Err(failure);
    }
    let after = closed_inventory(before).ok_or(failure)?;
    stage_patch(ctx, actor, before, after).map_err(|_| failure)?;
    // Source close marks both owner records even when the pack is unchanged.
    if let ActorKey::Player(session) = actor {
        ctx.record_crafting_command_publication_dirty(session);
    }
    Ok(())
}
/// Previews only the extended bench cells before returning to a personal grid.
/// A failed credit leaves the caller's record unchanged.
pub(crate) fn closed_inventory(before: InventoryRecord) -> Option<InventoryRecord> {
    if before.crafting_size != CraftingSize::Workbench {
        return Some(before);
    }
    let mut slots = before.slots;
    for cell in PERSONAL_GRID_EXTENT..CRAFTING_GRID_SLOTS {
        let held = before.crafting[cell];
        if held.item == ITEM_NONE {
            continue;
        }
        let (next, leftover) = add_stack(&slots, held);
        if leftover.count != 0 {
            return None;
        }
        slots = next;
    }
    let mut after = before;
    after.slots = slots;
    for cell in PERSONAL_GRID_EXTENT..CRAFTING_GRID_SLOTS {
        after.crafting[cell] = ItemStack::default();
    }
    after.crafting_size = CraftingSize::Personal;
    Some(after)
}
/// Recovers all nine grid cells into the pack and returns the grid to the
/// personal size (`repackCraftingAll` in
/// `packages/server/sim/entity/crafting.go`). The rehearsal runs first
/// through the shared repack invariant, then the credit loop replays the
/// same cell order through the pickup order; any leftover refuses the whole
/// recovery with no partial credit, so the caller keeps every cell. The
/// death settlement consumes this helper before its per-slot drop walk. Not
/// yet staged by any provider; the allow marks the landing until the death
/// node stages its first compound.
#[allow(dead_code)]
pub(crate) fn repack_all(before: InventoryRecord) -> Option<InventoryRecord> {
    if !can_repack(&before.slots, &before.crafting) {
        return None;
    }
    let mut slots = before.slots;
    for cell in 0..CRAFTING_GRID_SLOTS {
        let held = before.crafting[cell];
        if held.item == ITEM_NONE {
            continue;
        }
        let (next, leftover) = add_stack(&slots, held);
        if leftover.count != 0 {
            return None;
        }
        slots = next;
    }
    let mut after = before;
    after.slots = slots;
    after.crafting = [ItemStack::default(); CRAFTING_GRID_SLOTS];
    after.crafting_size = CraftingSize::Personal;
    Some(after)
}
pub(super) struct RayHit {
    observed: BlockObservation,
}
/// Walks the authoritative ray through the certified observations up to the
/// reach and reports the first target cell; an unobserved cell refuses the
/// whole walk. Cells the shared `target_block` classifier passes over continue
/// the walk. The shared open-surface row the container provider mirrors from
/// the Go loaded-chunk walk.
pub(super) fn cast_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Result<Option<RayHit>, RejectReason> {
    let normalized = normalized_direction(direction).ok_or(RejectReason::InvalidRay)?;
    let mut cursor = RayCursor::try_new(Ray {
        origin,
        direction: normalized,
        maximum: reach,
    })
    .map_err(|_| RejectReason::InvalidRay)?;
    loop {
        let batch = NativeRaycast
            .next_batch(&mut cursor)
            .map_err(|_| RejectReason::InvalidRay)?;
        for record in batch.records() {
            let cell = domain::BlockPos::new(record.cell[0], record.cell[1], record.cell[2]);
            match view.observation(dimension, cell) {
                None => return Err(RejectReason::ChunkNotReady),
                Some(observed) if !target_block(view, dimension, cell, observed.block) => {}
                Some(observed) => return Ok(Some(RayHit { observed })),
            }
        }
        if batch.is_done() {
            return Ok(None);
        }
    }
}
