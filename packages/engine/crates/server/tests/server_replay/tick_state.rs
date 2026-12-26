//! Production tick hydration: residents persist, logins seed actors.
//!
//! Live ticks used to run empty overlays: staged actors, runtimes,
//! inventories, mining, projectiles, environment, blocks, Ready chunks,
//! drops, and containers vanished at the tick edge, and an Active login
//! never became an actor. These tests pin the resident maps instead: a
//! committed overlay round-trips every map exactly, consecutive live ticks
//! carry residents, logins seed Go-default actors from saves, and empty
//! ticks stay empty.

use domain::{
    BlockPos, ChunkPos, ContainerKind, ContainerRef, CraftingSize, Dimension, DragMode, DropId,
    FiniteVec3, HeldActions, HostileId, HotbarSlot, LookAngles, MenuAction, MenuClick, MenuTarget,
    MotionState, MotionStateParts, Movement, PlayerControl, PlayerControlParts, PlayerId,
    ProjectileId, ProjectileKind, SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{AdmittedLogin, LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation,
    BowProgress, ChunkKey, CloseReason, CombatRuntime, ContainerRecord, ContainerSlots, DropRecord,
    EatingProgress, EnvironmentState, InventoryRecord, MiningProgress, ProjectileRecord,
    RuleEffect, RuleTunables, ServerError, ServerLimits, SessionKey, SleepState, TickBudget,
    TransportKind,
};
use server::core::login_seed::seed_player;
use server::core::world::ReadyChunk;
use server::state::{AuthorityState, TickContext};
use storage::{
    ChestSlot, Chunk, ContainerSnapshot, FurnaceSlot, Inventory, ItemStack,
    PlayerId as SavePlayerId, PlayerLocation, PlayerSave, StorageKind,
};

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

fn admitted(tag: u8, name: &str) -> AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = PlayerId::try_from_bytes(bytes).unwrap();
    let start = LoginStart::new(id, name, 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    admit_login(inbound).unwrap()
}

fn save_id(player: PlayerId) -> SavePlayerId {
    SavePlayerId::from_bytes(player.bytes())
}

fn coal(count: u8) -> ItemStack {
    ItemStack {
        item: 5,
        count,
        durability: 0,
    }
}

fn chestplate(durability: u16) -> ItemStack {
    ItemStack {
        item: domain::items::ITEM_IRON_CHESTPLATE,
        count: 1,
        durability,
    }
}

/// Builds the customized save inventory: hotbar selection 5 with a stack in
/// slot 2, backpack stacks first and last. Field assignment avoids naming
/// the unexported hotbar type; the selection stays inside the hotbar range
/// so the save validates at install.
fn customized_inventory() -> Inventory {
    let mut inventory = Inventory::default();
    inventory.hotbar.selected = 5;
    inventory.hotbar.slots[2] = coal(7);
    inventory.backpack[0] = coal(64);
    inventory.backpack[26] = coal(1);
    inventory
}

/// Save/player pair with every login-mapped field customized: position,
/// look, health, the hunger triple, hotbar selection and contents, backpack
/// contents, and armor. Both records carry identical values; the stored form
/// feeds `install` while the save form feeds the pure mapping.
fn customized_save(player: PlayerId) -> (PlayerSave, PlayerSave) {
    let mut armor = [ItemStack::default(); 4];
    armor[1] = chestplate(200);
    let stored = PlayerSave {
        player_id: save_id(player),
        revision: 1,
        display_name: "Ada".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position: [10.5, 65.0, -3.25],
        },
        yaw: 1.2,
        pitch: 0.3,
        safe: None,
        inventory: customized_inventory(),
        health: 15.0,
        hunger: 17,
        saturation: 9.0,
        exhaustion: 0.25,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor,
    };
    let save = PlayerSave {
        player_id: save_id(player),
        revision: 1,
        display_name: "Ada".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position: [10.5, 65.0, -3.25],
        },
        yaw: 1.2,
        pitch: 0.3,
        safe: None,
        inventory: customized_inventory(),
        health: 15.0,
        hunger: 17,
        saturation: 9.0,
        exhaustion: 0.25,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor,
    };
    (stored, save)
}

fn expected_actor(session: SessionKey, save: &PlayerSave) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(save.current.position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: false,
        }),
        LookAngles::try_new(save.yaw, save.pitch).unwrap(),
        SurvivalState::try_new(SurvivalStateParts {
            health: domain::survival::health_to_wire(save.health),
            oxygen: 300,
            hunger: save.hunger,
            saturation_zero: false,
            armor_points: 0,
        })
        .unwrap(),
        ActorBody::Player(save.clone()),
    )
    .unwrap()
}

fn expected_inventory(save: &PlayerSave) -> InventoryRecord {
    let mut slots = [ItemStack::default(); 36];
    slots[0..9].copy_from_slice(&save.inventory.hotbar.slots);
    slots[9..36].copy_from_slice(&save.inventory.backpack);
    InventoryRecord::try_new(
        slots,
        HotbarSlot::new(save.inventory.hotbar.selected).unwrap(),
        save.armor,
        [ItemStack::default(); 9],
        CraftingSize::Personal,
    )
    .unwrap()
}

fn login_session(
    authority: &mut AuthorityState,
    login: AdmittedLogin,
    stored: PlayerSave,
) -> SessionKey {
    let session = authority.prepare(login, TransportKind::Memory).unwrap();
    authority.install(session, Some(stored)).unwrap();
    authority.activate(session).unwrap();
    session
}

