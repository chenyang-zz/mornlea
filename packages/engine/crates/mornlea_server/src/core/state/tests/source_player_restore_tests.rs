use super::super::{
    step::{AuthoritativeFinalReducer, set_dispatch_hook},
    world::PreparedChunk,
};
use super::*;
use domain::{BlockPos, ChunkPos, HotbarSlot};
use protocol::{LoginStart, PlayerInput, SelectHotbar, admit_login};
use std::panic::{AssertUnwindSafe, catch_unwind};
use storage::{ContainerSnapshot, StorageKind};

fn fresh() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap()
}
fn login(tag: u8) -> AdmittedLogin {
    let mut id = [0; 16];
    id[0] = tag;
    id[6] = 64;
    id[8] = 128;
    let start = LoginStart::new(PlayerId::try_from_bytes(id).unwrap(), "Ada", 8).unwrap();
    admit_login(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()).unwrap()
}
fn saved(tag: u8) -> PlayerSave {
    let mut save = canonical_player(login(tag).player_id(), "Ada").unwrap();
    save.current = PlayerLocation {
        dimension: 0,
        position: [8.5, 65., 8.5],
    };
    save.safe = Some(PlayerLocation {
        dimension: 1,
        position: [56.5, 64., 8.5],
    });
    save.yaw = 0.1;
    save.pitch = 0.2;
    save.health = 15;
    save.hunger = 17;
    save.saturation_milli = 9000;
    save.exhaustion_milli = 250;
    save.inventory.hotbar.selected = 3;
    save.inventory.hotbar.slots[3] = storage::ItemStack {
        item: 1,
        count: 7,
        durability: 0,
    };
    save.respawn_present = true;
    save.respawn_dimension = 1;
    save.respawn_position = [-0.5, 1.5, 0.49];
    save
}
fn stored(s: PlayerSave) -> StoredPlayer {
    StoredPlayer {
        player_id: s.player_id,
        revision: s.revision,
        display_name: s.display_name,
        current: s.current,
        yaw: s.yaw,
        pitch: s.pitch,
        safe: s.safe,
        inventory: s.inventory,
        health: s.health,
        hunger: s.hunger,
        saturation_milli: s.saturation_milli,
        exhaustion_milli: s.exhaustion_milli,
        respawn_present: s.respawn_present,
        respawn_position: s.respawn_position,
        respawn_dimension: s.respawn_dimension,
        armor: s.armor,
        needs_rewrite: false,
    }
}
fn register(a: &mut AuthorityState, tag: u8, save: Option<PlayerSave>) -> SessionKey {
    let s = a.prepare(login(tag), TransportKind::Memory).unwrap();
    a.install(s, save.map(stored)).unwrap();
    a.activate(s).unwrap();
    s
}
fn key(dimension: Dimension, x: i32, z: i32) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(x, z),
    }
}
fn compact(kind: u8) -> Chunk {
    let mut chunk = Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: vec![],
                packed: vec![]
            };
            24
        ],
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    };
    if kind == 1 {
        chunk.sections[7].single = 1;
    }
    if kind == 2 {
        for section in &mut chunk.sections {
            section.single = 1;
        }
    }
    if kind == 3 {
        chunk.sections[1].single = 11;
        chunk.chests[0].generation = 1;
        chunk.chests[0].active = true;
        chunk.chests[0].block_index = 4096;
        chunk.chests[0].items[0] = storage::ItemStack {
            item: 1,
            count: 3,
            durability: 0,
        };
    }
    chunk
}
fn offer(a: &mut AuthorityState, key: ChunkKey, kind: u8) {
    let mut wants = a.residents.ready.keys().copied().collect::<BTreeSet<_>>();
    wants.extend(
        a.source_players
            .entries
            .values()
            .flat_map(|entry| entry.restore.pending_keys()),
    );
    wants.insert(key);
    a.replace_chunk_wants(wants).unwrap();
    let r = a.reserve_chunk_load(key).unwrap();
    let request = ChunkRequestId::try_new(r.generation()).unwrap();
    a.bind_chunk_load(r, request).unwrap();
    let prepared = PreparedChunk::try_new(
        key,
        r.generation(),
        RecoveredChunk {
            chunk: compact(kind),
            revision: 9,
            persisted_revision: 9,
            needs_rewrite: false,
            recovered: false,
        },
    )
    .unwrap();
    a.offer_acquired(AcquiredChunkEvent::Load {
        key,
        generation: r.generation(),
        request,
        result: Ok(Some(prepared)),
    })
    .unwrap();
}
fn fixture() -> (AuthorityState, SessionKey) {
    let mut a = fresh();
    a.metadata.spawn_anchor = storage::MetadataChunkPos { x: 2, z: 0 };
    a.enable_source_player_restoration(1).unwrap();
    a.enable_live_chunks().unwrap();
    let s = register(&mut a, 1, Some(saved(1)));
    (a, s)
}
fn player(a: &AuthorityState, s: SessionKey) -> &ActorRecord {
    a.residents
        .actors
        .iter()
        .find(|a| a.key == ActorKey::Player(s))
        .unwrap()
}
fn local(p: &TickPublication) -> &domain::PlayerState {
    p.events
        .iter()
        .find_map(|e| {
            if let domain::Event::PlayerState(s) = e.event() {
                Some(s)
            } else {
                None
            }
        })
        .unwrap()
}
#[test]
fn explicit_mode_radius_health_anchor_and_idempotence() {
    for radius in [1, 16, 64] {
        let mut a = fresh();
        a.enable_source_player_restoration(radius).unwrap();
        assert_eq!(a.source_player_radius, Some(radius));
    }
    for radius in [0, 65] {
        let mut a = fresh();
        assert_eq!(
            a.enable_source_player_restoration(radius),
            Err(ServerError::InvalidInput {
                field: "spawn_radius"
            })
        );
        assert_eq!(a.source_player_radius, None);
    }
    for x in [-134_217_724, 134_217_723] {
        let mut a = fresh();
        a.metadata.spawn_anchor.x = x;
        a.enable_source_player_restoration(64).unwrap();
    }
    for x in [i32::MIN, i32::MAX] {
        let mut a = fresh();
        a.metadata.spawn_anchor.x = x;
        assert_eq!(
            a.enable_source_player_restoration(1),
            Err(ServerError::InvalidInput {
                field: "spawn_anchor"
            })
        );
    }
    let mut a = fresh();
    a.enable_source_player_restoration(16).unwrap();
    a.prepare(login(1), TransportKind::Memory).unwrap();
    a.enable_source_player_restoration(16).unwrap();
    assert_eq!(
        a.enable_source_player_restoration(1),
        Err(ServerError::InvalidInput {
            field: "source_player_radius"
        })
    );
    for phase in [ServerPhase::Closing, ServerPhase::Closed] {
        let mut a = fresh();
        a.phase = phase;
        assert_eq!(
            a.enable_source_player_restoration(1),
            Err(ServerError::InvalidState { phase })
        );
        let error = ServerError::Internal {
            invariant: "injected failure",
        };
        a.tick_failure = Some(error);
        assert_eq!(a.enable_source_player_restoration(1), Err(error));
    }
    let mut a = fresh();
    a.metadata.spawn_dimension = 2;
    assert_eq!(
        a.enable_source_player_restoration(1),
        Err(ServerError::Internal {
            invariant: "source player spawn metadata"
        })
    );
}
#[test]
fn enable_refuses_existing_player_owners_and_history_without_mutation() {
    for lane in 0..6 {
        let mut a = fresh();
        let s = a.prepare(login(1), TransportKind::Memory).unwrap();
        let seeded = seed_player(s, &saved(1)).unwrap();
        let runtime = crate::rules::player_survival::merged_runtime(
            &a.settled_read().unwrap(),
            &seeded.actor,
        )
        .unwrap();
        if lane == 1 {
            a.retire(s, CloseReason::PeerGone).unwrap();
        }
        if lane >= 2 {
            a.sessions.clear();
            a.current_sessions.clear();
            a.occupied = 0;
        }
        match lane {
            2 => a.residents.actors.push(seeded.actor),
            3 => {
                a.residents
                    .inventories
                    .insert(ActorKey::Player(s), seeded.inventory);
            }
            4 => {
                a.residents.runtimes.insert(ActorKey::Player(s), runtime);
            }
            5 => {
                a.residents.mining.insert(
                    ActorKey::Player(s),
                    MiningProgress {
                        actor: ActorKey::Player(s),
                        dimension: Dimension::OVERWORLD,
                        target: BlockPos::new(0, 0, 0),
                        observed_block: 1,
                        tool_slot: HotbarSlot::new(0).unwrap(),
                        tool: Default::default(),
                        elapsed: 0,
                        required: 1,
                        last_tick: 0,
                    },
                );
            }
            _ => {}
        }
        let before = (
            a.sessions.len(),
            a.residents.actors.len(),
            a.residents.inventories.len(),
            a.residents.runtimes.len(),
            a.residents.mining.len(),
            a.next_session,
        );
        assert_eq!(
            a.enable_source_player_restoration(1),
            Err(ServerError::InvalidInput {
                field: "source_player_restoration"
            })
        );
        assert_eq!(a.source_player_radius, None);
        assert_eq!(
            before,
            (
                a.sessions.len(),
                a.residents.actors.len(),
                a.residents.inventories.len(),
                a.residents.runtimes.len(),
                a.residents.mining.len(),
                a.next_session
            )
        );
    }
}
#[test]
fn source_direct_allocation_refuses_before_reservation() {
    let mut a = fresh();
    a.enable_source_player_restoration(1).unwrap();
    assert_eq!(
        a.allocate(login(1), TransportKind::Memory),
        Err(ServerError::InvalidInput {
            field: "background_login_required"
        })
    );
    assert_eq!((a.next_session, a.occupied, a.sessions.len()), (1, 0, 0));
}
#[test]
fn missing_registration_separates_canonical_body_and_explicit_runtime() {
    let mut a = fresh();
    a.metadata.spawn_dimension = 1;
    a.metadata.spawn_anchor = storage::MetadataChunkPos { x: -2, z: 3 };
    a.enable_source_player_restoration(1).unwrap();
    let s = register(&mut a, 1, None);
    let p = player(&a, s);
    assert_eq!(p.lifecycle, ActorLifecycle::Pending);
    assert_eq!(p.dimension, Dimension::DEPTHS);
    assert_eq!(p.motion.position().get(), [-31.5, 321., 48.5]);
    assert_eq!(p.motion.velocity().get(), [0.; 3]);
    assert!(!p.motion.on_ground());
    let ActorBody::Player(body) = &p.body else {
        panic!("body")
    };
    assert_eq!(body.current.position, [0., 64., 0.]);
    assert_eq!(body.current.dimension, 0);
    assert_eq!(
        (
            p.survival.health(),
            p.survival.hunger(),
            p.survival.oxygen()
        ),
        (20, 20, 300)
    );
    let runtime = &a.residents.runtimes[&p.key];
    assert_eq!(
        (
            runtime.saturation_milli,
            runtime.exhaustion_milli,
            runtime.oxygen,
            runtime.peak_y
        ),
        (5000, 0, 300, 321.)
    );
    assert_eq!(runtime.controls, None);
    // Registered source sessions already own a view while actor placement remains pending.
    assert!(runtime.has_view && !runtime.reset);
    assert_eq!(
        runtime.aux,
        ActorAux::Player {
            respawn: None,
            workbench: None
        }
    );
    assert_eq!(
        a.residents.inventories[&p.key].slots,
        [Default::default(); 36]
    );
    assert_eq!(
        a.residents.inventories[&p.key].armor,
        [Default::default(); 4]
    );
    assert_eq!(
        a.residents.inventories[&p.key].crafting,
        [Default::default(); 9]
    );
    let entry = &a.source_players.entries[&s];
    assert!(!entry.ever_spawned);
    assert_eq!(
        entry.restore.pending_keys(),
        vec![key(Dimension::DEPTHS, -2, 3)]
    );
    assert!(!a.sessions[&s].loaded_current);
    assert!(a.login_seeds().is_empty());
}
#[test]
fn loaded_registration_preserves_source_fields_and_rounds_bed() {
    let (a, s) = fixture();
    let p = player(&a, s);
    assert_eq!(p.lifecycle, ActorLifecycle::Pending);
    assert_eq!(p.motion.position().get(), [32.5, 321., 0.5]);
    assert_eq!(
        (
            p.look.yaw(),
            p.look.pitch(),
            p.survival.health(),
            p.survival.hunger()
        ),
        (0.1, 0.2, 15, 17)
    );
    let r = &a.residents.runtimes[&p.key];
    assert_eq!((r.saturation_milli, r.exhaustion_milli), (9000, 250));
    assert_eq!(
        r.aux,
        ActorAux::Player {
            respawn: Some((Dimension::DEPTHS, BlockPos::new(-1, 2, 0))),
            workbench: None
        }
    );
    assert_eq!(a.residents.inventories[&p.key].selected.get(), 3);
    assert_eq!(a.residents.inventories[&p.key].slots[3].count, 7);
    assert!(a.sessions[&s].loaded_current);
    assert!(
        format!("{:?}", a.source_players.entries[&s].restore)
            .contains("require_support: false")
    );
    assert!(
        format!("{:?}", a.source_players.entries[&s].restore).contains("require_support: true")
    );
}
#[test]
fn failed_install_and_registration_leave_prepared_owners_intact() {
    let mut a = fresh();
    a.enable_source_player_restoration(1).unwrap();
    let s = a.prepare(login(1), TransportKind::Memory).unwrap();
    a.install(s, None).unwrap();
    let old = a.sessions[&s].body.clone();
    assert_eq!(
        a.install(s, Some(stored(saved(2)))),
        Err(ServerError::InvalidInput { field: "player_id" })
    );
    assert_eq!(a.sessions[&s].body, old);
    assert!(!a.sessions[&s].loaded_current);
    let mut invalid = saved(1);
    invalid.current.dimension = 2;
    assert!(a.install(s, Some(stored(invalid))).is_err());
    assert_eq!(a.sessions[&s].body, old);
    assert!(!a.sessions[&s].loaded_current);
    a.residents.inventories.insert(
        ActorKey::Player(s),
        seed_player(s, &saved(1)).unwrap().inventory,
    );
    assert_eq!(
        a.activate(s),
        Err(ServerError::Internal {
            invariant: "source player registration"
        })
    );
    assert_eq!(a.sessions[&s].phase, SessionPhase::Prepared);
    assert_eq!(a.sessions[&s].body, old);
    assert!(
        a.residents.actors.is_empty()
            && a.residents.runtimes.is_empty()
            && a.source_players.entries.is_empty()
    );
}
fn envelope(s: SessionKey, command: domain::Command) -> CommandEnvelope {
    CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: s.get(),
        sequence: 1,
        arrival_index: 0,
        command,
    })
    .unwrap()
}
#[test]
fn source_pending_commands_publish_original_owner_rejections() {
    use domain::{
        Command, CommandRejection, ContainerKind, CraftingMove, Event, InventoryMove,
        PartialMove, PlacementIntent, StackSource, StackView,
    };
    let (mut a, s) = fixture();
    let foreign = register(&mut a, 2, Some(saved(2)));
    let actor = ActorKey::Player(s);
    let pack = a.residents.inventories[&actor];
    let old_look = player(&a, s).look;
    let look = LookAngles::try_new(1.2, 0.3).unwrap();
    let control = domain::PlayerControl::new(domain::PlayerControlParts {
        movement: domain::Movement {
            move_x: 1,
            move_z: 0,
            jump: false,
        },
        look,
        actions: domain::HeldActions {
            primary: true,
            eating: true,
            sprinting: true,
            sneaking: true,
        },
    });
    let reference =
        ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1).unwrap();
    let mut commands = vec![
        Command::PlayerInput(control),
        Command::PlaceBlock(PlacementIntent::try_new(look, 0).unwrap()),
        Command::SelectHotbar(HotbarSlot::new(5).unwrap()),
        Command::OpenContainer(look),
        Command::TillSoil(look),
        Command::BoneMeal(look),
        Command::CollectWater(look),
        Command::PlaceWater(look),
        Command::MoveInventory(InventoryMove::try_new(0, 1).unwrap()),
        Command::MoveCrafting(CraftingMove::try_new(9, 0).unwrap()),
        Command::DropSelectedItem,
        Command::TakeCraftingOutput,
        Command::EquipArmor,
    ];
    for (view, from, to) in [
        (StackView::Inventory, 0, 1),
        (StackView::Crafting, 9, 5),
        (StackView::Container(reference), 0, 36),
    ] {
        commands.push(Command::MovePartial(
            PartialMove::try_new(view, from, to, false).unwrap(),
        ));
        commands.push(Command::QuickMove(StackSource::try_new(view, to).unwrap()));
        commands.push(Command::DropStack(StackSource::try_new(view, to).unwrap()));
    }
    assert_eq!(commands.len(), 22);
    for (index, command) in commands.into_iter().enumerate() {
        a.accept(
            s,
            PlayIntent::Sequenced {
                sequence: index as u64 + 1,
                command,
            },
        )
        .unwrap();
    }
    let tick = a.advance_tick(TickBudget::full()).unwrap();
    let expected: Vec<_> = (1..=22)
        .map(|sequence| {
            RoutedEvent::new(
                EventRecipient::Session(s.get()),
                Event::CommandRejected(CommandRejection::new(
                    sequence,
                    RejectReason::PlayerNotReady,
                )),
            )
        })
        .collect();
    let actual: Vec<_> = tick
        .events
        .iter()
        .filter(|event| matches!(event.event(), Event::CommandRejected(_)))
        .cloned()
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(&tick.events[..22], expected.as_slice());
    assert!(!tick.events.iter().any(|event| event.recipient()
        == EventRecipient::Session(foreign.get())
        && matches!(event.event(), Event::CommandRejected(_))));
    assert_eq!(a.residents.inventories[&actor], pack);
    assert_eq!(player(&a, s).look, old_look);
    assert_eq!(local(&tick).last_input_sequence(), 0);
    a.accept(
        s,
        PlayIntent::Sequenced {
            sequence: 1,
            command: Command::DropSelectedItem,
        },
    )
    .unwrap();
    let next = a.advance_tick(TickBudget::full()).unwrap();
    assert!(
        !next
            .events
            .iter()
            .any(|event| matches!(event.event(), Event::CommandRejected(_)))
    );
}

fn check_pending_input_after_admission(
    context: &mut TickContext<'_>,
) -> Result<(), ServerError> {
    let s = SessionKey::from_raw(1).unwrap();
    let actor = ActorKey::Player(s);
    let read = context.read();
    let runtime = read.runtime(actor).unwrap();
    let control = runtime.controls.unwrap();
    assert_eq!(
        control.movement(),
        domain::Movement {
            move_x: 1,
            move_z: -1,
            jump: true
        }
    );
    assert_eq!(control.look(), LookAngles::try_new(0.1, 0.2).unwrap());
    assert_eq!(
        control.actions(),
        domain::HeldActions {
            primary: false,
            eating: false,
            sprinting: true,
            sneaking: false
        }
    );
    assert_eq!(
        runtime.eating,
        Some(EatingProgress {
            slot: HotbarSlot::new(3).unwrap(),
            item: 36,
            ticks: 6
        })
    );
    assert!(runtime.bow.is_none());
    assert!(read.mining(actor).is_none());
    assert_eq!(
        read.actor(actor).unwrap().look,
        LookAngles::try_new(0.1, 0.2).unwrap()
    );
    assert_eq!(
        read.actor(actor).unwrap().lifecycle,
        ActorLifecycle::Pending
    );
    assert_eq!(context.authority.sessions[&s].last_input_sequence, 0);
    Ok(())
}

#[test]
fn source_pending_input_cleanup_precedes_current_activation() {
    let (mut a, s) = fixture();
    offer(&mut a, key(Dimension::DEPTHS, 3, 0), 1);
    let waiting = a.advance_tick(TickBudget::full()).unwrap();
    assert!(!local(&waiting).ready());
    let actor = ActorKey::Player(s);
    // Trusted preparation leaves stale intents in a Pending actor. The
    // actual source admission must defend against them before activation.
    let runtime = a.residents.runtimes.get_mut(&actor).unwrap();
    runtime.controls = Some(domain::PlayerControl::new(domain::PlayerControlParts {
        movement: domain::Movement {
            move_x: 1,
            move_z: -1,
            jump: true,
        },
        look: LookAngles::try_new(0.1, 0.2).unwrap(),
        actions: domain::HeldActions {
            primary: true,
            eating: true,
            sprinting: true,
            sneaking: true,
        },
    }));
    runtime.eating = Some(EatingProgress {
        slot: HotbarSlot::new(3).unwrap(),
        item: 36,
        ticks: 6,
    });
    runtime.bow = Some(BowProgress {
        slot: HotbarSlot::new(3).unwrap(),
        ticks: 8,
    });
    a.residents.mining.insert(
        actor,
        MiningProgress {
            actor,
            dimension: Dimension::OVERWORLD,
            target: BlockPos::new(0, 66, 1),
            observed_block: 45,
            tool_slot: HotbarSlot::new(3).unwrap(),
            tool: storage::ItemStack::default(),
            elapsed: 4,
            required: 15,
            last_tick: 0,
        },
    );
    a.accept(
        s,
        PlayIntent::try_from(protocol::ClientPacket::PlayerInput(
            PlayerInput::new(1, 1, 0, false, 1.2, 0.3, false, false, false, false).unwrap(),
        ))
        .unwrap(),
    )
    .unwrap();
    offer(&mut a, key(Dimension::OVERWORLD, 0, 0), 0);
    set_dispatch_hook(Some(check_pending_input_after_admission));
    let tick = a.advance_tick(TickBudget::full()).unwrap();
    assert!(local(&tick).ready() && local(&tick).reset());
    assert_eq!(local(&tick).last_input_sequence(), 0);
    assert_eq!(
        tick.events[0],
        RoutedEvent::new(
            EventRecipient::Session(s.get()),
            domain::Event::CommandRejected(domain::CommandRejection::new(
                1,
                RejectReason::PlayerNotReady
            ))
        )
    );
}

fn overfill_rejection_log(context: &mut TickContext<'_>) -> Result<(), ServerError> {
    context.record_command_rejection(
        &envelope(
            SessionKey::from_raw(1).unwrap(),
            domain::Command::DropSelectedItem,
        ),
        RejectReason::InvalidInput,
        super::super::command_outcome::RejectionStage::Admission,
    )
}

#[test]
fn source_refusal_log_overflow_fences_actual_tick() {
    let (mut a, s) = fixture();
    a.accept(
        s,
        PlayIntent::try_from(protocol::ClientPacket::PlayerInput(
            PlayerInput::new(1, 1, 0, false, 1.2, 0.3, false, false, false, false).unwrap(),
        ))
        .unwrap(),
    )
    .unwrap();
    a.take_outbox(s, 1024, 1_048_576).unwrap();
    assert!(a.take_outbox(s, 1024, 1_048_576).unwrap().is_empty());
    let tick = a.next_tick();
    let error = ServerError::Capacity {
        resource: Resource::Commands,
        limit: 1,
        observed: 2,
    };
    // One real admitted refusal fills the prefix quota; the trusted hook
    // attempts an impossible extra record to exercise the hard fence.
    set_dispatch_hook(Some(overfill_rejection_log));
    assert_eq!(a.advance_tick(TickBudget::full()), Err(error));
    assert_eq!(a.phase(), ServerPhase::Closing);
    assert_eq!(a.next_tick(), tick);
    assert_eq!(a.settled_read().err(), Some(error));
    assert!(a.take_outbox(s, 1024, 1_048_576).unwrap().is_empty());
    for _ in 0..2 {
        assert_eq!(a.advance_tick(TickBudget::full()), Err(error));
        assert_eq!(a.run_final(&mut AuthoritativeFinalReducer), Err(error));
        assert_eq!(a.next_tick(), tick);
    }
}

#[test]
fn source_refusal_owner_requires_live_initialization_and_consumes_once() {
    use super::super::command_outcome::RejectionStage;
    let (mut a, s) = fixture();
    let command = envelope(s, domain::Command::DropSelectedItem);
    let error = ServerError::Internal {
        invariant: "command rejection owner",
    };
    {
        let mut context = TickContext::for_tick(&mut a, TickBudget::full());
        assert_eq!(
            context.record_command_rejection(
                &command,
                RejectReason::InvalidSlot,
                RejectionStage::Admission
            ),
            Err(error)
        );
        context.begin_command_rejections(1).unwrap();
        assert_eq!(context.begin_command_rejections(0), Err(error));
        context
            .record_command_rejection(
                &command,
                RejectReason::InvalidSlot,
                RejectionStage::Admission,
            )
            .unwrap();
        assert_eq!(
            context.take_command_rejections().unwrap(),
            vec![RoutedEvent::new(
                EventRecipient::Session(s.get()),
                domain::Event::CommandRejected(domain::CommandRejection::new(
                    1,
                    RejectReason::InvalidSlot
                ))
            )]
        );
        assert_eq!(context.take_command_rejections(), Err(error));
    }
    let mut context = TickContext::harness(&mut a, TickBudget::full());
    assert_eq!(
        context.record_command_rejection(
            &command,
            RejectReason::InvalidSlot,
            RejectionStage::Admission
        ),
        Ok(())
    );
    assert!(context.take_command_rejections().unwrap().is_empty());
}

