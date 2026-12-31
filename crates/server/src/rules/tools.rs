use domain::items::{
    ITEM_BONE_MEAL, ITEM_EMPTY_BUCKET, ITEM_MILK_BUCKET, broken_item_form, is_intact_hoe,
};
use domain::{
    BlockPos, Command, CommandEnvelope, Event, EventRecipient, LookAngles, PlacementSuccess,
    RejectReason, RoutedEvent,
};
use storage::ItemStack;

use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::core::contracts::{
    ActorKey, ActorLifecycle, BlockTxn, BlockWrite, InventoryPatch, InventoryRecord,
    MutationProducer, PhaseReport, ResolvedPlacement, RuleCall, RulePhase, ServerError, SessionKey,
    WorkKind,
};
use crate::core::interaction::{RayFace, RayFluidMode};
use crate::core::state::{ActionKind, AuthorityReadView, ObservationTrace, TickContext};
use std::cell::RefCell;

mod bucket;
mod ray;
use self::bucket::{collect_water, place_water};
use self::ray::cast_ray;

const AIR: u16 = domain::blocks::AIR;
const DIRT: u16 = domain::blocks::DIRT;
const GRASS: u16 = domain::blocks::GRASS;
const FARMLAND_DRY: u16 = domain::blocks::FARMLAND_DRY;
const WHEAT_FIRST: u16 = domain::blocks::WHEAT_FIRST;
const WHEAT_LAST: u16 = domain::blocks::WHEAT_MATURE;
const POTATO_FIRST: u16 = domain::blocks::POTATO_FIRST;
const POTATO_LAST: u16 = domain::blocks::POTATO_MATURE;
const CARROT_FIRST: u16 = domain::blocks::CARROT_FIRST;
const CARROT_LAST: u16 = domain::blocks::CARROT_MATURE;
const WORLD_MIN_Y: i32 = domain::MIN_Y;
const WORLD_MAX_Y: i32 = domain::MAX_Y;
const BONEMEAL_CROP_SALT: u64 = 0x424f_4e45_4d45_414c;
const BONEMEAL_SAPLING_SALT: u64 = 0x5341_504c_424f_4e45;

const REFUSAL: ServerError = ServerError::InvalidInput {
    field: "interaction",
};

#[derive(Debug)]
enum ToolFailure {
    Refused(RejectReason),
    Trusted(ServerError),
}

impl ToolFailure {
    fn into_server_error(self) -> ServerError {
        match self {
            Self::Refused(_) => REFUSAL,
            Self::Trusted(error) => error,
        }
    }
}

fn trusted(invariant: &'static str) -> ToolFailure {
    ToolFailure::Trusted(ServerError::Internal { invariant })
}

struct ToolPrepared {
    txn: BlockTxn,
    used_stack: ItemStack,
    till: bool,
    bucket: bool,
}

fn tool_look(command: Command) -> Option<(LookAngles, RayFluidMode)> {
    match command {
        Command::TillSoil(look) | Command::BoneMeal(look) | Command::PlaceWater(look) => {
            Some((look, RayFluidMode::None))
        }
        Command::CollectWater(look) => Some((look, RayFluidMode::SourceOnly)),
        _ => None,
    }
}

fn crop_mature_id(block: u16) -> Option<u16> {
    if (WHEAT_FIRST..WHEAT_LAST).contains(&block) {
        Some(WHEAT_LAST)
    } else if (POTATO_FIRST..POTATO_LAST).contains(&block) {
        Some(POTATO_LAST)
    } else if (CARROT_FIRST..CARROT_LAST).contains(&block) {
        Some(CARROT_LAST)
    } else {
        None
    }
}

fn adjacent(pos: BlockPos, face: RayFace) -> Result<BlockPos, ToolFailure> {
    let (dx, dy, dz) = match face {
        RayFace::NegX => (-1, 0, 0),
        RayFace::PosX => (1, 0, 0),
        RayFace::NegY => (0, -1, 0),
        RayFace::PosY => (0, 1, 0),
        RayFace::NegZ => (0, 0, -1),
        RayFace::PosZ => (0, 0, 1),
    };
    let invalid = || ToolFailure::Refused(RejectReason::InvalidBlock);
    let x = pos.x().checked_add(dx).ok_or_else(invalid)?;
    let y = pos.y().checked_add(dy).ok_or_else(invalid)?;
    let z = pos.z().checked_add(dz).ok_or_else(invalid)?;
    if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y) {
        return Err(invalid());
    }
    Ok(BlockPos::new(x, y, z))
}