/// The pure save-to-actor mapping carries every login default: the save
/// position with zeroed velocity and a false ground bit, the restore look,
/// restore-or-full health, the save hunger triple, an empty personal
/// crafting grid, the unified hotbar-plus-backpack slots with the save
/// selection, slot-wise armor, the save dimension, and an Active lifecycle.
#[test]
fn login_mapping_carries_every_save_default() {
    let mut authority = authority();
    let session = authority
        .prepare(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let player = authority.session(session).unwrap().player_id;
    let (_, save) = customized_save(player);
    let seeded = seed_player(session, &save).unwrap();
    assert_eq!(seeded.actor, expected_actor(session, &save));
    assert_eq!(seeded.inventory, expected_inventory(&save));
}

/// A live tick stages the login seed: the session becomes an actor with the
/// mapped body and the exact inventory, with no runtime or mining records
/// staged (those transient lanes start zeroed), and the next tick stages
/// nothing twice.
#[test]
fn login_session_becomes_actor_on_live_tick() {
    let mut authority = authority();
    let login = admitted(1, "Ada");
    let (stored, save) = customized_save(login.player_id());
    let session = login_session(&mut authority, login, stored);
    authority.advance_tick(TickBudget::full()).unwrap();
    let residents = authority.residents();
    assert_eq!(residents.actors.len(), 1);
    let actor = &residents.actors[0];
    let want = expected_actor(session, &save);
    assert_eq!(actor.key, want.key);
    assert_eq!(actor.lifecycle, want.lifecycle);
    assert_eq!(actor.dimension, want.dimension);
    assert_eq!(actor.look, want.look);
    // Movement preserves the restored hunger lanes across the live reducer.
    assert_eq!(actor.survival.health(), want.survival.health());
    assert_eq!(actor.survival.hunger(), want.survival.hunger());
    assert_eq!(actor.survival.oxygen(), want.survival.oxygen());
    assert_eq!(actor.survival.armor_points(), 0);
    assert_eq!(
        actor.survival.saturation_zero(),
        want.survival.saturation_zero()
    );
    assert_eq!(residents.runtimes[&actor.key].saturation, 9.0);
    assert_eq!(residents.runtimes[&actor.key].exhaustion, 0.25);
    assert_eq!(
        residents.inventories.get(&actor.key),
        Some(&expected_inventory(&save))
    );
    assert!(!residents.mining.contains_key(&actor.key));
    authority.advance_tick(TickBudget::full()).unwrap();
    let again = authority.residents();
    assert_eq!(again.actors.len(), 1);
    assert_eq!(again.actors[0].key, want.key);
    assert!(!again.actors[0].survival.saturation_zero());
    assert_eq!(again.runtimes[&actor.key].saturation, 9.0);
    assert_eq!(again.runtimes[&actor.key].exhaustion, 0.25);
    assert_eq!(
        again.inventories.get(&actor.key),
        Some(&expected_inventory(&save))
    );
}

/// The real reducer publishes its final observation through canonical framing.
#[test]
fn live_player_state_reaches_owned_wire_after_environment_settlement() {
    let mut authority = authority();
    let login = admitted(1, "Ada");
    let (stored, _) = customized_save(login.player_id());
    let session = login_session(&mut authority, login, stored);
    for completed in 1..=2 {
        let publication = authority.advance_tick(TickBudget::full()).unwrap();
        let states: Vec<_> = publication
            .events
            .iter()
            .filter_map(|event| match event.event() {
                domain::Event::PlayerState(state) => Some(*state),
                _ => None,
            })
            .collect();
        assert_eq!(states.len(), 1, "one final private observation per tick");
        assert_eq!(states[0].server_tick(), completed - 1);
        assert_eq!(states[0].world().world_time_ticks(), completed);
        assert_eq!(states[0].motion(), authority.residents().actors[0].motion);
        let frames = authority.take_outbox(session, 16, 1_048_576).unwrap();
        let player_frames: Vec<_> = frames
            .iter()
            .filter(|bytes| {
                let frame = protocol::read_frame_ref(bytes).unwrap();
                frame.packet_id == 3
            })
            .collect();
        assert_eq!(player_frames.len(), 1, "the observation reaches the wire");
    }
}

fn private_player_state(publication: &server::contracts::TickPublication) -> domain::PlayerState {
    publication
        .events
        .iter()
        .find_map(|event| match event.event() {
            domain::Event::PlayerState(state) => Some(*state),
            _ => None,
        })
        .expect("final player observation")
}

/// Input acknowledgment survives idle ticks and differs from inventory ordering.
#[test]
fn live_player_state_retains_last_input_sequence_after_invalid_controls() {
    let mut authority = authority();
    let login = admitted(1, "Ada");
    let (stored, _) = customized_save(login.player_id());
    let session = login_session(&mut authority, login, stored);
    authority.advance_tick(TickBudget::full()).unwrap();
    let input = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 2,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    authority
        .submit(
            session,
            protocol::PlayIntent::Sequenced {
                sequence: 7,
                command: domain::Command::PlayerInput(input),
            },
        )
        .unwrap();
    let publication = authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(private_player_state(&publication).last_input_sequence(), 7);
    authority
        .submit(
            session,
            protocol::PlayIntent::Sequenced {
                sequence: 8,
                command: domain::Command::SelectHotbar(HotbarSlot::new(2).unwrap()),
            },
        )
        .unwrap();
    let publication = authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(private_player_state(&publication).last_input_sequence(), 7);
    let publication = authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(private_player_state(&publication).last_input_sequence(), 7);
}

/// Full open refusals settle before the environment and retire a saturated receiver.
#[test]
fn actual_full_open_refusals_reach_environment_and_close_saturated_receiver() {
    let mut clocks = Vec::new();
    for count in [2_049, 4_096] {
        let mut authority = authority();
        let session = authority
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        authority.take_outbox(session, 512, 1_048_576).unwrap();
        for sequence in 1..=count {
            authority
                .submit(
                    session,
                    protocol::PlayIntent::Sequenced {
                        sequence,
                        command: domain::Command::OpenContainer(
                            LookAngles::try_new(0.0, 0.0).unwrap(),
                        ),
                    },
                )
                .unwrap();
        }
        let publication = authority.advance_tick(TickBudget::full()).unwrap();
        assert_eq!(publication.counters.commands, count as usize);
        assert_eq!(authority.next_tick(), 1);
        assert_eq!(
            authority.session(session).unwrap().last_applied_sequence,
            count
        );
        assert!(authority.residents().actors.is_empty());
        let owner_events: Vec<_> = publication
            .events
            .iter()
            .filter(|event| event.recipient() == domain::EventRecipient::Session(session.get()))
            .map(|event| event.event().clone())
            .collect();
        let expected: Vec<_> = (1..=count)
            .map(|sequence| {
                domain::Event::CommandRejected(domain::CommandRejection::new(
                    sequence,
                    domain::RejectReason::PlayerNotReady,
                ))
            })
            .collect();
        assert_eq!(&owner_events[..expected.len()], expected.as_slice());
        assert_eq!(
            owner_events
                .iter()
                .filter(|event| matches!(event, domain::Event::CommandRejected(_)))
                .count(),
            count as usize
        );
        assert_eq!(
            authority.session(session).unwrap().phase,
            server::contracts::SessionPhase::Retired
        );
        assert_eq!(
            authority
                .take_outbox(session, 512, 1_048_576)
                .unwrap()
                .len(),
            512
        );
        assert!(
            authority
                .take_outbox(session, 512, 1_048_576)
                .unwrap()
                .is_empty()
        );
        let first = authority.residents().environment.unwrap();
        assert_eq!(
            authority.submit(
                session,
                protocol::PlayIntent::Sequenced {
                    sequence: count + 1,
                    command: domain::Command::SelectHotbar(HotbarSlot::new(2).unwrap()),
                }
            ),
            Err(ServerError::StaleSession { session })
        );
        authority.advance_tick(TickBudget::full()).unwrap();
        assert_eq!(authority.next_tick(), 2);
        let second = authority.residents().environment.unwrap();
        clocks.push((
            count,
            first.world_time,
            first.next_tick,
            second.world_time,
            second.next_tick,
        ));
    }
    assert_eq!(clocks, [(2_049, 1, 1, 2, 2), (4_096, 1, 1, 2, 2)]);
}

/// A full invalid prefix settles once; its refusal burst retires the bounded receiver.
#[test]
fn actual_full_invalid_control_batch_preserves_clock_and_closes_saturated_receiver() {
    let mut authority = authority();
    let login = admitted(1, "Ada");
    let stored = customized_save(login.player_id()).0;
    let session = login_session(&mut authority, login, stored);
    let input = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 2,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    authority.take_outbox(session, 512, 1_048_576).unwrap();
    for sequence in 1..=4_096 {
        authority
            .submit(
                session,
                protocol::PlayIntent::Sequenced {
                    sequence,
                    command: domain::Command::PlayerInput(input),
                },
            )
            .unwrap();
    }
    let publication = authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(publication.counters.commands, 4_096);
    assert_eq!(authority.next_tick(), 1);
    assert_eq!(
        authority.session(session).unwrap().last_applied_sequence,
        4_096
    );
    let last_input_sequence = private_player_state(&publication).last_input_sequence();
    // The saturated receiver retires in the same tick and leaves the roster.
    assert!(
        !authority
            .residents()
            .actors
            .iter()
            .any(|actor| actor.key == ActorKey::Player(session))
    );
    let expected: Vec<_> = (1..=4_096)
        .map(|sequence| {
            domain::Event::CommandRejected(domain::CommandRejection::new(
                sequence,
                domain::RejectReason::InvalidInput,
            ))
        })
        .collect();
    let owner_events: Vec<_> = publication
        .events
        .iter()
        .filter(|event| event.recipient() == domain::EventRecipient::Session(session.get()))
        .map(|event| event.event().clone())
        .collect();
    assert_eq!(&owner_events[..expected.len()], expected.as_slice());
    assert_eq!(
        owner_events
            .iter()
            .filter(|event| matches!(event, domain::Event::CommandRejected(_)))
            .count(),
        4_096
    );
    assert_eq!(
        authority.session(session).unwrap().phase,
        server::contracts::SessionPhase::Retired
    );
    assert_eq!(
        authority
            .take_outbox(session, 512, 1_048_576)
            .unwrap()
            .len(),
        512
    );
    assert!(
        authority
            .take_outbox(session, 512, 1_048_576)
            .unwrap()
            .is_empty()
    );
    let first = authority.residents().environment.unwrap();
    assert!(matches!(authority.submit(
        session,
        protocol::PlayIntent::Sequenced {
            sequence: 4_097,
            command: domain::Command::SelectHotbar(HotbarSlot::new(2).unwrap()),
        },
    ), Err(ServerError::StaleSession { session: rejected }) if rejected == session));
    authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(authority.next_tick(), 2);
    assert_eq!(
        authority.session(session).unwrap().last_applied_sequence,
        4_096
    );
    let second = authority.residents().environment.unwrap();
    assert_eq!(
        (
            first.world_time,
            first.next_tick,
            second.world_time,
            second.next_tick
        ),
        (1, 1, 2, 2)
    );
    assert_eq!(last_input_sequence, 4_096);
}

#[test]
fn live_pending_player_observation_is_private_and_retirement_stops_it() {
    let mut authority = authority();
    let first = admitted(1, "Ada");
    let save = customized_save(first.player_id()).1;
    let session = authority.admit(first, TransportKind::Memory).unwrap();
    let other = authority
        .admit(admitted(2, "Ben"), TransportKind::Memory)
        .unwrap();
    let mut seeded = seed_player(session, &save).unwrap();
    seeded.actor.lifecycle = ActorLifecycle::Pending;
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    context.stage_login(seeded);
    let residents = context.resident_snapshot();
    drop(context);
    authority.commit_residents(residents);
    let publication = authority.advance_tick(TickBudget::full()).unwrap();
    assert!(!private_player_state(&publication).ready());
    assert!(
        authority
            .take_outbox(other, 16, 1_048_576)
            .unwrap()
            .is_empty()
    );
    // Beside the owner-only record states, exactly one private observation
    // reaches the session's own wire and nothing reaches the peer's.
    let observation_frames = authority
        .take_outbox(session, 16, 1_048_576)
        .unwrap()
        .iter()
        .filter(|bytes| {
            let frame = protocol::read_frame_ref(bytes).unwrap();
            frame.packet_id == 3
        })
        .count();
    assert_eq!(observation_frames, 1);
    authority.retire(session, CloseReason::PeerGone).unwrap();
    let publication = authority.advance_tick(TickBudget::full()).unwrap();
    assert!(
        !publication
            .events
            .iter()
            .any(|event| matches!(event.event(), domain::Event::PlayerState(_)))
    );
}

/// Final corrections follow a real hit's settlement and precede its confirmation.
#[test]
fn live_projectile_hit_publishes_final_player_state_before_confirmation() {
    let mut authority = authority();
    authority.advance_tick(TickBudget::full()).unwrap();
    let victim_login = admitted(1, "Ada");
    let mut victim_save = customized_save(victim_login.player_id()).1;
    victim_save.armor = [ItemStack::default(); 4];
    let victim = authority
        .admit(victim_login, TransportKind::Memory)
        .unwrap();
    let shooter_login = admitted(2, "Ben");
    let mut shooter_save = customized_save(shooter_login.player_id()).1;
    shooter_save.current.position = [40.5, 65.0, 0.5];
    let shooter = authority
        .admit(shooter_login, TransportKind::Memory)
        .unwrap();
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    context.stage_login(seed_player(victim, &victim_save).unwrap());
    context.stage_login(seed_player(shooter, &shooter_save).unwrap());
    for key in [chunk_key(0, -1), chunk_key(2, 0)] {
        context.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, air_chunk()).unwrap());
    }
    context
        .stage(RuleEffect::Projectile {
            before: None,
            after: Some(ProjectileRecord {
                id: ProjectileId::try_new(1).unwrap(),
                owner: ActorKey::Player(shooter),
                dimension: Dimension::OVERWORLD,
                position: FiniteVec3::try_new([10.5, 66.0, -3.25]).unwrap(),
                velocity: FiniteVec3::try_new([1.0, 0.0, 0.0]).unwrap(),
                kind: ProjectileKind::Arrow,
                base_damage: 4.0,
                critical: false,
                stuck: None,
                age: 0,
            }),
        })
        .unwrap();
    let residents = context.resident_snapshot();
    drop(context);
    authority.commit_residents(residents);
    let publication = authority.advance_tick(TickBudget::full()).unwrap();
    let hit = publication
        .events
        .iter()
        .position(|event| matches!(event.event(), domain::Event::CombatHit(_)))
        .expect("actual projectile confirmation");
    let victim_state = publication
        .events
        .iter()
        .enumerate()
        .find_map(|(index, event)| {
            if event.recipient() == domain::EventRecipient::Session(victim.get())
                && let domain::Event::PlayerState(state) = event.event()
            {
                Some((index, *state))
            } else {
                None
            }
        })
        .unwrap();
    assert!(victim_state.0 < hit);
    assert_eq!(victim_state.1.survival().health(), 11);
    let wire = authority.take_outbox(shooter, 16, 1_048_576).unwrap();
    let ids: Vec<_> = wire
        .iter()
        .map(|frame| protocol::read_frame_ref(frame).unwrap().packet_id)
        .filter(|id| matches!(id, 3 | 25))
        .collect();
    assert_eq!(ids, [3, 25]);
}