#[test]
fn source_pending_gate_keeps_only_close_resync_and_whole_move_exceptions() {
    use domain::{
        Command, ContainerKind, ContainerMove, PartialMove, ResyncIntent, StackSource,
        StackView,
    };
    let (mut a, s) = fixture();
    let reference =
        ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1).unwrap();
    let mut context = TickContext::for_tick(&mut a, TickBudget::full());
    for command in [
        Command::SelectHotbar(HotbarSlot::new(5).unwrap()),
        Command::DropSelectedItem,
        Command::TakeCraftingOutput,
        Command::EquipArmor,
        Command::MovePartial(
            PartialMove::try_new(StackView::Container(reference), 0, 1, false).unwrap(),
        ),
        Command::QuickMove(StackSource::try_new(StackView::Container(reference), 0).unwrap()),
        Command::DropStack(StackSource::try_new(StackView::Container(reference), 0).unwrap()),
    ] {
        assert_eq!(
            context.source_player_command_ready(&envelope(s, command)),
            Ok(false)
        );
    }
    for command in [
        Command::CloseContainer,
        Command::Resync(ResyncIntent::try_new(0, ChunkPos::new(0, 0), 0).unwrap()),
        Command::MoveContainer(
            ContainerMove::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1, 0, 1)
                .unwrap(),
        ),
    ] {
        assert_eq!(
            context.source_player_command_ready(&envelope(s, command)),
            Ok(true)
        );
    }
    context.actors.clear();
    assert_eq!(
        context.source_player_command_ready(&envelope(s, Command::DropSelectedItem)),
        Err(ServerError::Internal {
            invariant: "source player registration"
        })
    );
}
#[test]
fn current_acquire_activates_after_pending_admission_and_keeps_scan() {
    let (mut a, s) = fixture();
    offer(&mut a, key(Dimension::DEPTHS, 3, 0), 1);
    let waiting = a.advance_tick(TickBudget::full()).unwrap();
    assert!(!local(&waiting).ready());
    assert!(!local(&waiting).reset());
    let node = &a.source_players.entries[&s] as *const _;
    for packet in [
        protocol::ClientPacket::PlayerInput(
            PlayerInput::new(1, 1, 0, false, 1.2, 0.3, false, false, false, false).unwrap(),
        ),
        protocol::ClientPacket::SelectHotbar(SelectHotbar::new(2, 5).unwrap()),
    ] {
        a.accept(s, PlayIntent::try_from(packet).unwrap()).unwrap();
    }
    offer(&mut a, key(Dimension::OVERWORLD, 0, 0), 0);
    let p = a.advance_tick(TickBudget::full()).unwrap();
    assert!(local(&p).ready() && local(&p).reset());
    assert_eq!(local(&p).last_input_sequence(), 0);
    assert_eq!(player(&a, s).motion.position().get(), [8.5, 65., 8.5]);
    assert_eq!(player(&a, s).motion.velocity().get(), [0.; 3]);
    assert!(!player(&a, s).motion.on_ground());
    assert_eq!(
        a.residents.inventories[&ActorKey::Player(s)].selected.get(),
        3
    );
    assert_eq!(
        (player(&a, s).look.yaw(), player(&a, s).look.pitch()),
        (0.1, 0.2)
    );
    assert!(!a.residents.runtimes[&ActorKey::Player(s)].reset);
    assert_eq!(&a.source_players.entries[&s] as *const _, node);
    assert!(a.source_players.entries[&s].ever_spawned);
    assert!(
        a.source_players.entries[&s]
            .restore
            .pending_keys()
            .is_empty()
    );
    assert!(format!("{:?}", a.source_players.entries[&s].restore).contains("completed: true"));
    a.advance_tick(TickBudget::full()).unwrap();
}
#[test]
fn solid_current_uses_safe_and_missing_uses_only_anchor() {
    let (mut a, s) = fixture();
    offer(&mut a, key(Dimension::OVERWORLD, 0, 0), 2);
    a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(player(&a, s).lifecycle, ActorLifecycle::Pending);
    offer(&mut a, key(Dimension::DEPTHS, 3, 0), 1);
    let p = a.advance_tick(TickBudget::full()).unwrap();
    assert!(local(&p).reset());
    assert_eq!(player(&a, s).dimension, Dimension::DEPTHS);
    assert_eq!(player(&a, s).motion.position().get(), [56.5, 64., 8.5]);
    let ActorBody::Player(body) = &player(&a, s).body else {
        panic!("body")
    };
    assert_eq!(body.safe, saved(1).safe);
    let mut a = fresh();
    a.metadata.spawn_dimension = 1;
    a.metadata.spawn_anchor = storage::MetadataChunkPos { x: 2, z: 0 };
    a.enable_source_player_restoration(1).unwrap();
    a.enable_live_chunks().unwrap();
    for (x, z) in [(-1, -1), (-1, 0), (0, -1), (0, 0)] {
        offer(&mut a, key(Dimension::OVERWORLD, x, z), 0);
    }
    a.advance_tick(TickBudget::full()).unwrap();
    let s = register(&mut a, 1, None);
    let p = a.advance_tick(TickBudget::full()).unwrap();
    assert!(!local(&p).ready());
    offer(&mut a, key(Dimension::DEPTHS, 2, 0), 1);
    let p = a.advance_tick(TickBudget::full()).unwrap();
    assert!(local(&p).ready() && local(&p).reset());
    assert_eq!(player(&a, s).motion.position().get(), [32.5, 64., 0.5]);
    assert!(player(&a, s).motion.on_ground());
}
#[test]
fn pending_whole_container_move_defers_but_initial_viewer_is_absent() {
    use domain::{Command, ContainerKind, ContainerMove, ResyncIntent};
    let (mut a, s) = fixture();
    let movement =
        ContainerMove::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1, 0, 1).unwrap();
    let command = envelope(s, Command::MoveContainer(movement));
    {
        let mut context = TickContext::for_tick(&mut a, TickBudget::full());
        assert_eq!(context.source_player_command_ready(&command), Ok(true));
        crate::rules::containers::run(
            &mut context,
            RuleCall {
                phase: RulePhase::PlayerCommand,
                actor: None,
                command: Some(&command),
                internal: None,
            },
        )
        .unwrap();
        assert_eq!(context.deferred(RulePhase::ContainerMove), vec![command]);
        assert!(context.read().viewer(s).is_none());
    }
    a.accept(
        s,
        PlayIntent::Sequenced {
            sequence: 1,
            command: Command::MoveContainer(movement),
        },
    )
    .unwrap();
    a.accept(
        s,
        PlayIntent::Sequenced {
            sequence: 2,
            command: Command::Resync(ResyncIntent::try_new(0, ChunkPos::new(0, 0), 0).unwrap()),
        },
    )
    .unwrap();
    offer(&mut a, key(Dimension::OVERWORLD, 0, 0), 3);
    let p = a.advance_tick(TickBudget::full()).unwrap();
    assert!(local(&p).ready() && local(&p).reset());
    let view = a.settled_read().unwrap();
    let chest = view.container(movement.container()).unwrap();
    let ContainerSlots::Chest(slots) = chest.slots else {
        panic!("chest")
    };
    assert_eq!(slots[0].count, 3);
    assert_eq!(slots[1].count, 0);
    assert_eq!(
        view.inventory(ActorKey::Player(s)).unwrap().slots[3].count,
        7
    );
    assert!(view.viewer(s).is_none());
    let mut a = fresh();
    a.enable_source_player_restoration(1).unwrap();
    let s = register(&mut a, 1, None);
    // A private stale-view injection pins the existing unconditional close leg.
    a.views.insert(s, ViewLease::new(s, movement.container()));
    a.accept(
        s,
        PlayIntent::Sequenced {
            sequence: 1,
            command: Command::CloseContainer,
        },
    )
    .unwrap();
    a.advance_tick(TickBudget::full()).unwrap();
    assert!(a.views.is_empty());
}
/// Eight live players landing on one tick fill the trample batch exactly
/// and each leave one Snow candidate. Both batches keep the Go capture
/// order (ascending session, covered columns X-major then Z) and settle
/// without refusal.
#[test]
fn eight_players_trample_and_snow_in_one_tick_settle_in_session_order() {
    use super::super::source_player_restore::{
        capture_snow, capture_trample, settle_snow, settle_tramples,
    };
    use crate::rules::crops::{FootprintCell, SOURCE_SNOW_CAPACITY, SOURCE_TRAMPLE_CAPACITY};
    let players = usize::from(MAX_PLAYERS);
    let (mut a, first) = fixture();
    let mut sessions = vec![first];
    for tag in 2..=MAX_PLAYERS {
        sessions.push(register(&mut a, tag, Some(saved(tag))));
    }
    offer(&mut a, key(Dimension::OVERWORLD, 0, 0), 0);
    a.advance_tick(TickBudget::full()).unwrap();
    offer(&mut a, key(Dimension::DEPTHS, 0, 0), 1);
    a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(sessions.len(), players);
    assert!(sessions.windows(2).all(|pair| pair[0] < pair[1]));
    // Later sessions stand at lower X, so session order differs from spatial order.
    let column = |index: usize| ((players - 1 - index) * 2) as i32;
    for (index, session) in sessions.iter().enumerate() {
        assert!(a.source_players.entries[session].ever_spawned);
        let slot = a.residents.player_slots[session];
        let actor = &mut a.residents.actors[slot];
        actor.lifecycle = ActorLifecycle::Active;
        actor.dimension = Dimension::DEPTHS;
        // Airborne before the step, so the grounded result is a landing edge.
        actor.motion = ctx_trample_motion([column(index) as f32 + 1.2, 65., 15.9], false);
        a.residents
            .runtimes
            .get_mut(&ActorKey::Player(*session))
            .unwrap()
            .reset = false;
        a.source_players
            .snow_test_set_state(*session, 0., BlockPos::ORIGIN, false);
    }
    let mut book = std::mem::take(&mut a.source_players);
    assert_eq!(book.trample_test_snapshot().1, 0);
    assert_eq!(book.snow_test_snapshot().1, 0);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    for (index, session) in sessions.iter().enumerate() {
        c.actors[c.player_slots[session]].motion =
            ctx_trample_motion([column(index) as f32 + 1.9, 64., 15.9], true);
    }
    // The reducer visits Active players in ascending session order.
    for session in &sessions {
        capture_trample(&mut book, &c, *session).unwrap();
        capture_snow(&mut book, &c, *session).unwrap();
    }
    let mut want_trample = Vec::new();
    let mut want_snow = Vec::new();
    for index in 0..players {
        let x = column(index) + 1;
        for cx in [x, x + 1] {
            for cz in [15, 16] {
                want_trample.push(FootprintCell {
                    dimension: Dimension::DEPTHS,
                    pos: BlockPos::new(cx, 63, cz),
                });
            }
        }
        want_snow.push(FootprintCell {
            dimension: Dimension::DEPTHS,
            pos: BlockPos::new(x, 64, 15),
        });
    }
    let (trample, trample_len) = book.trample_test_snapshot();
    assert_eq!(trample_len, SOURCE_TRAMPLE_CAPACITY);
    assert_eq!(trample.as_slice(), want_trample.as_slice());
    let (snow, snow_len) = book.snow_test_snapshot();
    assert_eq!(snow_len, SOURCE_SNOW_CAPACITY);
    assert_eq!(snow.as_slice(), want_snow.as_slice());
    c.ready.clear();
    c.blocks = Default::default();
    let r = settle_tramples(&mut book, &mut c).unwrap();
    assert_eq!(
        (r.examined, r.applied, r.carried, r.rejected),
        (SOURCE_TRAMPLE_CAPACITY, 0, 0, 0)
    );
    let r = settle_snow(&mut book, &mut c).unwrap();
    assert_eq!(
        (r.examined, r.applied, r.carried, r.rejected),
        (SOURCE_SNOW_CAPACITY, 0, 0, 0)
    );
    assert_eq!(book.trample_test_snapshot().1, 0);
    assert_eq!(book.snow_test_snapshot().1, 0);
}
/// Eight live players land in the same `advance_tick`. The reducer hands
/// all thirty-two trample cells and eight Snow candidates to settlement in
/// Go order: every trample cell before any Snow cell (`player.go`), each
/// lane in ascending session order with covered columns X-major then Z
/// (`trample.go`), and every bare farmland support cell reverts to dirt.
#[test]
fn eight_players_landing_in_one_advance_tick_settle_in_go_order() {
    use super::super::source_player_restore::{SETTLED_FOOTPRINTS, SettledFootprint};
    use crate::rules::crops::{FootprintCell, SOURCE_SNOW_CAPACITY, SOURCE_TRAMPLE_CAPACITY};
    const DRY_FARMLAND: u16 = 35;
    const TRAMPLED_DIRT: u16 = 3;
    let players = usize::from(MAX_PLAYERS);
    let (mut a, first) = fixture();
    let mut sessions = vec![first];
    for tag in 2..=MAX_PLAYERS {
        sessions.push(register(&mut a, tag, Some(saved(tag))));
    }
    offer(&mut a, key(Dimension::OVERWORLD, 0, 0), 0);
    a.advance_tick(TickBudget::full()).unwrap();
    offer(&mut a, key(Dimension::DEPTHS, 0, 0), 1);
    a.advance_tick(TickBudget::full()).unwrap();
    // Later sessions stand at lower X, so session order differs from spatial order.
    let column = |index: usize| ((players - 1 - index) * 2) as i32;
    // Bare farmland under every support cell, so each trample commits.
    let floor = a
        .residents
        .ready
        .get_mut(&key(Dimension::DEPTHS, 0, 0))
        .unwrap();
    for index in 0..players {
        let x = column(index);
        for cx in [x, x + 1] {
            for cz in [8, 9] {
                floor.set_block(BlockPos::new(cx, 63, cz), DRY_FARMLAND);
            }
        }
    }
    for (index, session) in sessions.iter().enumerate() {
        let slot = a.residents.player_slots[session];
        let actor = &mut a.residents.actors[slot];
        actor.lifecycle = ActorLifecycle::Active;
        actor.dimension = Dimension::DEPTHS;
        // Airborne just above the floor top at y=64, falling onto it this tick.
        actor.motion = MotionState::new(domain::MotionStateParts {
            position: domain::FiniteVec3::try_new([column(index) as f32 + 1.2, 64.05, 8.9])
                .unwrap(),
            velocity: domain::FiniteVec3::try_new([0., -2., 0.]).unwrap(),
            on_ground: false,
        });
        let runtime = a
            .residents
            .runtimes
            .get_mut(&ActorKey::Player(*session))
            .unwrap();
        runtime.reset = false;
        runtime.controls = None;
        // Travel already at the source stride, so the landing cell is fresh.
        a.source_players
            .snow_test_set_state(*session, 0.6, BlockPos::ORIGIN, false);
    }
    a.advance_tick(TickBudget::full()).unwrap();
    let mut want_trample = Vec::new();
    let mut want_snow = Vec::new();
    for index in 0..players {
        let x = column(index);
        for cx in [x, x + 1] {
            for cz in [8, 9] {
                want_trample.push(FootprintCell {
                    dimension: Dimension::DEPTHS,
                    pos: BlockPos::new(cx, 63, cz),
                });
            }
        }
        // Feet rest on the farmland top below y=64, so the Snow cell is
        // the farmland cell itself.
        want_snow.push(FootprintCell {
            dimension: Dimension::DEPTHS,
            pos: BlockPos::new(x + 1, 63, 8),
        });
    }
    SETTLED_FOOTPRINTS.with(|seen| {
        let seen = seen.borrow();
        // Every trample cell settles before any Snow cell (`player.go`
        // settles tramples, then Snow), each lane in its own Go order.
        let split = seen
            .iter()
            .position(|(kind, _)| *kind == SettledFootprint::Snow)
            .unwrap_or(seen.len());
        assert!(
            seen[..split]
                .iter()
                .all(|(kind, _)| *kind == SettledFootprint::Trample)
        );
        assert!(
            seen[split..]
                .iter()
                .all(|(kind, _)| *kind == SettledFootprint::Snow)
        );
        let trample: Vec<_> = seen[..split].iter().map(|(_, cell)| *cell).collect();
        let snow: Vec<_> = seen[split..].iter().map(|(_, cell)| *cell).collect();
        assert_eq!(trample, want_trample);
        assert_eq!(snow, want_snow);
    });
    assert_eq!(want_trample.len(), SOURCE_TRAMPLE_CAPACITY);
    assert_eq!(want_snow.len(), SOURCE_SNOW_CAPACITY);
    // Settlement committed every support cell, not just examined it.
    for cell in &want_trample {
        assert_eq!(
            a.residents.ready[&key(Dimension::DEPTHS, 0, 0)].block(cell.pos),
            Some(TRAMPLED_DIRT),
            "{cell:?}"
        );
    }
}
/// The fixed source book refuses a registration beyond its structural
/// capacity with the typed player-plane error, even if the occupancy
/// counter drifted, and leaves the prepared session untouched.
#[test]
fn source_book_registration_overflow_is_typed_capacity() {
    let mut a = fresh();
    a.enable_source_player_restoration(1).unwrap();
    for tag in 1..=MAX_PLAYERS {
        register(&mut a, tag, None);
    }
    assert_eq!(a.source_players.entries.len(), usize::from(MAX_PLAYERS));
    // A drifted occupancy counter lets one more login through prepare.
    a.occupied -= 1;
    let s = a
        .prepare(login(MAX_PLAYERS + 1), TransportKind::Memory)
        .unwrap();
    a.install(s, None).unwrap();
    assert_eq!(
        a.activate(s),
        Err(ServerError::Capacity {
            resource: Resource::Players,
            limit: usize::from(MAX_PLAYERS),
            observed: usize::from(MAX_PLAYERS) + 1,
        })
    );
    assert_eq!(a.sessions[&s].phase, SessionPhase::Prepared);
    assert_eq!(a.source_players.entries.len(), usize::from(MAX_PLAYERS));
    assert!(!a.residents.player_slots.contains_key(&s));
    assert!(a.tick_failure.is_none());
}
#[test]
fn source_book_is_live_bounded_and_retirement_releases_resident_lanes() {
    let mut a = fresh();
    a.enable_source_player_restoration(1).unwrap();
    let sessions: Vec<_> = (1..=8).map(|tag| register(&mut a, tag, None)).collect();
    let next = a.next_session;
    assert!(matches!(
        a.prepare(login(9), TransportKind::Memory),
        Err(ServerError::Capacity {
            resource: Resource::Players,
            ..
        })
    ));
    assert_eq!(a.next_session, next);
    a.retire(sessions[0], CloseReason::PeerGone).unwrap();
    assert_eq!(a.source_players.entries.len(), 7);
    // The retired session record stays; its resident lanes leave with it.
    assert_eq!(a.residents.actors.len(), 7);
    assert_eq!(a.residents.runtimes.len(), 7);
    assert_eq!(a.sessions.len(), 8);
    register(&mut a, 9, None);
    assert_eq!(a.source_players.entries.len(), 8);
    assert_eq!(a.residents.actors.len(), 8);
    assert_eq!(a.sessions.len(), 9);
}
thread_local! {
    static ROSTER_SEEN: std::cell::RefCell<Vec<SessionKey>> =
        const { std::cell::RefCell::new(Vec::new()) };
}
fn record_online_roster(c: &mut TickContext<'_>) -> Result<(), ServerError> {
    let roster: Vec<SessionKey> = c
        .read()
        .online_players()
        .map(|actor| match actor.key {
            ActorKey::Player(session) => session,
            _ => unreachable!("the online roster only yields players"),
        })
        .collect();
    ROSTER_SEEN.with(|seen| *seen.borrow_mut() = roster);
    Ok(())
}
/// A full server loses one player and admits a replacement: the retired
/// actor leaves the online roster in the same call, so the next tick sees
/// exactly the eight live players and the hostile and drop providers,
/// which count players from that roster, do not refuse with capacity.
#[test]
fn retired_player_leaves_online_roster_before_replacement_fills_slot() {
    let (mut a, first) = fixture();
    let mut sessions = vec![first];
    for tag in 2..=8 {
        sessions.push(register(&mut a, tag, Some(saved(tag))));
    }
    offer(&mut a, key(Dimension::OVERWORLD, 0, 0), 0);
    a.advance_tick(TickBudget::full()).unwrap();
    let online = |a: &AuthorityState| {
        a.residents
            .actors
            .iter()
            .filter(|actor| {
                matches!(actor.key, ActorKey::Player(_))
                    && actor.lifecycle == ActorLifecycle::Active
            })
            .count()
    };
    assert_eq!(online(&a), 8);
    let retired = sessions[0];
    let key = ActorKey::Player(retired);
    a.retire(retired, CloseReason::PeerGone).unwrap();
    assert!(a.residents.actors.iter().all(|actor| actor.key != key));
    assert!(!a.residents.inventories.contains_key(&key));
    assert!(!a.residents.runtimes.contains_key(&key));
    assert!(!a.residents.mining.contains_key(&key));
    assert_eq!(online(&a), 7);
    for (slot, actor) in a.residents.actors.iter().enumerate() {
        if let ActorKey::Player(session) = actor.key {
            assert_eq!(a.residents.player_slots[&session], slot);
        }
    }
    let replacement = register(&mut a, 9, Some(saved(9)));
    for _ in 0..3 {
        a.advance_tick(TickBudget::full()).unwrap();
    }
    assert_eq!(online(&a), 8);
    assert_eq!(player(&a, replacement).lifecycle, ActorLifecycle::Active);
    set_dispatch_hook(Some(record_online_roster));
    a.advance_tick(TickBudget::full()).unwrap();
    set_dispatch_hook(None);
    // Hostile outcomes and drops count this roster; the retired session
    // is absent, so their eight-player ceilings hold with nine sessions.
    let mut want: Vec<_> = sessions[1..].to_vec();
    want.push(replacement);
    ROSTER_SEEN.with(|seen| {
        let mut seen = seen.borrow().clone();
        seen.sort_unstable();
        assert_eq!(seen, want);
    });
}
fn error() -> ServerError {
    ServerError::Capacity {
        resource: Resource::Commands,
        limit: 4096,
        observed: 4097,
    }
}
fn partial(context: &mut TickContext<'_>) -> Result<(), ServerError> {
    let old = context
        .read()
        .observation(Dimension::DEPTHS, BlockPos::new(56, 64, 8))
        .unwrap();
    context
        .transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(old, 1).unwrap()],
        )
        .unwrap();
    Ok(())
}
fn fault(context: &mut TickContext<'_>) -> Result<(), ServerError> {
    partial(context)?;
    Err(error())
}
fn unwind(context: &mut TickContext<'_>) -> Result<(), ServerError> {
    partial(context)?;
    panic!("trusted source ownership fault")
}
fn moved_book_and_schedules(panic: bool) {
    let (mut a, s) = fixture();
    offer(&mut a, key(Dimension::DEPTHS, 3, 0), 1);
    a.advance_tick(TickBudget::full()).unwrap();
    let entry = &a.source_players.entries[&s];
    let node = entry as *const _;
    let progress = format!("{:?}", entry.restore);
    let keys = entry.restore.pending_keys();
    assert!(!keys.is_empty());
    assert_eq!(player(&a, s).lifecycle, ActorLifecycle::Pending);
    let key = key(Dimension::DEPTHS, 3, 0);
    let pos = BlockPos::new(63, 200, 15);
    a.fluid_schedule.enqueue_fluid(key, pos, 100);
    a.farmland_schedule.enqueue_candidate(key, pos, 100);
    let tick = a.next_tick();
    set_dispatch_hook(Some(if panic { unwind } else { fault }));
    let result = catch_unwind(AssertUnwindSafe(|| a.advance_tick(TickBudget::full())));
    if panic {
        assert_eq!(
            result.unwrap(),
            Err(ServerError::Internal {
                invariant: "authoritative tick panic"
            })
        );
    } else {
        assert_eq!(result.unwrap(), Err(error()));
    }
    set_dispatch_hook(None);
    assert_eq!(&a.source_players.entries[&s] as *const _, node);
    assert_eq!(
        format!("{:?}", a.source_players.entries[&s].restore),
        progress
    );
    assert_eq!(a.source_players.entries[&s].restore.pending_keys(), keys);
    assert_eq!(a.next_tick(), tick);
    assert_eq!(
        a.residents.ready[&key].block(BlockPos::new(56, 64, 8)),
        Some(1)
    );
    assert!(a.settled_read().is_err());
    assert_eq!(a.phase, ServerPhase::Closing);
    assert_eq!(
        a.advance_tick(TickBudget::full()).unwrap_err(),
        a.tick_failure.unwrap()
    );
    assert_eq!(a.fluid_schedule.pending_fluid(Dimension::DEPTHS), 1);
    assert_eq!(a.farmland_schedule.pending_candidates(Dimension::DEPTHS), 1);
    assert_eq!(
        a.fluid_schedule.fluid_due(Dimension::DEPTHS, pos),
        Some(100)
    );
    assert_eq!(
        a.farmland_schedule.candidate_due(Dimension::DEPTHS, pos),
        Some(100)
    );
}
#[test]
fn moved_book_and_schedules_return_after_error() {
    moved_book_and_schedules(false);
}
#[test]
fn moved_book_and_schedules_return_after_unwind() {
    moved_book_and_schedules(true);
}
thread_local! {
    static RETIRE_DURING: std::cell::Cell<Option<Result<(), ServerError>>> =
        const { std::cell::Cell::new(None) };
}
fn retire_during(context: &mut TickContext<'_>) -> Result<(), ServerError> {
    let s = context
        .read()
        .actors()
        .iter()
        .find_map(|a| {
            if let ActorKey::Player(s) = a.key {
                Some(s)
            } else {
                None
            }
        })
        .unwrap();
    let result = context.authority.retire(s, CloseReason::PeerGone);
    RETIRE_DURING.with(|slot| slot.set(Some(result)));
    Ok(())
}
/// Retirement belongs between ticks. A call while a tick holds the
/// resident loan refuses with a typed error and changes nothing, so the
/// loan can never carry a retired player's actor back.
#[test]
fn retire_during_a_running_tick_is_rejected_without_effect() {
    let (mut a, s) = fixture();
    a.advance_tick(TickBudget::full()).unwrap();
    let entries = a.source_players.entries.len();
    let phase = a.sessions[&s].phase;
    assert_ne!(phase, SessionPhase::Retired);
    set_dispatch_hook(Some(retire_during));
    a.advance_tick(TickBudget::full()).unwrap();
    set_dispatch_hook(None);
    assert_eq!(
        RETIRE_DURING.with(|slot| slot.take()),
        Some(Err(ServerError::InvalidState {
            phase: ServerPhase::Running
        }))
    );
    assert_eq!(a.sessions[&s].phase, phase);
    assert!(a.current_sessions.contains(&s));
    assert_eq!(a.source_players.entries.len(), entries);
    assert!(a.residents.player_slots.contains_key(&s));
    assert!(
        a.residents
            .actors
            .iter()
            .any(|actor| actor.key == ActorKey::Player(s))
    );
    assert!(a.tick_failure.is_none());
    // The same retirement succeeds at the next tick boundary.
    a.retire(s, CloseReason::PeerGone).unwrap();
    assert_eq!(a.sessions[&s].phase, SessionPhase::Retired);
}
thread_local! {
    static MID_TICK_SESSION: std::cell::Cell<Option<SessionKey>> =
        const { std::cell::Cell::new(None) };
}
fn install_during(context: &mut TickContext<'_>) -> Result<(), ServerError> {
    let s = MID_TICK_SESSION.with(|slot| slot.get()).unwrap();
    let result = context.authority.install(s, None);
    RETIRE_DURING.with(|slot| slot.set(Some(result)));
    Ok(())
}
fn activate_during(context: &mut TickContext<'_>) -> Result<(), ServerError> {
    let s = MID_TICK_SESSION.with(|slot| slot.get()).unwrap();
    let result = context.authority.activate(s);
    RETIRE_DURING.with(|slot| slot.set(Some(result)));
    Ok(())
}
fn prepared(a: &mut AuthorityState, tag: u8) -> SessionKey {
    a.prepare(login(tag), TransportKind::Memory).unwrap()
}
/// Install shares the between-ticks membership guard.
#[test]
fn install_during_a_running_tick_is_rejected_without_effect() {
    let (mut a, _) = fixture();
    a.advance_tick(TickBudget::full()).unwrap();
    let s = prepared(&mut a, 2);
    MID_TICK_SESSION.with(|slot| slot.set(Some(s)));
    set_dispatch_hook(Some(install_during));
    a.advance_tick(TickBudget::full()).unwrap();
    set_dispatch_hook(None);
    assert_eq!(
        RETIRE_DURING.with(|slot| slot.take()),
        Some(Err(ServerError::InvalidState {
            phase: ServerPhase::Running
        }))
    );
    assert_eq!(a.sessions[&s].phase, SessionPhase::Prepared);
    assert!(a.sessions[&s].body.is_none());
    assert!(a.tick_failure.is_none());
    a.install(s, None).unwrap();
    assert!(a.sessions[&s].body.is_some());
}
/// Activate shares the between-ticks membership guard.
#[test]
fn activate_during_a_running_tick_is_rejected_without_effect() {
    let (mut a, _) = fixture();
    a.advance_tick(TickBudget::full()).unwrap();
    let s = prepared(&mut a, 2);
    a.install(s, Some(stored(saved(2)))).unwrap();
    let actors = a.residents.actors.len();
    MID_TICK_SESSION.with(|slot| slot.set(Some(s)));
    set_dispatch_hook(Some(activate_during));
    a.advance_tick(TickBudget::full()).unwrap();
    set_dispatch_hook(None);
    assert_eq!(
        RETIRE_DURING.with(|slot| slot.take()),
        Some(Err(ServerError::InvalidState {
            phase: ServerPhase::Running
        }))
    );
    assert_eq!(a.sessions[&s].phase, SessionPhase::Prepared);
    assert!(!a.residents.player_slots.contains_key(&s));
    assert_eq!(a.residents.actors.len(), actors);
    assert!(!a.source_players.entries.contains_key(&s));
    assert!(a.tick_failure.is_none());
    a.activate(s).unwrap();
    assert_eq!(a.sessions[&s].phase, SessionPhase::Active);
}
/// A slot index that no longer names the retiring player's actor is a
/// hard invariant failure, never a silent skip.
#[test]
fn retire_refuses_a_mismatched_player_slot() {
    let (mut a, s) = fixture();
    let other = register(&mut a, 2, Some(saved(2)));
    a.advance_tick(TickBudget::full()).unwrap();
    let slot = a.residents.player_slots[&s];
    let wrong = a.residents.player_slots[&other];
    a.residents.player_slots.insert(s, wrong);
    let error = ServerError::Internal {
        invariant: "retired player slot",
    };
    assert_eq!(a.retire(s, CloseReason::PeerGone), Err(error));
    assert_eq!(a.tick_failure, Some(error));
    assert_ne!(a.sessions[&s].phase, SessionPhase::Retired);
    assert_eq!(a.residents.actors.len(), 2);
    assert_eq!(a.residents.actors[slot].key, ActorKey::Player(s));
}
fn panic_during(_: &mut TickContext<'_>) -> Result<(), ServerError> {
    panic!("tick unwinds while the residents are borrowed");
}
/// The guard flag is scoped to the resident borrow, so a tick that panics
/// while borrowing clears it and membership changes work again after.
#[test]
fn panicking_tick_clears_the_membership_guard() {
    let (mut a, s) = fixture();
    a.advance_tick(TickBudget::full()).unwrap();
    set_dispatch_hook(Some(panic_during));
    let result = a.advance_tick(TickBudget::full());
    set_dispatch_hook(None);
    assert!(result.is_err());
    assert!(!a.tick_running);
    assert!(a.residents.player_slots.contains_key(&s));
    a.retire(s, CloseReason::PeerGone).unwrap();
    assert!(a.residents.actors.is_empty());
}
#[test]
fn boundary_retirement_prunes_book_and_resident_actor() {
    let (mut a, s) = fixture();
    a.advance_tick(TickBudget::full()).unwrap();
    a.retire(s, CloseReason::PeerGone).unwrap();
    a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(a.sessions[&s].phase, SessionPhase::Retired);
    assert!(a.source_players.entries.is_empty());
    assert!(
        a.residents
            .actors
            .iter()
            .all(|actor| actor.key != ActorKey::Player(s))
    );
}
#[test]
fn manual_session_actual_final_restores_once_without_delivery() {
    let (mut a, s) = fixture();
    offer(&mut a, key(Dimension::OVERWORLD, 0, 0), 0);
    let tick = a.next_tick();
    let frames = a.sessions[&s].outbox.len();
    a.begin_close();
    assert_eq!(a.run_final(&mut AuthoritativeFinalReducer).unwrap(), tick);
    assert_eq!(a.next_tick(), tick + 1);
    assert_eq!(a.sessions[&s].outbox.len(), frames);
    assert_eq!(player(&a, s).lifecycle, ActorLifecycle::Active);
    assert!(a.source_players.entries[&s].ever_spawned);
    assert!(format!("{:?}", a.source_players.entries[&s].restore).contains("completed: true"));
    assert!(!a.residents.runtimes[&ActorKey::Player(s)].reset);
    assert_eq!(
        a.run_final(&mut AuthoritativeFinalReducer),
        Err(ServerError::InvalidState {
            phase: ServerPhase::Closing
        })
    );
    assert_eq!(a.next_tick(), tick + 1);
}
// Actual acquisition qualifies successful scans; subsequent preparation is off tick.
fn ctx_fixture(two: bool) -> (AuthorityState, SessionKey, Option<SessionKey>) {
    let (mut a, s) = fixture();
    let other = two.then(|| register(&mut a, 2, Some(saved(2))));
    offer(&mut a, key(Dimension::OVERWORLD, 0, 0), 0);
    a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(player(&a, s).lifecycle, ActorLifecycle::Active);
    assert!(a.source_players.entries[&s].ever_spawned);
    assert!(
        a.source_players.entries[&s]
            .restore
            .player_reset_anchor()
            .is_ok()
    );
    let slot = a.residents.player_slots[&s];
    let actor = &mut a.residents.actors[slot];
    actor.dimension = Dimension::DEPTHS;
    actor.motion = MotionState::new(domain::MotionStateParts {
        position: domain::FiniteVec3::try_new([6., 90., 7.]).unwrap(),
        velocity: domain::FiniteVec3::try_new([1., 2., 3.]).unwrap(),
        on_ground: true,
    });
    actor.look = domain::LookAngles::try_new(0.1, 0.2).unwrap();
    actor.survival = ctx_survival(7, 9, 3);
    let r = a.residents.runtimes.get_mut(&ActorKey::Player(s)).unwrap();
    r.controls = Some(domain::PlayerControl::new(domain::PlayerControlParts {
        movement: domain::Movement {
            move_x: 1,
            move_z: -1,
            jump: true,
        },
        look: actor.look,
        actions: domain::HeldActions {
            primary: true,
            eating: true,
            sprinting: true,
            sneaking: true,
        },
    }));
    r.reset = true;
    r.has_view = true;
    r.attack_cooldown = 11;
    r.hurt_cooldown = 12;
    r.burn_cooldown = 13;
    r.oxygen = 3;
    r.peak_y = 90.;
    r.exhaustion_milli = 250;
    r.saturation_milli = 9000;
    r.since_damage_ticks = 17;
    r.drown_ticks = 18;
    r.starvation_ticks = 19;
    r.eating = Some(EatingProgress {
        slot: HotbarSlot::new(2).unwrap(),
        item: 5,
        ticks: 6,
    });
    r.bow = Some(BowProgress {
        slot: HotbarSlot::new(3).unwrap(),
        ticks: 8,
    });
    r.aux = ActorAux::Player {
        respawn: Some((Dimension::DEPTHS, BlockPos::new(-1, 2, 0))),
        workbench: Some(BlockPos::new(2, 3, 4)),
    };
    (a, s, other)
}
fn ctx_survival(health: u8, hunger: u8, oxygen: u16) -> domain::SurvivalState {
    domain::SurvivalState::try_new(domain::SurvivalStateParts {
        health,
        oxygen,
        hunger,
        saturation_zero: false,
        armor_points: 4,
    })
    .unwrap()
}
fn ctx_expected(c: &TickContext<'_>, s: SessionKey) -> (ActorRecord, ActorRuntime) {
    let mut actor = c.actors[c.player_slots[&s]].clone();
    let mut runtime = c.runtimes[&ActorKey::Player(s)].clone();
    actor.lifecycle = ActorLifecycle::Pending;
    actor.motion = MotionState::new(domain::MotionStateParts {
        position: domain::FiniteVec3::try_new([32.5, 321., 0.5]).unwrap(),
        velocity: domain::FiniteVec3::try_new([0.; 3]).unwrap(),
        on_ground: false,
    });
    actor.survival = ctx_survival(actor.survival.health(), actor.survival.hunger(), 300);
    runtime.controls = None;
    runtime.reset = false;
    runtime.attack_cooldown = 0;
    runtime.hurt_cooldown = 0;
    runtime.oxygen = 300;
    runtime.peak_y = 321.;
    runtime.drown_ticks = 0;
    runtime.eating = None;
    runtime.bow = None;
    (actor, runtime)
}
fn ctx_assert_pair(c: &TickContext<'_>, s: SessionKey, want: &(ActorRecord, ActorRuntime)) {
    assert_eq!(
        (
            &c.actors[c.player_slots[&s]],
            &c.runtimes[&ActorKey::Player(s)]
        ),
        (&want.0, &want.1)
    );
}
fn ctx_seed_transients(c: &mut TickContext<'_>, sessions: &[SessionKey]) {
    for &s in sessions {
        let actor = ActorKey::Player(s);
        c.mining.insert(
            actor,
            MiningProgress {
                actor,
                dimension: Dimension::DEPTHS,
                target: BlockPos::new(2, 3, 4),
                observed_block: 1,
                tool_slot: HotbarSlot::new(3).unwrap(),
                tool: storage::ItemStack::default(),
                elapsed: 2,
                required: 9,
                last_tick: 7,
            },
        );
        c.sleeping.insert(s);
        c.suppressed_mining.insert(actor);
    }
}
fn ctx_snapshot(c: &TickContext<'_>) -> String {
    format!(
        "{:?}",
        (
            (&c.actors, &c.player_slots, &c.runtimes, &c.inventories),
            (
                &c.mining,
                &c.sleeping,
                &c.suppressed_mining,
                &c.sleep_record,
                c.sleep_record_touched
            ),
            (
                &c.viewers,
                &c.charges,
                &c.pre_step,
                &c.damage_intents,
                &c.events
            ),
            (
                c.spent_commands,
                c.spent_fluid,
                c.spent_rescan,
                c.spent_farmland_checks,
                c.spent_farmland_reads,
                c.spent_effects,
                c.spent_snapshot_chunks,
                c.spent_snapshot_bytes
            ),
            (
                c.authority
                    .sessions
                    .iter()
                    .map(|(key, record)| (
                        *key,
                        record.player_id,
                        &record.display_name,
                        record.phase,
                        record.last_applied_sequence,
                        record.last_input_sequence,
                        record.next_arrival,
                        &record.body,
                        record.loaded_current,
                        &record.outbox,
                        record.outbox_closed
                    ))
                    .collect::<Vec<_>>(),
                c.authority.source_player_radius,
                c.authority.phase,
                &c.authority.tick_failure
            ),
        )
    )
}
fn ctx_refuse(
    c: &mut TickContext<'_>,
    s: SessionKey,
    scan: &super::super::pending_restore::PendingRestore,
    error: ServerError,
) {
    let before = ctx_snapshot(c);
    let scan_before = format!("{scan:?}");
    assert_eq!(c.begin_source_player_reset(s, scan), Err(error));
    assert_eq!(ctx_snapshot(c), before);
    assert_eq!(format!("{scan:?}"), scan_before);
}
fn ctx_error() -> ServerError {
    ServerError::InvalidInput {
        field: "source_player_reset",
    }
}
#[test]
fn ctx_reset_recovery_preserves_durable_owners() {
    let (mut a, s, _) = ctx_fixture(false);
    let book = std::mem::take(&mut a.source_players);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    let want = ctx_expected(&c, s);
    let inventories = c.inventories.clone();
    c.begin_source_player_reset(s, &book.entries[&s].restore)
        .unwrap();
    ctx_assert_pair(&c, s, &want);
    assert_eq!(c.inventories, inventories);
}
#[test]
fn ctx_reset_death_prepared_pair_reuses_mapping() {
    let (mut a, s, _) = ctx_fixture(false);
    // Prepared death caller fills survival before the common context operation.
    a.residents.actors[a.residents.player_slots[&s]].survival = ctx_survival(20, 20, 3);
    let r = a.residents.runtimes.get_mut(&ActorKey::Player(s)).unwrap();
    r.saturation_milli = 5000;
    r.exhaustion_milli = 0;
    r.since_damage_ticks = 0;
    r.starvation_ticks = 0;
    let book = std::mem::take(&mut a.source_players);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    let want = ctx_expected(&c, s);
    let inventories = c.inventories.clone();
    c.begin_source_player_reset(s, &book.entries[&s].restore)
        .unwrap();
    ctx_assert_pair(&c, s, &want);
    assert_eq!(c.inventories, inventories);
}
#[test]
fn ctx_reset_clears_only_owned_transients() {
    let (mut a, s, other) = ctx_fixture(true);
    let other = other.unwrap();
    let book = std::mem::take(&mut a.source_players);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    ctx_seed_transients(&mut c, &[s, other]);
    c.sleep_record = SleepState::try_new(
        vec![
            (s, Dimension::DEPTHS, BlockPos::new(-1, 2, 0)),
            (other, Dimension::OVERWORLD, BlockPos::new(2, 3, 4)),
        ],
        55,
        Some(66),
    )
    .unwrap();
    let reference =
        ContainerRef::try_new(ChunkPos::new(0, 0), domain::ContainerKind::Chest, 0, 1).unwrap();
    c.viewers.insert(s, ViewLease::new(s, reference));
    c.viewers.insert(other, ViewLease::new(other, reference));
    let want = ctx_expected(&c, s);
    let before = (
        c.actors.clone(),
        c.runtimes.clone(),
        c.inventories.clone(),
        c.mining.clone(),
        c.sleeping.clone(),
        c.suppressed_mining.clone(),
        c.sleep_record.clone(),
        c.sleep_record_touched,
        c.viewers.clone(),
    );
    c.begin_source_player_reset(s, &book.entries[&s].restore)
        .unwrap();
    ctx_assert_pair(&c, s, &want);
    let mut expected_actors = before.0;
    expected_actors[c.player_slots[&s]] = want.0;
    let mut expected_runtimes = before.1;
    expected_runtimes.insert(ActorKey::Player(s), want.1);
    let mut mining = before.3;
    mining.remove(&ActorKey::Player(s));
    let mut sleeping = before.4;
    sleeping.remove(&s);
    let mut suppressed = before.5;
    suppressed.remove(&ActorKey::Player(s));
    assert_eq!(
        (
            c.actors.clone(),
            c.runtimes.clone(),
            c.inventories.clone(),
            c.mining.clone(),
            c.sleeping.clone(),
            c.suppressed_mining.clone(),
            c.sleep_record.clone(),
            c.sleep_record_touched,
            c.viewers.clone()
        ),
        (
            expected_actors,
            expected_runtimes,
            before.2,
            mining,
            sleeping,
            suppressed,
            before.6,
            before.7,
            before.8
        )
    );
}
#[test]
fn ctx_reset_preserves_earned_charges_and_input_ack() {
    let (mut a, s, other) = ctx_fixture(true);
    let other = other.unwrap();
    a.sessions.get_mut(&s).unwrap().last_input_sequence = 3;
    let book = std::mem::take(&mut a.source_players);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    // Prepared receipts do not qualify actual mining or late action producers.
    c.charges = vec![
        (ActorKey::Player(s), ActionKind::Till),
        (ActorKey::Player(s), ActionKind::Mining),
        (ActorKey::Player(other), ActionKind::Mining),
        (ActorKey::Player(s), ActionKind::Melee),
        (ActorKey::Player(other), ActionKind::Melee),
    ];
    c.damage_intents.push(DamageIntent {
        source: ActorKey::Player(other),
        target: ActorKey::Player(s),
        dimension: Dimension::DEPTHS,
        amount: 2,
        cause: DamageCause::Melee,
        projectile: None,
        tick: 7,
    });
    let want = ctx_expected(&c, s);
    let before = (
        c.charges.clone(),
        c.pre_step.clone(),
        c.damage_intents.clone(),
        c.events.clone(),
        c.spent_commands,
        c.spent_fluid,
        c.spent_rescan,
        c.spent_farmland_checks,
        c.spent_farmland_reads,
        c.spent_effects,
        c.spent_snapshot_chunks,
        c.spent_snapshot_bytes,
    );
    c.begin_source_player_reset(s, &book.entries[&s].restore)
        .unwrap();
    ctx_assert_pair(&c, s, &want);
    assert_eq!(c.authority.sessions[&s].last_input_sequence, 3);
    assert_eq!(
        (
            c.charges.clone(),
            c.pre_step.clone(),
            c.damage_intents.clone(),
            c.events.clone(),
            c.spent_commands,
            c.spent_fluid,
            c.spent_rescan,
            c.spent_farmland_checks,
            c.spent_farmland_reads,
            c.spent_effects,
            c.spent_snapshot_chunks,
            c.spent_snapshot_bytes
        ),
        before
    );
}
fn ctx_add_allocations(a: &mut AuthorityState, s: SessionKey) {
    let ActorBody::Player(body) = &mut a.residents.actors[a.residents.player_slots[&s]].body
    else {
        unreachable!()
    };
    let mut name = String::with_capacity(65536);
    name.push_str("Ada");
    body.display_name = name;
    let mut revisions = Vec::with_capacity(65536);
    revisions.extend((0..9).map(|n| (key(Dimension::DEPTHS, n, -n), n as u64)));
    let mut waypoints = Vec::with_capacity(65536);
    waypoints.extend((0..17).map(|n| BlockPos::new(n, 64, -n)));
    a.residents
        .runtimes
        .get_mut(&ActorKey::Player(s))
        .unwrap()
        .path = Some(PathState {
        generation: 7,
        target: BlockPos::new(1, 2, 3),
        revisions,
        waypoints,
        cursor: 2,
        next_repath_tick: 900,
    });
}
fn ctx_allocations(
    actor: &ActorRecord,
    r: &ActorRuntime,
) -> (
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
) {
    let ActorBody::Player(body) = &actor.body else {
        unreachable!()
    };
    let p = r.path.as_ref().unwrap();
    (
        body.display_name.as_ptr() as usize,
        body.display_name.len(),
        body.display_name.capacity(),
        p.revisions.as_ptr() as usize,
        p.revisions.len(),
        p.revisions.capacity(),
        p.waypoints.as_ptr() as usize,
        p.waypoints.len(),
        p.waypoints.capacity(),
    )
}
fn ctx_book_snapshot(book: &SourcePlayerBook, s: SessionKey) -> String {
    let entry = &book.entries[&s];
    format!(
        "{:p}/{:?}/{:?}/{:?}",
        entry,
        entry.restore.pending_keys(),
        entry.restore,
        entry.ever_spawned
    )
}
#[test]
fn ctx_reset_preserves_public_allocations_and_book_scan() {
    let (mut a, s, _) = ctx_fixture(false);
    ctx_add_allocations(&mut a, s);
    let book = std::mem::take(&mut a.source_players);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    let want = ctx_expected(&c, s);
    let allocations = ctx_allocations(
        &c.actors[c.player_slots[&s]],
        &c.runtimes[&ActorKey::Player(s)],
    );
    let scan = ctx_book_snapshot(&book, s);
    c.begin_source_player_reset(s, &book.entries[&s].restore)
        .unwrap();
    ctx_assert_pair(&c, s, &want);
    assert_eq!(
        ctx_allocations(
            &c.actors[c.player_slots[&s]],
            &c.runtimes[&ActorKey::Player(s)]
        ),
        allocations
    );
    assert_eq!(ctx_book_snapshot(&book, s), scan);
}
#[test]
fn ctx_reset_rejects_disabled_or_retired_owner() {
    for case in 0..3 {
        let (mut a, s, other) = ctx_fixture(true);
        let other = other.unwrap();
        match case {
            0 => a.source_player_radius = None,
            1 => {
                a.sessions.remove(&s);
            }
            2 => a.sessions.get_mut(&s).unwrap().phase = SessionPhase::Retired,
            _ => unreachable!(),
        }
        let book = std::mem::take(&mut a.source_players);
        let before_book = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_seed_transients(&mut c, &[s, other]);
        ctx_refuse(&mut c, s, &book.entries[&s].restore, ctx_error());
        assert_eq!(ctx_book_snapshot(&book, s), before_book);
    }
}
#[test]
fn ctx_reset_rejects_missing_or_mismatched_pair() {
    for case in 0..10 {
        let (mut a, s, other) = ctx_fixture(true);
        let other = other.unwrap();
        let book = std::mem::take(&mut a.source_players);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_seed_transients(&mut c, &[s, other]);
        let slot = c.player_slots[&s];
        match case {
            0 => {
                c.player_slots.remove(&s);
            }
            1 => {
                c.player_slots.insert(s, c.actors.len());
            }
            2 => c.actors[slot].key = ActorKey::Player(other),
            3 => {
                c.runtimes.remove(&ActorKey::Player(s));
            }
            4 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().key = ActorKey::Player(other)
            }
            5 => {
                c.actors[slot].body = ActorBody::Passive(storage::PassiveMob {
                    id: 1,
                    dimension: 0,
                    position: [0., 64., 0.],
                    velocity: [0.; 3],
                    on_ground: true,
                    yaw: 0.,
                    health: 7,
                })
            }
            6 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().aux = ActorAux::Hostile {
                    distant_ticks: 1,
                    shoot_cooldown: 2,
                    fresh: true,
                }
            }
            7 => c.actors[slot].lifecycle = ActorLifecycle::Pending,
            8 => c.actors[slot].lifecycle = ActorLifecycle::Respawning,
            9 => c.actors[slot].lifecycle = ActorLifecycle::Dead,
            _ => unreachable!(),
        }
        let incomplete = ctx_scan(super::super::pending_restore::RestoreKind::Player, false);
        let scan = if case == 4 {
            &incomplete
        } else {
            &book.entries[&s].restore
        };
        let before_book = ctx_book_snapshot(&book, s);
        ctx_refuse(&mut c, s, scan, ctx_error());
        assert_eq!(ctx_book_snapshot(&book, s), before_book);
    }
}
// AIR/Ready is used only to construct scan-kind guard doubles.
struct ContextAirReady;
impl super::super::actor_placement::PlacementWorld for ContextAirReady {
    fn ready_revision(&self, k: ChunkKey) -> Option<u64> {
        (k == key(Dimension::OVERWORLD, 0, 0)).then_some(9)
    }
    fn block_at(&self, dimension: Dimension, pos: BlockPos) -> Option<u16> {
        self.ready_revision(key(dimension, pos.x() >> 4, pos.z() >> 4))?;
        Some(0)
    }
}
fn ctx_scan(
    kind: super::super::pending_restore::RestoreKind,
    complete: bool,
) -> super::super::pending_restore::PendingRestore {
    use super::super::pending_restore::{PendingRestore, RestoreKind, RestoreProgress};
    let mut scan = PendingRestore::try_new(
        kind,
        Dimension::DEPTHS,
        ChunkPos::new(2, 0),
        if kind == RestoreKind::Companion {
            16
        } else {
            1
        },
        vec![super::super::actor_placement::RestoreCandidate {
            dimension: Dimension::OVERWORLD,
            position: [8.5, 65., 8.5],
            require_support: false,
        }],
    )
    .unwrap();
    if complete {
        assert!(matches!(
            scan.advance(&ContextAirReady, 1.62).unwrap(),
            RestoreProgress::Activated(_)
        ));
    }
    scan
}
#[test]
fn ctx_reset_rejects_incomplete_or_companion_scan() {
    use super::super::pending_restore::RestoreKind;
    for scan in [
        ctx_scan(RestoreKind::Player, false),
        ctx_scan(RestoreKind::Companion, true),
    ] {
        let (mut a, s, other) = ctx_fixture(true);
        let book = std::mem::take(&mut a.source_players);
        let before_book = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_seed_transients(&mut c, &[s, other.unwrap()]);
        ctx_refuse(
            &mut c,
            s,
            &scan,
            ServerError::InvalidInput {
                field: "restore_restart",
            },
        );
        assert_eq!(ctx_book_snapshot(&book, s), before_book);
    }
}
#[test]
fn ctx_reset_health_and_closed_guard_precedence() {
    for case in 0..4 {
        let (mut a, s, _) = ctx_fixture(false);
        let failure = ServerError::Internal {
            invariant: "retained context failure",
        };
        match case {
            0 => {
                a.tick_failure = Some(failure);
                a.phase = ServerPhase::Closed;
            }
            1 => {
                a.tick_failure = Some(failure);
                a.source_player_radius = None;
            }
            2 => {
                a.phase = ServerPhase::Closed;
                a.residents.player_slots.remove(&s);
            }
            3 => a.phase = ServerPhase::Closing,
            _ => unreachable!(),
        }
        let book = std::mem::take(&mut a.source_players);
        let before_book = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_seed_transients(&mut c, &[s]);
        if case == 3 {
            let want = ctx_expected(&c, s);
            c.begin_source_player_reset(s, &book.entries[&s].restore)
                .unwrap();
            ctx_assert_pair(&c, s, &want);
            assert!(!c.mining.contains_key(&ActorKey::Player(s)));
            assert!(!c.sleeping.contains(&s));
            assert!(!c.suppressed_mining.contains(&ActorKey::Player(s)));
        } else {
            ctx_refuse(
                &mut c,
                s,
                &book.entries[&s].restore,
                if case < 2 {
                    failure
                } else {
                    ServerError::InvalidState {
                        phase: ServerPhase::Closed,
                    }
                },
            );
        }
        assert_eq!(ctx_book_snapshot(&book, s), before_book);
    }
}
#[test]
fn ctx_reset_partial_mutation_returns_after_context_drop() {
    let (mut a, s, other) = ctx_fixture(true);
    let other = other.unwrap();
    ctx_add_allocations(&mut a, s);
    let book = std::mem::take(&mut a.source_players);
    let book_before = ctx_book_snapshot(&book, s);
    let allocations =
        ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]);
    let other_pair = (
        player(&a, other).clone(),
        a.residents.runtimes[&ActorKey::Player(other)].clone(),
    );
    let inventories = a.residents.inventories.clone();
    let want;
    let other_mining;
    {
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_seed_transients(&mut c, &[s, other]);
        other_mining = c.mining[&ActorKey::Player(other)].clone();
        want = ctx_expected(&c, s);
        c.begin_source_player_reset(s, &book.entries[&s].restore)
            .unwrap();
        // Deliberately drop the resident loan without commit or publication.
    }
    a.source_players = book;
    assert_eq!(
        (player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]),
        (&want.0, &want.1)
    );
    assert_eq!(
        (
            player(&a, other),
            &a.residents.runtimes[&ActorKey::Player(other)]
        ),
        (&other_pair.0, &other_pair.1)
    );
    assert!(!a.residents.mining.contains_key(&ActorKey::Player(s)));
    assert!(!a.residents.sleeping.contains(&s));
    assert_eq!(a.residents.mining[&ActorKey::Player(other)], other_mining);
    assert!(a.residents.sleeping.contains(&other));
    assert_eq!(a.residents.inventories, inventories);
    assert_eq!(
        ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]),
        allocations
    );
    assert_eq!(ctx_book_snapshot(&a.source_players, s), book_before);
}
// These checked preparations are off tick; Ready AIR came from the actual fixture.
fn ctx_recovery_pose(
    a: &mut AuthorityState,
    s: SessionKey,
    dimension: Dimension,
    position: [f32; 3],
) {
    let actor = &mut a.residents.actors[a.residents.player_slots[&s]];
    actor.dimension = dimension;
    actor.motion = MotionState::new(domain::MotionStateParts {
        position: domain::FiniteVec3::try_new(position).unwrap(),
        velocity: actor.motion.velocity(),
        on_ground: actor.motion.on_ground(),
    });
    a.residents
        .runtimes
        .get_mut(&ActorKey::Player(s))
        .unwrap()
        .reset = false;
}
fn ctx_recovery_stone(c: &mut TickContext<'_>, x: i32, ys: std::ops::RangeInclusive<i32>) {
    for y in ys {
        let observed = c
            .read()
            .observation(Dimension::OVERWORLD, BlockPos::new(x, y, 8))
            .unwrap();
        assert_eq!(observed.block, 0);
        c.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(observed, 2).unwrap()],
            )
            .unwrap();
    }
}
fn ctx_recovery_restart(book: &SourcePlayerBook, s: SessionKey, dimension: Dimension) {
    let entry = &book.entries[&s];
    assert!(entry.ever_spawned);
    assert_eq!(
        entry.restore.player_reset_anchor(),
        Err(ServerError::InvalidInput {
            field: "restore_restart"
        })
    );
    assert!(entry.restore.pending_keys().contains(&key(dimension, 2, 0)));
}
#[test]
fn ctx_recover_below_world_restarts_same_captured_scan() {
    let (mut a, s, other) = ctx_fixture(true);
    let other = other.unwrap();
    ctx_add_allocations(&mut a, s);
    ctx_recovery_pose(&mut a, s, Dimension::DEPTHS, [6., -80.0625, 7.]);
    a.sessions.get_mut(&s).unwrap().last_input_sequence = 3;
    let mut book = std::mem::take(&mut a.source_players);
    let allocations =
        ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]);
    let want;
    {
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_seed_transients(&mut c, &[s, other]);
        c.charges.push((ActorKey::Player(s), ActionKind::Mining));
        let retained = (
            c.pre_step.clone(),
            c.inventories.clone(),
            c.charges.clone(),
            c.viewers.clone(),
        );
        let other_pair = (
            c.actors[c.player_slots[&other]].clone(),
            c.runtimes[&ActorKey::Player(other)].clone(),
        );
        want = ctx_expected(&c, s);
        assert_eq!(
            super::super::source_player_restore::recover(&mut book, &mut c, s),
            Ok(true)
        );
        ctx_assert_pair(&c, s, &want);
        assert_eq!(
            (
                c.pre_step.clone(),
                c.inventories.clone(),
                c.charges.clone(),
                c.viewers.clone()
            ),
            retained
        );
        ctx_assert_pair(&c, other, &other_pair);
        assert!(
            !c.mining.contains_key(&ActorKey::Player(s))
                && !c.sleeping.contains(&s)
                && !c.suppressed_mining.contains(&ActorKey::Player(s))
        );
        assert!(
            c.mining.contains_key(&ActorKey::Player(other))
                && c.sleeping.contains(&other)
                && c.suppressed_mining.contains(&ActorKey::Player(other))
        );
        assert_eq!(c.authority.sessions[&s].last_input_sequence, 3);
        ctx_recovery_restart(&book, s, Dimension::DEPTHS);
        // Deliberately return mapped residents through Drop without commit.
    }
    a.source_players = book;
    assert_eq!(
        (player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]),
        (&want.0, &want.1)
    );
    assert_eq!(
        ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]),
        allocations
    );
    ctx_recovery_restart(&a.source_players, s, Dimension::DEPTHS);
    let (mut a, s, _) = ctx_fixture(false);
    ctx_recovery_pose(&mut a, s, Dimension::OVERWORLD, [8.5, -80., 8.5]);
    let mut book = std::mem::take(&mut a.source_players);
    let before_book = ctx_book_snapshot(&book, s);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    let before = ctx_snapshot(&c);
    assert_eq!(
        super::super::source_player_restore::recover(&mut book, &mut c, s),
        Ok(false)
    );
    assert_eq!(ctx_snapshot(&c), before);
    assert_eq!(ctx_book_snapshot(&book, s), before_book);
}
#[test]
fn ctx_recover_lifts_first_free_sixteenth_and_rebases_pre_step() {
    for y in [64.75, 64.] {
        let (mut a, s, _) = ctx_fixture(false);
        ctx_add_allocations(&mut a, s);
        ctx_recovery_pose(&mut a, s, Dimension::OVERWORLD, [8.5, y, 8.5]);
        let mut book = std::mem::take(&mut a.source_players);
        let before_book = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_recovery_stone(&mut c, 8, 64..=64);
        ctx_seed_transients(&mut c, &[s]);
        let slot = c.player_slots[&s];
        let allocations = ctx_allocations(&c.actors[slot], &c.runtimes[&ActorKey::Player(s)]);
        let mut want = (
            c.actors[slot].clone(),
            c.runtimes[&ActorKey::Player(s)].clone(),
        );
        want.0.motion = MotionState::new(domain::MotionStateParts {
            position: domain::FiniteVec3::try_new([8.5, 65., 8.5]).unwrap(),
            velocity: want.0.motion.velocity(),
            on_ground: want.0.motion.on_ground(),
        });
        let before = ctx_snapshot(&c);
        assert_eq!(
            super::super::source_player_restore::recover(&mut book, &mut c, s),
            Ok(false)
        );
        ctx_assert_pair(&c, s, &want);
        assert_eq!(c.pre_step[&ActorKey::Player(s)], want.0.motion);
        assert_eq!(
            ctx_allocations(&c.actors[slot], &c.runtimes[&ActorKey::Player(s)]),
            allocations
        );
        assert_eq!(ctx_book_snapshot(&book, s), before_book);
        // Restore only the two expected differences to compare every other owned value.
        c.actors[slot].motion = MotionState::new(domain::MotionStateParts {
            position: domain::FiniteVec3::try_new([8.5, y, 8.5]).unwrap(),
            velocity: want.0.motion.velocity(),
            on_ground: want.0.motion.on_ground(),
        });
        *c.pre_step.get_mut(&ActorKey::Player(s)).unwrap() = c.actors[slot].motion;
        assert_eq!(ctx_snapshot(&c), before);
    }
}
#[test]
fn ctx_recover_all_sixteenths_blocked_enter_pending() {
    let (mut a, s, _) = ctx_fixture(false);
    ctx_recovery_pose(&mut a, s, Dimension::OVERWORLD, [8.5, 64.75, 8.5]);
    let mut book = std::mem::take(&mut a.source_players);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    ctx_recovery_stone(&mut c, 8, 64..=67);
    let want = ctx_expected(&c, s);
    assert_eq!(
        super::super::source_player_restore::recover(&mut book, &mut c, s),
        Ok(true)
    );
    ctx_assert_pair(&c, s, &want);
    ctx_recovery_restart(&book, s, Dimension::OVERWORLD);
}
#[test]
fn ctx_recover_unknown_stops_initial_and_later_attempts() {
    for blocked in [false, true] {
        let (mut a, s, _) = ctx_fixture(false);
        ctx_recovery_pose(&mut a, s, Dimension::OVERWORLD, [15.85, 64.75, 8.5]);
        let mut book = std::mem::take(&mut a.source_players);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        if blocked {
            ctx_recovery_stone(&mut c, 15, 64..=64);
        }
        let space = super::super::actor_placement::body_space(
            &c.read(),
            Dimension::OVERWORLD,
            [15.85, 64.75, 8.5],
        )
        .unwrap();
        assert_eq!(space.ready, blocked);
        assert!(!space.free);
        let want = ctx_expected(&c, s);
        assert_eq!(
            super::super::source_player_restore::recover(&mut book, &mut c, s),
            Ok(true)
        );
        ctx_assert_pair(&c, s, &want);
        ctx_recovery_restart(&book, s, Dimension::OVERWORLD);
    }
}
#[test]
fn ctx_recover_free_inactive_and_absent_book_are_quiet() {
    for case in 0..8 {
        let (mut a, s, _) = ctx_fixture(false);
        ctx_recovery_pose(&mut a, s, Dimension::OVERWORLD, [8.5, 65., 8.5]);
        match case {
            1 => {
                a.residents.actors[a.residents.player_slots[&s]].lifecycle =
                    ActorLifecycle::Pending
            }
            2 => {
                a.residents.actors[a.residents.player_slots[&s]].lifecycle =
                    ActorLifecycle::Respawning
            }
            3 => {
                a.residents.actors[a.residents.player_slots[&s]].lifecycle =
                    ActorLifecycle::Dead
            }
            4 => {
                a.source_players.entries.remove(&s);
            }
            5 => a.sessions.get_mut(&s).unwrap().phase = SessionPhase::Retired,
            6 => {
                a.source_player_radius = None;
                a.source_players.entries.clear();
            }
            7 => {
                a.sessions.get_mut(&s).unwrap().phase = SessionPhase::Retired;
                a.residents.player_slots.remove(&s);
            }
            _ => {}
        }
        let mut book = std::mem::take(&mut a.source_players);
        let before_book = format!(
            "{:?}",
            book.entries
                .iter()
                .map(|(s, e)| (*s, format!("{:?}", e.restore), e.ever_spawned))
                .collect::<Vec<_>>()
        );
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        let before = ctx_snapshot(&c);
        assert_eq!(
            super::super::source_player_restore::recover(&mut book, &mut c, s),
            Ok(false)
        );
        assert_eq!(ctx_snapshot(&c), before);
        assert_eq!(
            format!(
                "{:?}",
                book.entries
                    .iter()
                    .map(|(s, e)| (*s, format!("{:?}", e.restore), e.ever_spawned))
                    .collect::<Vec<_>>()
            ),
            before_book
        );
    }
}
#[test]
fn ctx_recover_refusals_preserve_owned_state() {
    for case in 0..14 {
        let (mut a, s, other) = ctx_fixture(true);
        let other = other.unwrap();
        ctx_recovery_pose(&mut a, s, Dimension::OVERWORLD, [8.5, 64.75, 8.5]);
        let failure = ServerError::Internal {
            invariant: "retained context failure",
        };
        if case == 0 {
            a.tick_failure = Some(failure);
            a.phase = ServerPhase::Closed;
        }
        if case == 1 {
            a.phase = ServerPhase::Closed;
        }
        if case == 2 {
            a.source_player_radius = None;
        }
        let mut book = std::mem::take(&mut a.source_players);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_seed_transients(&mut c, &[s, other]);
        let slot = c.player_slots[&s];
        match case {
            3 => {
                c.player_slots.remove(&s);
            }
            4 => {
                c.player_slots.insert(s, c.actors.len());
            }
            5 => c.actors[slot].key = ActorKey::Player(other),
            7 => {
                c.runtimes.remove(&ActorKey::Player(s));
            }
            8 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().key = ActorKey::Player(other);
                book.entries.get_mut(&s).unwrap().restore =
                    ctx_scan(super::super::pending_restore::RestoreKind::Player, false);
            }
            9 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().aux = ActorAux::Hostile {
                    distant_ticks: 1,
                    shoot_cooldown: 2,
                    fresh: true,
                }
            }
            10 => {
                book.entries.get_mut(&s).unwrap().restore =
                    ctx_scan(super::super::pending_restore::RestoreKind::Player, false)
            }
            11 => book.entries.get_mut(&s).unwrap().ever_spawned = false,
            12 => {
                c.actors[slot].motion = MotionState::new(domain::MotionStateParts {
                    position: domain::FiniteVec3::try_new([1e30, 65., 8.5]).unwrap(),
                    velocity: c.actors[slot].motion.velocity(),
                    on_ground: true,
                })
            }
            13 => {
                ctx_recovery_stone(&mut c, 8, 64..=64);
                c.pre_step.remove(&ActorKey::Player(s));
            }
            _ => {}
        }
        if case == 6 {
            c.actors[slot].body = ActorBody::Passive(storage::PassiveMob {
                id: 1,
                dimension: 0,
                position: [0., 64., 0.],
                velocity: [0.; 3],
                on_ground: true,
                yaw: 0.,
                health: 7,
            });
        }
        let expected = match case {
            0 => failure,
            1 => ServerError::InvalidState {
                phase: ServerPhase::Closed,
            },
            10 => ServerError::InvalidInput {
                field: "restore_restart",
            },
            11 => ServerError::Internal {
                invariant: "source player registration",
            },
            12 => ServerError::InvalidInput {
                field: "actor_geometry",
            },
            13 => ServerError::Internal {
                invariant: "source player recovery",
            },
            _ => ctx_error(),
        };
        let before = ctx_snapshot(&c);
        let before_book = ctx_book_snapshot(&book, s);
        assert_eq!(
            super::super::source_player_restore::recover(&mut book, &mut c, s),
            Err(expected),
            "case {case}"
        );
        assert_eq!(ctx_snapshot(&c), before, "case {case}");
        assert_eq!(ctx_book_snapshot(&book, s), before_book, "case {case}");
    }
}
fn ctx_death_snapshot(c: &TickContext<'_>) -> String {
    format!(
        "{}/{:?}",
        ctx_snapshot(c),
        (
            c.drops
                .iter()
                .map(|(k, v)| (*k, v.slots, v.dirty, v.records()))
                .collect::<Vec<_>>(),
            &c.dirty_chunks,
            c.ready
                .iter()
                .map(|(k, v)| (*k, v.key, v.generation, v.revision))
                .collect::<Vec<_>>(),
            &c.environment,
        )
    )
}
fn ctx_death_zero(a: &mut AuthorityState, s: SessionKey) {
    a.residents.actors[a.residents.player_slots[&s]].survival = ctx_survival(0, 9, 3);
}
fn ctx_death_expected(c: &TickContext<'_>, s: SessionKey) -> (ActorRecord, ActorRuntime) {
    let mut want = ctx_expected(c, s);
    want.0.survival = domain::SurvivalState::try_new(domain::SurvivalStateParts {
        health: 20,
        hunger: 20,
        oxygen: 300,
        saturation_zero: false,
        armor_points: crate::rules::inventory::armor_points(
            &c.inventories[&ActorKey::Player(s)].armor,
        ),
    })
    .unwrap();
    want.1.saturation_milli = 5000;
    want.1.exhaustion_milli = 0;
    want.1.since_damage_ticks = 0;
    want.1.starvation_ticks = 0;
    want
}
fn ctx_death_result(
    dimension: Dimension,
    candidate: Option<super::super::actor_placement::RestoreCandidate>,
) -> Option<super::super::source_player_death::SourceDeathReset> {
    Some(super::super::source_player_death::SourceDeathReset {
        dimension,
        candidate,
    })
}
fn ctx_death_refuse(
    c: &mut TickContext<'_>,
    s: SessionKey,
    scan: &super::super::pending_restore::PendingRestore,
    error: ServerError,
) {
    let before = ctx_death_snapshot(c);
    let scan_before = format!("{scan:?}");
    assert_eq!(c.settle_source_player_death(s, scan), Err(error));
    assert_eq!(ctx_death_snapshot(c), before);
    assert_eq!(format!("{scan:?}"), scan_before);
}
fn ctx_death_stack(count: u8) -> storage::ItemStack {
    storage::ItemStack {
        item: 2,
        count,
        durability: 0,
    }
}
fn ctx_death_write(c: &mut TickContext<'_>, pos: BlockPos, block: u16) {
    let observed = c.read().observation(Dimension::OVERWORLD, pos).unwrap();
    c.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(observed, block).unwrap()],
        )
        .unwrap();
}
fn ctx_death_live_bed(
    c: &mut TickContext<'_>,
    s: SessionKey,
    bed: Option<(Dimension, BlockPos)>,
) {
    let ActorAux::Player { respawn, .. } =
        &mut c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().aux
    else {
        unreachable!()
    };
    *respawn = bed;
}
#[test]
fn ctx_death_mode_eligibility_is_explicit() {
    for case in 0..6 {
        let (mut a, s, _) = ctx_fixture(false);
        let book = std::mem::take(&mut a.source_players);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        let absent = SessionKey::from_raw(999).unwrap();
        match case {
            1 => c.authority.source_player_radius = None,
            2 => c.authority.sessions.get_mut(&s).unwrap().phase = SessionPhase::Retired,
            4 => c.authority.phase = ServerPhase::Closing,
            5 => {
                c.player_slots.remove(&s);
            }
            _ => {}
        }
        let before = ctx_death_snapshot(&c);
        let scan = ctx_book_snapshot(&book, s);
        assert_eq!(
            c.source_player_death_deferred(if case == 3 { absent } else { s }),
            !matches!(case, 1..=3),
            "case {case}"
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(ctx_book_snapshot(&book, s), scan);
    }
}
#[test]
fn ctx_death_healthy_inactive_are_quiet() {
    for lifecycle in [
        ActorLifecycle::Active,
        ActorLifecycle::Pending,
        ActorLifecycle::Respawning,
        ActorLifecycle::Dead,
    ] {
        let (mut a, s, _) = ctx_fixture(false);
        if lifecycle != ActorLifecycle::Active {
            ctx_death_zero(&mut a, s);
        }
        a.residents.actors[a.residents.player_slots[&s]].lifecycle = lifecycle;
        a.residents.runtimes.remove(&ActorKey::Player(s));
        let book = std::mem::take(&mut a.source_players);
        let scan = ctx_scan(super::super::pending_restore::RestoreKind::Player, false);
        let before_book = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        let before = ctx_death_snapshot(&c);
        assert_eq!(c.settle_source_player_death(s, &scan), Ok(None));
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(ctx_book_snapshot(&book, s), before_book);
    }
}
#[test]
fn ctx_death_refusals_preserve_owners() {
    for case in 0..16 {
        let (mut a, s, other) = ctx_fixture(true);
        let other = other.unwrap();
        ctx_death_zero(&mut a, s);
        let book = std::mem::take(&mut a.source_players);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_seed_transients(&mut c, &[s, other]);
        let slot = c.player_slots[&s];
        let mut incomplete = None;
        match case {
            0 => {
                c.authority.tick_failure = Some(ServerError::Disconnected);
                c.authority.phase = ServerPhase::Closed;
            }
            1 => {
                c.authority.phase = ServerPhase::Closed;
                c.actors[slot].survival = ctx_survival(7, 9, 3);
            }
            2 => c.authority.source_player_radius = None,
            3 => c.authority.sessions.get_mut(&s).unwrap().phase = SessionPhase::Retired,
            4 => {
                c.player_slots.remove(&s);
            }
            5 => {
                c.player_slots.insert(s, c.actors.len());
            }
            6 => c.actors[slot].key = ActorKey::Player(other),
            7 => {
                c.actors[slot].body = ActorBody::Passive(storage::PassiveMob {
                    id: 1,
                    dimension: 0,
                    position: [0., 64., 0.],
                    velocity: [0.; 3],
                    on_ground: true,
                    yaw: 0.,
                    health: 7,
                })
            }
            8 => {
                c.runtimes.remove(&ActorKey::Player(s));
            }
            9 | 14 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().key = ActorKey::Player(other);
                if case == 14 {
                    incomplete = Some(ctx_scan(
                        super::super::pending_restore::RestoreKind::Player,
                        false,
                    ));
                }
            }
            10 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().aux = ActorAux::Hostile {
                    distant_ticks: 1,
                    shoot_cooldown: 2,
                    fresh: true,
                }
            }
            11 => {
                incomplete = Some(ctx_scan(
                    super::super::pending_restore::RestoreKind::Player,
                    false,
                ))
            }
            12 => {
                incomplete = Some(ctx_scan(
                    super::super::pending_restore::RestoreKind::Companion,
                    true,
                ))
            }
            13 => {
                c.inventories.remove(&ActorKey::Player(s));
            }
            15 => c.environment = None,
            _ => unreachable!(),
        }
        let error = match case {
            0 => ServerError::Disconnected,
            1 => ServerError::InvalidState {
                phase: ServerPhase::Closed,
            },
            11 | 12 => ServerError::InvalidInput {
                field: "restore_restart",
            },
            13 | 15 => ServerError::Internal {
                invariant: "source player death",
            },
            _ => ctx_error(),
        };
        let scan = incomplete.as_ref().unwrap_or(&book.entries[&s].restore);
        let before_book = ctx_book_snapshot(&book, s);
        ctx_death_refuse(&mut c, s, scan, error);
        assert_eq!(ctx_book_snapshot(&book, s), before_book);
    }
}
#[test]
fn ctx_death_fills_stats_and_cleans_only_owned_state() {
    let (mut a, s, other) = ctx_fixture(true);
    let other = other.unwrap();
    ctx_death_zero(&mut a, s);
    ctx_add_allocations(&mut a, s);
    a.sessions.get_mut(&s).unwrap().last_input_sequence = 3;
    let book = std::mem::take(&mut a.source_players);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    ctx_seed_transients(&mut c, &[s, other]);
    c.sleep_record = SleepState::try_new(
        vec![
            (s, Dimension::DEPTHS, BlockPos::new(-1, 2, 0)),
            (other, Dimension::OVERWORLD, BlockPos::new(2, 3, 4)),
        ],
        55,
        Some(66),
    )
    .unwrap();
    let reference =
        ContainerRef::try_new(ChunkPos::new(0, 0), domain::ContainerKind::Chest, 0, 1).unwrap();
    c.viewers.insert(s, ViewLease::new(s, reference));
    c.viewers.insert(other, ViewLease::new(other, reference));
    c.charges = vec![
        (ActorKey::Player(s), ActionKind::Till),
        (ActorKey::Player(other), ActionKind::Mining),
        (ActorKey::Player(s), ActionKind::Mining),
        (ActorKey::Player(other), ActionKind::Melee),
        (ActorKey::Player(s), ActionKind::Melee),
    ];
    let want = ctx_death_expected(&c, s);
    let allocations = ctx_allocations(
        &c.actors[c.player_slots[&s]],
        &c.runtimes[&ActorKey::Player(s)],
    );
    let other_pair = (
        c.actors[c.player_slots[&other]].clone(),
        c.runtimes[&ActorKey::Player(other)].clone(),
    );
    let before = (
        c.inventories.clone(),
        c.pre_step.clone(),
        c.sleep_record.clone(),
        c.viewers.clone(),
        c.sleep_record_touched,
        c.mining[&ActorKey::Player(other)].clone(),
    );
    let book_before = ctx_book_snapshot(&book, s);
    assert_eq!(
        c.settle_source_player_death(s, &book.entries[&s].restore),
        Ok(ctx_death_result(Dimension::DEPTHS, None))
    );
    ctx_assert_pair(&c, s, &want);
    ctx_assert_pair(&c, other, &other_pair);
    assert_eq!(
        ctx_allocations(
            &c.actors[c.player_slots[&s]],
            &c.runtimes[&ActorKey::Player(s)]
        ),
        allocations
    );
    assert_eq!(
        (
            c.inventories.clone(),
            c.pre_step.clone(),
            c.sleep_record.clone(),
            c.viewers.clone(),
            c.sleep_record_touched,
            c.mining[&ActorKey::Player(other)].clone()
        ),
        before
    );
    assert!(!c.mining.contains_key(&ActorKey::Player(s)));
    assert!(!c.sleeping.contains(&s));
    assert!(c.sleeping.contains(&other));
    assert!(!c.suppressed_mining.contains(&ActorKey::Player(s)));
    assert!(c.suppressed_mining.contains(&ActorKey::Player(other)));
    assert_eq!(
        c.charges,
        vec![
            (ActorKey::Player(other), ActionKind::Mining),
            (ActorKey::Player(other), ActionKind::Melee)
        ]
    );
    assert_eq!(c.authority.sessions[&s].last_input_sequence, 3);
    assert_eq!(ctx_book_snapshot(&book, s), book_before);
    assert_eq!(
        book.entries[&s].restore.player_reset_anchor(),
        Ok(ChunkPos::new(2, 0))
    );
}
#[test]
fn ctx_death_repack_is_lossless_or_hard_failure() {
    for impossible in [false, true] {
        let (mut a, s, _) = ctx_fixture(false);
        ctx_death_zero(&mut a, s);
        let mut inventory = InventoryRecord::empty();
        inventory.crafting_size = domain::CraftingSize::Workbench;
        if impossible {
            inventory.slots = [ctx_death_stack(64); 36];
            inventory.crafting[0] = ctx_death_stack(1);
        } else {
            inventory.crafting = [ctx_death_stack(1); 9];
        }
        a.residents
            .inventories
            .insert(ActorKey::Player(s), inventory);
        let book = std::mem::take(&mut a.source_players);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        let body = c.actors[c.player_slots[&s]].body.clone();
        c.charges.push((ActorKey::Player(s), ActionKind::Mining));
        if impossible {
            ctx_death_refuse(
                &mut c,
                s,
                &book.entries[&s].restore,
                ServerError::Internal {
                    invariant: "source player death crafting",
                },
            );
        } else {
            assert_eq!(
                c.settle_source_player_death(s, &book.entries[&s].restore),
                Ok(ctx_death_result(Dimension::DEPTHS, None))
            );
            let after = &c.inventories[&ActorKey::Player(s)];
            let mut expected = inventory;
            expected.slots[0] = ctx_death_stack(9);
            expected.crafting = [Default::default(); 9];
            expected.crafting_size = domain::CraftingSize::Personal;
            assert_eq!(*after, expected);
            assert_eq!(
                after
                    .slots
                    .iter()
                    .chain(after.armor.iter())
                    .map(|s| u32::from(s.count))
                    .sum::<u32>(),
                9
            );
        }
        assert_eq!(c.actors[c.player_slots[&s]].body, body);
    }
}
fn ctx_death_full_drops(k: ChunkKey) -> super::super::drop_store::DropState {
    super::super::drop_store::DropState::new(
        k,
        [storage::DropSlot {
            generation: 1,
            active: true,
            stack: ctx_death_stack(64),
            block_index: domain::chunk_block_index(BlockPos::new(8, 65, 8)),
            age_ticks: 0,
            pickup_delay_ticks: 0,
        }; 32],
    )
}
fn ctx_death_total(c: &TickContext<'_>, s: SessionKey) -> u32 {
    let inv = &c.inventories[&ActorKey::Player(s)];
    inv.slots
        .iter()
        .chain(inv.armor.iter())
        .chain(inv.crafting.iter())
        .map(|s| u32::from(s.count))
        .sum::<u32>()
        + c.drops
            .values()
            .flat_map(|v| v.records())
            .map(|v| u32::from(v.stack.count))
            .sum::<u32>()
}
#[test]
fn ctx_death_ring_previews_clear_only_accepted_slots() {
    for case in 0..3 {
        let (mut a, s, _) = ctx_fixture(false);
        if case != 2 {
            offer(&mut a, key(Dimension::OVERWORLD, 1, 0), 0);
            a.advance_tick(TickBudget::full()).unwrap();
        }
        ctx_recovery_pose(
            &mut a,
            s,
            if case == 2 {
                Dimension::DEPTHS
            } else {
                Dimension::OVERWORLD
            },
            [8.5, 65., 8.5],
        );
        ctx_death_zero(&mut a, s);
        let mut inventory = InventoryRecord::empty();
        inventory.selected = HotbarSlot::new(3).unwrap();
        inventory.crafting_size = domain::CraftingSize::Workbench;
        inventory.slots[0] = ctx_death_stack(1);
        inventory.slots[1] = ctx_death_stack(2);
        inventory.armor[0] = ctx_death_stack(1);
        a.residents
            .inventories
            .insert(ActorKey::Player(s), inventory);
        let current = key(Dimension::OVERWORLD, 0, 0);
        let neighbor = key(Dimension::OVERWORLD, 1, 0);
        a.residents
            .drops
            .insert(current, ctx_death_full_drops(current));
        if case == 1 {
            a.residents
                .drops
                .insert(neighbor, ctx_death_full_drops(neighbor));
        }
        let book = std::mem::take(&mut a.source_players);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        let before = ctx_death_snapshot(&c);
        let total = ctx_death_total(&c, s);
        let full = c.drops[&current].slots;
        let delay = c
            .environment
            .as_ref()
            .unwrap()
            .tunables
            .player_drop_pickup_delay_ticks();
        let dimension = c.actors[c.player_slots[&s]].dimension;
        let prepared = super::super::source_player_death::prepare_inventory(
            &c.read(),
            ActorKey::Player(s),
            dimension,
            [8.5, 65., 8.5],
            delay,
            inventory,
        )
        .unwrap();
        assert_eq!(ctx_death_snapshot(&c), before);
        if case == 0 {
            assert_eq!(prepared.drops.len(), 3);
            for effect in &prepared.drops {
                let RuleEffect::Drops(batch) = effect else {
                    unreachable!()
                };
                assert_eq!(
                    batch.source,
                    DropSource::Death {
                        actor: ActorKey::Player(s),
                        tick: c.read().tick()
                    }
                );
                assert_eq!(batch.dimension, dimension);
                assert_eq!(batch.origin.get(), [16.5, 65.5, 8.5]);
                assert_eq!(batch.pickup_delay, delay);
            }
        } else {
            assert!(prepared.drops.is_empty());
        }
        assert_eq!(
            c.settle_source_player_death(s, &book.entries[&s].restore),
            Ok(ctx_death_result(dimension, None))
        );
        assert_eq!(ctx_death_total(&c, s), total);
        assert_eq!(c.drops[&current].slots, full);
        let mut expected = inventory;
        expected.crafting_size = domain::CraftingSize::Personal;
        if case == 0 {
            expected.slots[0] = Default::default();
            expected.slots[1] = Default::default();
            expected.armor[0] = Default::default();
            let records = c.drops[&neighbor].records();
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].stack, ctx_death_stack(4));
            assert_eq!(records[0].position.get(), [16.5, 65.5, 8.5]);
            assert_eq!(records[0].pickup_delay, delay);
        }
        assert_eq!(c.inventories[&ActorKey::Player(s)], expected);
        assert_eq!(
            c.actors[c.player_slots[&s]].lifecycle,
            ActorLifecycle::Pending
        );
        assert_eq!(c.actors[c.player_slots[&s]].survival.health(), 20);
    }
}
#[test]
fn ctx_death_uses_live_bed_and_delays_geometry() {
    let mut rows = vec![
        (None, None, None, false),
        (
            Some((Dimension::DEPTHS, BlockPos::new(8, 64, 8))),
            None,
            None,
            false,
        ),
        (
            Some((Dimension::OVERWORLD, BlockPos::new(1000, 64, 8))),
            None,
            None,
            false,
        ),
        (
            Some((Dimension::OVERWORLD, BlockPos::new(8, 64, 8))),
            None,
            None,
            true,
        ),
        (
            Some((Dimension::OVERWORLD, BlockPos::new(8, 64, 8))),
            Some(76),
            Some(80),
            false,
        ),
        (
            Some((Dimension::OVERWORLD, BlockPos::new(8, 64, 8))),
            Some(76),
            Some(81),
            true,
        ),
        (
            Some((Dimension::OVERWORLD, BlockPos::new(15, 64, 8))),
            Some(79),
            None,
            false,
        ),
        (
            Some((Dimension::OVERWORLD, BlockPos::new(8, 64, 8))),
            Some(80),
            None,
            true,
        ),
    ];
    for y in [-65, -64, 319, 320] {
        rows.push((
            Some((Dimension::OVERWORLD, BlockPos::new(1000, y, 8))),
            None,
            None,
            !(-64..320).contains(&y),
        ));
        if (-64..320).contains(&y) {
            rows.push((
                Some((Dimension::OVERWORLD, BlockPos::new(8, y, 8))),
                None,
                None,
                true,
            ));
        }
        rows.push((
            Some((Dimension::DEPTHS, BlockPos::new(1000, y, 8))),
            None,
            None,
            false,
        ));
    }
    for dir in 0..4 {
        rows.push((
            Some((Dimension::OVERWORLD, BlockPos::new(8, 64, 8))),
            Some(76 + dir),
            Some(80 + dir),
            false,
        ));
    }
    for (bed, foot, head, clear) in rows {
        let (mut a, s, _) = ctx_fixture(false);
        ctx_recovery_pose(&mut a, s, Dimension::OVERWORLD, [8.5, 65., 8.5]);
        ctx_death_zero(&mut a, s);
        let book = std::mem::take(&mut a.source_players);
        let book_before = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        if let (Some((_, pos)), Some(form)) = (bed, foot) {
            ctx_death_write(&mut c, pos, form);
            if let Some(head) = head {
                let partner = crate::rules::sleep::bed_head_neighbor(
                    pos,
                    crate::rules::sleep::bed_dir(form).unwrap(),
                )
                .unwrap();
                ctx_death_write(&mut c, partner, head);
            }
        }
        ctx_death_live_bed(&mut c, s, bed);
        let durable = (
            c.actors[c.player_slots[&s]].body.clone(),
            c.sleep_record.clone(),
        );
        let workbench = match c.runtimes[&ActorKey::Player(s)].aux {
            ActorAux::Player { workbench, .. } => workbench,
            _ => unreachable!(),
        };
        let valid = foot.is_some_and(|f| (76..80).contains(&f)) && head == foot.map(|f| f + 4);
        let candidate = if valid {
            let pos = bed.unwrap().1;
            Some(super::super::actor_placement::RestoreCandidate {
                dimension: Dimension::OVERWORLD,
                position: [
                    pos.x() as f32 + 0.5,
                    pos.y() as f32 + 0.5625,
                    pos.z() as f32 + 0.5,
                ],
                require_support: false,
            })
        } else {
            None
        };
        assert_eq!(
            c.settle_source_player_death(s, &book.entries[&s].restore),
            Ok(ctx_death_result(Dimension::OVERWORLD, candidate))
        );
        assert_eq!(
            c.runtimes[&ActorKey::Player(s)].aux,
            ActorAux::Player {
                respawn: if clear { None } else { bed },
                workbench
            }
        );
        assert_eq!(
            (
                c.actors[c.player_slots[&s]].body.clone(),
                c.sleep_record.clone()
            ),
            durable
        );
        assert_eq!(ctx_book_snapshot(&book, s), book_before);
    }
    // The source placement read owns height semantics even without acquisition.
    for y in [-65, -64, 319, 320] {
        for dimension in [Dimension::OVERWORLD, Dimension::DEPTHS] {
            for x in [8, 1000] {
                let (mut a, s, _) = ctx_fixture(false);
                a.acquisition = Default::default();
                let book = std::mem::take(&mut a.source_players);
                let c = TickContext::for_tick(&mut a, TickBudget::full());
                let before = ctx_death_snapshot(&c);
                let trace = RefCell::new(ObservationTrace::default());
                let view = c.read();
                let traced = view.with_observation_trace(&trace);
                let bed = Some((dimension, BlockPos::new(x, y, 8)));
                let prepared = super::super::source_player_death::prepare_bed(
                    &traced,
                    Dimension::OVERWORLD,
                    bed,
                )
                .unwrap();
                let clear =
                    dimension == Dimension::OVERWORLD && (!(-64..320).contains(&y) || x == 8);
                assert_eq!(prepared.respawn, if clear { None } else { bed });
                assert_eq!(prepared.candidate, None);
                if !(-64..320).contains(&y) || dimension != Dimension::OVERWORLD {
                    assert!(trace.borrow().cells.is_empty());
                }
                assert_eq!(ctx_death_snapshot(&c), before);
                assert!(book.entries[&s].restore.player_reset_anchor().is_ok());
            }
        }
    }
    // One real acquired extreme foot proves checked neighbor overflow without a head read.
    let (mut a, s, _) = ctx_fixture(false);
    offer(&mut a, key(Dimension::OVERWORLD, i32::MAX >> 4, 0), 0);
    a.advance_tick(TickBudget::full()).unwrap();
    ctx_recovery_pose(&mut a, s, Dimension::OVERWORLD, [8.5, 65., 8.5]);
    ctx_death_zero(&mut a, s);
    let book = std::mem::take(&mut a.source_players);
    let before_book = ctx_book_snapshot(&book, s);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    let pos = BlockPos::new(i32::MAX, 64, 8);
    ctx_death_write(&mut c, pos, 79);
    let bed = Some((Dimension::OVERWORLD, pos));
    ctx_death_live_bed(&mut c, s, bed);
    let before = ctx_death_snapshot(&c);
    let trace = RefCell::new(ObservationTrace::default());
    {
        let view = c.read();
        let traced = view.with_observation_trace(&trace);
        let prepared =
            super::super::source_player_death::prepare_bed(&traced, Dimension::OVERWORLD, bed)
                .unwrap();
        assert_eq!(prepared.respawn, bed);
        assert_eq!(prepared.candidate, None);
    }
    assert_eq!(trace.borrow().cells.len(), 1);
    assert!(
        trace
            .borrow()
            .cells
            .contains_key(&(Dimension::OVERWORLD, pos))
    );
    assert_eq!(ctx_death_snapshot(&c), before);
    assert_eq!(
        c.settle_source_player_death(s, &book.entries[&s].restore),
        Ok(ctx_death_result(Dimension::OVERWORLD, None))
    );
    assert_eq!(ctx_book_snapshot(&book, s), before_book);
}
#[test]
fn ctx_death_ready_cap_precedes_enumeration_and_drop_returns() {
    for over in [false, true] {
        let (mut a, s, _) = ctx_fixture(false);
        ctx_death_zero(&mut a, s);
        a.residents
            .inventories
            .insert(ActorKey::Player(s), InventoryRecord::empty());
        let original = a.residents.ready[&key(Dimension::OVERWORLD, 0, 0)].clone();
        let count = super::super::acquisition::MAX_MANAGED + usize::from(over);
        for x in 1..count {
            let k = key(Dimension::OVERWORLD, x as i32, 0);
            let mut copy = original.clone();
            copy.key = k;
            a.residents.ready.insert(k, copy);
        }
        let book = std::mem::take(&mut a.source_players);
        let book_before = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        assert_eq!(c.ready.len(), count);
        if over {
            ctx_death_refuse(
                &mut c,
                s,
                &book.entries[&s].restore,
                ServerError::Capacity {
                    resource: Resource::ResidentChunks,
                    limit: super::super::acquisition::MAX_MANAGED,
                    observed: count,
                },
            );
        } else {
            assert_eq!(
                c.settle_source_player_death(s, &book.entries[&s].restore),
                Ok(ctx_death_result(Dimension::DEPTHS, None))
            );
        }
        assert_eq!(ctx_book_snapshot(&book, s), book_before);
    }
    let (mut a, s, _) = ctx_fixture(false);
    ctx_recovery_pose(&mut a, s, Dimension::OVERWORLD, [8.5, 65., 8.5]);
    ctx_death_zero(&mut a, s);
    ctx_add_allocations(&mut a, s);
    let selected = a.residents.inventories[&ActorKey::Player(s)].selected;
    a.residents.inventories.insert(
        ActorKey::Player(s),
        InventoryRecord::empty().with_selected(selected),
    );
    let book = std::mem::take(&mut a.source_players);
    let before_book = ctx_book_snapshot(&book, s);
    let allocations =
        ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]);
    let inventory = a.residents.inventories[&ActorKey::Player(s)];
    let want;
    let reset;
    {
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_seed_transients(&mut c, &[s]);
        ctx_death_write(&mut c, BlockPos::new(8, 64, 8), 76);
        ctx_death_write(&mut c, BlockPos::new(8, 64, 9), 80);
        ctx_death_live_bed(
            &mut c,
            s,
            Some((Dimension::OVERWORLD, BlockPos::new(8, 64, 8))),
        );
        want = ctx_death_expected(&c, s);
        reset = c
            .settle_source_player_death(s, &book.entries[&s].restore)
            .unwrap();
    }
    a.source_players = book;
    assert_eq!(
        reset,
        ctx_death_result(
            Dimension::OVERWORLD,
            Some(super::super::actor_placement::RestoreCandidate {
                dimension: Dimension::OVERWORLD,
                position: [8.5, 64.5625, 8.5],
                require_support: false,
            })
        )
    );
    assert_eq!(
        (player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]),
        (&want.0, &want.1)
    );
    assert_eq!(a.residents.inventories[&ActorKey::Player(s)], inventory);
    assert_eq!(
        ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]),
        allocations
    );
    assert_eq!(ctx_book_snapshot(&a.source_players, s), before_book);
}
fn ctx_death_consumer_call(s: SessionKey, phase: RulePhase) -> RuleCall<'static> {
    RuleCall {
        phase,
        actor: Some(ActorKey::Player(s)),
        command: None,
        internal: None,
    }
}
#[test]
fn ctx_death_consumer_defers_both_legacy_entries() {
    let (mut a, s, _) = ctx_fixture(false);
    ctx_death_zero(&mut a, s);
    ctx_add_allocations(&mut a, s);
    let book = std::mem::take(&mut a.source_players);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    c.environment = None;
    let runtime = c.runtimes.remove(&ActorKey::Player(s)).unwrap();
    let body_ptr = match &c.actors[c.player_slots[&s]].body {
        ActorBody::Player(b) => b.display_name.as_ptr(),
        _ => unreachable!(),
    };
    let before = ctx_death_snapshot(&c);
    let scan = ctx_book_snapshot(&book, s);
    for phase in [
        RulePhase::PlayerRegenStarvation,
        RulePhase::PlayerPrePhysicsOxygen,
        RulePhase::PlayerPostPhysics,
    ] {
        assert_eq!(
            crate::rules::player_survival::run(&mut c, ctx_death_consumer_call(s, phase)),
            Ok(PhaseReport {
                examined: 1,
                applied: 0,
                carried: 0,
                rejected: 0
            })
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(ctx_book_snapshot(&book, s), scan);
        let ActorBody::Player(body) = &c.actors[c.player_slots[&s]].body else {
            unreachable!()
        };
        assert_eq!(body.display_name.as_ptr(), body_ptr);
    }
    assert_eq!(
        crate::rules::hostile_outcomes::run(
            &mut c,
            RuleCall {
                phase: RulePhase::HostilePlayerDeaths,
                actor: None,
                command: None,
                internal: None
            }
        ),
        Ok(PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0
        })
    );
    assert_eq!(ctx_death_snapshot(&c), before);
    assert_eq!(ctx_book_snapshot(&book, s), scan);
    assert_eq!(
        c.actors[c.player_slots[&s]].lifecycle,
        ActorLifecycle::Active
    );
    assert_eq!(c.actors[c.player_slots[&s]].survival.health(), 0);
    let command = domain::CommandEnvelope::try_new(domain::CommandEnvelopeParts {
        tick: 0,
        session: s.get(),
        sequence: 1,
        arrival_index: 0,
        command: domain::Command::CloseContainer,
    })
    .unwrap();
    let internal = AuthorityInteraction {
        session: s,
        look: c.actors[c.player_slots[&s]].look,
        kind: InteractionKind::Bed,
        sequence: 1,
    };
    for row in 0..4 {
        if row == 3 {
            c.actors[c.player_slots[&s]].lifecycle = ActorLifecycle::Pending;
        }
        let mut call = ctx_death_consumer_call(s, RulePhase::PlayerPostPhysics);
        match row {
            0 => call.phase = RulePhase::Publish,
            1 => call.command = Some(&command),
            2 => call.internal = Some(&internal),
            _ => {}
        }
        let before = ctx_death_snapshot(&c);
        assert_eq!(
            crate::rules::player_survival::run(&mut c, call),
            Err(ServerError::InvalidInput {
                field: if row == 3 { "actor" } else { "phase" }
            })
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(ctx_book_snapshot(&book, s), scan);
    }
    assert!(runtime.path.is_some());
    drop(c);
    let (mut legacy, s, _) = ctx_fixture(false);
    ctx_death_zero(&mut legacy, s);
    legacy.source_player_radius = None;
    let mut c = TickContext::for_tick(&mut legacy, TickBudget::full());
    let result = crate::rules::hostile_outcomes::run(
        &mut c,
        RuleCall {
            phase: RulePhase::HostilePlayerDeaths,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .unwrap();
    assert_eq!((result.examined, result.applied), (1, 1));
    assert_eq!(
        c.actors[c.player_slots[&s]].lifecycle,
        ActorLifecycle::Respawning
    );
    assert_eq!(c.actors[c.player_slots[&s]].survival.health(), 20);
}
#[test]
fn ctx_death_consumer_sorted_restart_is_once() {
    let (mut a, s, other) = ctx_fixture(true);
    let other = other.unwrap();
    assert!(s < other);
    for session in [s, other] {
        ctx_death_zero(&mut a, session);
        ctx_add_allocations(&mut a, session);
        let actor = &mut a.residents.actors[a.residents.player_slots[&session]];
        actor.dimension = Dimension::OVERWORLD;
        actor.motion = MotionState::new(domain::MotionStateParts {
            position: domain::FiniteVec3::try_new([8.5, 65., 8.5]).unwrap(),
            velocity: domain::FiniteVec3::try_new([0.; 3]).unwrap(),
            on_ground: false,
        });
        let mut inventory = InventoryRecord::empty();
        inventory.slots[0] = storage::ItemStack {
            item: if session == s { 1 } else { 2 },
            count: 1,
            durability: 0,
        };
        a.residents
            .inventories
            .insert(ActorKey::Player(session), inventory);
    }
    let mut book = std::mem::take(&mut a.source_players);
    let addresses: Vec<_> = [s, other]
        .into_iter()
        .map(|s| &book.entries[&s] as *const _ as usize)
        .collect();
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    for session in [s, other] {
        ctx_death_live_bed(&mut c, session, None);
    }
    ctx_seed_transients(&mut c, &[s, other]);
    let outsider = ActorKey::Hostile(domain::HostileId::try_new(99).unwrap());
    c.charges = vec![
        (ActorKey::Player(s), ActionKind::Mining),
        (outsider, ActionKind::Melee),
        (ActorKey::Player(other), ActionKind::Till),
    ];
    let allocations: Vec<_> = [s, other]
        .into_iter()
        .map(|s| {
            ctx_allocations(
                &c.actors[c.player_slots[&s]],
                &c.runtimes[&ActorKey::Player(s)],
            )
        })
        .collect();
    let current = key(Dimension::OVERWORLD, 0, 0);
    let mut drops = ctx_death_full_drops(current);
    drops.slots[31] = storage::DropSlot::default();
    c.drops.insert(current, drops);
    assert_eq!(
        super::super::source_player_restore::settle_deaths(&mut book, &mut c),
        Ok(())
    );
    for (index, session) in [s, other].into_iter().enumerate() {
        let actor = &c.actors[c.player_slots[&session]];
        assert_eq!(actor.lifecycle, ActorLifecycle::Pending);
        assert_eq!(
            (
                actor.survival.health(),
                actor.survival.hunger(),
                actor.survival.oxygen()
            ),
            (20, 20, 300)
        );
        assert_eq!(
            ctx_allocations(actor, &c.runtimes[&actor.key]),
            allocations[index]
        );
        assert!(!c.mining.contains_key(&actor.key));
        assert!(!c.sleeping.contains(&session));
        assert!(!c.suppressed_mining.contains(&actor.key));
        assert_eq!(
            &book.entries[&session] as *const _ as usize,
            addresses[index]
        );
        assert!(book.entries[&session].ever_spawned);
        assert_eq!(
            book.entries[&session].restore.player_reset_anchor(),
            Err(ServerError::InvalidInput {
                field: "restore_restart"
            })
        );
        assert!(book.entries[&session].restore.pending_keys().contains(&key(
            Dimension::OVERWORLD,
            2,
            0
        )));
        assert!(
            format!("{:?}", book.entries[&session].restore)
                .contains("anchor: ChunkPos { x: 2, z: 0 }")
        );
    }
    assert_eq!(c.charges, vec![(outsider, ActionKind::Melee)]);
    assert_eq!(
        c.inventories[&ActorKey::Player(s)].slots[0],
        storage::ItemStack::default()
    );
    assert_eq!(
        c.inventories[&ActorKey::Player(other)].slots[0],
        ctx_death_stack(1)
    );
    let ground: u32 = c
        .drops
        .values()
        .flat_map(|d| d.records())
        .map(|d| u32::from(d.stack.count))
        .sum();
    assert_eq!(ground, 31 * 64 + 1);
    assert_eq!(
        ctx_death_total(&c, s)
            + u32::from(c.inventories[&ActorKey::Player(other)].slots[0].count),
        31 * 64 + 2
    );
    let before = ctx_death_snapshot(&c);
    let scans = [ctx_book_snapshot(&book, s), ctx_book_snapshot(&book, other)];
    assert_eq!(
        super::super::source_player_restore::settle_deaths(&mut book, &mut c),
        Ok(())
    );
    assert_eq!(ctx_death_snapshot(&c), before);
    assert_eq!(
        [ctx_book_snapshot(&book, s), ctx_book_snapshot(&book, other)],
        scans
    );
}
#[test]
fn ctx_death_consumer_ineligible_is_quiet() {
    for row in 0..7 {
        let (mut a, s) = if row == 3 {
            fixture()
        } else {
            let (a, s, _) = ctx_fixture(false);
            (a, s)
        };
        match row {
            0 => a.source_player_radius = None,
            1 => a.sessions.get_mut(&s).unwrap().phase = SessionPhase::Retired,
            2 => {
                a.sessions.remove(&s);
            }
            4 => {
                a.residents.actors[a.residents.player_slots[&s]].lifecycle =
                    ActorLifecycle::Pending
            }
            6 => a.source_players.entries.clear(),
            _ => {}
        }
        a.residents.runtimes.remove(&ActorKey::Player(s));
        let mut book = std::mem::take(&mut a.source_players);
        let scans: Vec<_> = book
            .entries
            .keys()
            .map(|s| ctx_book_snapshot(&book, *s))
            .collect();
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        c.environment = None;
        let before = ctx_death_snapshot(&c);
        assert_eq!(
            super::super::source_player_restore::settle_deaths(&mut book, &mut c),
            Ok(()),
            "row {row}"
        );
        assert_eq!(ctx_death_snapshot(&c), before, "row {row}");
        assert_eq!(
            book.entries
                .keys()
                .map(|s| ctx_book_snapshot(&book, *s))
                .collect::<Vec<_>>(),
            scans
        );
    }
}

fn ctx_safe_fixture(two: bool) -> (AuthorityState, SessionKey, Option<SessionKey>) {
    let (mut a, s, other) = ctx_fixture(two);
    offer(&mut a, key(Dimension::DEPTHS, 0, 0), 1);
    a.advance_tick(TickBudget::full()).unwrap();
    for session in std::iter::once(s).chain(other) {
        let actor = &mut a.residents.actors[a.residents.player_slots[&session]];
        actor.lifecycle = ActorLifecycle::Active;
        actor.dimension = Dimension::DEPTHS;
        actor.motion = MotionState::new(domain::MotionStateParts {
            position: domain::FiniteVec3::try_new([8.5, 64., 8.5]).unwrap(),
            velocity: domain::FiniteVec3::try_new([0.; 3]).unwrap(),
            on_ground: true,
        });
        a.residents
            .runtimes
            .get_mut(&ActorKey::Player(session))
            .unwrap()
            .reset = false;
    }
    (a, s, other)
}
fn ctx_safe_value(c: &TickContext<'_>, s: SessionKey) -> Option<PlayerLocation> {
    let ActorBody::Player(body) = &c.actors[c.player_slots[&s]].body else {
        unreachable!()
    };
    body.safe.as_ref().map(|v| PlayerLocation {
        dimension: v.dimension,
        position: v.position,
    })
}
fn ctx_safe_set(c: &mut TickContext<'_>, s: SessionKey, safe: Option<PlayerLocation>) {
    let slot = c.player_slots[&s];
    let ActorBody::Player(body) = &mut c.actors[slot].body else {
        unreachable!()
    };
    body.safe = safe;
}
fn ctx_safe_error() -> ServerError {
    ServerError::InvalidInput {
        field: "source_player_safe",
    }
}
fn ctx_safe_refuse(c: &mut TickContext<'_>, s: SessionKey, error: ServerError) {
    let before = ctx_death_snapshot(c);
    assert_eq!(c.checkpoint_source_player_safe(s), Err(error));
    assert_eq!(ctx_death_snapshot(c), before);
}

#[test]
fn ctx_safe_checkpoint_updates_in_place() {
    for row in 0..4 {
        let (mut a, s, _) = ctx_safe_fixture(false);
        ctx_add_allocations(&mut a, s);
        let book = std::mem::take(&mut a.source_players);
        let scan = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        c.environment = None;
        ctx_seed_transients(&mut c, &[s]);
        let want = Some(PlayerLocation {
            dimension: 1,
            position: [8.5, 64., 8.5],
        });
        let old = match row {
            0 | 3 => None,
            1 => Some(PlayerLocation {
                dimension: 0,
                position: [56.5, 65., 8.5],
            }),
            2 => want.clone(),
            _ => unreachable!(),
        };
        ctx_safe_set(&mut c, s, old.clone());
        if row == 3 {
            let slot = c.player_slots[&s];
            c.actors[slot].survival = ctx_survival(0, 9, 3);
            c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().has_view = false;
        }
        let allocations = ctx_allocations(
            &c.actors[c.player_slots[&s]],
            &c.runtimes[&ActorKey::Player(s)],
        );
        let before = ctx_death_snapshot(&c);
        assert_eq!(
            super::super::source_player_restore::checkpoint_safe(&book, &mut c, s),
            Ok(())
        );
        let observed = ctx_safe_value(&c, s);
        assert_eq!(observed, want, "row {row}");
        assert_eq!(
            ctx_allocations(
                &c.actors[c.player_slots[&s]],
                &c.runtimes[&ActorKey::Player(s)]
            ),
            allocations
        );
        assert_eq!(ctx_book_snapshot(&book, s), scan);
        // Normalize only the checked fixed Safe field to compare every other owner.
        ctx_safe_set(&mut c, s, old);
        assert_eq!(ctx_death_snapshot(&c), before);
        ctx_safe_set(&mut c, s, observed);
        let accepted = ctx_death_snapshot(&c);
        assert_eq!(
            super::super::source_player_restore::checkpoint_safe(&book, &mut c, s),
            Ok(())
        );
        assert_eq!(ctx_death_snapshot(&c), accepted);
        assert_eq!(ctx_book_snapshot(&book, s), scan);
        assert_eq!(
            ctx_allocations(
                &c.actors[c.player_slots[&s]],
                &c.runtimes[&ActorKey::Player(s)]
            ),
            allocations
        );
    }
}

#[test]
fn ctx_safe_checkpoint_ineligible_is_quiet() {
    for row in 0..10 {
        let (mut a, s) = if row == 1 {
            fixture()
        } else {
            let (a, s, _) = ctx_safe_fixture(false);
            (a, s)
        };
        if row == 2 {
            a.source_player_radius = None;
        }
        if row == 3 {
            a.sessions.get_mut(&s).unwrap().phase = SessionPhase::Retired;
        }
        if row == 4 {
            a.sessions.remove(&s);
        }
        let mut book = std::mem::take(&mut a.source_players);
        if row == 0 {
            book.entries.remove(&s);
        }
        if row == 1 {
            assert!(!book.entries[&s].ever_spawned);
        }
        let scans = book
            .entries
            .keys()
            .map(|s| ctx_book_snapshot(&book, *s))
            .collect::<Vec<_>>();
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        let slot = c.player_slots[&s];
        match row {
            5 => c.actors[slot].lifecycle = ActorLifecycle::Pending,
            6 => c.actors[slot].lifecycle = ActorLifecycle::Respawning,
            7 => c.actors[slot].lifecycle = ActorLifecycle::Dead,
            8 => {
                let m = c.actors[slot].motion;
                c.actors[slot].motion = MotionState::new(domain::MotionStateParts {
                    position: m.position(),
                    velocity: m.velocity(),
                    on_ground: false,
                });
            }
            9 => c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().reset = true,
            _ => {}
        }
        c.environment = None;
        if row != 9 {
            c.runtimes.remove(&ActorKey::Player(s));
        }
        let before = ctx_death_snapshot(&c);
        assert_eq!(
            super::super::source_player_restore::checkpoint_safe(&book, &mut c, s),
            Ok(()),
            "row {row}"
        );
        assert_eq!(ctx_death_snapshot(&c), before, "row {row}");
        assert_eq!(
            book.entries
                .keys()
                .map(|s| ctx_book_snapshot(&book, *s))
                .collect::<Vec<_>>(),
            scans
        );
    }
}

#[test]
fn ctx_safe_checkpoint_refusals_and_abandonment() {
    for row in 0..10 {
        let (mut a, s, other) = ctx_safe_fixture(true);
        let other = other.unwrap();
        let book = std::mem::take(&mut a.source_players);
        let scan = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        let slot = c.player_slots[&s];
        match row {
            0 => {
                c.player_slots.remove(&s);
            }
            1 => {
                c.player_slots.insert(s, c.actors.len());
            }
            2 => c.actors[slot].key = ActorKey::Player(other),
            3 => {
                c.actors[slot].body = ActorBody::Passive(storage::PassiveMob {
                    id: 1,
                    dimension: 0,
                    position: [0., 64., 0.],
                    velocity: [0.; 3],
                    on_ground: true,
                    yaw: 0.,
                    health: 7,
                })
            }
            4 => {
                c.runtimes.remove(&ActorKey::Player(s));
            }
            5 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().key = ActorKey::Player(other)
            }
            6 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().aux = ActorAux::Hostile {
                    distant_ticks: 1,
                    shoot_cooldown: 2,
                    fresh: true,
                }
            }
            7 => {
                c.actors[slot].motion = MotionState::new(domain::MotionStateParts {
                    position: domain::FiniteVec3::try_new([f32::MAX, 64., 8.5]).unwrap(),
                    velocity: domain::FiniteVec3::try_new([0.; 3]).unwrap(),
                    on_ground: true,
                })
            }
            8 | 9 => {
                c.authority.source_player_radius = None;
                c.authority.phase = ServerPhase::Closed;
                if row == 9 {
                    c.authority.tick_failure = Some(ServerError::Disconnected);
                }
            }
            _ => unreachable!(),
        }
        let error = match row {
            7 => ServerError::InvalidInput {
                field: "actor_geometry",
            },
            8 => ServerError::InvalidState {
                phase: ServerPhase::Closed,
            },
            9 => ServerError::Disconnected,
            _ => ctx_safe_error(),
        };
        ctx_safe_refuse(&mut c, s, error);
        assert_eq!(ctx_book_snapshot(&book, s), scan);
    }
    for row in 0..3 {
        let (mut a, s, _) = ctx_safe_fixture(false);
        let book = std::mem::take(&mut a.source_players);
        let scan = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        let slot = c.player_slots[&s];
        let pose = match row {
            0 => [15.9, 64., 8.5],
            1 => [8.5, 63., 8.5],
            _ => [8.5, 65., 8.5],
        };
        c.actors[slot].motion = MotionState::new(domain::MotionStateParts {
            position: domain::FiniteVec3::try_new(pose).unwrap(),
            velocity: domain::FiniteVec3::try_new([0.; 3]).unwrap(),
            on_ground: true,
        });
        let before = ctx_death_snapshot(&c);
        assert_eq!(c.checkpoint_source_player_safe(s), Ok(()));
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(ctx_book_snapshot(&book, s), scan);
    }
    let (mut a, s, other) = ctx_safe_fixture(true);
    let other = other.unwrap();
    ctx_add_allocations(&mut a, s);
    let book = std::mem::take(&mut a.source_players);
    let scans = [ctx_book_snapshot(&book, s), ctx_book_snapshot(&book, other)];
    let allocations =
        ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]);
    let other_before;
    {
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        c.runtimes.get_mut(&ActorKey::Player(other)).unwrap().key = ActorKey::Player(s);
        other_before = (
            c.actors[c.player_slots[&other]].clone(),
            c.runtimes[&ActorKey::Player(other)].clone(),
        );
        assert_eq!(
            super::super::source_player_restore::checkpoint_safe(&book, &mut c, s),
            Ok(())
        );
        assert_eq!(
            ctx_safe_value(&c, s),
            Some(PlayerLocation {
                dimension: 1,
                position: [8.5, 64., 8.5]
            })
        );
        let accepted = ctx_death_snapshot(&c);
        assert_eq!(
            super::super::source_player_restore::checkpoint_safe(&book, &mut c, other),
            Err(ctx_safe_error())
        );
        assert_eq!(ctx_death_snapshot(&c), accepted);
        // Abandon the actual exclusive loan without committing or publishing.
    }
    a.source_players = book;
    let ActorBody::Player(body) = &player(&a, s).body else {
        unreachable!()
    };
    assert_eq!(
        body.safe,
        Some(PlayerLocation {
            dimension: 1,
            position: [8.5, 64., 8.5]
        })
    );
    assert_eq!(
        (
            player(&a, other),
            &a.residents.runtimes[&ActorKey::Player(other)]
        ),
        (&other_before.0, &other_before.1)
    );
    assert_eq!(
        ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]),
        allocations
    );
    assert_eq!(
        [
            ctx_book_snapshot(&a.source_players, s),
            ctx_book_snapshot(&a.source_players, other)
        ],
        scans
    );
}
fn ctx_trample_motion(position: [f32; 3], grounded: bool) -> MotionState {
    MotionState::new(domain::MotionStateParts {
        position: domain::FiniteVec3::try_new(position).unwrap(),
        velocity: domain::FiniteVec3::try_new([0.; 3]).unwrap(),
        on_ground: grounded,
    })
}
fn ctx_trample_airborne(a: &mut AuthorityState, sessions: &[SessionKey]) {
    for s in sessions {
        a.residents.actors[a.residents.player_slots[s]].motion =
            ctx_trample_motion([15.9, 67., 15.9], false);
    }
}
fn ctx_trample_edge(c: &mut TickContext<'_>, s: SessionKey) {
    c.actors[c.player_slots[&s]].motion = ctx_trample_motion([15.9, 64., 15.9], true);
}
fn ctx_trample_positions() -> [BlockPos; 4] {
    [
        BlockPos::new(15, 63, 15),
        BlockPos::new(15, 63, 16),
        BlockPos::new(16, 63, 15),
        BlockPos::new(16, 63, 16),
    ]
}
#[test]
fn ctx_trample_borrowed_edge_and_legacy_exclusion() {
    for healthless in [false, true] {
        let (mut a, s, _) = ctx_safe_fixture(false);
        ctx_add_allocations(&mut a, s);
        ctx_trample_airborne(&mut a, &[s]);
        let mut book = std::mem::take(&mut a.source_players);
        let scan = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_trample_edge(&mut c, s);
        ctx_seed_transients(&mut c, &[s]);
        if healthless {
            c.actors[c.player_slots[&s]].survival = ctx_survival(0, 9, 3);
            c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().has_view = false;
        }
        let env = c.environment.take();
        c.ready.clear();
        c.blocks = Default::default();
        let before = ctx_death_snapshot(&c);
        let pointers = ctx_allocations(
            &c.actors[c.player_slots[&s]],
            &c.runtimes[&ActorKey::Player(s)],
        );
        assert_eq!(
            c.capture_source_player_trample(s),
            Ok(Some((Dimension::DEPTHS, ctx_trample_positions(), 4)))
        );
        super::super::source_player_restore::capture_trample(&mut book, &c, s).unwrap();
        let (cells, len) = book.trample_test_snapshot();
        assert_eq!(len, 4);
        for (cell, pos) in cells[..4].iter().zip(ctx_trample_positions()) {
            assert_eq!(
                *cell,
                crate::rules::crops::FootprintCell {
                    dimension: Dimension::DEPTHS,
                    pos
                }
            );
        }
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(ctx_book_snapshot(&book, s), scan);
        assert_eq!(
            ctx_allocations(
                &c.actors[c.player_slots[&s]],
                &c.runtimes[&ActorKey::Player(s)]
            ),
            pointers
        );
        c.environment = env;
        let before = ctx_death_snapshot(&c);
        let batch = book.trample_test_snapshot();
        let mut legacy = crate::rules::crops::FootprintSchedule::new();
        let r = crate::rules::crops::settle_tramples(&mut legacy, &mut c).unwrap();
        assert_eq!((r.examined, r.applied), (0, 0));
        assert_eq!(book.trample_test_snapshot(), batch);
        assert_eq!(ctx_death_snapshot(&c), before);
        c.authority.source_player_radius = None;
        let r = crate::rules::crops::settle_tramples(&mut legacy, &mut c).unwrap();
        assert_eq!((r.examined, r.applied), (4, 0));
    }
}
#[test]
fn ctx_trample_ineligible_is_quiet() {
    for row in 0..12 {
        let (mut a, s) = if row == 1 {
            fixture()
        } else {
            let (a, s, _) = ctx_safe_fixture(false);
            (a, s)
        };
        ctx_trample_airborne(&mut a, &[s]);
        if row == 2 {
            a.source_player_radius = None;
        }
        if row == 3 {
            a.sessions.get_mut(&s).unwrap().phase = SessionPhase::Retired;
        }
        if row == 4 {
            a.sessions.remove(&s);
        }
        let mut book = std::mem::take(&mut a.source_players);
        if row == 0 {
            book.entries.remove(&s);
        }
        if row == 1 {
            assert!(!book.entries[&s].ever_spawned);
        }
        let scans = book
            .entries
            .keys()
            .map(|s| ctx_book_snapshot(&book, *s))
            .collect::<Vec<_>>();
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_trample_edge(&mut c, s);
        let slot = c.player_slots[&s];
        match row {
            5 => c.actors[slot].lifecycle = ActorLifecycle::Pending,
            6 => c.actors[slot].lifecycle = ActorLifecycle::Respawning,
            7 => c.actors[slot].lifecycle = ActorLifecycle::Dead,
            8 => c.actors[slot].motion = ctx_trample_motion([15.9, 64., 15.9], false),
            9 => c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().reset = true,
            10 => {
                c.pre_step.remove(&ActorKey::Player(s));
            }
            11 => {
                c.pre_step.insert(
                    ActorKey::Player(s),
                    ctx_trample_motion([15.9, 64., 15.9], true),
                );
            }
            _ => {}
        }
        c.environment = None;
        c.ready.clear();
        c.blocks = Default::default();
        if (2..=4).contains(&row) {
            c.actors.clear();
            c.player_slots.clear();
        }
        if row <= 8 {
            c.runtimes.remove(&ActorKey::Player(s));
        }
        let before = ctx_death_snapshot(&c);
        let batch = book.trample_test_snapshot();
        if row > 1 {
            assert_eq!(c.capture_source_player_trample(s), Ok(None), "row {row}");
        }
        assert_eq!(
            super::super::source_player_restore::capture_trample(&mut book, &c, s),
            Ok(()),
            "row {row}"
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(book.trample_test_snapshot(), batch);
        assert_eq!(
            book.entries
                .keys()
                .map(|s| ctx_book_snapshot(&book, *s))
                .collect::<Vec<_>>(),
            scans
        );
    }
}
#[test]
fn ctx_trample_refusal_and_prefix_drop() {
    for row in 0..10 {
        let (mut a, s, other) = ctx_safe_fixture(true);
        let other = other.unwrap();
        ctx_trample_airborne(&mut a, &[s, other]);
        let mut book = std::mem::take(&mut a.source_players);
        let scan = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_trample_edge(&mut c, s);
        let slot = c.player_slots[&s];
        match row {
            0 => {
                c.player_slots.remove(&s);
            }
            1 => {
                c.player_slots.insert(s, c.actors.len());
            }
            2 => c.actors[slot].key = ActorKey::Player(other),
            3 => {
                c.actors[slot].body = ActorBody::Passive(storage::PassiveMob {
                    id: 1,
                    dimension: 0,
                    position: [0., 64., 0.],
                    velocity: [0.; 3],
                    on_ground: true,
                    yaw: 0.,
                    health: 7,
                })
            }
            4 => {
                c.runtimes.remove(&ActorKey::Player(s));
            }
            5 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().key = ActorKey::Player(other)
            }
            6 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().aux = ActorAux::Hostile {
                    distant_ticks: 1,
                    shoot_cooldown: 2,
                    fresh: true,
                }
            }
            7 => c.actors[slot].motion = ctx_trample_motion([f32::MAX, 64., 8.5], true),
            8 | 9 => {
                c.authority.phase = ServerPhase::Closed;
                c.authority.source_player_radius = None;
                if row == 9 {
                    c.authority.tick_failure = Some(ServerError::Disconnected);
                }
            }
            _ => unreachable!(),
        }
        let err = match row {
            7 => ServerError::InvalidInput {
                field: "actor_geometry",
            },
            8 => ServerError::InvalidState {
                phase: ServerPhase::Closed,
            },
            9 => ServerError::Disconnected,
            _ => ServerError::InvalidInput {
                field: "source_player_trample",
            },
        };
        let before = ctx_death_snapshot(&c);
        let batch = book.trample_test_snapshot();
        assert_eq!(c.capture_source_player_trample(s), Err(err));
        assert_eq!(
            super::super::source_player_restore::capture_trample(&mut book, &c, s),
            Err(err)
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(book.trample_test_snapshot(), batch);
        assert_eq!(ctx_book_snapshot(&book, s), scan);
    }
    let (mut a, s, other) = ctx_safe_fixture(true);
    let other = other.unwrap();
    ctx_add_allocations(&mut a, s);
    ctx_trample_airborne(&mut a, &[s, other]);
    let mut book = std::mem::take(&mut a.source_players);
    let scans = [ctx_book_snapshot(&book, s), ctx_book_snapshot(&book, other)];
    let pointers = ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]);
    let batch;
    let environment = a.residents.environment.clone();
    {
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_trample_edge(&mut c, s);
        ctx_trample_edge(&mut c, other);
        super::super::source_player_restore::capture_trample(&mut book, &c, s).unwrap();
        batch = book.trample_test_snapshot();
        assert_eq!(batch.1, 4);
        c.runtimes.get_mut(&ActorKey::Player(other)).unwrap().key = ActorKey::Player(s);
        let before = ctx_death_snapshot(&c);
        assert_eq!(
            super::super::source_player_restore::capture_trample(&mut book, &c, other),
            Err(ServerError::InvalidInput {
                field: "source_player_trample"
            })
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(book.trample_test_snapshot(), batch);
        c.environment = None;
        assert_eq!(
            super::super::source_player_restore::settle_tramples(&mut book, &mut c),
            Err(ServerError::InvalidInput {
                field: "environment"
            })
        );
        assert_eq!(book.trample_test_snapshot(), batch);
    }
    a.source_players = book;
    a.residents.environment = environment;
    assert_eq!(a.source_players.trample_test_snapshot(), batch);
    assert_eq!(
        [
            ctx_book_snapshot(&a.source_players, s),
            ctx_book_snapshot(&a.source_players, other)
        ],
        scans
    );
    assert_eq!(
        ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]),
        pointers
    );
    let mut book = std::mem::take(&mut a.source_players);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    c.ready.clear();
    c.blocks = Default::default();
    let before = ctx_death_snapshot(&c);
    let r = super::super::source_player_restore::settle_tramples(&mut book, &mut c).unwrap();
    assert_eq!((r.examined, r.applied, r.carried, r.rejected), (4, 0, 0, 0));
    let drained = book.trample_test_snapshot();
    assert_eq!(drained.1, 0);
    assert_eq!(drained.0, batch.0);
    assert_eq!(ctx_death_snapshot(&c), before);
}
fn ctx_snow_before(a: &mut AuthorityState, sessions: &[SessionKey]) {
    for s in sessions {
        a.residents.actors[a.residents.player_slots[s]].motion =
            ctx_trample_motion([8., 64., 8.], true);
    }
}
fn ctx_snow_after(c: &mut TickContext<'_>, s: SessionKey) {
    c.actors[c.player_slots[&s]].motion = ctx_trample_motion([8.7, 64., 8.], true);
}
fn ctx_snow_error() -> ServerError {
    ServerError::InvalidInput {
        field: "source_player_snow",
    }
}
#[test]
fn ctx_snow_borrowed_motion_and_legacy_exclusion() {
    for healthless in [false, true] {
        let (mut a, s, _) = ctx_safe_fixture(false);
        ctx_add_allocations(&mut a, s);
        ctx_snow_before(&mut a, &[s]);
        let mut book = std::mem::take(&mut a.source_players);
        let scan = ctx_book_snapshot(&book, s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_snow_after(&mut c, s);
        ctx_seed_transients(&mut c, &[s]);
        if healthless {
            c.actors[c.player_slots[&s]].survival = ctx_survival(0, 9, 3);
            c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().has_view = false;
        }
        c.environment = None;
        c.ready.clear();
        c.blocks = Default::default();
        let before = ctx_death_snapshot(&c);
        let pointers = ctx_allocations(
            &c.actors[c.player_slots[&s]],
            &c.runtimes[&ActorKey::Player(s)],
        );
        assert_eq!(
            c.capture_source_player_snow(s),
            Ok(Some((Dimension::DEPTHS, [8., 64., 8.], [8.7, 64., 8.])))
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        super::super::source_player_restore::capture_snow(&mut book, &c, s).unwrap();
        let batch = book.snow_test_snapshot();
        assert_eq!(batch.1, 1);
        assert_eq!(
            batch.0[0],
            crate::rules::crops::FootprintCell {
                dimension: Dimension::DEPTHS,
                pos: BlockPos::new(8, 64, 8)
            }
        );
        assert_eq!(
            book.snow_test_state(s),
            Some((0., BlockPos::new(8, 64, 8), true))
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(ctx_book_snapshot(&book, s), scan);
        assert_eq!(
            ctx_allocations(
                &c.actors[c.player_slots[&s]],
                &c.runtimes[&ActorKey::Player(s)]
            ),
            pointers
        );
        let mut legacy = crate::rules::crops::FootprintSchedule::new();
        let r = crate::rules::crops::settle_snow_footprints(&mut legacy, &mut c).unwrap();
        assert_eq!((r.examined, r.applied), (0, 0));
        assert_eq!(book.snow_test_snapshot(), batch);
        assert_eq!(ctx_death_snapshot(&c), before);
        c.actors[c.player_slots[&s]].dimension = Dimension::OVERWORLD;
        super::super::source_player_restore::capture_snow(&mut book, &c, s).unwrap();
        assert_eq!(book.snow_test_snapshot(), batch);
        c.authority.source_player_radius = None;
        let r = crate::rules::crops::settle_snow_footprints(&mut legacy, &mut c).unwrap();
        assert_eq!((r.examined, r.applied), (1, 0));
    }
}
#[test]
fn ctx_snow_quiet_and_refusal_precedence() {
    for row in 0..11 {
        let (mut a, s) = if row == 1 {
            fixture()
        } else {
            let (a, s, _) = ctx_safe_fixture(false);
            (a, s)
        };
        ctx_snow_before(&mut a, &[s]);
        if row == 2 {
            a.source_player_radius = None;
        }
        if row == 3 {
            a.sessions.get_mut(&s).unwrap().phase = SessionPhase::Retired;
        }
        if row == 4 {
            a.sessions.remove(&s);
        }
        let mut book = std::mem::take(&mut a.source_players);
        if row == 0 {
            book.entries.remove(&s);
        }
        if row == 1 {
            assert!(!book.entries[&s].ever_spawned);
        }
        let scans = book
            .entries
            .keys()
            .map(|s| ctx_book_snapshot(&book, *s))
            .collect::<Vec<_>>();
        if book.entries.contains_key(&s) {
            book.snow_test_set_state(s, 0.4, BlockPos::new(3, 64, 8), true);
        }
        let tracker = book.snow_test_state(s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_snow_after(&mut c, s);
        let slot = c.player_slots[&s];
        match row {
            5 => c.actors[slot].lifecycle = ActorLifecycle::Pending,
            6 => c.actors[slot].lifecycle = ActorLifecycle::Respawning,
            7 => c.actors[slot].lifecycle = ActorLifecycle::Dead,
            8 => c.actors[slot].motion = ctx_trample_motion([8.7, 64., 8.], false),
            9 => c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().reset = true,
            10 => {
                c.pre_step.remove(&ActorKey::Player(s));
            }
            _ => {}
        }
        c.environment = None;
        c.ready.clear();
        c.blocks = Default::default();
        if (2..=4).contains(&row) {
            c.actors.clear();
            c.player_slots.clear();
        }
        if row <= 8 {
            c.runtimes.remove(&ActorKey::Player(s));
        }
        let before = ctx_death_snapshot(&c);
        let batch = book.snow_test_snapshot();
        if row > 1 {
            assert_eq!(c.capture_source_player_snow(s), Ok(None), "row {row}");
        }
        assert_eq!(
            super::super::source_player_restore::capture_snow(&mut book, &c, s),
            Ok(()),
            "row {row}"
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(book.snow_test_snapshot(), batch);
        assert_eq!(book.snow_test_state(s), tracker);
        assert_eq!(
            book.entries
                .keys()
                .map(|s| ctx_book_snapshot(&book, *s))
                .collect::<Vec<_>>(),
            scans
        );
    }

    for row in 0..9 {
        let (mut a, s, other) = ctx_safe_fixture(true);
        let other = other.unwrap();
        ctx_snow_before(&mut a, &[s, other]);
        let mut book = std::mem::take(&mut a.source_players);
        let scan = ctx_book_snapshot(&book, s);
        if book.entries.contains_key(&s) {
            book.snow_test_set_state(s, 0.4, BlockPos::new(3, 64, 8), true);
        }
        let tracker = book.snow_test_state(s);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_snow_after(&mut c, s);
        let slot = c.player_slots[&s];
        match row {
            0 => {
                c.player_slots.remove(&s);
            }
            1 => {
                c.player_slots.insert(s, c.actors.len());
            }
            2 => c.actors[slot].key = ActorKey::Player(other),
            3 => {
                c.actors[slot].body = ActorBody::Passive(storage::PassiveMob {
                    id: 1,
                    dimension: 0,
                    position: [0., 64., 0.],
                    velocity: [0.; 3],
                    on_ground: true,
                    yaw: 0.,
                    health: 7,
                })
            }
            4 => {
                c.runtimes.remove(&ActorKey::Player(s));
            }
            5 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().key = ActorKey::Player(other)
            }
            6 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().aux = ActorAux::Hostile {
                    distant_ticks: 1,
                    shoot_cooldown: 2,
                    fresh: true,
                }
            }
            7 | 8 => {
                c.authority.phase = ServerPhase::Closed;
                c.authority.source_player_radius = None;
                if row == 8 {
                    c.authority.tick_failure = Some(ServerError::Disconnected);
                }
            }
            _ => unreachable!(),
        }
        let err = match row {
            7 => ServerError::InvalidState {
                phase: ServerPhase::Closed,
            },
            8 => ServerError::Disconnected,
            _ => ServerError::InvalidInput {
                field: "source_player_snow",
            },
        };
        let before = ctx_death_snapshot(&c);
        let batch = book.snow_test_snapshot();
        assert_eq!(c.capture_source_player_snow(s), Err(err));
        assert_eq!(
            super::super::source_player_restore::capture_snow(&mut book, &c, s),
            Err(err)
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(book.snow_test_snapshot(), batch);
        assert_eq!(book.snow_test_state(s), tracker);
        assert_eq!(ctx_book_snapshot(&book, s), scan);
    }
}

#[test]
fn ctx_snow_prefix_drop_and_atomic_capacity() {
    // Prepared context evidence qualifies copied-prefix ownership independently of native motion.
    let (mut a, s, other) = ctx_safe_fixture(true);
    let other = other.unwrap();
    ctx_add_allocations(&mut a, s);
    ctx_snow_before(&mut a, &[s, other]);
    let mut book = std::mem::take(&mut a.source_players);
    let scans = [ctx_book_snapshot(&book, s), ctx_book_snapshot(&book, other)];
    let pointers = ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]);
    let batch;
    {
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_snow_after(&mut c, s);
        ctx_snow_after(&mut c, other);
        super::super::source_player_restore::capture_snow(&mut book, &c, s).unwrap();
        batch = book.snow_test_snapshot();
        assert_eq!(batch.1, 1);
        c.runtimes.get_mut(&ActorKey::Player(other)).unwrap().key = ActorKey::Player(s);
        let before = ctx_death_snapshot(&c);
        let trackers = [book.snow_test_state(s), book.snow_test_state(other)];
        assert_eq!(
            super::super::source_player_restore::capture_snow(&mut book, &c, other),
            Err(ctx_snow_error())
        );
        assert_eq!(ctx_death_snapshot(&c), before);
        assert_eq!(book.snow_test_snapshot(), batch);
        assert_eq!(
            [book.snow_test_state(s), book.snow_test_state(other)],
            trackers
        );
    }
    a.source_players = book;
    assert_eq!(a.source_players.snow_test_snapshot(), batch);
    assert_eq!(
        [
            ctx_book_snapshot(&a.source_players, s),
            ctx_book_snapshot(&a.source_players, other)
        ],
        scans
    );
    assert_eq!(
        ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]),
        pointers
    );
    let mut book = std::mem::take(&mut a.source_players);
    let tracker = book.snow_test_state(s);
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    c.environment = None;
    c.ready.clear();
    c.blocks = Default::default();
    let before = ctx_death_snapshot(&c);
    let r = super::super::source_player_restore::settle_snow(&mut book, &mut c).unwrap();
    assert_eq!((r.examined, r.applied, r.carried, r.rejected), (1, 0, 0, 0));
    assert_eq!(book.snow_test_snapshot(), (batch.0, 0));
    assert_eq!(book.snow_test_state(s), tracker);
    assert_eq!(ctx_death_snapshot(&c), before);
    for i in 0..8 {
        c.pre_step.insert(
            ActorKey::Player(s),
            ctx_trample_motion([i as f32 + 10., 64., 8.], true),
        );
        c.actors[c.player_slots[&s]].motion =
            ctx_trample_motion([i as f32 + 10.7, 64., 8.], true);
        super::super::source_player_restore::capture_snow(&mut book, &c, s).unwrap();
    }
    let prefix = book.snow_test_snapshot();
    assert_eq!(prefix.1, 8);
    let tracker = book.snow_test_state(s);
    c.pre_step.insert(
        ActorKey::Player(s),
        ctx_trample_motion([30., 64., 8.], true),
    );
    c.actors[c.player_slots[&s]].motion = ctx_trample_motion([30.7, 64., 8.], true);
    let before = ctx_death_snapshot(&c);
    assert_eq!(
        super::super::source_player_restore::capture_snow(&mut book, &c, s),
        Err(ServerError::Capacity {
            resource: Resource::Players,
            limit: crate::rules::crops::SOURCE_SNOW_CAPACITY,
            observed: crate::rules::crops::SOURCE_SNOW_CAPACITY + 1,
        })
    );
    assert_eq!(book.snow_test_snapshot(), prefix);
    assert_eq!(book.snow_test_state(s), tracker);
    assert_eq!(ctx_death_snapshot(&c), before);
}
#[test]
fn ctx_snow_reset_clears_tracker_keeps_candidates() {
    for death in [false, true] {
        let (mut a, s, other) = ctx_safe_fixture(true);
        let other = other.unwrap();
        ctx_snow_before(&mut a, &[s, other]);
        let mut book = std::mem::take(&mut a.source_players);
        book.snow_test_set_state(other, 0.4, BlockPos::new(3, 64, 8), true);
        let other_scan = ctx_book_snapshot(&book, other);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        ctx_snow_after(&mut c, s);
        super::super::source_player_restore::capture_snow(&mut book, &c, s).unwrap();
        let batch = book.snow_test_snapshot();
        assert_eq!(batch.1, 1);
        book.snow_test_set_state(s, 0.55, BlockPos::new(4, 64, 8), true);
        let quiet = book.snow_test_state(s);
        assert!(!super::super::source_player_restore::recover(&mut book, &mut c, s).unwrap());
        super::super::source_player_restore::settle_deaths(&mut book, &mut c).unwrap();
        assert_eq!(book.snow_test_state(s), quiet);
        let radius = c.authority.source_player_radius.take();
        assert_eq!(
            super::super::source_player_restore::recover(&mut book, &mut c, s),
            Err(ServerError::InvalidInput {
                field: "source_player_reset"
            })
        );
        assert_eq!(book.snow_test_state(s), quiet);
        c.authority.source_player_radius = radius;
        if death {
            c.actors[c.player_slots[&s]].survival = ctx_survival(0, 20, 300);
            c.inventories
                .get_mut(&ActorKey::Player(s))
                .unwrap()
                .slots
                .fill(Default::default());
            c.inventories
                .get_mut(&ActorKey::Player(s))
                .unwrap()
                .crafting
                .fill(Default::default());
            super::super::source_player_restore::settle_deaths(&mut book, &mut c).unwrap();
        } else {
            c.actors[c.player_slots[&s]].motion = ctx_trample_motion([8.7, -81., 8.], true);
            assert!(
                super::super::source_player_restore::recover(&mut book, &mut c, s).unwrap()
            );
        }
        assert_eq!(book.snow_test_state(s), Some((0., BlockPos::ORIGIN, false)));
        assert_eq!(book.snow_test_snapshot(), batch);
        assert_eq!(
            book.snow_test_state(other),
            Some((0.4, BlockPos::new(3, 64, 8), true))
        );
        assert_eq!(ctx_book_snapshot(&book, other), other_scan);
    }
}
fn ctx_action_seed(
    c: &mut TickContext<'_>,
    session: SessionKey,
    saturation: u32,
    exhaustion: u32,
) {
    let slot = c.player_slots[&session];
    c.actors[slot].survival = ctx_survival(20, 20, 300);
    let ActorBody::Player(body) = &mut c.actors[slot].body else {
        unreachable!()
    };
    body.hunger = 20;
    body.saturation_milli = saturation.min(65535) as u16;
    body.exhaustion_milli = exhaustion.min(65535) as u16;
    let r = c.runtimes.get_mut(&ActorKey::Player(session)).unwrap();
    r.saturation_milli = saturation;
    r.exhaustion_milli = exhaustion;
    r.reset = false;
}
fn ctx_action_lanes(c: &TickContext<'_>, session: SessionKey) -> (u8, u32, u32) {
    let a = &c.actors[c.player_slots[&session]];
    let r = &c.runtimes[&ActorKey::Player(session)];
    let ActorBody::Player(body) = &a.body else {
        unreachable!()
    };
    assert_eq!(
        (
            body.hunger,
            u32::from(body.saturation_milli),
            u32::from(body.exhaustion_milli)
        ),
        (a.survival.hunger(), r.saturation_milli, r.exhaustion_milli)
    );
    assert_eq!(a.survival.saturation_zero(), r.saturation_milli == 0);
    (a.survival.hunger(), r.saturation_milli, r.exhaustion_milli)
}
fn ctx_action_threshold(threshold: u16) -> RuleTunables {
    let d = RuleTunables::source_defaults();
    RuleTunables::try_new(
        d.physics(),
        d.regen_delay_ticks(),
        d.regen_interval_ticks(),
        d.drown_interval_ticks(),
        d.starvation_interval_ticks(),
        d.regen_hunger_threshold(),
        threshold,
        d.eating_ticks(),
        d.furnace_burn_ticks(),
        d.furnace_smelt_ticks(),
        d.fluid_delay(),
        d.random_attempts(),
        d.crop_growth_percent(),
        d.interaction_reach(),
        d.eye_height(),
        d.drop_pickup_delay_ticks(),
        d.player_drop_pickup_delay_ticks(),
        d.drop_lifetime_ticks(),
        d.drop_pickup_range(),
    )
    .unwrap()
}
#[test]
fn ctx_action_costs_scalar_borrow_and_order() {
    let (mut a, s, other) = ctx_safe_fixture(true);
    let other = other.unwrap();
    ctx_add_allocations(&mut a, s);
    let book = std::mem::take(&mut a.source_players);
    let scans = [ctx_book_snapshot(&book, s), ctx_book_snapshot(&book, other)];
    let mut c = TickContext::for_tick(&mut a, TickBudget::full());
    c.freeze_environment(0);
    ctx_seed_transients(&mut c, &[s, other]);
    ctx_action_seed(&mut c, s, 500, 3999);
    c.charges = vec![
        (ActorKey::Player(s), ActionKind::Till),
        (ActorKey::Player(other), ActionKind::Melee),
        (ActorKey::Player(s), ActionKind::Mining),
        (ActorKey::Player(other), ActionKind::Till),
    ];
    let pointers = ctx_allocations(
        &c.actors[c.player_slots[&s]],
        &c.runtimes[&ActorKey::Player(s)],
    );
    let before = ctx_death_snapshot(&c);
    let old_actor = c.actors[c.player_slots[&s]].clone();
    let old_runtime = c.runtimes[&ActorKey::Player(s)].clone();
    let old_charges = c.charges.clone();
    let report = c.settle_source_player_action_costs(s).unwrap();
    assert_eq!((report.examined, report.applied), (2, 2));
    assert_eq!(ctx_action_lanes(&c, s), (20, 0, 9));
    assert_eq!(
        c.charges,
        vec![
            (ActorKey::Player(other), ActionKind::Melee),
            (ActorKey::Player(other), ActionKind::Till)
        ]
    );
    assert_eq!(
        ctx_allocations(
            &c.actors[c.player_slots[&s]],
            &c.runtimes[&ActorKey::Player(s)]
        ),
        pointers
    );
    let accepted_survival = c.actors[c.player_slots[&s]].survival;
    let accepted_charges = c.charges.clone();
    assert_eq!(
        (
            accepted_survival.health(),
            accepted_survival.oxygen(),
            accepted_survival.armor_points()
        ),
        (
            old_actor.survival.health(),
            old_actor.survival.oxygen(),
            old_actor.survival.armor_points()
        )
    );
    c.actors[c.player_slots[&s]].survival = old_actor.survival;
    let ActorBody::Player(body) = &mut c.actors[c.player_slots[&s]].body else {
        unreachable!()
    };
    let ActorBody::Player(old_body) = &old_actor.body else {
        unreachable!()
    };
    body.hunger = old_body.hunger;
    body.saturation_milli = old_body.saturation_milli;
    body.exhaustion_milli = old_body.exhaustion_milli;
    let runtime = c.runtimes.get_mut(&ActorKey::Player(s)).unwrap();
    runtime.saturation_milli = old_runtime.saturation_milli;
    runtime.exhaustion_milli = old_runtime.exhaustion_milli;
    c.charges = old_charges;
    assert_eq!(ctx_death_snapshot(&c), before);
    c.actors[c.player_slots[&s]].survival = accepted_survival;
    let ActorBody::Player(body) = &mut c.actors[c.player_slots[&s]].body else {
        unreachable!()
    };
    body.hunger = 20;
    body.saturation_milli = 0;
    body.exhaustion_milli = 9;
    let runtime = c.runtimes.get_mut(&ActorKey::Player(s)).unwrap();
    runtime.saturation_milli = 0;
    runtime.exhaustion_milli = 9;
    c.charges = accepted_charges;
    let accepted = ctx_death_snapshot(&c);
    assert_eq!(
        c.settle_source_player_action_costs(s),
        Ok(PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0
        })
    );
    assert_eq!(ctx_death_snapshot(&c), accepted);
    assert_eq!(
        [ctx_book_snapshot(&book, s), ctx_book_snapshot(&book, other)],
        scans
    );
}
#[test]
fn ctx_action_costs_source_threshold_table() {
    for kind in [ActionKind::Till, ActionKind::Mining] {
        for (sat, exh, threshold, want) in [
            (500, 3999, 4000, (20, 0, 4)),
            (0, 3999, 4000, (19, 0, 4)),
            (500, 3999, 8000, (20, 500, 4004)),
            (500, 3999, 0, (0, 0, 0)),
            (500, 3999, 1, (0, 0, 0)),
            (500, 65535, 65535, (20, 0, 5)),
            (u32::MAX, u32::MAX, 4000, (20, 49535, 1540)),
        ] {
            let (mut a, s, _) = ctx_safe_fixture(false);
            let mut c = TickContext::for_tick(&mut a, TickBudget::full());
            c.freeze_environment(0);
            c.environment.as_mut().unwrap().tunables = ctx_action_threshold(threshold);
            ctx_action_seed(&mut c, s, sat, exh);
            c.charges = vec![(ActorKey::Player(s), kind)];
            let health = c.actors[c.player_slots[&s]].survival.health();
            let r = c.settle_source_player_action_costs(s).unwrap();
            assert_eq!((r.examined, r.applied), (1, 1));
            assert_eq!(
                ctx_action_lanes(&c, s),
                want,
                "{kind:?} threshold {threshold}"
            );
            assert_eq!(c.actors[c.player_slots[&s]].survival.health(), health);
            assert!(c.charges.is_empty());
        }
    }
}
#[test]
fn ctx_action_costs_quiet_and_refusal_precedence() {
    for row in 0..25 {
        let (mut a, s, other) = ctx_safe_fixture(true);
        let other = other.unwrap();
        let mut book = std::mem::take(&mut a.source_players);
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        c.freeze_environment(0);
        ctx_action_seed(&mut c, s, 500, 3999);
        let slot = c.player_slots[&s];
        c.charges = vec![(ActorKey::Player(s), ActionKind::Till)];
        let invalid = ServerError::InvalidInput {
            field: "source_player_action_costs",
        };
        let expected = match row {
            0 => {
                c.authority.source_player_radius = None;
                c.player_slots.remove(&s);
                Ok(PhaseReport {
                    examined: 0,
                    applied: 0,
                    carried: 0,
                    rejected: 0,
                })
            }
            1 => {
                c.authority.sessions.remove(&s);
                c.player_slots.remove(&s);
                Ok(PhaseReport {
                    examined: 0,
                    applied: 0,
                    carried: 0,
                    rejected: 0,
                })
            }
            2 => {
                c.authority.sessions.get_mut(&s).unwrap().phase = SessionPhase::Retired;
                Ok(PhaseReport {
                    examined: 0,
                    applied: 0,
                    carried: 0,
                    rejected: 0,
                })
            }
            3..=5 => {
                c.actors[slot].lifecycle = match row {
                    3 => ActorLifecycle::Pending,
                    4 => ActorLifecycle::Respawning,
                    _ => ActorLifecycle::Dead,
                };
                c.charges
                    .resize(4097, (ActorKey::Player(s), ActionKind::Till));
                Ok(PhaseReport {
                    examined: 0,
                    applied: 0,
                    carried: 0,
                    rejected: 0,
                })
            }
            6 => {
                c.charges.clear();
                c.runtimes.remove(&ActorKey::Player(s));
                c.environment = None;
                Ok(PhaseReport {
                    examined: 0,
                    applied: 0,
                    carried: 0,
                    rejected: 0,
                })
            }
            7 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().reset = true;
                c.environment = None;
                Ok(PhaseReport {
                    examined: 0,
                    applied: 0,
                    carried: 0,
                    rejected: 0,
                })
            }
            8 => {
                book.entries.remove(&s);
                book.entries.remove(&other);
                Ok(PhaseReport {
                    examined: 0,
                    applied: 0,
                    carried: 0,
                    rejected: 0,
                })
            }
            9 => {
                for e in book.entries.values_mut() {
                    e.ever_spawned = false;
                }
                Ok(PhaseReport {
                    examined: 0,
                    applied: 0,
                    carried: 0,
                    rejected: 0,
                })
            }
            10 => {
                c.authority.tick_failure = Some(ServerError::Disconnected);
                c.authority.phase = ServerPhase::Closed;
                Err(ServerError::Disconnected)
            }
            11 => {
                c.authority.phase = ServerPhase::Closed;
                c.authority.source_player_radius = None;
                Err(ServerError::InvalidState {
                    phase: ServerPhase::Closed,
                })
            }
            12 => {
                c.player_slots.remove(&s);
                Err(invalid)
            }
            13 => {
                c.player_slots.insert(s, c.actors.len());
                Err(invalid)
            }
            14 => {
                c.actors[slot].key = ActorKey::Player(other);
                Err(invalid)
            }
            15..=19 => {
                c.charges = vec![(ActorKey::Player(other), ActionKind::Till); 4097];
                match row {
                    15 => {}
                    16 => {
                        c.actors[slot].body = c.actors[c.player_slots[&other]].body.clone();
                        if let ActorBody::Player(b) = &c.actors[slot].body {
                            c.actors[slot].body = ActorBody::Passive(storage::PassiveMob {
                                id: 1,
                                dimension: 0,
                                position: b.current.position,
                                velocity: [0.; 3],
                                on_ground: true,
                                yaw: 0.,
                                health: 7,
                            });
                        }
                    }
                    17 => {
                        c.runtimes.remove(&ActorKey::Player(s));
                    }
                    18 => c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().reset = true,
                    _ => c.environment = None,
                };
                Err(ServerError::Capacity {
                    resource: Resource::Commands,
                    limit: 4096,
                    observed: 4097,
                })
            }
            20 => {
                c.actors[slot].body = ActorBody::Passive(storage::PassiveMob {
                    id: 1,
                    dimension: 0,
                    position: [0., 64., 0.],
                    velocity: [0.; 3],
                    on_ground: true,
                    yaw: 0.,
                    health: 7,
                });
                Err(invalid)
            }
            21 => {
                c.runtimes.remove(&ActorKey::Player(s));
                Err(invalid)
            }
            22 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().key = ActorKey::Player(other);
                Err(invalid)
            }
            23 => {
                c.runtimes.get_mut(&ActorKey::Player(s)).unwrap().aux = ActorAux::Hostile {
                    distant_ticks: 1,
                    shoot_cooldown: 2,
                    fresh: true,
                };
                Err(invalid)
            }
            _ => {
                c.environment = None;
                Err(ServerError::Internal {
                    invariant: "tick environment snapshot",
                })
            }
        };
        let book_before = book
            .entries
            .keys()
            .map(|s| ctx_book_snapshot(&book, *s))
            .collect::<Vec<_>>();
        let before = ctx_death_snapshot(&c);
        let result = if row == 8 || row == 9 {
            super::super::source_player_restore::settle_action_costs(&book, &mut c)
        } else {
            c.settle_source_player_action_costs(s)
        };
        assert_eq!(result, expected, "row {row}");
        assert_eq!(ctx_death_snapshot(&c), before, "row {row}");
        assert_eq!(
            book.entries
                .keys()
                .map(|s| ctx_book_snapshot(&book, *s))
                .collect::<Vec<_>>(),
            book_before
        );
    }
}
#[test]
fn ctx_action_costs_accepted_prefix_survives_drop() {
    let (mut a, s, other) = ctx_safe_fixture(true);
    let other = other.unwrap();
    ctx_add_allocations(&mut a, s);
    let book = std::mem::take(&mut a.source_players);
    let scans = [ctx_book_snapshot(&book, s), ctx_book_snapshot(&book, other)];
    let pointers = ctx_allocations(player(&a, s), &a.residents.runtimes[&ActorKey::Player(s)]);
    {
        let mut c = TickContext::for_tick(&mut a, TickBudget::full());
        c.freeze_environment(0);
        ctx_action_seed(&mut c, s, 500, 3999);
        ctx_action_seed(&mut c, other, 500, 3999);
        let foreign = ActorKey::Player(SessionKey::from_raw(99).unwrap());
        c.charges = vec![
            (foreign, ActionKind::Melee),
            (ActorKey::Player(s), ActionKind::Till),
            (ActorKey::Player(other), ActionKind::Mining),
            (foreign, ActionKind::Till),
            (ActorKey::Player(s), ActionKind::Mining),
        ];
        c.runtimes.get_mut(&ActorKey::Player(other)).unwrap().key = ActorKey::Player(s);
        assert_eq!(
            super::super::source_player_restore::settle_action_costs(&book, &mut c),
            Err(ServerError::InvalidInput {
                field: "source_player_action_costs"
            })
        );
        assert_eq!(ctx_action_lanes(&c, s), (20, 0, 9));
        assert_eq!(
            c.charges,
            vec![
                (foreign, ActionKind::Melee),
                (ActorKey::Player(other), ActionKind::Mining),
                (foreign, ActionKind::Till)
            ]
        );
    }
    a.source_players = book;
    let r = &a.residents.runtimes[&ActorKey::Player(s)];
    assert_eq!(
        (
            player(&a, s).survival.hunger(),
            r.saturation_milli,
            r.exhaustion_milli
        ),
        (20, 0, 9)
    );
    assert_eq!(ctx_allocations(player(&a, s), r), pointers);
    assert_eq!(
        [
            ctx_book_snapshot(&a.source_players, s),
            ctx_book_snapshot(&a.source_players, other)
        ],
        scans
    );
}

