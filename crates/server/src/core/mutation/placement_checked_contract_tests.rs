use super::placement::placement_write;
use super::*;
use crate::contracts::{PhaseReport, ServerError, ServerLimits, SessionKey, TickBudget};
use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::state::{AuthorityState, TickContext};

fn example_consumer(
    actor: ActorKey,
    intent: &PlacementIntent,
    view: &AuthorityReadView<'_>,
) -> CommandResult {
    match resolve_place_checked(actor, intent, view) {
        Ok(_) => Ok(CommandDisposition::Settled(PhaseReport {
            examined: 1,
            applied: 0,
            carried: 1,
            rejected: 0,
        })),
        Err(PlacementResolveFailure::Refused(reason)) => Ok(CommandDisposition::Refused(reason)),
        Err(PlacementResolveFailure::Trusted(_)) => Err(ServerError::Internal {
            invariant: "placement resolver example",
        }),
    }
}

#[test]
fn placement_checked_contract_missing_owned_basis() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let context = TickContext::harness(&mut authority, TickBudget::full());
    let actor = ActorKey::Player(SessionKey::from_raw(1).unwrap());
    let intent =
        PlacementIntent::try_new(domain::LookAngles::try_new(0.0, 0.0).unwrap(), 0).unwrap();
    assert_eq!(
        resolve_place_checked(actor, &intent, &context.read()),
        Err(PlacementResolveFailure::Trusted(
            RuleReject::StaleObservation
        ))
    );
    assert_eq!(
        resolve_place(actor, &intent, &context.read()),
        Err(RuleReject::StaleObservation)
    );
    assert_eq!(
        example_consumer(actor, &intent, &context.read()),
        Err(ServerError::Internal {
            invariant: "placement resolver example"
        })
    );
    assert!(context.events().is_empty());
}

#[test]
fn placement_checked_contract_invalid_derived_write() {
    let observed = BlockObservation::try_new(
        ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        },
        1,
        1,
        BlockPos::new(0, 65, 0),
        AIR,
    )
    .unwrap();
    assert_eq!(
        placement_write(observed, u16::MAX),
        Err(PlacementResolveFailure::Trusted(RuleReject::Wire(
            RejectReason::InvalidBlock
        )))
    );
}