/// Zero health restores full health instead of staging a dead actor.
#[test]
fn login_zero_health_restores_full_health() {
    let mut authority = authority();
    let login = admitted(2, "Bo");
    let (mut stored, mut save) = customized_save(login.player_id());
    stored.health = 0.0;
    save.health = 0.0;
    let session = login_session(&mut authority, login, stored);
    let seeded = seed_player(session, &save).unwrap();
    assert_eq!(seeded.actor.survival.health(), 20);
    authority.advance_tick(TickBudget::full()).unwrap();
    let residents = authority.residents();
    assert_eq!(residents.actors.len(), 1);
    assert_eq!(residents.actors[0].key, ActorKey::Player(session));
    assert_eq!(residents.actors[0].survival.health(), 20);
}

/// Sessions without a save body, and sessions that never reached Active,
/// never become actors.
#[test]
fn login_without_body_or_activation_never_becomes_actor() {
    let mut authority = authority();
    let _ = authority
        .admit(admitted(3, "Cy"), TransportKind::Memory)
        .unwrap();
    let pending = authority
        .prepare(admitted(4, "Dee"), TransportKind::Memory)
        .unwrap();
    let player = authority.session(pending).unwrap().player_id;
    let (stored, _) = customized_save(player);
    authority.install(pending, Some(stored)).unwrap();
    authority.advance_tick(TickBudget::full()).unwrap();
    authority.advance_tick(TickBudget::full()).unwrap();
    assert!(authority.residents().actors.is_empty());
}

