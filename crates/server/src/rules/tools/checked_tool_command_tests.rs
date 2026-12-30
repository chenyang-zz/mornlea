use super::*;
use crate::core::command_outcome::CommandDisposition;
use crate::core::contracts::{
    ActorBody, ActorRecord, BlockObservation, EnvironmentState, RuleEffect, RuleTunables,
    RuleTunablesParts, ServerLimits, TickBudget,
};
use crate::core::state::AuthorityState;
use domain::blocks::WATER_SOURCE;
use domain::items::{ITEM_EMPTY_BUCKET, ITEM_WATER_BUCKET};
use domain::{
    ChunkPos, CommandEnvelope, CommandEnvelopeParts, Dimension, FiniteVec3, MotionState,
    MotionStateParts, SurvivalState, SurvivalStateParts, Weather,
};
use storage::{PlayerLocation, PlayerSave};

fn owned_actor(session: SessionKey) -> ActorRecord {
    let position = [0.5, 64.0, 0.5];
    let mut id = [0u8; 16];
    id[0] = 1;
    id[6] = 0x40;
    id[8] = 0x80;
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap(),
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap(),
        ActorBody::Player(PlayerSave {
            player_id: storage::PlayerId::from_bytes(id),
            revision: 1,
            display_name: "Tester".to_owned(),
            current: PlayerLocation {
                dimension: 0,
                position,
            },
            yaw: std::f32::consts::PI,
            pitch: 0.0,
            safe: None,
            inventory: storage::Inventory::default(),
            health: 20.0,
            hunger: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            respawn_present: false,
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: [ItemStack::EMPTY; 4],
        }),
    )
    .unwrap()
}

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

fn envelope(command: Command) -> CommandEnvelope {
    CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: 1,
        sequence: 0,
        arrival_index: 0,
        command,
    })
    .unwrap()
}

#[test]
fn checked_tool_command_contract_example() {
    let mut state = authority();
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let foreign = envelope(Command::CloseContainer);
    assert_eq!(
        admit_command(&mut context, &foreign),
        Ok(CommandDisposition::Unowned)
    );
    assert_eq!(
        settle_command(&mut context, &foreign),
        Ok(CommandDisposition::Unowned)
    );
    for command in [
        Command::TillSoil,
        Command::BoneMeal,
        Command::CollectWater,
        Command::PlaceWater,
    ] {
        let action = envelope(command(LookAngles::try_new(0.0, 0.0).unwrap()));
        assert_eq!(
            admit_command(&mut context, &action),
            Ok(CommandDisposition::Refused(
                domain::RejectReason::PlayerNotReady
            ))
        );
        assert_eq!(
            settle_command(&mut context, &action),
            Ok(CommandDisposition::Refused(
                domain::RejectReason::PlayerNotReady
            ))
        );
    }
    let session = SessionKey::from_raw(1).unwrap();
    context
        .stage(RuleEffect::Actor(owned_actor(session)))
        .unwrap();
    let before = context
        .read()
        .actor(ActorKey::Player(session))
        .unwrap()
        .look;
    for command in [
        Command::TillSoil,
        Command::BoneMeal,
        Command::CollectWater,
        Command::PlaceWater,
    ] {
        let action = envelope(command(
            LookAngles::try_new(0.0, std::f32::consts::FRAC_PI_2).unwrap(),
        ));
        assert_eq!(
            admit_command(&mut context, &action),
            Ok(CommandDisposition::Refused(
                domain::RejectReason::InvalidInput
            ))
        );
    }
    assert_eq!(
        context
            .read()
            .actor(ActorKey::Player(session))
            .unwrap()
            .look,
        before
    );
    assert!(context.events().is_empty());
}