fn subscription_snapshots(p: &TickPublication, session: SessionKey) -> Vec<ChunkKey> {
    p.events
        .iter()
        .filter_map(|event| {
            if event.recipient() != EventRecipient::Session(session.get()) {
                return None;
            }
            match event.event() {
                domain::Event::ChunkSnapshot(snapshot) => Some(ChunkKey {
                    dimension: snapshot.dimension(),
                    pos: snapshot.chunk(),
                }),
                _ => None,
            }
        })
        .collect()
}

fn subscription_fifo(a: &mut AuthorityState, p: &TickPublication, session: SessionKey) {
    let expected: Vec<_> = p
        .events
        .iter()
        .filter(|event| {
            matches!(event.recipient(), EventRecipient::Broadcast)
                || event.recipient() == EventRecipient::Session(session.get())
        })
        .map(|event| {
            PreparedFrame::encode(
                &mut ProtocolCodec::new().unwrap(),
                &ServerPacket::try_from(event.event().clone()).unwrap(),
            )
            .unwrap()
            .as_bytes()
            .to_vec()
        })
        .collect();
    assert_eq!(a.take_outbox(session, 512, 1_048_576).unwrap(), expected);
}

#[test]
fn publication_subscription_pending_anchor_snapshots_before_activation() {
    let (mut a, session) = fixture();
    a.limits = a.limits.with_view_radius(1);
    let anchor = key(Dimension::OVERWORLD, 2, 0);
    offer(&mut a, anchor, 0);
    let publication = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(player(&a, session).lifecycle, ActorLifecycle::Pending);
    assert!(!local(&publication).ready());
    assert_eq!(subscription_snapshots(&publication, session), vec![anchor]);
    assert!(a.session_views[&session].chunks[&anchor].snapshot_sent);
    assert!(a.session_views[&session].wanted.contains(&anchor));
    assert_eq!(a.session_views[&session].last_inventory, None);
    assert_eq!(a.session_views[&session].last_crafting, None);
    subscription_fifo(&mut a, &publication, session);
    let next = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(player(&a, session).lifecycle, ActorLifecycle::Pending);
    assert!(subscription_snapshots(&next, session).is_empty());
    subscription_fifo(&mut a, &next, session);
}

