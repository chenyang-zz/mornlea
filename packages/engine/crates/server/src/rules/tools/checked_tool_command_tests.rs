use super::*;
use crate::core::command_outcome::CommandDisposition;
use crate::core::contracts::{
    ActorBody, ActorRecord, BlockObservation, EnvironmentState, RuleEffect, RuleTunables,
    ServerLimits, TickBudget,
};
use crate::core::state::AuthorityState;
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
            health: 20,
            hunger: 20,
            saturation_milli: 5_000,
            exhaustion_milli: 0,
            respawn_present: false,
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: [ItemStack::default(); 4],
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
    let tunables = RuleTunables::try_new(
        d.physics(),
        d.regen_delay_ticks(),
        d.regen_interval_ticks(),
        d.drown_interval_ticks(),
        d.starvation_interval_ticks(),
        d.regen_hunger_threshold(),
        d.exhaustion_threshold_milli(),
        d.eating_ticks(),
        d.furnace_burn_ticks(),
        d.furnace_smelt_ticks(),
        d.fluid_delay(),
        d.random_attempts(),
        d.crop_growth_percent(),
        600.0,
        d.eye_height(),
        d.drop_pickup_delay_ticks(),
        d.player_drop_pickup_delay_ticks(),
        d.drop_lifetime_ticks(),
        d.drop_pickup_range(),
    )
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
    // Extended reach is a prepared trace consumer, not a default gameplay producer.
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