#[test]
fn checked_tool_trace_capacity_contract_example() {
    let mut state = authority();
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let session = SessionKey::from_raw(1).unwrap();
    let actor = ActorKey::Player(session);
    context
        .stage(RuleEffect::Actor(owned_actor(session)))
        .unwrap();
    context.preload_inventory(actor, InventoryRecord::empty());
    let d = RuleTunables::source_defaults();
    let tunables = RuleTunables::try_new(RuleTunablesParts {
        physics: d.physics(),
        eating_ticks: d.eating_ticks(),
        furnace_burn_ticks: d.furnace_burn_ticks(),
        furnace_smelt_ticks: d.furnace_smelt_ticks(),
        fluid_delay: d.fluid_delay(),
        random_attempts: d.random_attempts(),
        interaction_reach: 600.0,
        eye_height: d.eye_height(),
        drop_pickup_delay_ticks: d.drop_pickup_delay_ticks(),
        player_drop_pickup_delay_ticks: d.player_drop_pickup_delay_ticks(),
        drop_lifetime_ticks: d.drop_lifetime_ticks(),
    })
    .unwrap();
    context
        .stage(RuleEffect::Environment(EnvironmentState {
            seed: 7,
            next_tick: 0,
            world_time: 0,
            day_phase_offset: 0,
            season_offset: 0,
            weather: Weather::Clear,
            weather_remaining: 0,
            difficulty: 0,
            tunables,
        }))
        .unwrap();
    for z in 0..=512 {
        let pos = BlockPos::new(0, 65, z);
        let key = crate::core::contracts::ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, z >> 4),
        };
        context.preload_block(BlockObservation::try_new(key, 1, 1, pos, AIR).unwrap());
    }
    assert!(matches!(
        prepare_tool(
            &context,
            actor,
            Command::TillSoil(LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap())
        ),
        Err(ToolFailure::Trusted(ServerError::Internal {
            invariant: "tool observations"
        }))
    ));
    assert_eq!(
        context.read().inventory(actor),
        Some(&InventoryRecord::empty())
    );
    assert!(context.events().is_empty());
}

#[test]
fn place_water_inside_outline_refuses_occupied_while_collect_water_allows_inside() {
    let wheat_pos = BlockPos::new(1, 65, 0);
    let west_pos = BlockPos::new(0, 65, 0);
    let look_east = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap();
    let chunk_key = crate::core::contracts::ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let stage_scene = |context: &mut TickContext<'_>, block_at_eye: u16, held_item: u16| {
        let session = SessionKey::from_raw(1).unwrap();
        let mut actor_record = owned_actor(session);
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = ItemStack {
            components: None,
            item: held_item,
            count: 1,
            durability: 0,
        };
        let env = EnvironmentState {
            seed: 7,
            next_tick: 0,
            world_time: 0,
            day_phase_offset: 0,
            season_offset: 0,
            weather: Weather::Clear,
            weather_remaining: 0,
            difficulty: 0,
            tunables: RuleTunables::source_defaults(),
        };
        if let ActorBody::Player(ref mut save) = actor_record.body {
            save.current.position = [1.5, 64.0, 0.5];
            save.yaw = -std::f32::consts::FRAC_PI_2;
            save.pitch = 0.0;
        }
        actor_record = ActorRecord::try_new(
            actor_record.key,
            actor_record.lifecycle,
            actor_record.dimension,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new([1.5, 64.0, 0.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground: true,
            }),
            look_east,
            actor_record.survival,
            actor_record.body,
        )
        .unwrap();
        context.stage(RuleEffect::Environment(env)).unwrap();
        context.stage(RuleEffect::Actor(actor_record)).unwrap();
        context.preload_inventory(ActorKey::Player(session), inv);
        context.preload_block(BlockObservation::try_new(chunk_key, 1, 1, west_pos, AIR).unwrap());
        context.preload_block(
            BlockObservation::try_new(chunk_key, 1, 1, wheat_pos, block_at_eye).unwrap(),
        );
        session
    };

    let mut place_state = authority();
    let mut context = TickContext::harness(&mut place_state, TickBudget::full());
    let session = stage_scene(&mut context, WHEAT_LAST, ITEM_WATER_BUCKET);
    let place_cmd = envelope(Command::PlaceWater(look_east));
    assert_eq!(
        settle_command(&mut context, &place_cmd),
        Ok(CommandDisposition::Refused(RejectReason::Occupied))
    );
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, west_pos)
            .unwrap()
            .block,
        AIR
    );
    assert_eq!(
        context
            .read()
            .inventory(ActorKey::Player(session))
            .unwrap()
            .slots[0]
            .item,
        ITEM_WATER_BUCKET
    );

    drop(context);
    let mut collect_state = authority();
    let mut context = TickContext::harness(&mut collect_state, TickBudget::full());
    stage_scene(&mut context, WATER_SOURCE, ITEM_EMPTY_BUCKET);
    let collect_cmd = envelope(Command::CollectWater(look_east));
    assert!(matches!(
        settle_command(&mut context, &collect_cmd),
        Ok(CommandDisposition::Settled(_))
    ));
}