#[test]
fn publication_subscription_two_pending_sessions_keep_separate_views() {
    let (mut a, first) = fixture();
    a.limits = a.limits.with_view_radius(1);
    a.metadata.spawn_anchor = storage::MetadataChunkPos { x: 20, z: 0 };
    let second = register(&mut a, 2, Some(saved(2)));
    let keys = [
        key(Dimension::OVERWORLD, 2, 0),
        key(Dimension::OVERWORLD, 20, 0),
    ];
    for key in keys {
        offer(&mut a, key, 0);
    }
    let mut wanted: BTreeSet<_> = a
        .source_players
        .entries
        .values()
        .flat_map(|entry| entry.restore.pending_keys())
        .collect();
    wanted.extend(keys);
    a.replace_chunk_wants(wanted).unwrap();
    let publication = a.advance_tick(TickBudget::full()).unwrap();
    for (session, own, foreign) in [(first, keys[0], keys[1]), (second, keys[1], keys[0])] {
        assert_eq!(player(&a, session).lifecycle, ActorLifecycle::Pending);
        assert_eq!(subscription_snapshots(&publication, session), vec![own]);
        let view = &a.session_views[&session];
        assert!(view.chunks[&own].snapshot_sent);
        assert!(!view.wanted.contains(&foreign));
        assert!(!view.chunks.contains_key(&foreign));
        subscription_fifo(&mut a, &publication, session);
    }
}

