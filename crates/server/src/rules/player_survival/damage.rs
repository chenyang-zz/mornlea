use super::*;

pub(super) fn apply_damage(work: &mut SurvivalWork, amount: f32) -> f32 {
    if !amount.is_finite() || amount <= 0.0 || work.health <= 0.0 {
        return 0.0;
    }
    if work
        .eating
        .is_none_or(|progress| progress.item != domain::items::ITEM_SHIELD)
    {
        work.eating = None;
    }
    work.bow = None;
    let dealt = amount.min(work.health);
    work.health = (work.health - dealt).max(0.0);
    dealt
}

pub(super) fn emit_damage(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    dealt: f32,
) -> Result<(), ServerError> {
    if dealt <= 0.0 {
        return Ok(());
    }
    ctx.note_player_damaged(session);
    let tick = ctx.read().tick();
    if tick == 0 {
        return Ok(());
    }
    let wire_dealt = dealt.ceil().clamp(1.0, MAX_HEALTH) as u8;
    let hit = CombatHit::try_new(tick, wire_dealt, CombatTarget::Player).map_err(|_| {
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

pub(crate) fn charge_amount(kind: ActionKind) -> f32 {
    match kind {
        ActionKind::Mining => MINING_EXHAUSTION,
        ActionKind::Till => TILL_EXHAUSTION,
        ActionKind::Melee => MELEE_EXHAUSTION,
    }
}

pub(super) fn write_back(
    ctx: &mut TickContext<'_>,
    record: &ActorRecord,
    runtime: &ActorRuntime,
    work: &SurvivalWork,
    controls: Option<PlayerControl>,
    fall_distance: f32,
) -> Result<(), ServerError> {
    let ActorBody::Player(save) = &record.body else {
        return Err(ServerError::Internal {
            invariant: "player survival body",
        });
    };
    let survival = SurvivalState::try_new(SurvivalStateParts {
        health: health_to_wire(work.health),
        hunger: work.food.food,
        oxygen: work.air_supply.clamp(0, MAX_AIR_SUPPLY) as u16,
        saturation_zero: work.food.saturation == 0.0,
        armor_points: record.survival.armor_points(),
        attack_ticker: record.survival.attack_ticker(),
        freeze_ticks: record.survival.freeze_ticks(),
    })
    .map_err(|_| ServerError::Internal {
        invariant: "player survival staging",
    })?;
    let mut body = save.clone();
    body.health = work.health;
    body.hunger = work.food.food;
    body.saturation = work.food.saturation;
    body.exhaustion = work.food.exhaustion;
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
    let mut combat = runtime.combat;
    combat.last_hurt = work.last_hurt;
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        combat,
        hurt_cooldown: work.hurt_cooldown,
        air_supply: work.air_supply,
        fall_distance,
        exhaustion: work.food.exhaustion,
        saturation: work.food.saturation,
        food_timer: work.food.timer,
        peaceful_tick: work.peaceful_tick,
        freeze_ticks: work.freeze_ticks,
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
