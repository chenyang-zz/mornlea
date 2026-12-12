use super::*;

/// The support cell under the feet: floor of X/Z with the Y one ground probe
/// below, the same geometry the trample collectors use so grazing reads the
/// same standing block physics settles on (`passiveGrazeSupport`).
pub(super) fn graze_support(position: [f32; 3]) -> BlockPos {
    BlockPos::new(
        position[0].floor() as i32,
        (position[1] - GROUND_PROBE).floor() as i32,
        position[2].floor() as i32,
    )
}
/// One graze pass: trigger under the frozen 1-in-600 roll, then the in-event
/// path on the same tick; aborts clear the transient without writing, and the
/// twentieth tick settles the trigger cell through the system transaction
/// (`advancePassiveGrazeOne`, `tryStartPassiveGraze`, `settlePassiveGraze`).
pub(super) fn advance_graze(
    ctx: &mut TickContext<'_>,
    key: ActorKey,
    environment: &EnvironmentState,
    report: &mut PhaseReport,
) -> Result<(), ServerError> {
    let ActorKey::Passive(id) = key else {
        return Ok(());
    };
    let Some(record) = ctx.read().actor(key).cloned() else {
        return Ok(());
    };
    let Some(runtime) = ctx.read().runtime(key).cloned() else {
        return Ok(());
    };
    let ActorAux::Passive {
        home,
        flee_ticks,
        flee_from,
        graze_ticks,
        graze_at,
        fresh,
    } = runtime.aux
    else {
        return Err(ServerError::Internal {
            invariant: "passive lifecycle aux",
        });
    };
    let position = record.motion.position().get();
    let mut graze_ticks = graze_ticks;
    let mut graze_at = graze_at;
    if graze_ticks == 0 {
        // Cheap-first trigger gates: no flee, then the deterministic roll,
        // then standing grass on loaded ground.
        if flee_ticks > 0 {
            return Ok(());
        }
        if !graze_hit(environment.seed, ctx.read().tick(), id.get()) {
            return Ok(());
        }
        let support = graze_support(position);
        match ctx.read().observation(record.dimension, support) {
            Some(observed) if observed.block == GRASS => {}
            _ => return Ok(()),
        }
        graze_at = Some(support);
        graze_ticks = GRAZE_DURATION_TICKS;
    }
    // In-event path, entered on the trigger tick too. Abort checks run before
    // the countdown: a fleeing cow, a moved support, or a trigger cell that is
    // no longer standing grass on ready ground ends the event with no write.
    let aborted = match graze_at {
        // A live event always names its trigger cell; the checks mirror
        // `advancePassiveGrazeOne`: flee, support change, cell no longer
        // standing grass on ready ground.
        Some(cell) => {
            flee_ticks > 0
                || graze_support(position) != cell
                || !ctx
                    .read()
                    .observation(record.dimension, cell)
                    .is_some_and(|observed| observed.block == GRASS)
        }
        None => true,
    };
    if aborted {
        if graze_at.is_some() {
            stage_runtime(
                ctx,
                key,
                ActorAux::Passive {
                    home,
                    flee_ticks,
                    flee_from,
                    graze_ticks: 0,
                    graze_at: None,
                    fresh,
                },
            )?;
            report.applied += 1;
        }
        return Ok(());
    }
    graze_ticks -= 1;
    if graze_ticks == 0 {
        // Settlement: the cell is re-verified as standing grass and the write
        // commits through the accepted system transaction; a refused
        // transaction discards the settlement without writing, the idempotent
        // drop guard of `settlePassiveGraze`.
        let settled = match graze_at {
            Some(cell) => match ctx.read().observation(record.dimension, cell) {
                Some(observed) if observed.block == GRASS => BlockWrite::try_new(observed, DIRT)
                    .is_ok_and(|write| {
                        ctx.transaction()
                            .try_system(SystemRule::PassiveGraze(id), vec![write])
                            .is_ok()
                    }),
                _ => false,
            },
            None => false,
        };
        if settled {
            report.applied += 1;
        }
        graze_at = None;
    }
    stage_runtime(
        ctx,
        key,
        ActorAux::Passive {
            home,
            flee_ticks,
            flee_from,
            graze_ticks,
            graze_at,
            fresh,
        },
    )?;
    report.applied += 1;
    Ok(())
}
/// `Sampler.PassiveGrazeHit`: a pure integer hash over (world seed, tick, id)
/// against the 1-in-600 denominator; stateless, so an aborted event can
/// re-open on the next hit with no appetite state.
pub(super) fn graze_hit(seed: i64, tick: u64, id: u64) -> bool {
    let hash = splitmix64(splitmix64((seed as u64) ^ GRAZE_SALT) ^ tick);
    splitmix64(hash ^ id).is_multiple_of(GRAZE_PERIOD)
}
