use super::*;

/// Settles one admission or runs the lifecycle pass, exactly one of which
/// the call shape names. Admission (`RulePhase::PlayerCommand` with a
/// command) settles whole, partial and quick crafting-view moves and the output take inline,
/// mirroring the Go command rows that touch only player state, and defers
/// the bench opens into the lifecycle phase. The lifecycle pass
/// (`RulePhase::WorkbenchLifecycle` with no command) settles the deferred
/// bench opens against the authoritative ray and closes lapsed benches.
/// Every other shape refuses without effect.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::PlayerCommand => admit(ctx, &call),
        RulePhase::WorkbenchLifecycle => advance(ctx, &call),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}
/// One player-command settlement. The envelope's session is the sole
/// identity source; a refused settlement stages nothing, so the observable
/// state hash is untouched.
pub(super) fn admit(
    ctx: &mut TickContext<'_>,
    call: &RuleCall<'_>,
) -> Result<PhaseReport, ServerError> {
    if call.actor.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "command" });
    }
    let envelope = call
        .command
        .ok_or(ServerError::InvalidInput { field: "command" })?;
    let session = SessionKey::from_raw(envelope.session())
        .ok_or(ServerError::InvalidInput { field: "session" })?;
    if matches!(envelope.command(), Command::OpenContainer(_)) {
        // Direct phase harnesses retain their original deferred bench owner.
        ctx.defer(*envelope, RulePhase::WorkbenchLifecycle)?;
        return Ok(applied_report());
    }
    if !owns_command(envelope.command()) {
        return Err(ServerError::InvalidInput { field: "command" });
    }
    let before = *ctx
        .read()
        .inventory(ActorKey::Player(session))
        .ok_or(ServerError::InvalidInput { field: "session" })?;
    match settle_owned(ctx, envelope, session, before)? {
        CommandDisposition::Settled(report) => Ok(report),
        CommandDisposition::Refused(_) => Err(ServerError::InvalidInput { field: "crafting" }),
        CommandDisposition::Unowned => Err(ServerError::InvalidInput { field: "command" }),
    }
}
pub(super) fn owns_command(command: Command) -> bool {
    matches!(
        command,
        Command::MoveCrafting(_) | Command::TakeCraftingOutput
    ) || matches!(command, Command::MovePartial(partial) if partial.view() == StackView::Crafting)
        || matches!(command, Command::QuickMove(source) if source.view() == StackView::Crafting)
}
/// Live admission owns only ordinary crafting; raw harnesses retain their
/// actor-free wrapper, while missing live inventory remains an invariant.
pub(crate) fn admit_command(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    if !owns_command(envelope.command()) {
        return Ok(CommandDisposition::Unowned);
    }
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "crafting admission session",
    })?;
    let actor = ActorKey::Player(session);
    if !ctx
        .read()
        .actor(actor)
        .is_some_and(|record| record.lifecycle == ActorLifecycle::Active)
    {
        return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
    }
    let before = *ctx.read().inventory(actor).ok_or(ServerError::Internal {
        invariant: "crafting admission owner",
    })?;
    settle_owned(ctx, envelope, session, before)
}
/// Settlement on one private copy keeps dynamic slot refusal ahead of
/// stack and repack checks; successful staging marks both owner lanes.
pub(super) fn settle_owned(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
    session: SessionKey,
    before: InventoryRecord,
) -> CommandResult {
    let actor = ActorKey::Player(session);
    match envelope.command() {
        Command::MovePartial(movement) if movement.view() == StackView::Crafting => {
            let from = usize::from(movement.from());
            let to = usize::from(movement.to());
            let mut after = before;
            let extent = usize::from(grid_extent(after.crafting_size));
            if [from, to]
                .into_iter()
                .any(|slot| slot < CRAFTING_GRID_SLOTS && slot >= extent * extent)
            {
                return Ok(CommandDisposition::Refused(RejectReason::InvalidSlot));
            }
            if from >= CRAFTING_GRID_SLOTS && to >= CRAFTING_GRID_SLOTS {
                return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
            }
            // The client chooses half or single; the current authority stack
            // supplies the count, including odd halves rounded upward.
            let count = view_slot(&after, from).count;
            let amount = if movement.single() {
                1
            } else {
                count.div_ceil(2)
            };
            if !move_view_stack(&mut after, from, to, amount) {
                return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
            }
            stage_patch(ctx, actor, before, after)?;
            ctx.record_crafting_command_publication_dirty(session);
            Ok(CommandDisposition::Settled(applied_report()))
        }
        Command::QuickMove(source) if source.view() == StackView::Crafting => {
            let from = usize::from(source.slot());
            let mut after = before;
            let extent = usize::from(grid_extent(after.crafting_size));
            if from < CRAFTING_GRID_SLOTS && from >= extent * extent {
                return Ok(CommandDisposition::Refused(RejectReason::InvalidSlot));
            }
            if !quick_move_view(&mut after, from) {
                return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
            }
            stage_patch(ctx, actor, before, after)?;
            ctx.record_crafting_command_publication_dirty(session);
            Ok(CommandDisposition::Settled(applied_report()))
        }
        Command::MoveCrafting(movement) => {
            let from = usize::from(movement.from());
            let to = usize::from(movement.to());
            let mut after = before;
            // The size gate of `craftingMoveCommandReasons`: a grid-side end
            // beyond the effective cells refuses, so the personal grid
            // rejects its extended slots in both directions. The static view
            // bounds, the same-slot rule and the pack-internal rule are
            // already the domain value rules `CraftingMove` enforces.
            let edge = usize::from(grid_extent(after.crafting_size));
            for end in [from, to] {
                if end < CRAFTING_GRID_SLOTS && end >= edge * edge {
                    return Ok(CommandDisposition::Refused(RejectReason::InvalidSlot));
                }
            }
            // The whole-stack amount is the source's current count, the
            // `CommandMoveCraftingStack` row in
            // `packages/server/sim/entity/tick.go`.
            let amount = view_slot(&after, from).count;
            if !move_view_stack(&mut after, from, to, amount) {
                return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
            }
            stage_patch(ctx, actor, before, after)?;
            // An accepted move settles into the owner record and the private
            // grid, so it marks both owner-only publication lanes.
            ctx.record_crafting_command_publication_dirty(session);
            Ok(CommandDisposition::Settled(applied_report()))
        }
        Command::TakeCraftingOutput => {
            let mut after = before;
            let size = grid_extent(after.crafting_size);
            let Some((index, output)) = match_grid(size, &after.crafting) else {
                return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
            };
            let pattern = &RECIPES[index];
            // Matching and consuming differ in strictness, so a successful
            // match does not imply a successful consume; the refusal is
            // stable and leaves every cell unchanged.
            let Some(consumed) = consume_grid(size, &after.crafting, pattern) else {
                return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
            };
            // `tryAddPreservingCrafting`: the full output must enter the
            // pack and the pack after that must still absorb the consumed
            // grid. Either half failing refuses the whole take, which is the
            // full-result-slot refusal of a full pack.
            let (next_slots, leftover) = add_stack(&after.slots, output);
            if leftover.count != 0 {
                return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
            }
            if !can_repack(&next_slots, &consumed) {
                return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
            }
            after.slots = next_slots;
            after.crafting = consumed;
            stage_patch(ctx, actor, before, after)?;
            // An accepted take, like the move above, marks both owner-only
            // publication lanes.
            ctx.record_crafting_command_publication_dirty(session);
            Ok(CommandDisposition::Settled(applied_report()))
        }
        _ => Ok(CommandDisposition::Unowned),
    }
}
/// The lifecycle pass: the deferred bench opens settle in admission order
/// against the current state, then every bench-size session the actor
/// records name is checked and lapsed ones close.
pub(super) fn advance(
    ctx: &mut TickContext<'_>,
    call: &RuleCall<'_>,
) -> Result<PhaseReport, ServerError> {
    if call.actor.is_some() || call.command.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    let mut examined = 0;
    let mut applied = 0;
    let mut carried = 0;
    let mut rejected = 0;
    for envelope in ctx.deferred(RulePhase::WorkbenchLifecycle) {
        examined += 1;
        match envelope.command() {
            Command::OpenContainer(look) => match settle_bench_open(ctx, &envelope, look) {
                OpenOutcome::Applied => applied += 1,
                OpenOutcome::Carried => carried += 1,
                OpenOutcome::Refused => rejected += 1,
            },
            _ => rejected += 1,
        }
    }
    // Every bench-size session revalidates here, the full
    // `advanceWorkbenchLifecycle` row (`packages/server/sim/entity/crafting.go`),
    // in ascending actor key order like the Go session sort. Lapsed records
    // close exactly as before; Active actors run the staged anchor against
    // the chunk, block and reach gates. A bench with no staged anchor keeps
    // the lapsed-only behavior: there is nothing to invalidate. A close the
    // grid cannot repack stages nothing and stops the caller with a hard
    // invariant failure, preserving contents without settling later actors.
    let mut bench: Vec<ActorKey> = ctx
        .read()
        .actors()
        .iter()
        .filter(|record| {
            matches!(record.key, ActorKey::Player(_))
                && ctx
                    .read()
                    .inventory(record.key)
                    .is_some_and(|inventory| inventory.crafting_size == CraftingSize::Workbench)
        })
        .map(|record| record.key)
        .collect();
    bench.sort();
    for actor in bench {
        examined += 1;
        let basis = ctx.read().actor(actor).cloned();
        let Some(record) = basis.filter(|record| record.lifecycle == ActorLifecycle::Active) else {
            close_bench(ctx, actor)?;
            applied += 1;
            continue;
        };
        let anchored = match ctx.read().runtime(actor) {
            Some(runtime) => match &runtime.aux {
                ActorAux::Player { workbench, .. } => *workbench,
                _ => None,
            },
            None => None,
        };
        let Some(anchor) = anchored else {
            continue;
        };
        let Some(environment) = ctx.read().environment().cloned() else {
            // Without tunables the reach check cannot run, so the bench
            // fails closed exactly like a failed block lookup.
            close_bench(ctx, actor)?;
            applied += 1;
            continue;
        };
        let position = record.motion.position().get();
        let eye = [
            position[0],
            position[1] + environment.tunables.eye_height(),
            position[2],
        ];
        if anchor_valid(
            &ctx.read(),
            record.dimension,
            eye,
            environment.tunables.interaction_reach(),
            anchor,
        ) {
            continue;
        }
        close_bench(ctx, actor)?;
        applied += 1;
    }
    Ok(PhaseReport {
        examined,
        applied,
        carried,
        rejected,
    })
}