#[test]
fn publication_subscription_late_death_keeps_mid_tick_center() {
    let mut a = fresh();
    a.limits = a.limits.with_view_radius(1);
    a.metadata.spawn_anchor = storage::MetadataChunkPos { x: 2, z: 0 };
    a.enable_source_player_restoration(1).unwrap();
    a.enable_live_chunks().unwrap();
    let mut save = saved(1);
    save.safe = None;
    save.respawn_present = false;
    let session = register(&mut a, 1, Some(save));
    let keys = [
        key(Dimension::OVERWORLD, 0, 0),
        key(Dimension::OVERWORLD, 1, 0),
        key(Dimension::OVERWORLD, 2, 0),
    ];
    offer(&mut a, keys[0], 0);
    let initial = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(player(&a, session).lifecycle, ActorLifecycle::Active);
    assert_eq!(subscription_snapshots(&initial, session), vec![keys[0]]);
    subscription_fifo(&mut a, &initial, session);
    offer(&mut a, keys[1], 0);
    offer(&mut a, keys[2], 0);
    a.replace_chunk_wants(keys.into_iter().collect()).unwrap();
    // The checked survival cause enters the actual late source death reducer.
    ctx_death_zero(&mut a, session);
    let death = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(player(&a, session).lifecycle, ActorLifecycle::Pending);
    assert!(!local(&death).ready());
    assert!(!local(&death).reset());
    assert_eq!(
        player(&a, session).motion.position().get(),
        [32.5, 321., 0.5]
    );
    assert_eq!(subscription_snapshots(&death, session), vec![keys[1]]);
    assert!(a.session_views[&session].wanted.contains(&keys[0]));
    assert!(!a.session_views[&session].wanted.contains(&keys[2]));
    assert!(a.session_views[&session].chunks[&keys[0]].snapshot_sent);
    subscription_fifo(&mut a, &death, session);
    let next = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(player(&a, session).lifecycle, ActorLifecycle::Pending);
    assert_eq!(subscription_snapshots(&next, session), vec![keys[2]]);
    assert!(!a.session_views[&session].wanted.contains(&keys[0]));
    assert!(a.session_views[&session].chunks[&keys[2]].snapshot_sent);
    subscription_fifo(&mut a, &next, session);
}