fn hostile_actor(id: u64, position: [f32; 3]) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Hostile(HostileId::try_new(id).unwrap()),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).unwrap(),
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .unwrap(),
        ActorBody::Hostile(storage::HostileMob {
            id,
            dimension: 0,
            position,
            velocity: [0.0; 3],
            on_ground: true,
            yaw: 0.0,
            health: 20.0,
            attack_cooldown: 0,
            hurt_cooldown: 0,
            fire_ticks: 0,
            has_target: false,
            player_id: SavePlayerId::from_bytes([0; 16]),
            next_repath_ticks: 0,
            no_action_ticks: 0,
            kind: 0,
        }),
    )
    .unwrap()
}

fn chunk_key(x: i32, z: i32) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(x, z),
    }
}

fn air_chunk() -> Chunk {
    Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: vec![],
                packed: vec![],
            };
            24
        ],
        drops: vec![Default::default(); 32],
        furnaces: vec![FurnaceSlot::default(); 32],
        chests: vec![ChestSlot::default(); 16],
    }
}

/// Chunk with one active chest: the slot must point at a matching chest
/// block inside the chunk or chunk validation refuses the whole aggregate.
fn chest_chunk() -> Chunk {
    const CHEST_BLOCK: u16 = 11;
    let mut chunk = air_chunk();
    let pos = BlockPos::new(0, 65, 0);
    let index = domain::chunk_block_index(pos) as usize;
    let section = &mut chunk.sections[index / 4096];
    *section = ContainerSnapshot {
        kind: StorageKind::Direct,
        bits: 15,
        single: 0,
        palette: vec![],
        packed: vec![0; 1024],
    };
    section.packed[(index % 4096) / 4] |= u64::from(CHEST_BLOCK) << (((index % 4096) % 4) * 15);
    let mut items = [ItemStack::default(); 27];
    items[0] = coal(3);
    chunk.chests[0] = ChestSlot {
        generation: 1,
        active: true,
        block_index: index as u32,
        items,
    };
    chunk
}

fn drop_record(slot: u8, age: u32) -> DropRecord {
    DropRecord {
        id: DropId::try_new(0, ChunkPos::new(0, 0), slot, 1).unwrap(),
        position: FiniteVec3::try_new([0.5, 65.5, 2.5]).unwrap(),
        stack: coal(2),
        pickup_delay: 5,
        age,
    }
}

const OVERLAY_HOSTILE_POS: [f32; 3] = [60.5, 65.0, 60.5];

/// Stages one entry per resident map on a harness overlay and commits the
/// extracted snapshot: the commit-back path every production tick uses.
fn commit_full_overlay(authority: &mut AuthorityState) {
    let first = authority
        .prepare(admitted(254, "Sleeper"), TransportKind::Memory)
        .unwrap();
    let second = authority
        .prepare(admitted(255, "Dozer"), TransportKind::Memory)
        .unwrap();
    let key = chunk_key(0, 0);
    let mut ctx = TickContext::harness(authority, TickBudget::full());
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chest_chunk()).unwrap());
    let sparse_pos = BlockPos::new(80, 64, 80);
    let sparse_key = chunk_key(5, 5);
    ctx.preload_block(BlockObservation::try_new(sparse_key, 1, 1, sparse_pos, 4).unwrap());
    ctx.preload_drop(drop_record(3, 7));
    ctx.preload_drop(drop_record(4, 7));
    let sparse_ref =
        ContainerRef::try_new(ChunkPos::new(9, 9), ContainerKind::Chest, 0, 1).unwrap();
    let mut chest_items = [ItemStack::default(); 27];
    chest_items[1] = coal(9);
    ctx.preload_container(ContainerRecord {
        reference: sparse_ref,
        revision: 3,
        slots: ContainerSlots::Chest(chest_items),
    });
    let hostile = hostile_actor(11, OVERLAY_HOSTILE_POS);
    ctx.stage(RuleEffect::Actor(hostile)).unwrap();
    let runtime_key = ActorKey::Hostile(HostileId::try_new(12).unwrap());
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        drag: None,
        key: runtime_key,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 0,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 0.0,
        food_timer: 0,
        peaceful_tick: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Hostile({
            let mut aux = server::contracts::HostileAux::restored(2, 0);
            aux.attack_time = 3;
            aux.fresh = true;
            aux
        }),
    }))
    .unwrap();
    let mining_key = ActorKey::Hostile(HostileId::try_new(13).unwrap());
    ctx.preload_mining(MiningProgress {
        actor: mining_key,
        dimension: Dimension::OVERWORLD,
        state: server::contracts::MiningEntry::Active {
            target: BlockPos::new(1, 64, 1),
            observed_block: 3,
            tool_slot: HotbarSlot::new(0).unwrap(),
            tool: ItemStack::default(),
            progress: 0.1,
            last_delta: 0.025,
            harvestable: true,
            ticks: 4,
        },
        last_tick: 0,
    });
    ctx.preload_inventory(runtime_key, InventoryRecord::empty());
    ctx.preload_inventory(mining_key, InventoryRecord::empty());
    ctx.stage(RuleEffect::Projectile {
        before: None,
        after: Some(ProjectileRecord {
            id: ProjectileId::try_new(9).unwrap(),
            owner: hostile_actor(11, OVERLAY_HOSTILE_POS).key,
            dimension: Dimension::OVERWORLD,
            // Scoped aside from the login column: the same column would
            // entity-hit the falling player and despawn on impact.
            position: FiniteVec3::try_new([40.5, 66.0, 0.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0, -1.0, 0.0]).unwrap(),
            kind: ProjectileKind::Arrow,
            base_damage: 4.0,
            critical: false,
            stuck: None,
            age: 6,
        }),
    })
    .unwrap();
    ctx.stage(RuleEffect::Environment(EnvironmentState {
        seed: 7,
        next_tick: 0,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 100,
        difficulty: 2,
        tunables: RuleTunables::source_defaults(),
    }))
    .unwrap();
    ctx.set_sleep_record(
        SleepState::try_new(
            vec![
                (second, Dimension::DEPTHS, BlockPos::new(16, 64, 32)),
                (first, Dimension::OVERWORLD, BlockPos::new(0, 65, 0)),
            ],
            123,
            Some(456),
        )
        .unwrap(),
    );
    ctx.set_sleeping(vec![second, first, second]);
    let snapshot = ctx.resident_snapshot();
    drop(ctx);
    authority.commit_residents(snapshot);
}