fn selected(
    view: &AuthorityReadView<'_>,
    actor: ActorKey,
) -> Result<(InventoryRecord, usize, ItemStack), ToolFailure> {
    let inventory = view
        .inventory(actor)
        .ok_or_else(|| trusted("tool inventory"))?
        .clone();
    let index = usize::from(inventory.selected.get());
    let stack = inventory.slots[index].clone();
    Ok((inventory, index, stack))
}

fn try_milk_cow(
    view: &AuthorityReadView<'_>,
    actor: ActorKey,
    look: LookAngles,
) -> Result<bool, ToolFailure> {
    let record = view
        .actor(actor)
        .filter(|record| record.lifecycle == ActorLifecycle::Active)
        .ok_or(ToolFailure::Refused(RejectReason::PlayerNotReady))?;
    let dimension = record.dimension;
    let tunables = view
        .environment()
        .ok_or_else(|| trusted("tool environment"))?
        .tunables;
    let pos = record.motion.position().get();
    let origin = [
        pos[0],
        pos[1] + crate::core::actor_motion::actor_eye_height(view, actor, tunables.eye_height()),
        pos[2],
    ];
    let dir = crate::core::interaction::look_direction(look.yaw(), look.pitch());
    let reach = tunables.interaction_reach();
    let cow = crate::rules::mobs::COW_PROFILE;
    let mut best_dist: Option<f32> = None;
    for candidate in view.actors() {
        if candidate.lifecycle != ActorLifecycle::Active
            || candidate.dimension != dimension
            || candidate.survival.health() == 0
        {
            continue;
        }
        let crate::core::contracts::ActorBody::Passive(body) = &candidate.body else {
            continue;
        };
        if crate::rules::mobs::PassiveKind::from_wire(body.kind)
            != Some(crate::rules::mobs::PassiveKind::Cow)
        {
            continue;
        }
        if let Some(dist) = domain::combat::ray_hits_aabb_within(
            origin,
            dir,
            candidate.motion.position().get(),
            cow.width * 0.5,
            cow.height,
            reach,
        ) && best_dist.is_none_or(|prev| dist < prev)
        {
            best_dist = Some(dist);
        }
    }
    let Some(cow_dist) = best_dist else {
        return Ok(false);
    };
    let Some(block_dist) = ray::cast_block_distance(view, dimension, origin, dir, reach)? else {
        return Ok(true);
    };
    Ok(block_dist >= f64::from(cow_dist))
}