#[derive(Clone, Copy)]
enum PendingEntity {
    Companion,
    Hostile,
    Passive,
    Projectile,
}

fn pending_limits(a: &mut AuthorityState, outbox: usize, snapshots: usize) {
    // Immutable prepared limits qualify publication budgets, not configuration loading.
    a.limits = ServerLimits::try_new(8, 4096, outbox, 64, snapshots, 1_048_576)
        .unwrap()
        .with_view_radius(1);
}

fn pending_fixture(kind: PendingEntity) -> (AuthorityState, SessionKey, SessionKey) {
    let (mut a, observer) = fixture();
    pending_limits(&mut a, 512, 0);
    let mut peer_save = saved(2);
    peer_save.current.position = [42.5, 65., 14.5];
    peer_save.safe = None;
    peer_save.respawn_present = false;
    let peer = register(&mut a, 2, Some(peer_save));
    match kind {
        PendingEntity::Companion => {
            let mut bytes = [0; 16];
            bytes[0] = 10;
            bytes[6] = 64;
            bytes[8] = 128;
            let id = CompanionId::try_from_bytes(bytes).unwrap();
            a.register_source_companion(
                id,
                ChunkPos::new(2, 0),
                Some(storage::CompanionBody {
                    id: storage::PlayerId::from_bytes(bytes),
                    dimension: 0,
                    position: [34.5, 65., 2.5],
                    yaw: 0.,
                    pitch: 0.,
                    inventory: Default::default(),
                }),
            )
            .unwrap();
        }
        PendingEntity::Hostile | PendingEntity::Passive => {
            // Checked prepared targets enter actual native movement before publication.
            let position = if matches!(kind, PendingEntity::Hostile) {
                [39.5, 65., 8.5]
            } else {
                [44.5, 65., 8.5]
            };
            let (key, body) = if matches!(kind, PendingEntity::Hostile) {
                (
                    ActorKey::Hostile(HostileId::try_new(1).unwrap()),
                    ActorBody::Hostile(storage::HostileMob {
                        id: 1,
                        dimension: 0,
                        position,
                        velocity: [0.; 3],
                        on_ground: true,
                        yaw: 0.,
                        health: 20,
                        attack_cooldown: 0,
                        hurt_cooldown: 0,
                        burn_cooldown: 20,
                        has_target: false,
                        player_id: storage::PlayerId::from_bytes([0; 16]),
                        next_repath_ticks: 0,
                        distant_ticks: 0,
                        kind: 0,
                    }),
                )
            } else {
                (
                    ActorKey::Passive(PassiveId::try_new(1).unwrap()),
                    ActorBody::Passive(storage::PassiveMob {
                        id: 1,
                        dimension: 0,
                        position,
                        velocity: [0.; 3],
                        on_ground: true,
                        yaw: 0.,
                        health: 20,
                    }),
                )
            };
            let survival = domain::SurvivalState::try_new(domain::SurvivalStateParts {
                health: 20,
                oxygen: 300,
                hunger: 20,
                saturation_zero: true,
                armor_points: 0,
            })
            .unwrap();
            let actor = ActorRecord::try_new(
                key,
                ActorLifecycle::Active,
                Dimension::OVERWORLD,
                MotionState::new(domain::MotionStateParts {
                    position: FiniteVec3::try_new(position).unwrap(),
                    velocity: FiniteVec3::try_new([0.; 3]).unwrap(),
                    on_ground: true,
                }),
                LookAngles::try_new(0., 0.).unwrap(),
                survival,
                body,
            )
            .unwrap();
            let mut context = TickContext::for_tick(&mut a, TickBudget::full());
            context.stage(RuleEffect::Actor(actor)).unwrap();
            if matches!(kind, PendingEntity::Passive) {
                // Combat precedes passive admission, so a prepared resident owns both lanes.
                context
                    .stage(RuleEffect::Runtime(ActorRuntime {
                        key: ActorKey::Passive(PassiveId::try_new(1).unwrap()),
                        controls: None,
                        has_view: false,
                        reset: false,
                        attack_cooldown: 0,
                        hurt_cooldown: 0,
                        burn_cooldown: 0,
                        oxygen: 0,
                        peak_y: 0.,
                        exhaustion_milli: 0,
                        saturation_milli: 0,
                        since_damage_ticks: 0,
                        drown_ticks: 0,
                        starvation_ticks: 0,
                        eating: None,
                        bow: None,
                        path: None,
                        aux: ActorAux::Passive {
                            home: BlockPos::new(44, 65, 8),
                            flee_ticks: 0,
                            flee_from: None,
                            graze_ticks: 0,
                            graze_at: None,
                            fresh: false,
                        },
                    }))
                    .unwrap();
            }
            context.commit_carried();
        }
        PendingEntity::Projectile => {
            // The real restored peer supplies flight scope; the prepared shot avoids actors.
            let record = ProjectileRecord {
                id: domain::ProjectileId::try_new(1).unwrap(),
                owner: ActorKey::Player(peer),
                dimension: Dimension::OVERWORLD,
                position: FiniteVec3::try_new([34.5, 70., 12.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.25, 0., 0.]).unwrap(),
                kind: domain::ProjectileKind::Arrow,
                damage: 3,
                age: 0,
            };
            let mut context = TickContext::for_tick(&mut a, TickBudget::full());
            context
                .stage(RuleEffect::Projectile {
                    before: None,
                    after: Some(record),
                })
                .unwrap();
            context.commit_carried();
        }
    }
    offer(&mut a, key(Dimension::OVERWORLD, 2, 0), 0);
    (a, observer, peer)
}