/// Commit-back mirrors the overlay one-to-one: every staged map survives
/// the commit with its fields intact, including the committed mob actor.
#[test]
fn committed_overlay_round_trips_every_map() {
    let mut authority = authority();
    commit_full_overlay(&mut authority);
    let residents = authority.residents();
    let hostile = hostile_actor(11, OVERLAY_HOSTILE_POS);
    assert_eq!(residents.actors, vec![hostile.clone()]);
    let runtime_key = ActorKey::Hostile(HostileId::try_new(12).unwrap());
    assert_eq!(residents.runtimes.len(), 1);
    assert_eq!(
        residents.runtimes.get(&runtime_key).unwrap().key,
        runtime_key
    );
    let mining_key = ActorKey::Hostile(HostileId::try_new(13).unwrap());
    assert_eq!(residents.inventories.len(), 2);
    assert_eq!(
        residents.inventories.get(&runtime_key),
        Some(&InventoryRecord::empty())
    );
    assert_eq!(residents.mining.len(), 1);
    assert!(matches!(
        residents.mining.get(&mining_key).unwrap().state,
        server::contracts::MiningEntry::Active { ticks: 4, .. }
    ));
    assert_eq!(residents.projectiles.len(), 1);
    assert_eq!(residents.projectiles[0].base_damage, 4.0);
    assert_eq!(residents.projectiles[0].age, 6);
    assert_eq!(
        residents.environment.as_ref().unwrap().weather_remaining,
        100
    );
    let sleep = residents.sleep_record.as_ref().unwrap();
    assert_eq!(sleep.day_phase_offset, 123);
    assert_eq!(sleep.pending_offset, Some(456));
    assert_eq!(sleep.beds.len(), 2);
    assert_eq!(sleep.beds[0].1, Dimension::DEPTHS);
    assert_eq!(sleep.beds[0].2, BlockPos::new(16, 64, 32));
    assert_eq!(sleep.beds[1].1, Dimension::OVERWORLD);
    assert_eq!(sleep.beds[1].2, BlockPos::new(0, 65, 0));
    assert_eq!(
        residents.sleeping.iter().copied().collect::<Vec<_>>(),
        vec![sleep.beds[1].0, sleep.beds[0].0]
    );
    let sparse_key = chunk_key(5, 5);
    let sparse_pos = BlockPos::new(80, 64, 80);
    assert_eq!(residents.blocks.len(), 1);
    assert_eq!(
        residents
            .blocks
            .get(&(sparse_key, sparse_pos))
            .unwrap()
            .block,
        4
    );
    let key = chunk_key(0, 0);
    let snapshot = residents.ready_snapshot();
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].0, key);
    assert_eq!(snapshot[0].1, 1);
    assert_eq!(snapshot[0].2, 1);
    let mut expected_chunk = chest_chunk();
    for slot in [3, 4] {
        expected_chunk.drops[slot] = storage::DropSlot {
            generation: 1,
            active: true,
            stack: coal(2),
            block_index: domain::chunk_block_index(BlockPos::new(0, 65, 2)),
            age_ticks: 7,
            pickup_delay_ticks: 5,
        };
    }
    assert_eq!(snapshot[0].3, expected_chunk);
    assert_eq!(
        residents.drop_records(),
        vec![drop_record(3, 7), drop_record(4, 7)]
    );
    let stored = residents.container_records();
    assert_eq!(stored.len(), 2);
    let sparse_ref =
        ContainerRef::try_new(ChunkPos::new(9, 9), ContainerKind::Chest, 0, 1).unwrap();
    assert_eq!(stored.get(&sparse_ref).unwrap().revision, 3);
    let chest_ref = ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1).unwrap();
    let chest_record = stored.get(&chest_ref).unwrap();
    assert_eq!(chest_record.revision, 1);
    match &chest_record.slots {
        ContainerSlots::Chest(items) => assert_eq!(items[0], coal(3)),
        ContainerSlots::Furnace { .. } => panic!("chest slot read as furnace"),
    }
}

/// Two consecutive live ticks carry every resident map: stable maps compare
/// exactly, scoped drops age deterministically, the environment clock
/// advances, and the committed mob actor and projectile persist by identity
/// under a real login scope.
#[test]
fn consecutive_live_ticks_carry_residents() {
    let mut authority = authority();
    let login = admitted(5, "Eli");
    let mut inventory = Inventory::default();
    inventory.hotbar.slots[0] = coal(1);
    let player = login.player_id();
    let stored = PlayerSave {
        player_id: save_id(player),
        revision: 1,
        display_name: "Eli".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position: [0.5, 65.0, 0.5],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory,
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: [ItemStack::default(); 4],
    };
    let session = login_session(&mut authority, login, stored);
    commit_full_overlay(&mut authority);
    let before = authority.residents();
    authority.advance_tick(TickBudget::full()).unwrap();
    authority.advance_tick(TickBudget::full()).unwrap();
    let after = authority.residents();
    // The login seeds exactly one player actor beside the committed mob.
    assert_eq!(after.actors.len(), 2);
    let player_key = ActorKey::Player(session);
    assert!(after.actors.iter().any(|actor| actor.key == player_key));
    let mob = after
        .actors
        .iter()
        .find(|actor| actor.key == before.actors[0].key)
        .unwrap();
    assert_eq!(mob.lifecycle, before.actors[0].lifecycle);
    assert_eq!(mob.dimension, before.actors[0].dimension);
    // Mob bodies carry their own physics state, so live ticks evolve the
    // position, velocity, and cooldowns while the identity persists.
    match (&mob.body, &before.actors[0].body) {
        (ActorBody::Hostile(next), ActorBody::Hostile(prev)) => {
            assert_eq!(next.id, prev.id);
            assert_eq!(next.dimension, prev.dimension);
            assert_eq!(next.health, prev.health);
            assert_eq!(next.kind, prev.kind);
        }
        _ => panic!("committed mob actor must persist"),
    }
    let runtime_key = ActorKey::Hostile(HostileId::try_new(12).unwrap());
    assert_eq!(
        after.runtimes.get(&runtime_key),
        before.runtimes.get(&runtime_key)
    );
    let player_runtime = after.runtimes.get(&player_key).unwrap();
    assert_eq!(player_runtime.combat.attack_ticker, 1);
    assert_eq!(player_runtime.hurt_cooldown, 0);
    assert_eq!(player_runtime.burn_cooldown, 0);
    assert!(player_runtime.eating.is_none());
    assert!(player_runtime.bow.is_none());
    // The login inventory stages exactly and rides both ticks untouched.
    let mut want_inventory = InventoryRecord::empty();
    want_inventory.slots[0] = coal(1);
    assert_eq!(after.inventories.get(&player_key), Some(&want_inventory));
    for (key, record) in &before.inventories {
        assert_eq!(after.inventories.get(key), Some(record));
    }
    assert_eq!(after.mining, before.mining);
    assert_eq!(after.blocks, before.blocks);
    let mut expected_chunks = before.ready_snapshot();
    // Counter-only aging changes saved slot contents without a durable touch.
    for (_, _, _, chunk) in &mut expected_chunks {
        for slot in chunk.drops.iter_mut().filter(|slot| slot.active) {
            slot.age_ticks = slot.age_ticks.wrapping_add(2);
            slot.pickup_delay_ticks = slot.pickup_delay_ticks.saturating_sub(2);
        }
    }
    assert_eq!(after.ready_snapshot(), expected_chunks);
    assert_eq!(after.container_records(), before.container_records());
    // Scoped drops age one step per tick with the pickup delay counting down.
    let mut aged = before.drop_records();
    for record in &mut aged {
        record.age = record.age.wrapping_add(2);
        record.pickup_delay = record.pickup_delay.saturating_sub(2);
    }
    assert_eq!(after.drop_records(), aged);
    // Each tick advances the carried clock and weather without replacing
    // the committed environment with its original metadata seed.
    let before_env = before.environment.unwrap();
    let after_env = after.environment.unwrap();
    assert_eq!(after_env.next_tick, before_env.next_tick + 2);
    assert_eq!(after_env.seed, before_env.seed);
    assert_eq!(after_env.difficulty, before_env.difficulty);
    assert_eq!(after_env.tunables, before_env.tunables);
    assert_eq!(after_env.day_phase_offset, before_env.day_phase_offset);
    assert_eq!(after_env.world_time, before_env.world_time + 2);
    assert_eq!(
        after_env.weather_remaining,
        before_env.weather_remaining - 2
    );
    assert_eq!(after_env.season_offset, before_env.season_offset);
    assert_eq!(after.projectiles.len(), 1);
    assert_eq!(after.projectiles[0].id, before.projectiles[0].id);
    assert_eq!(after.projectiles[0].owner, before.projectiles[0].owner);
    assert_eq!(
        after.projectiles[0].dimension,
        before.projectiles[0].dimension
    );
    assert_eq!(after.projectiles[0].kind, before.projectiles[0].kind);
    assert_eq!(
        after.projectiles[0].base_damage,
        before.projectiles[0].base_damage
    );
}

