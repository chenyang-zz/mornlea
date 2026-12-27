use super::*;

pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::PlayerCommand => admit(ctx, &call),
        RulePhase::WorkbenchLifecycle => advance(ctx, &call),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}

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
    SessionKey::from_raw(envelope.session())
        .ok_or(ServerError::InvalidInput { field: "session" })?;
    if matches!(envelope.command(), Command::OpenContainer(_)) {
        ctx.defer(*envelope, RulePhase::WorkbenchLifecycle)?;
        return Ok(applied_report());
    }
    Err(ServerError::InvalidInput { field: "command" })
}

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
        let view = ctx.read();
        let Some(record) = view.actor(actor) else {
            rejected += 1;
            continue;
        };
        if record.lifecycle != ActorLifecycle::Active || record.dimension != Dimension::OVERWORLD {
            match close_bench(ctx, actor)? {
                CloseOutcome::Closed => applied += 1,
                CloseOutcome::Deferred => carried += 1,
            }
            continue;
        }
        let anchor = view.runtime(actor).and_then(|runtime| match &runtime.aux {
            ActorAux::Player { workbench, .. } => *workbench,
            _ => None,
        });
        let Some(anchor) = anchor else {
            continue;
        };
        let Some(environment) = view.environment() else {
            return Err(ServerError::Internal {
                invariant: "workbench lifecycle environment",
            });
        };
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
        if !anchor_valid(
            &view,
            record.dimension,
            eye,
            environment.tunables.interaction_reach(),
            anchor,
        ) {
            match close_bench(ctx, actor)? {
                CloseOutcome::Closed => applied += 1,
                CloseOutcome::Deferred => carried += 1,
            }
        }
    }
    Ok(PhaseReport {
        examined,
        applied,
        carried,
        rejected,
    })
}