fn pending_members(a: &AuthorityState, observer: SessionKey, kind: PendingEntity) -> usize {
    let view = &a.session_views[&observer];
    let count = match kind {
        PendingEntity::Companion => view.visible_companions.len(),
        PendingEntity::Hostile => view.visible_hostiles.len(),
        PendingEntity::Passive => view.visible_passives.len(),
        PendingEntity::Projectile => view.visible_projectiles.len(),
    };
    if count != 0 {
        match kind {
            PendingEntity::Companion => {
                let mut bytes = [0; 16];
                bytes[0] = 10;
                bytes[6] = 64;
                bytes[8] = 128;
                assert_eq!(
                    view.visible_companions,
                    [CompanionId::try_from_bytes(bytes).unwrap()]
                        .into_iter()
                        .collect()
                );
            }
            PendingEntity::Hostile => assert_eq!(
                view.visible_hostiles,
                [HostileId::try_new(1).unwrap()].into_iter().collect()
            ),
            PendingEntity::Passive => assert_eq!(
                view.visible_passives,
                [PassiveId::try_new(1).unwrap()].into_iter().collect()
            ),
            PendingEntity::Projectile => assert_eq!(
                view.visible_projectiles,
                [domain::ProjectileId::try_new(1).unwrap()]
                    .into_iter()
                    .collect()
            ),
        }
    }
    count
}