/// The production tick-start freeze updates execution inputs while retaining
/// the previously committed climate, including fields distinct from metadata.
#[test]
fn live_ticks_advance_committed_environment() {
    let mut authority = authority();
    let environment = EnvironmentState {
        seed: -9,
        next_tick: 0,
        world_time: 0,
        day_phase_offset: 123,
        season_offset: 45_678,
        weather: Weather::Rain,
        weather_remaining: 100,
        difficulty: 2,
        tunables: RuleTunables::source_defaults(),
    };
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    context
        .stage(RuleEffect::Environment(environment.clone()))
        .unwrap();
    let snapshot = context.resident_snapshot();
    drop(context);
    authority.commit_residents(snapshot);
    authority.advance_tick(TickBudget::full()).unwrap();
    authority.advance_tick(TickBudget::full()).unwrap();
    let residents = authority.residents();
    let actual = residents.environment.unwrap();
    assert_eq!(actual.world_time, 2);
    assert_eq!(actual.weather_remaining, 98);
    assert_eq!(
        actual,
        EnvironmentState {
            next_tick: 2,
            world_time: 2,
            weather_remaining: 98,
            ..environment
        }
    );
}

/// An awake eligible player prevents morning settlement while a sleeping
/// player's bed anchor and eligibility survive every production tick edge.
#[test]
fn live_ticks_retain_sleep_anchors_and_eligibility() {
    let mut authority = authority();
    let first_login = admitted(1, "Ada");
    let first_save = customized_save(first_login.player_id()).0;
    let sleeping = login_session(&mut authority, first_login, first_save);
    let second_login = admitted(2, "Ben");
    let second_save = customized_save(second_login.player_id()).0;
    let awake = login_session(&mut authority, second_login, second_save);
    let record = SleepState::try_new(
        vec![
            (awake, Dimension::DEPTHS, BlockPos::new(16, 64, 32)),
            (sleeping, Dimension::OVERWORLD, BlockPos::new(0, 65, 0)),
        ],
        123,
        None,
    )
    .unwrap();
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    context.set_sleep_record(record.clone());
    context.set_sleeping(vec![sleeping]);
    let snapshot = context.resident_snapshot();
    drop(context);
    authority.commit_residents(snapshot);
    assert_eq!(authority.residents().sleep_record, Some(record.clone()));
    for _ in 0..2 {
        authority.advance_tick(TickBudget::full()).unwrap();
        let residents = authority.residents();
        assert_eq!(residents.sleep_record, Some(record.clone()));
        assert_eq!(
            residents.sleeping.into_iter().collect::<Vec<_>>(),
            vec![sleeping]
        );
        assert!(
            residents
                .actors
                .iter()
                .any(|actor| actor.key == ActorKey::Player(awake)
                    && actor.lifecycle == ActorLifecycle::Active)
        );
    }
}

/// Empty ticks stay empty: no actor, runtime, inventory, block, chunk, drop,
/// container, projectile, or environment appears from nothing.
#[test]
fn empty_live_ticks_stay_empty() {
    let mut authority = authority();
    authority.advance_tick(TickBudget::full()).unwrap();
    authority.advance_tick(TickBudget::full()).unwrap();
    let residents = authority.residents();
    assert!(residents.actors.is_empty());
    assert!(residents.runtimes.is_empty());
    assert!(residents.inventories.is_empty());
    assert!(residents.mining.is_empty());
    assert!(residents.projectiles.is_empty());
    assert!(residents.blocks.is_empty());
    assert!(residents.ready_snapshot().is_empty());
    assert!(residents.drop_records().is_empty());
    assert!(residents.container_records().is_empty());
}

/// A full house carries over: the player cap of logins and the chunk-result
/// cap of Ready chunks all survive one live tick with nothing dropped.
#[test]
fn full_residents_carry_within_caps() {
    let mut authority = authority();
    for tag in 1..=8u8 {
        let name = ["Ada", "Bo", "Cy", "Dee", "Eli", "Fay", "Gus", "Hal"][usize::from(tag - 1)];
        let session = authority
            .prepare(admitted(tag, name), TransportKind::Memory)
            .unwrap();
        let player = authority.session(session).unwrap().player_id;
        let mut inventory = Inventory::default();
        inventory.hotbar.slots[0] = coal(1);
        let stored = PlayerSave {
            player_id: save_id(player),
            revision: 1,
            display_name: name.to_owned(),
            current: PlayerLocation {
                dimension: 0,
                position: [0.5, 65.0, 0.5],
            },
            yaw: 0.0,
            pitch: 0.0,
            safe: None,
            inventory,
            health: 20.0,
            hunger: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            respawn_present: false,
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: [ItemStack::default(); 4],
        };
        authority.install(session, Some(stored)).unwrap();
        authority.activate(session).unwrap();
    }
    {
        let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
        for x in 0..64 {
            ctx.preload_ready_chunk(
                ReadyChunk::try_new(chunk_key(x, 0), 1, 1, air_chunk()).unwrap(),
            );
        }
        let snapshot = ctx.resident_snapshot();
        drop(ctx);
        authority.commit_residents(snapshot);
    }
    authority.advance_tick(TickBudget::full()).unwrap();
    let residents = authority.residents();
    assert_eq!(residents.actors.len(), 8);
    assert_eq!(residents.ready_snapshot().len(), 64);
    let mut keys: Vec<ChunkKey> = residents
        .ready_snapshot()
        .iter()
        .map(|entry| entry.0)
        .collect();
    keys.sort();
    let mut want: Vec<ChunkKey> = (0..64).map(|x| chunk_key(x, 0)).collect();
    want.sort();
    assert_eq!(keys, want);
    authority.advance_tick(TickBudget::full()).unwrap();
    let again = authority.residents();
    assert_eq!(again.actors.len(), 8);
    assert_eq!(again.ready_snapshot().len(), 64);
}