fn prepare_tool(
    ctx: &TickContext<'_>,
    actor: ActorKey,
    command: Command,
) -> Result<ToolPrepared, ToolFailure> {
    let (look, fluid_mode) = tool_look(command).ok_or_else(|| trusted("tool command owner"))?;
    let trace = RefCell::new(ObservationTrace::default());
    let base = ctx.read();
    let view = base.with_observation_trace(&trace);
    let result = (|| {
        let (inventory, index, stack) = selected(&view, actor)?;
        if crate::rules::cooldowns::is_storage_stack_on_cooldown(&view, actor, &stack) {
            return Err(ToolFailure::Refused(RejectReason::InvalidInput));
        }
        let used_stack = stack.clone();
        if matches!(command, Command::CollectWater(_))
            && stack.item == ITEM_EMPTY_BUCKET
            && stack.count == 1
            && try_milk_cow(&view, actor, look)?
        {
            let mut after = inventory.clone();
            after.slots[index] =
                ItemStack::with_components(ITEM_MILK_BUCKET, 1, 0, stack.components);
            let patch = InventoryPatch::try_new(actor, inventory, after)
                .map_err(|_| trusted("tool preparation"))?;
            let read_basis = view
                .mutation_basis(actor, &trace.borrow())
                .map_err(|_| trusted("tool preparation"))?;
            return Ok(ToolPrepared {
                txn: BlockTxn {
                    producer: MutationProducer::Actor(actor),
                    tick: ctx.read().tick(),
                    read_basis: Some(read_basis),
                    writes: Vec::new(),
                    inventory: Some(patch),
                    containers: Vec::new(),
                    drops: None,
                    mining: None,
                },
                used_stack,
                till: false,
                bucket: true,
            });
        }
        let (dimension, hit) = cast_ray(&view, actor, look, fluid_mode)?;
        let invalid = || ToolFailure::Refused(RejectReason::InvalidBlock);
        let (writes, next_stack, bucket, till) = match command {
            Command::TillSoil(_) => {
                if !matches!(hit.observed.block, DIRT | GRASS) {
                    return Err(invalid());
                }
                let y = hit.observed.pos.y().checked_add(1).ok_or_else(invalid)?;
                let above = if y >= WORLD_MAX_Y {
                    AIR
                } else {
                    view.observation(
                        dimension,
                        BlockPos::new(hit.observed.pos.x(), y, hit.observed.pos.z()),
                    )
                    .ok_or(ToolFailure::Refused(RejectReason::ChunkNotReady))?
                    .block
                };
                if above != AIR {
                    return Err(ToolFailure::Refused(RejectReason::Occupied));
                }
                if !is_intact_hoe(stack.item) || stack.count != 1 || stack.durability == 0 {
                    return Err(invalid());
                }
                let broken = broken_item_form(stack.item).ok_or_else(invalid)?;
                let next = if stack.durability == 1 {
                    ItemStack::plain(broken, 1, 0)
                } else {
                    ItemStack {
                        durability: stack.durability - 1,
                        ..stack
                    }
                };
                let write = BlockWrite::try_new(hit.observed, FARMLAND_DRY)
                    .map_err(|_| trusted("tool preparation"))?;
                (vec![write], next, false, true)
            }
            Command::BoneMeal(_) => {
                if stack.item != ITEM_BONE_MEAL || stack.count == 0 {
                    return Err(invalid());
                }
                let env = view
                    .environment()
                    .ok_or_else(|| trusted("tool environment"))?;
                let writes = if let Some(mature) = crop_mature_id(hit.observed.block) {
                    let increase = 2
                        + (crate::rules::random_blocks::roll(
                            env.seed,
                            view.tick(),
                            dimension,
                            hit.observed.pos,
                            BONEMEAL_CROP_SALT,
                        ) % 4) as u16;
                    let replacement = hit.observed.block.saturating_add(increase).min(mature);
                    let write = BlockWrite::try_new(hit.observed, replacement)
                        .map_err(|_| trusted("tool preparation"))?;
                    vec![write]
                } else if let Some(max_y) =
                    crate::rules::random_blocks::sapling_max_root_y(hit.observed.block)
                {
                    let below = BlockPos::new(
                        hit.observed.pos.x(),
                        hit.observed.pos.y() - 1,
                        hit.observed.pos.z(),
                    );
                    if hit.observed.pos.y() > max_y
                        || !view
                            .block(dimension, below)
                            .is_some_and(world::supports_sapling)
                    {
                        return Err(invalid());
                    }
                    let roll = crate::rules::random_blocks::roll(
                        env.seed,
                        view.tick(),
                        dimension,
                        hit.observed.pos,
                        BONEMEAL_SAPLING_SALT,
                    );
                    if roll % 100 < 45 {
                        crate::rules::random_blocks::try_build_species_tree_writes(
                            &view,
                            dimension,
                            hit.observed.pos,
                            env.seed,
                            hit.observed.block,
                        )
                        .unwrap_or_default()
                    } else {
                        Vec::new()
                    }
                } else {
                    return Err(invalid());
                };
                let next = if stack.count == 1 {
                    ItemStack::EMPTY
                } else {
                    ItemStack {
                        count: stack.count - 1,
                        durability: 0,
                        ..stack
                    }
                };
                (writes, next, false, false)
            }
            Command::CollectWater(_) => {
                let (writes, next) = collect_water(hit, stack)?;
                (writes, next, true, false)
            }
            Command::PlaceWater(_) => {
                let (writes, next) = place_water(&view, dimension, hit, stack)?;
                (writes, next, true, false)
            }
            _ => unreachable!("tool family checked before lookup"),
        };
        let mut after = inventory.clone();
        after.slots[index] = next_stack;
        let patch = InventoryPatch::try_new(actor, inventory, after)
            .map_err(|_| trusted("tool preparation"))?;
        let read_basis = view
            .mutation_basis(actor, &trace.borrow())
            .map_err(|_| trusted("tool preparation"))?;
        Ok(ToolPrepared {
            txn: BlockTxn {
                producer: MutationProducer::Actor(actor),
                tick: ctx.read().tick(),
                read_basis: Some(read_basis),
                writes,
                inventory: Some(patch),
                containers: Vec::new(),
                drops: None,
                mining: None,
            },
            used_stack,
            till,
            bucket,
        })
    })();
    trace
        .borrow()
        .check_capacity()
        .map_err(|_| trusted("tool observations"))?;
    result
}