#[test]
fn block_placement_starts_cooldown_and_blocks_shared_group_until_expiry() {
    use std::sync::Arc;

    use domain::items::{ITEM_DIRT, ITEM_STONE, ItemComponents, ResourceId, UseCooldown};
    use domain::{
        Command, CommandEnvelope, CommandEnvelopeParts, CooldownGroup, Event, FiniteVec3,
        ItemCooldown, MotionState, MotionStateParts, SurvivalState, SurvivalStateParts, Weather,
    };

    use crate::core::contracts::{
        ActorAux, ActorBody, ActorLifecycle, ActorRecord, ActorRuntime, CombatRuntime,
        EnvironmentState, InventoryRecord, RuleEffect, RuleTunables,
    };
    use crate::rules::world_mutation::settle_command;

    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    let session = SessionKey::from_raw(1).unwrap();
    let actor = ActorKey::Player(session);
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    for x in 0..=3 {
        for z in 0..=3 {
            ctx.preload_block(
                BlockObservation::try_new(
                    key,
                    1,
                    1,
                    BlockPos::new(x, 63, z),
                    domain::blocks::STONE,
                )
                .unwrap(),
            );
            for y in 64..=66 {
                ctx.preload_block(
                    BlockObservation::try_new(key, 1, 1, BlockPos::new(x, y, z), AIR).unwrap(),
                );
            }
        }
    }
    let player_id =
        storage::PlayerId::from_bytes([1, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 0]);
    let save = storage::PlayerSave {
        player_id,
        revision: 1,
        display_name: "Ada".into(),
        current: storage::PlayerLocation {
            dimension: 0,
            position: [0.5, 64.0, 0.5],
        },
        safe: None,
        yaw: 0.0,
        pitch: 0.0,
        inventory: storage::Inventory::default(),
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_dimension: 0,
        respawn_position: [0.0; 3],
        armor: [storage::ItemStack::EMPTY; 4],
    };
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            actor,
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new([0.5, 64.0, 0.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground: true,
            }),
            domain::LookAngles::try_new(0.0, 0.0).unwrap(),
            SurvivalState::try_new(SurvivalStateParts {
                health: 20,
                hunger: 20,
                oxygen: 300,
                saturation_zero: false,
                armor_points: 0,
                attack_ticker: domain::combat::MAX_ATTACK_TICKER,
                freeze_ticks: 0,
            })
            .unwrap(),
            ActorBody::Player(save),
        )
        .unwrap(),
    ))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        key: actor,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: true,
        reset: false,
        combat: CombatRuntime::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: domain::survival::MAX_AIR_SUPPLY,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 5.0,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        drag: None,
        item_cooldowns: domain::ItemCooldowns::default(),
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
    }))
    .unwrap();
    ctx.stage(RuleEffect::Environment(EnvironmentState {
        seed: 7,
        next_tick: 0,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }))
    .unwrap();
    let shared = ResourceId::try_new("mornlea:builder").unwrap();
    let cooldown = Arc::new(
        ItemComponents::default()
            .with_use_cooldown(UseCooldown::try_new(5, Some(shared.clone())).unwrap()),
    );
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = storage::ItemStack::with_components(ITEM_STONE, 2, 0, Some(cooldown.clone()));
    inv.slots[1] = storage::ItemStack::with_components(ITEM_DIRT, 1, 0, Some(cooldown));
    ctx.preload_inventory(actor, inv);

    let look = domain::LookAngles::try_new(std::f32::consts::PI, -0.65).unwrap();
    let place_cmd = |seq: u64, slot: u8| {
        CommandEnvelope::try_new(CommandEnvelopeParts {
            tick: 0,
            session: session.get(),
            sequence: seq,
            arrival_index: seq,
            command: Command::PlaceBlock(PlacementIntent::try_new(look, slot).unwrap()),
        })
        .unwrap()
    };

    let first = settle_command(&mut ctx, &place_cmd(0, 0));
    assert!(
        matches!(first, Ok(CommandDisposition::Settled(_))),
        "first placement failed: {first:?}"
    );
    assert!(ctx.events().iter().any(|event| {
        event.event()
            == &Event::ItemCooldown(
                ItemCooldown::try_new(CooldownGroup::Named(shared.clone()), 5).unwrap(),
            )
    }));

    assert_eq!(
        settle_command(&mut ctx, &place_cmd(1, 0)),
        Ok(CommandDisposition::Refused(RejectReason::InvalidInput))
    );
    assert_eq!(
        settle_command(&mut ctx, &place_cmd(2, 1)),
        Ok(CommandDisposition::Refused(RejectReason::InvalidInput))
    );
    let slot0_intent = PlacementIntent::try_new(look, 0).unwrap();
    let slot1_intent = PlacementIntent::try_new(look, 1).unwrap();
    let slot2_intent = PlacementIntent::try_new(look, 2).unwrap();
    assert_eq!(
        resolve_place_checked(actor, &slot0_intent, &ctx.read()),
        Err(PlacementResolveFailure::Refused(RejectReason::InvalidInput))
    );
    assert_eq!(
        resolve_place_checked(actor, &slot1_intent, &ctx.read()),
        Err(PlacementResolveFailure::Refused(RejectReason::InvalidInput))
    );
    assert_eq!(
        resolve_place_checked(actor, &slot2_intent, &ctx.read()),
        Err(PlacementResolveFailure::Refused(RejectReason::InvalidBlock))
    );

    for _ in 0..5 {
        crate::rules::cooldowns::tick_player(&mut ctx, session).unwrap();
    }
    assert!(matches!(
        settle_command(&mut ctx, &place_cmd(3, 1)),
        Ok(CommandDisposition::Settled(_))
    ));
}