#[test]
fn live_reset_keeps_physics_lanes_while_regen_and_actions_advance() {
    let mut authority = authority();
    let login = admitted(1, "Ada");
    let (_, save) = customized_save(login.player_id());
    let session = authority.admit(login, TransportKind::Memory).unwrap();
    let mut actor = expected_actor(session, &save);
    actor.motion = MotionState::new(MotionStateParts {
        position: actor.motion.position(),
        velocity: FiniteVec3::try_new([4.0, -3.0, 2.0]).unwrap(),
        on_ground: false,
    });
    actor.survival = SurvivalState::try_new(SurvivalStateParts {
        health: 15,
        oxygen: 211,
        hunger: 17,
        saturation_zero: false,
        armor_points: 0,
    })
    .unwrap();
    let key = actor.key;
    let raw = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 1,
            jump: true,
        },
        look: actor.look,
        actions: HeldActions {
            primary: true,
            eating: true,
            sprinting: true,
            sneaking: false,
        },
    });
    let before = ActorRuntime {
        drag: None,
        key,
        controls: Some(raw),
        locomotion: domain::LocomotionState::default(),
        has_view: true,
        reset: true,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 211,
        fall_distance: 0.0,
        exhaustion: 1.25,
        saturation: 8.5,
        food_timer: 0,
        peaceful_tick: 0,
        eating: Some(EatingProgress {
            slot: HotbarSlot::new(0).unwrap(),
            item: 36,
            ticks: 31,
        }),
        bow: Some(BowProgress {
            slot: HotbarSlot::new(0).unwrap(),
            ticks: 20,
        }),
        path: None,
        aux: ActorAux::Player {
            respawn: Some((Dimension::DEPTHS, BlockPos::new(16, 64, 32))),
            workbench: None,
        },
    };
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    context.stage(RuleEffect::Actor(actor.clone())).unwrap();
    context.stage(RuleEffect::Runtime(before.clone())).unwrap();
    context.preload_inventory(key, InventoryRecord::empty());
    let water = BlockPos::new(10, 66, -4);
    context.preload_block(BlockObservation::try_new(chunk_key(0, -1), 1, 1, water, 27).unwrap());
    let residents = context.resident_snapshot();
    drop(context);
    authority.commit_residents(residents);
    let publication = authority.advance_tick(TickBudget::full()).unwrap();
    assert!(private_player_state(&publication).reset());
    let resident = authority.residents();
    let after = resident.runtimes.get(&key).unwrap();
    assert_eq!(
        after.food_timer, 0,
        "regen advances before reset short-circuit"
    );
    assert_eq!(after.eating, None, "Eating still interrupts reset actors");
    assert_eq!(after.bow, None, "BowDraw still interrupts reset actors");
    assert_eq!(
        after,
        &ActorRuntime {
            reset: false,
            combat: CombatRuntime {
                last_hurt: 0.0,
                attack_ticker: 1,
                attack_item: 0,
                primary_held: true,
            },
            food_timer: 0,
            eating: None,
            bow: None,
            ..before
        }
    );
    assert_eq!(
        resident.actors[0].motion, actor.motion,
        "position and nonzero velocity are preserved"
    );
    assert_eq!(resident.actors[0].look, actor.look);
    assert_eq!(resident.actors[0].survival, actor.survival);
    let ActorBody::Player(body) = &mut actor.body else {
        unreachable!()
    };
    body.saturation = 8.5;
    body.exhaustion = 1.25;
    assert_eq!(
        resident.actors[0], actor,
        "regen changes only its saved survival lanes"
    );
    assert_eq!(
        resident.inventories.get(&key),
        Some(&InventoryRecord::empty())
    );
    let publication = authority.advance_tick(TickBudget::full()).unwrap();
    assert!(!private_player_state(&publication).reset());
}

/// Retirement releases transient participation and the retired player's own
/// resident lanes without rewriting any other committed resident lane.
#[test]
fn retirement_prunes_sleep_and_releases_only_retired_lanes() {
    let mut authority = authority();
    commit_full_overlay(&mut authority);
    let mut before = authority.residents();
    let retired = before.sleep_record.as_ref().unwrap().beds[0].0;
    let player = authority.session(retired).unwrap().player_id;
    let mut save = customized_save(player).1;
    save.respawn_present = true;
    save.respawn_dimension = 1;
    save.respawn_position = [16.5, 65.0, 32.5];
    before.actors.push(expected_actor(retired, &save));
    before
        .inventories
        .insert(ActorKey::Player(retired), expected_inventory(&save));
    let mut runtime = before.runtimes.values().next().unwrap().clone();
    runtime.key = ActorKey::Player(retired);
    runtime.aux = ActorAux::Player {
        respawn: Some((Dimension::DEPTHS, BlockPos::new(16, 64, 32))),
        workbench: Some(BlockPos::new(2, 65, 3)),
    };
    before.runtimes.insert(runtime.key, runtime);
    authority.commit_residents(before.clone());
    authority.retire(retired, CloseReason::PeerGone).unwrap();
    let after = authority.residents();
    let mut expected_sleep = before.sleep_record.clone().unwrap();
    expected_sleep
        .beds
        .retain(|(session, _, _)| *session != retired);
    assert_eq!(after.sleep_record, Some(expected_sleep));
    let mut expected_sleepers = before.sleeping.clone();
    expected_sleepers.remove(&retired);
    assert_eq!(after.sleeping, expected_sleepers);
    let retired_key = ActorKey::Player(retired);
    let mut expected_actors = before.actors.clone();
    expected_actors.retain(|actor| actor.key != retired_key);
    assert_eq!(after.actors, expected_actors);
    let mut expected_runtimes = before.runtimes.clone();
    expected_runtimes.remove(&retired_key);
    assert_eq!(after.runtimes, expected_runtimes);
    let mut expected_inventories = before.inventories.clone();
    expected_inventories.remove(&retired_key);
    assert_eq!(after.inventories, expected_inventories);
    let mut expected_mining = before.mining.clone();
    expected_mining.remove(&retired_key);
    assert_eq!(after.mining, expected_mining);
    assert_eq!(after.projectiles, before.projectiles);
    assert_eq!(after.environment, before.environment);
    assert_eq!(after.blocks, before.blocks);
    assert_eq!(after.ready_snapshot(), before.ready_snapshot());
    assert_eq!(after.drop_records(), before.drop_records());
    assert_eq!(after.container_records(), before.container_records());
    assert_eq!(
        authority.retire(retired, CloseReason::PeerGone),
        Err(ServerError::StaleSession { session: retired })
    );
    let mut other = self::authority();
    other
        .prepare(admitted(200, "OtherOne"), TransportKind::Memory)
        .unwrap();
    other
        .prepare(admitted(201, "OtherTwo"), TransportKind::Memory)
        .unwrap();
    let unknown = other
        .prepare(admitted(202, "OtherThree"), TransportKind::Memory)
        .unwrap();
    assert_eq!(
        authority.retire(unknown, CloseReason::PeerGone),
        Err(ServerError::StaleSession { session: unknown })
    );
    let refused = authority.residents();
    assert_eq!(refused.sleep_record, after.sleep_record);
    assert_eq!(refused.sleeping, after.sleeping);
    assert_eq!(refused.actors, after.actors);
    assert_eq!(refused.runtimes, after.runtimes);
}

