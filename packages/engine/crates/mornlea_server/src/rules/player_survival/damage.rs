use super::*;

/// Shared damage entry mirror (`applyDamage` in
/// `packages/server/sim/entity/player.go`): non-positive damage is a no-op so
/// a safe landing never interrupts anything; real damage resets the
/// since-damage counter, clears eating and bow progress, clamps health at zero,
/// and reports the applied damage for the observation below. The sleep node
/// wakes sleepers by consuming the emitted observation.
pub(super) fn apply_damage(work: &mut SurvivalWork, amount: i32) -> u8 {
    if amount <= 0 {
        return 0;
    }
    work.since_damage_ticks = 0;
    work.eating = None;
    work.bow = None;
    if amount >= i32::from(work.health) {
        let dealt = work.health;
        work.health = 0;
        dealt
    } else {
        work.health -= amount as u8;
        amount as u8
    }
}
/// Damage observation: every real damage emits one victim-routed combat hit
/// naming the existing tick, the applied damage and the player kind. The
/// applied damage never exceeds the pre-damage health, so it always fits the
/// frozen 1..=20 damage range. Tick zero admits no combat-hit publication
/// under the frozen `CombatHit.Validate` rule, so the opening tick stays
/// pose-only while still staging the damage.
pub(super) fn emit_damage(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    dealt: u8,
) -> Result<(), ServerError> {
    if dealt == 0 {
        return Ok(());
    }
    let tick = ctx.read().tick();
    if tick == 0 {
        return Ok(());
    }
    let hit = CombatHit::try_new(tick, dealt, CombatTarget::Player).map_err(|_| {
        ServerError::Internal {
            invariant: "player survival damage",
        }
    })?;
    ctx.emit(domain::RoutedEvent::new(
        EventRecipient::Session(session.get()),
        Event::CombatHit(hit),
    ))
    .map_err(|_| ServerError::Internal {
        invariant: "player survival emission",
    })?;
    Ok(())
}
/// Action-receipt drain: settles this actor's noted mining/till/melee charges
/// through the shared loop and re-notes every other actor's receipts, so one
/// drain never starves a later per-actor pass in the same tick. Re-noting a
/// drained log only shrinks it below the budget it already fit, so the error
/// arm is unreachable but loud.
pub(super) fn take_own_charges(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
) -> Result<Vec<ActionKind>, ServerError> {
    let mut own = Vec::new();
    for (key, kind) in ctx.take_charges() {
        if key == actor {
            own.push(kind);
        } else if ctx.note_charge(key, kind).is_err() {
            return Err(ServerError::Internal {
                invariant: "player survival charges",
            });
        }
    }
    Ok(own)
}
/// Charge amount per receipt kind, from the fixed exhaustion table in
/// `packages/server/sim/entity/hunger.go` (deliberately not tunable: the
/// ratios are the gameplay).
/// The late source-player consumer reuses these exact provider charge units.
pub(crate) fn charge_milli(kind: ActionKind) -> u16 {
    match kind {
        ActionKind::Mining => MINING_EXHAUSTION_MILLI,
        ActionKind::Till => TILL_EXHAUSTION_MILLI,
        ActionKind::Melee => MELEE_EXHAUSTION_MILLI,
    }
}
/// Threshold settlement mirror (`applyExhaustion` in
/// `packages/server/sim/entity/hunger.go`): wide accumulation, then one
/// resource per crossed threshold — full saturation points first, then a
/// partial remainder cleared alone, then hunger. The loop (not a single step)
/// is load-bearing because one regen charge crosses twice.
pub(crate) fn exhausted_state(
    hunger: u8,
    saturation: u16,
    exhaustion: u16,
    milli: u16,
    threshold: u16,
) -> (u8, u16, u16) {
    let threshold = u32::from(threshold.max(1));
    let mut hunger = hunger;
    let mut saturation = saturation;
    let mut total = u32::from(exhaustion) + u32::from(milli);
    while total >= threshold {
        total -= threshold;
        if saturation >= SATURATION_MILLI_PER_POINT {
            saturation -= SATURATION_MILLI_PER_POINT;
        } else if saturation > 0 {
            saturation = 0;
        } else {
            hunger = hunger.saturating_sub(1);
        }
    }
    (hunger, saturation, total as u16)
}
pub(super) fn settle_exhaustion(work: &mut SurvivalWork, milli: u16, threshold: u16) {
    (work.hunger, work.saturation_milli, work.exhaustion_milli) = exhausted_state(
        work.hunger,
        work.saturation_milli,
        work.exhaustion_milli,
        milli,
        threshold,
    );
}
/// Writes the settled lanes back to the staged actor, body and runtime
/// records. Survival owns the health, hunger, saturation, exhaustion, oxygen
/// and eating lanes, plus bow interruption on damage; every other lane carries
/// forward untouched so the latest-wins overlay never clobbers a sibling
/// provider's record.
pub(super) fn write_back(
    ctx: &mut TickContext<'_>,
    record: &ActorRecord,
    runtime: &ActorRuntime,
    work: &SurvivalWork,
    controls: Option<PlayerControl>,
    peak_y: f32,
) -> Result<(), ServerError> {
    let ActorBody::Player(save) = &record.body else {
        return Err(ServerError::Internal {
            invariant: "player survival body",
        });
    };
    let survival = SurvivalState::try_new(SurvivalStateParts {
        health: work.health,
        hunger: work.hunger,
        oxygen: work.oxygen,
        saturation_zero: work.saturation_milli == 0,
        armor_points: record.survival.armor_points(),
    })
    .map_err(|_| ServerError::Internal {
        invariant: "player survival staging",
    })?;
    let mut body = save.clone();
    body.health = work.health;
    body.hunger = work.hunger;
    body.saturation_milli = work.saturation_milli;
    body.exhaustion_milli = work.exhaustion_milli;
    let settled = ActorRecord::try_new(
        record.key,
        record.lifecycle,
        record.dimension,
        record.motion,
        record.look,
        survival,
        ActorBody::Player(body),
    )
    .map_err(|_| ServerError::Internal {
        invariant: "player survival staging",
    })?;
    ctx.stage(RuleEffect::Actor(settled))
        .map_err(|_| ServerError::Internal {
            invariant: "player survival staging",
        })?;
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        oxygen: work.oxygen,
        peak_y,
        exhaustion_milli: u32::from(work.exhaustion_milli),
        saturation_milli: u32::from(work.saturation_milli),
        since_damage_ticks: work.since_damage_ticks,
        drown_ticks: work.drown_ticks,
        starvation_ticks: work.starvation_ticks,
        eating: work.eating,
        bow: work.bow,
        controls,
        ..runtime.clone()
    }))
    .map_err(|_| ServerError::Internal {
        invariant: "player survival staging",
    })?;
    Ok(())
}