fn pending_order(
    p: &TickPublication,
    observer: SessionKey,
    kind: PendingEntity,
) -> Vec<&'static str> {
    use domain::Event;
    p.events
        .iter()
        .filter(|event| event.recipient() == EventRecipient::Session(observer.get()))
        .filter_map(|event| match (kind, event.event()) {
            (_, Event::ChunkSnapshot(snapshot)) if snapshot.chunk() == ChunkPos::new(2, 0) => {
                Some("snapshot")
            }
            (PendingEntity::Companion, Event::CompanionSpawn(_))
            | (PendingEntity::Hostile, Event::HostileSpawn(_))
            | (PendingEntity::Passive, Event::PassiveSpawn(_))
            | (PendingEntity::Projectile, Event::ProjectileSpawn(_)) => Some("spawn"),
            (PendingEntity::Companion, Event::CompanionStates(_))
            | (PendingEntity::Hostile, Event::HostileState(_))
            | (PendingEntity::Passive, Event::PassiveState(_))
            | (PendingEntity::Projectile, Event::ProjectileState(_)) => Some("state"),
            (PendingEntity::Companion, Event::CompanionDespawn(_))
            | (PendingEntity::Hostile, Event::HostileDespawn(_))
            | (PendingEntity::Passive, Event::PassiveDespawn(_))
            | (PendingEntity::Projectile, Event::ProjectileDespawn(_)) => Some("despawn"),
            _ => None,
        })
        .collect()
}

fn pending_guards(a: &AuthorityState, p: &TickPublication, observer: SessionKey) {
    use domain::Event;
    assert_eq!(player(a, observer).lifecycle, ActorLifecycle::Pending);
    assert!(!p.events.iter().any(|event| event.recipient()
        == EventRecipient::Session(observer.get())
        && matches!(
            event.event(),
            Event::RemotePlayerSpawn(_)
                | Event::RemotePlayerStates(_)
                | Event::RemotePlayerDespawn(_)
                | Event::ItemDropUpserts(_)
                | Event::ItemDropRemoves(_)
                | Event::InventoryState(_)
                | Event::CraftingState(_)
        )));
    let view = &a.session_views[&observer];
    assert!(view.visible_remotes.is_empty());
    assert!(view.visible_drops.is_empty());
    assert_eq!(view.last_inventory, None);
    assert_eq!(view.last_crafting, None);
}

fn pending_first(
    a: &mut AuthorityState,
    observer: SessionKey,
    peer: SessionKey,
    kind: PendingEntity,
) -> TickPublication {
    let p = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(player(a, observer).lifecycle, ActorLifecycle::Pending);
    assert_eq!(player(a, peer).lifecycle, ActorLifecycle::Active);
    assert!(
        a.residents
            .ready
            .contains_key(&key(Dimension::OVERWORLD, 2, 0))
    );
    assert!(pending_order(&p, observer, kind).is_empty());
    assert_eq!(pending_members(a, observer, kind), 0);
    match kind {
        PendingEntity::Projectile => assert_eq!(a.residents.projectiles.len(), 1),
        _ => assert!(a.residents.actors.iter().any(|actor| {
            actor.lifecycle == ActorLifecycle::Active
                && match kind {
                    PendingEntity::Companion => matches!(actor.key, ActorKey::Companion(_)),
                    PendingEntity::Hostile => matches!(actor.key, ActorKey::Hostile(_)),
                    PendingEntity::Passive => matches!(actor.key, ActorKey::Passive(_)),
                    PendingEntity::Projectile => false,
                }
        })),
    }
    pending_guards(a, &p, observer);
    subscription_fifo(a, &p, observer);
    subscription_fifo(a, &p, peer);
    p
}

fn pending_after_snapshot(kind: PendingEntity) {
    let (mut a, observer, peer) = pending_fixture(kind);
    pending_first(&mut a, observer, peer, kind);
    pending_limits(&mut a, 512, 1);
    let p = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(pending_order(&p, observer, kind), vec!["snapshot", "spawn"]);
    assert_eq!(pending_members(&a, observer, kind), 1);
    assert!(a.session_views[&observer].chunks[&key(Dimension::OVERWORLD, 2, 0)].snapshot_sent);
    pending_guards(&a, &p, observer);
    subscription_fifo(&mut a, &p, observer);
    subscription_fifo(&mut a, &p, peer);
    let next = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(pending_order(&next, observer, kind), vec!["state"]);
    assert_eq!(pending_members(&a, observer, kind), 1);
    pending_guards(&a, &next, observer);
    subscription_fifo(&mut a, &next, observer);
    subscription_fifo(&mut a, &next, peer);
}

#[test]
fn pending_entities_companion_after_snapshot() {
    pending_after_snapshot(PendingEntity::Companion);
}
#[test]
fn pending_entities_hostile_after_snapshot() {
    pending_after_snapshot(PendingEntity::Hostile);
}
#[test]
fn pending_entities_passive_after_snapshot() {
    pending_after_snapshot(PendingEntity::Passive);
}
#[test]
fn pending_entities_projectile_after_snapshot() {
    pending_after_snapshot(PendingEntity::Projectile);
}

#[test]
fn pending_entities_closed_receiver_retry() {
    let kind = PendingEntity::Companion;
    let (mut a, observer, peer) = pending_fixture(kind);
    pending_first(&mut a, observer, peer, kind);
    pending_limits(&mut a, 512, 1);
    a.close_outbox(observer, CloseReason::PeerGone);
    let p = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(pending_order(&p, observer, kind), vec!["snapshot", "spawn"]);
    assert!(a.take_outbox(observer, 512, 1_048_576).unwrap().is_empty());
    assert_eq!(pending_members(&a, observer, kind), 0);
    assert!(!a.session_views[&observer].chunks[&key(Dimension::OVERWORLD, 2, 0)].snapshot_sent);
    assert_eq!(a.session(observer).unwrap().phase, SessionPhase::Active);
    assert_eq!(pending_order(&p, peer, kind), vec!["snapshot", "spawn"]);
    assert_eq!(pending_members(&a, peer, kind), 1);
    subscription_fifo(&mut a, &p, peer);
    // Reopening is a prepared queue-consumer cause, not transport recovery.
    a.sessions.get_mut(&observer).unwrap().outbox_closed = false;
    let retry = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(
        pending_order(&retry, observer, kind),
        vec!["snapshot", "spawn"]
    );
    assert_eq!(pending_members(&a, observer, kind), 1);
    pending_guards(&a, &retry, observer);
    subscription_fifo(&mut a, &retry, observer);
    subscription_fifo(&mut a, &retry, peer);
}

#[test]
fn pending_entities_saturated_snapshot_prefix_peer() {
    let kind = PendingEntity::Companion;
    let (mut a, observer, peer) = pending_fixture(kind);
    let first = pending_first(&mut a, observer, peer, kind);
    pending_limits(&mut a, 16, 1);
    let marker = first
        .events
        .iter()
        .find(|event| {
            event.recipient() == EventRecipient::Session(observer.get())
                && matches!(event.event(), domain::Event::PlayerState(_))
        })
        .unwrap()
        .clone();
    let encode = |event: &RoutedEvent| {
        PreparedFrame::encode(
            &mut ProtocolCodec::new().unwrap(),
            &ServerPacket::try_from(event.event().clone()).unwrap(),
        )
        .unwrap()
        .as_bytes()
        .to_vec()
    };
    a.publish(TickPublication {
        tick: first.tick,
        events: vec![marker.clone(); 15],
        control: vec![],
        counters: Default::default(),
    })
    .unwrap();
    let p = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(pending_order(&p, observer, kind), vec!["snapshot", "spawn"]);
    let snapshot = p
        .events
        .iter()
        .find(|event| {
            event.recipient() == EventRecipient::Session(observer.get())
                && matches!(event.event(), domain::Event::ChunkSnapshot(_))
        })
        .unwrap();
    let mut expected = vec![encode(&marker); 15];
    expected.push(encode(snapshot));
    assert_eq!(a.take_outbox(observer, 512, 1_048_576).unwrap(), expected);
    assert_eq!(a.session(observer).unwrap().phase, SessionPhase::Retired);
    assert!(!a.session_views.contains_key(&observer));
    assert_eq!(pending_order(&p, peer, kind), vec!["snapshot", "spawn"]);
    assert_eq!(pending_members(&a, peer, kind), 1);
    subscription_fifo(&mut a, &p, peer);
    let next = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(pending_order(&next, peer, kind), vec!["state"]);
    subscription_fifo(&mut a, &next, peer);
}

#[test]
fn pending_entities_keep_remote_drop_owner_active_gates() {
    let kind = PendingEntity::Companion;
    let (mut a, observer, peer) = pending_fixture(kind);
    pending_limits(&mut a, 512, 1);
    let first = a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(
        subscription_snapshots(&first, observer),
        vec![key(Dimension::OVERWORLD, 2, 0)]
    );
    pending_guards(&a, &first, observer);
    subscription_fifo(&mut a, &first, observer);
    subscription_fifo(&mut a, &first, peer);
    let id = domain::DropId::try_new(0, ChunkPos::new(2, 0), 0, 1).unwrap();
    {
        // Prepared physical state qualifies the actual drop publication Active guard.
        let mut context = TickContext::for_tick(&mut a, TickBudget::full());
        context.preload_drop(DropRecord {
            id,
            position: FiniteVec3::try_new([39.5, 64.5, 0.5]).unwrap(),
            stack: storage::ItemStack {
                item: 1,
                count: 3,
                durability: 0,
            },
            pickup_delay: 200,
            age: 0,
        });
        context.commit_carried();
    }
    let p = a.advance_tick(TickBudget::full()).unwrap();
    let values: Vec<_> = p
        .events
        .iter()
        .filter(|event| event.recipient() == EventRecipient::Session(peer.get()))
        .filter_map(|event| {
            if let domain::Event::ItemDropUpserts(batch) = event.event() {
                Some(batch.drops())
            } else {
                None
            }
        })
        .flatten()
        .copied()
        .collect();
    assert_eq!(
        values,
        vec![
            domain::ItemDrop::try_new(domain::ItemDropParts {
                id,
                block_index: 32775,
                stack: domain::ItemStack::try_new(1, 3, 0).unwrap(),
            })
            .unwrap()
        ]
    );
    pending_guards(&a, &p, observer);
    assert!(a.session_views[&observer].chunks[&key(Dimension::OVERWORLD, 2, 0)].snapshot_sent);
    assert_eq!(a.session_views[&peer].visible_drops.len(), 1);
    subscription_fifo(&mut a, &p, observer);
    subscription_fifo(&mut a, &p, peer);
}