/// A disconnected bed owner frees one of the bounded transient anchors for
/// a replacement login, and the live tick carries the new set unchanged.
#[test]
fn retired_sleep_anchor_frees_replacement_capacity_across_ticks() {
    let mut authority = authority();
    let mut sessions = Vec::new();
    for tag in 1..=8 {
        let login = admitted(tag, "Sleeper");
        let stored = customized_save(login.player_id()).0;
        sessions.push(login_session(&mut authority, login, stored));
    }
    let beds = sessions
        .iter()
        .enumerate()
        .map(|(index, session)| {
            (
                *session,
                Dimension::OVERWORLD,
                BlockPos::new(index as i32, 65, 0),
            )
        })
        .collect();
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    context.set_sleep_record(SleepState::try_new(beds, 123, None).unwrap());
    context.set_sleeping(sessions.clone());
    let before = context.resident_snapshot();
    drop(context);
    authority.commit_residents(before);
    let retired = sessions.remove(0);
    authority.retire(retired, CloseReason::PeerGone).unwrap();
    let mut residents = authority.residents();
    assert_eq!(residents.sleep_record.as_ref().unwrap().beds.len(), 7);
    assert_eq!(residents.sleeping.len(), 7);
    let login = admitted(9, "Replacement");
    let stored = customized_save(login.player_id()).0;
    let replacement = login_session(&mut authority, login, stored);
    let mut beds = residents.sleep_record.take().unwrap().beds;
    beds.push((replacement, Dimension::DEPTHS, BlockPos::new(16, 64, 32)));
    let record = SleepState::try_new(beds, 123, None).unwrap();
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    context.set_sleep_record(record.clone());
    context.set_sleeping(sessions.clone());
    let snapshot = context.resident_snapshot();
    drop(context);
    authority.commit_residents(snapshot);
    for _ in 0..2 {
        authority.advance_tick(TickBudget::full()).unwrap();
        let residents = authority.residents();
        assert_eq!(residents.sleep_record, Some(record.clone()));
        assert_eq!(
            residents.sleeping.iter().copied().collect::<Vec<_>>(),
            sessions
        );
        assert_eq!(residents.actors.len(), 8);
        assert!(
            !residents
                .actors
                .iter()
                .any(|actor| actor.key == ActorKey::Player(retired))
        );
        assert!(
            residents
                .actors
                .iter()
                .any(|actor| actor.key == ActorKey::Player(replacement))
        );
    }
}

#[test]
fn first_tick_intake_preserves_saved_bed_respawn() {
    let expected_bed = (Dimension::OVERWORLD, BlockPos::new(12, 65, -4));
    let expected_pos = [12.0, 65.0, -4.0];
    let bench_pos = BlockPos::new(0, 66, -1);

    let run_case = |open_workbench: bool| {
        let mut authority = authority();
        let login = admitted(if open_workbench { 22 } else { 21 }, "BedOwner");
        let mut inventory = Inventory::default();
        inventory.hotbar.slots[0] = coal(4);
        let stored = PlayerSave {
            player_id: save_id(login.player_id()),
            revision: 1,
            display_name: "BedOwner".to_owned(),
            current: PlayerLocation {
                dimension: 0,
                position: [0.5, 65.0, 0.5],
            },
            yaw: 0.0,
            pitch: 0.0,
            safe: None,
            inventory,
            health: 20.0,
            hunger: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            respawn_present: true,
            respawn_position: expected_pos,
            respawn_dimension: 0,
            armor: [ItemStack::default(); 4],
        };
        if open_workbench {
            let mut front = air_chunk();
            let index = domain::chunk_block_index(bench_pos) as usize;
            let section = &mut front.sections[index / 4096];
            *section = ContainerSnapshot {
                kind: StorageKind::Direct,
                bits: 15,
                single: 0,
                palette: vec![],
                packed: vec![0; 1024],
            };
            section.packed[(index % 4096) / 4] |=
                u64::from(domain::blocks::WORKBENCH) << (((index % 4096) % 4) * 15);
            let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
            ctx.preload_ready_chunk(ReadyChunk::try_new(chunk_key(0, -1), 1, 1, front).unwrap());
            ctx.preload_ready_chunk(
                ReadyChunk::try_new(chunk_key(0, 0), 1, 1, air_chunk()).unwrap(),
            );
            let snapshot = ctx.resident_snapshot();
            drop(ctx);
            authority.commit_residents(snapshot);
        }
        let session = login_session(&mut authority, login, stored);
        if open_workbench {
            authority
                .submit(
                    session,
                    protocol::PlayIntent::Sequenced {
                        sequence: 1,
                        command: domain::Command::OpenContainer(
                            LookAngles::try_new(0.0, 0.0).unwrap(),
                        ),
                    },
                )
                .unwrap();
        } else {
            for (sequence, action) in [
                (
                    1,
                    MenuAction::Pickup {
                        slot: 36,
                        primary: true,
                    },
                ),
                (
                    2,
                    MenuAction::QuickCraftStart {
                        mode: DragMode::EvenSplit,
                    },
                ),
            ] {
                authority
                    .submit(
                        session,
                        protocol::PlayIntent::Sequenced {
                            sequence,
                            command: domain::Command::MenuClick(
                                MenuClick::try_new(MenuTarget::Inventory, action).unwrap(),
                            ),
                        },
                    )
                    .unwrap();
            }
        }
        authority.advance_tick(TickBudget::full()).unwrap();
        let residents = authority.residents();
        let key = ActorKey::Player(session);
        let actor = residents.actors.iter().find(|a| a.key == key).unwrap();
        let runtime = residents.runtimes.get(&key).unwrap();
        let inv = residents.inventories.get(&key).unwrap();
        if open_workbench {
            assert_eq!(inv.crafting_size, CraftingSize::Workbench);
        } else {
            assert!(runtime.drag.is_some());
        }
        let projected =
            server::core::actor_projection::project_player(actor, Some(inv), Some(runtime), 2)
                .unwrap();
        (
            runtime.aux.clone(),
            projected.respawn_present,
            projected.respawn_dimension,
            projected.respawn_position,
        )
    };

    let actual = [run_case(false), run_case(true)];
    let expected = [
        (
            ActorAux::Player {
                respawn: Some(expected_bed),
                workbench: None,
            },
            true,
            0,
            expected_pos,
        ),
        (
            ActorAux::Player {
                respawn: Some(expected_bed),
                workbench: Some(bench_pos),
            },
            true,
            0,
            expected_pos,
        ),
    ];
    assert_eq!(actual, expected);
}
