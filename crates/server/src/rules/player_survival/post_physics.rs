use super::*;

const CACTUS_DAMAGE: f32 = 1.0;
const FIRE_DAMAGE: f32 = 1.0;
const SOUL_FIRE_DAMAGE: f32 = 2.0;
const LAVA_DAMAGE: f32 = 4.0;

fn floor_coord(value: f64) -> Option<i32> {
    let floored = value.floor();
    if !floored.is_finite() || !(COORD_MIN..=COORD_MAX).contains(&floored) {
        return None;
    }
    Some(floored as i32)
}

fn touching_cactus(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
    height: f32,
) -> bool {
    const HALF_WIDTH: f64 = 0.3;
    const EXPAND: f64 = 0.002;
    let (Some(x0), Some(x1), Some(y0), Some(y1), Some(z0), Some(z1)) = (
        floor_coord(f64::from(position[0]) - HALF_WIDTH - EXPAND),
        floor_coord(f64::from(position[0]) + HALF_WIDTH + EXPAND),
        floor_coord(f64::from(position[1]) - EXPAND),
        floor_coord(f64::from(position[1]) + f64::from(height) + EXPAND),
        floor_coord(f64::from(position[2]) - HALF_WIDTH - EXPAND),
        floor_coord(f64::from(position[2]) + HALF_WIDTH + EXPAND),
    ) else {
        return false;
    };
    for y in y0.max(domain::MIN_Y)..=y1.min(domain::MAX_Y - 1) {
        for z in z0..=z1 {
            for x in x0..=x1 {
                if view
                    .block(dimension, BlockPos::new(x, y, z))
                    .is_some_and(domain::mining::is_cactus)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn inside_hazard_damage(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
    height: f32,
    sneaking: bool,
) -> Option<f32> {
    const HALF_WIDTH: f64 = 0.3;
    const SHRINK: f64 = 0.001;
    let (Some(x0), Some(x1), Some(y0), Some(y1), Some(z0), Some(z1)) = (
        floor_coord(f64::from(position[0]) - HALF_WIDTH + SHRINK),
        floor_coord(f64::from(position[0]) + HALF_WIDTH - SHRINK),
        floor_coord(f64::from(position[1]) + SHRINK),
        floor_coord(f64::from(position[1]) + f64::from(height) - SHRINK),
        floor_coord(f64::from(position[2]) - HALF_WIDTH + SHRINK),
        floor_coord(f64::from(position[2]) + HALF_WIDTH - SHRINK),
    ) else {
        return None;
    };
    let mut damage = 0.0_f32;
    for y in y0.max(domain::MIN_Y)..=y1.min(domain::MAX_Y - 1) {
        for z in z0..=z1 {
            for x in x0..=x1 {
                let Some(block) = view.block(dimension, BlockPos::new(x, y, z)) else {
                    continue;
                };
                if world::is_lava(block) {
                    return Some(LAVA_DAMAGE);
                }
                match domain::blocks::block_id(block) {
                    Some(domain::blocks::BlockId::Fire) => damage = damage.max(FIRE_DAMAGE),
                    Some(domain::blocks::BlockId::SoulFire) => {
                        damage = damage.max(SOUL_FIRE_DAMAGE);
                    }
                    _ => {}
                }
                if !sneaking
                    && let Some(st) = domain::blocks::state_of(block)
                    && st.lit() == Some(true)
                {
                    match st.block() {
                        domain::blocks::BlockId::Campfire => damage = damage.max(FIRE_DAMAGE),
                        domain::blocks::BlockId::SoulCampfire => {
                            damage = damage.max(SOUL_FIRE_DAMAGE);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    (damage > 0.0).then_some(damage)
}

fn on_climbable(view: &AuthorityReadView<'_>, dimension: Dimension, position: [f32; 3]) -> bool {
    let (Some(x), Some(y), Some(z)) = (
        floor_coord(f64::from(position[0])),
        floor_coord(f64::from(position[1])),
        floor_coord(f64::from(position[2])),
    ) else {
        return false;
    };
    let Some(block) = view.block(dimension, BlockPos::new(x, y, z)) else {
        return false;
    };
    let below = y
        .checked_sub(1)
        .and_then(|by| view.block(dimension, BlockPos::new(x, by, z)))
        .unwrap_or(domain::blocks::AIR);
    world::is_climbable_at(block, below)
}

pub(super) fn post_physics(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    record: &ActorRecord,
    runtime: &ActorRuntime,
    standing_eye_height: f32,
) -> Result<PhaseReport, ServerError> {
    let position = record.motion.position().get();
    if !runtime.fall_distance.is_finite() {
        return Err(ServerError::Internal {
            invariant: "player survival fall distance",
        });
    }
    let pose = runtime.locomotion.pose;
    let height = pose.height();
    let eye_height = pose.eye_height(standing_eye_height);
    let body_in_fluid = crate::core::actor_motion::submersion_state(
        &ctx.read(),
        record.dimension,
        position,
        height,
        eye_height,
    )?
    .in_water;
    let pre_step = ctx
        .read()
        .pre_step_motion(record.key)
        .map(|pre| {
            let pre_position = pre.position().get();
            crate::core::actor_motion::submersion_state(
                &ctx.read(),
                record.dimension,
                pre_position,
                height,
                eye_height,
            )
            .map(|imm| (pre, pre_position, imm.in_water, imm.eye_in_water))
        })
        .transpose()?;
    let mut work = load_work(record, runtime);
    let held = held_control(ctx, session, runtime.controls);
    for kind in take_own_charges(ctx, record.key)? {
        work.food.add_exhaustion(charge_amount(kind));
    }
    let (dy, in_water) = if let Some((pre, pre_position, pre_water, pre_eye_water)) = pre_step {
        let jumped_dry = held.is_some_and(|control| control.movement().jump)
            && pre.on_ground()
            && !pre_water
            && !record.motion.on_ground();
        work.food
            .add_exhaustion(movement_exhaustion(MovementExhaustionInput {
                pre_pos: pre_position,
                post_pos: position,
                swimming: runtime.locomotion.swimming,
                eye_in_water: pre_eye_water,
                in_water: pre_water,
                on_ground: pre.on_ground(),
                sprinting: runtime.locomotion.sprinting,
                jumped_dry,
            }));
        (position[1] - pre_position[1], pre_water || body_in_fluid)
    } else {
        (0.0, body_in_fluid)
    };
    let climbable = pre_step
        .is_some_and(|(_, pre_pos, _, _)| on_climbable(&ctx.read(), record.dimension, pre_pos))
        || on_climbable(&ctx.read(), record.dimension, position);
    let (next_fall, landed_distance) = advance_fall_distance(
        runtime.fall_distance,
        dy,
        record.motion.on_ground(),
        in_water || climbable,
    );
    if let Some(distance) = landed_distance {
        ctx.note_landing(record.key, distance);
        let dealt = apply_damage(&mut work, calculate_fall_damage(distance));
        emit_damage(ctx, session, dealt)?;
    }
    if work.health > 0.0 {
        let sneaking = held.is_some_and(|control| control.actions().sneaking);
        let hazard = {
            let view = ctx.read();
            inside_hazard_damage(&view, record.dimension, position, height, sneaking).or_else(
                || {
                    touching_cactus(&view, record.dimension, position, height)
                        .then_some(CACTUS_DAMAGE)
                },
            )
        };
        if let Some(amount) = hazard
            && let Some(gate) =
                crate::rules::combat::evaluate_hurt(amount, work.hurt_cooldown, work.last_hurt)
        {
            let dealt = apply_damage(&mut work, gate.damage);
            if dealt > 0.0 {
                work.hurt_cooldown = gate.next_cooldown;
                work.last_hurt = gate.next_last_hurt;
                emit_damage(ctx, session, dealt)?;
            }
        }
    }
    write_back(ctx, record, runtime, &work, held, next_fall)?;
    if work.health <= 0.0 {
        return Ok(PhaseReport {
            examined: 1,
            applied: 1,
            carried: 0,
            rejected: 0,
        });
    }
    if let Some(world) = ctx.read().world() {
        emit_pose(ctx, session, world)?;
    }
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}

pub(super) fn held_control(
    ctx: &TickContext<'_>,
    session: SessionKey,
    staged: Option<PlayerControl>,
) -> Option<PlayerControl> {
    match ctx.latest_deferred(RulePhase::PlayerMotion, session) {
        Some(envelope) => match envelope.command() {
            Command::PlayerInput(control) if valid_control(control) => {
                if ctx.owns_command_prefix() {
                    staged
                } else {
                    Some(control)
                }
            }
            _ => None,
        },
        None => staged,
    }
}

pub(super) fn latest_sequence(ctx: &TickContext<'_>, session: SessionKey) -> u64 {
    ctx.latest_deferred_sequence(RulePhase::PlayerMotion, session)
}

pub(super) fn emit_pose(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    world: domain::WorldState,
) -> Result<(), ServerError> {
    let tick = ctx.read().tick();
    let sequence = latest_sequence(ctx, session);
    let record =
        ctx.read()
            .actor(ActorKey::Player(session))
            .cloned()
            .ok_or(ServerError::Internal {
                invariant: "player survival pose",
            })?;
    let locomotion = ctx
        .read()
        .runtime(record.key)
        .map(|runtime| runtime.locomotion)
        .unwrap_or_default();
    let pose = PlayerState::new(PlayerStateParts {
        server_tick: tick,
        last_input_sequence: sequence,
        dimension: record.dimension,
        motion: record.motion,
        look: record.look,
        locomotion,
        ready: true,
        reset: ctx
            .read()
            .runtime(record.key)
            .map(|runtime| runtime.reset)
            .unwrap_or(false),
        mining: MiningState::Idle,
        survival: record.survival,
        world,
    });
    ctx.emit(domain::RoutedEvent::new(
        EventRecipient::Session(session.get()),
        Event::PlayerState(pose),
    ))
    .map_err(|_| ServerError::Internal {
        invariant: "player survival emission",
    })?;
    Ok(())
}

pub(super) fn valid_control(control: PlayerControl) -> bool {
    let movement = control.movement();
    (-1..=1).contains(&movement.move_x)
        && (-1..=1).contains(&movement.move_z)
        && control.look().yaw().is_finite()
        && control.look().pitch().is_finite()
        && control.look().pitch() >= -MAX_PITCH
        && control.look().pitch() <= MAX_PITCH
}