fn settle_checked(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    session: SessionKey,
    sequence: u64,
    command: Command,
) -> Result<PhaseReport, ToolFailure> {
    let prepared = prepare_tool(ctx, actor, command)?;
    if prepared.till {
        ctx.check_charge_capacity().map_err(ToolFailure::Trusted)?;
    }
    if prepared.bucket {
        ctx.check_mining_suppression(actor)
            .map_err(ToolFailure::Trusted)?;
    }
    ctx.charge(WorkKind::Effects, 1)
        .map_err(ToolFailure::Trusted)?;
    ctx.transaction()
        .try_place(ResolvedPlacement::new(prepared.txn))
        .map_err(|_| trusted("tool staging"))?;
    crate::rules::cooldowns::start_storage_stack_cooldown(ctx, session, &prepared.used_stack)
        .map_err(ToolFailure::Trusted)?;
    if prepared.till {
        ctx.note_charge(actor, ActionKind::Till)
            .map_err(ToolFailure::Trusted)?;
    }
    if prepared.bucket {
        ctx.suppress_mining(actor).map_err(ToolFailure::Trusted)?;
    }
    ctx.record_inventory_publication_dirty(session);
    if prepared.bucket {
        ctx.emit(RoutedEvent::new(
            EventRecipient::Session(session.get()),
            Event::PlaceBlockSucceeded(PlacementSuccess::new(sequence)),
        ))
        .map_err(ToolFailure::Trusted)?;
    }
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}

pub(crate) fn admit_command(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    let Some((look, _)) = tool_look(envelope.command()) else {
        return Ok(CommandDisposition::Unowned);
    };
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "tool admission session",
    })?;
    if !matches!(ctx.read().actor(ActorKey::Player(session)),Some(record) if record.lifecycle == ActorLifecycle::Active)
    {
        return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
    }
    const MAX_PITCH: f32 = (std::f64::consts::PI / 2.0 - 0.01) as f32;
    if !(-MAX_PITCH..=MAX_PITCH).contains(&look.pitch()) {
        return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
    }
    ctx.defer(*envelope, RulePhase::Interaction)?;
    Ok(CommandDisposition::Settled(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    }))
}

pub(crate) fn settle_command(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    if tool_look(envelope.command()).is_none() {
        return Ok(CommandDisposition::Unowned);
    }
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "tool session",
    })?;
    match settle_checked(
        ctx,
        ActorKey::Player(session),
        session,
        envelope.sequence(),
        envelope.command(),
    ) {
        Ok(report) => Ok(CommandDisposition::Settled(report)),
        Err(ToolFailure::Refused(reason)) => Ok(CommandDisposition::Refused(reason)),
        Err(ToolFailure::Trusted(error)) => Err(error),
    }
}

/// Direct provider callers retain generic semantic errors and share the checked atomic core.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::Interaction || call.internal.is_some() || call.actor.is_some() {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    let envelope = call
        .command
        .ok_or(ServerError::InvalidInput { field: "command" })?;
    if tool_look(envelope.command()).is_none() {
        return Err(ServerError::InvalidInput { field: "command" });
    }
    let session = SessionKey::from_raw(envelope.session()).ok_or(REFUSAL)?;
    settle_checked(
        ctx,
        ActorKey::Player(session),
        session,
        envelope.sequence(),
        envelope.command(),
    )
    .map_err(ToolFailure::into_server_error)
}

#[cfg(test)]
mod checked_tool_command_tests;
