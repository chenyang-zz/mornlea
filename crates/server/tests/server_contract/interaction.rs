use domain::{BlockPos, ChunkPos, Dimension};
use server::{
    contracts::*,
    core::interaction::target_block,
    state::{AuthorityState, TickContext},
};

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap()
}
fn observe(ctx: &mut TickContext<'_>, dimension: Dimension, pos: BlockPos, block: u16) {
    ctx.preload_block(BlockObservation {
        key: ChunkKey {
            dimension,
            pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
        },
        generation: 1,
        revision: 1,
        pos,
        block,
    });
}

#[test]
fn literal_source_target_matrix_keeps_plants_glass_and_doors() {
    let mut authority = authority();
    let ctx = TickContext::harness(&mut authority, TickBudget::full());
    for block in (0..domain::blocks::BLOCK_ID_MAX).chain([u16::MAX]) {
        let non_target = block == domain::blocks::AIR || domain::mining::is_fluid(block);
        assert_eq!(
            target_block(
                &ctx.read(),
                Dimension::OVERWORLD,
                BlockPos::new(0, 65, 0),
                block
            ),
            !non_target,
            "block {block}"
        );
    }
    assert!(ctx.events().is_empty());
}

#[test]
fn upper_door_ray_shape_matches_its_matching_lower_door_state() {
    use domain::blocks::{BlockState, DoorHalf, DoorHinge, HorizontalFacing};
    use engine::native::contracts::raycast::RayBlockMode;
    for facing in HorizontalFacing::ALL {
        for hinge in DoorHinge::ALL {
            for open in [false, true] {
                let lower = BlockState::door(facing, DoorHalf::Lower, hinge, open).id();
                let upper = BlockState::door(facing, DoorHalf::Upper, hinge, open).id();
                for mode in [RayBlockMode::Outline, RayBlockMode::Collider] {
                    assert_eq!(
                        world::block_ray_shape(upper, mode),
                        world::block_ray_shape(lower, mode),
                        "facing={facing:?} hinge={hinge:?} open={open} mode={mode:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn unready_missing_or_nonlower_support_keeps_upper_targetable() {
    for lower in [None, Some(0), Some(70), Some(11), Some(27)] {
        let mut authority = authority();
        let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
        if let Some(block) = lower {
            observe(
                &mut ctx,
                Dimension::OVERWORLD,
                BlockPos::new(0, 64, 0),
                block,
            );
        }
        assert!(target_block(
            &ctx.read(),
            Dimension::OVERWORLD,
            BlockPos::new(0, 65, 0),
            70
        ));
        assert!(target_block(
            &ctx.read(),
            Dimension::OVERWORLD,
            BlockPos::new(0, -64, 0),
            70
        ));
        assert!(ctx.events().is_empty());
    }
}

#[test]
fn source_look_components_match_go_float_bits() {
    use server::core::interaction::look_direction;
    for (yaw, pitch, bits) in [
        (0.0, 0.0, [0x80000000, 0, 0xbf800000]),
        (0.1, 0.2, [0xbdc8621f, 0x3e4b6ff9, 0xbf79a4c4]),
        (1.234, -0.456, [0xbf58ede4, 0xbee176ea, 0xbe97e8e0]),
        (
            f32::from_bits(0x40490fdb),
            f32::from_bits(0x3fc90fdb),
            [0xa789aded, 0x3f800000, 0xb33bbd2e],
        ),
    ] {
        assert_eq!(look_direction(yaw, pitch).map(f32::to_bits), bits);
    }
}

#[test]
fn source_ray_normalization_matches_go_without_large_vector_overflow() {
    use server::core::interaction::normalized_direction;
    for (vector, bits) in [
        ([1.0, 2.0, 3.0], [0x3e88d677, 0x3f08d677, 0x3f4d41b2]),
        ([3.0, 4.0, 0.0], [0x3f19999a, 0x3f4ccccd, 0]),
        ([1e30; 3], [0x3f13cd3a; 3]),
        ([-2.8, 0.123, 9.5], [0xbe90bce4, 0x3c4b75c8, 0x3f758996]),
    ] {
        let original = vector;
        assert_eq!(
            normalized_direction(vector).unwrap().map(f32::to_bits),
            bits
        );
        assert_eq!(vector, original);
    }
}

#[test]
fn ray_normalization_refuses_nonfinite_and_source_tiny_boundary() {
    use server::core::interaction::normalized_direction;
    for vector in [
        [0.0; 3],
        [1e-7, 0.0, 0.0],
        [1e-6, 0.0, 0.0],
        [f32::NAN, 1.0, 0.0],
        [0.0, f32::INFINITY, 0.0],
        [0.0, 0.0, f32::NEG_INFINITY],
    ] {
        assert_eq!(normalized_direction(vector), None);
    }
    let above = f32::from_bits(1e-6f32.to_bits() + 1);
    assert!(normalized_direction([above, 0.0, 0.0]).is_some());
}

fn admit_player(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = domain::PlayerId::try_from_bytes(bytes).unwrap();
    let start = protocol::LoginStart::new(id, name, 8).unwrap();
    let inbound = protocol::LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    state
        .admit(
            protocol::admit_login(inbound).unwrap(),
            TransportKind::Memory,
        )
        .unwrap()
}

fn wire_player_actor(session: SessionKey, tag: u8, name: &str, position: [f32; 3]) -> ActorRecord {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let save = storage::PlayerSave {
        player_id: storage::PlayerId::from_bytes(bytes),
        revision: 1,
        display_name: name.to_owned(),
        current: storage::PlayerLocation {
            dimension: 0,
            position,
        },
        yaw: 0.0,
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
        armor: std::array::from_fn(|_| storage::ItemStack::default()),
    };
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        domain::MotionState::new(domain::MotionStateParts {
            position: domain::FiniteVec3::try_new(position).unwrap(),
            velocity: domain::FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        domain::LookAngles::try_new(0.0, 0.0).unwrap(),
        domain::SurvivalState::try_new(domain::SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap(),
        ActorBody::Player(save),
    )
    .unwrap()
}

fn flat_chunk_with_blocks(blocks: &[(BlockPos, u16)]) -> storage::Chunk {
    let mut section_cells = [[0u16; 4096]; 24];
    for x in 0..16 {
        for z in 0..16 {
            section_cells[4][z * 16 + x] = domain::blocks::STONE;
        }
    }
    for &(pos, block) in blocks {
        let sec = ((pos.y() + 64) / 16) as usize;
        let ly = ((pos.y() + 64) % 16) as usize;
        let lx = pos.x().rem_euclid(16) as usize;
        let lz = pos.z().rem_euclid(16) as usize;
        section_cells[sec][ly * 256 + lz * 16 + lx] = block;
    }
    let sections = section_cells
        .iter()
        .map(|cells| {
            if cells.iter().all(|&b| b == cells[0]) {
                storage::ContainerSnapshot {
                    kind: storage::StorageKind::Single,
                    bits: 0,
                    single: cells[0],
                    palette: Vec::new(),
                    packed: Vec::new(),
                }
            } else {
                let mut packed = vec![0u64; 1024];
                for (i, &block) in cells.iter().enumerate() {
                    packed[i / 4] |= u64::from(block) << ((i % 4) * 15);
                }
                storage::ContainerSnapshot {
                    kind: storage::StorageKind::Direct,
                    bits: 15,
                    single: 0,
                    palette: Vec::new(),
                    packed,
                }
            }
        })
        .collect();
    storage::Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        furnaces: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        chests: std::iter::repeat_with(|| Default::default())
            .take(16)
            .collect(),
    }
}

fn look_at(eye: [f32; 3], target: [f32; 3]) -> domain::LookAngles {
    let dx = target[0] - eye[0];
    let dy = target[1] - eye[1];
    let dz = target[2] - eye[2];
    let horiz = (dx * dx + dz * dz).sqrt();
    let yaw = (-dx).atan2(-dz);
    let pitch = dy.atan2(horiz);
    domain::LookAngles::try_new(yaw, pitch).unwrap()
}

#[test]
fn wire_toggle_door_and_sleep_bed_settle_through_authority_tick() {
    let mut state = authority();
    let alice = admit_player(&mut state, 1, "Alice");
    let bob = admit_player(&mut state, 2, "Bob");
    let door_lower = BlockPos::new(3, 1, 3);
    let door_upper = BlockPos::new(3, 2, 3);
    let bed_foot = BlockPos::new(5, 1, 3);
    let bed_head = BlockPos::new(5, 1, 4);
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let chunk = flat_chunk_with_blocks(&[
        (door_lower, domain::blocks::DOOR_LOWER_SOUTH_CLOSED),
        (door_upper, domain::blocks::DOOR_UPPER),
        (bed_foot, domain::blocks::BED_FOOT_SOUTH),
        (bed_head, domain::blocks::BED_HEAD_SOUTH),
    ]);
    let mut ctx = TickContext::restage(&mut state, TickBudget::full());
    ctx.preload_ready_chunk(server::core::world::ReadyChunk::try_new(key, 1, 1, chunk).unwrap());
    ctx.stage(RuleEffect::Environment(EnvironmentState {
        seed: 0,
        next_tick: 0,
        world_time: 18_000,
        day_phase_offset: 0,
        season_offset: 0,
        weather: domain::Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }))
    .unwrap();
    let alice_pos = [3.5, 1.0, 5.5];
    let bob_pos = [5.5, 1.0, 5.5];
    ctx.stage(RuleEffect::Actor(wire_player_actor(
        alice, 1, "Alice", alice_pos,
    )))
    .unwrap();
    ctx.stage(RuleEffect::Actor(wire_player_actor(bob, 2, "Bob", bob_pos)))
        .unwrap();
    ctx.preload_inventory(ActorKey::Player(alice), InventoryRecord::empty());
    ctx.preload_inventory(ActorKey::Player(bob), InventoryRecord::empty());
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);

    let door_look = look_at([3.5, 2.62, 5.5], [3.5, 1.5, 3.5]);
    state
        .submit(
            alice,
            protocol::PlayIntent::Sequenced {
                sequence: 1,
                command: domain::Command::ToggleDoor(door_look),
            },
        )
        .unwrap();
    state.advance_tick_full().unwrap();
    assert_eq!(
        state
            .settled_read()
            .unwrap()
            .block(Dimension::OVERWORLD, door_lower),
        Some(domain::blocks::DOOR_LOWER_SOUTH_OPEN)
    );

    let alice_bed_look = look_at([3.5, 2.62, 5.5], [5.5, 1.3, 3.5]);
    let bob_bed_look = look_at([5.5, 2.62, 5.5], [5.5, 1.3, 3.5]);
    state
        .submit(
            alice,
            protocol::PlayIntent::Sequenced {
                sequence: 2,
                command: domain::Command::SleepBed(alice_bed_look),
            },
        )
        .unwrap();
    state.advance_tick_full().unwrap();
    let after_alice = state.residents();
    assert!(after_alice.sleeping.contains(&alice));
    assert_eq!(
        after_alice.runtimes[&ActorKey::Player(alice)].aux,
        ActorAux::Player {
            respawn: Some((Dimension::OVERWORLD, bed_foot)),
            workbench: None,
        }
    );

    state
        .submit(
            bob,
            protocol::PlayIntent::Sequenced {
                sequence: 1,
                command: domain::Command::SleepBed(bob_bed_look),
            },
        )
        .unwrap();
    let bob_tick = state.advance_tick_full().unwrap();
    let after_bob = state.residents();
    assert!(after_bob.sleeping.contains(&alice));
    assert!(!after_bob.sleeping.contains(&bob));
    assert_eq!(
        after_bob
            .runtimes
            .get(&ActorKey::Player(bob))
            .map(|rt| &rt.aux),
        Some(&ActorAux::Player {
            respawn: None,
            workbench: None,
        })
    );
    assert_eq!(
        system_chat_messages(&bob_tick.events),
        vec![(
            domain::EventRecipient::Session(bob.get()),
            "This bed is occupied.".to_owned(),
        )]
    );
}

fn system_chat_messages(events: &[domain::RoutedEvent]) -> Vec<(domain::EventRecipient, String)> {
    events
        .iter()
        .filter_map(|event| match event.event() {
            domain::Event::Chat(chat) => match chat.body() {
                domain::ChatBody::Speech { companion, text }
                    if companion.name().as_str() == "Server" =>
                {
                    Some((event.recipient(), text.as_str().to_owned()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn bed_refusals_emit_sender_only_feedback_and_non_bed_hits_stay_silent() {
    let mut state = authority();
    let alice = admit_player(&mut state, 1, "Alice");
    let bob = admit_player(&mut state, 2, "Bob");
    let bed_foot = BlockPos::new(5, 1, 3);
    let bed_head = BlockPos::new(5, 1, 4);
    let stone = BlockPos::new(3, 1, 3);
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let chunk = flat_chunk_with_blocks(&[
        (bed_foot, domain::blocks::BED_FOOT_SOUTH),
        (bed_head, domain::blocks::BED_HEAD_SOUTH),
        (stone, domain::blocks::STONE),
    ]);
    let mut ctx = TickContext::restage(&mut state, TickBudget::full());
    ctx.preload_ready_chunk(server::core::world::ReadyChunk::try_new(key, 1, 1, chunk).unwrap());
    ctx.stage(RuleEffect::Environment(EnvironmentState {
        seed: 0,
        next_tick: 0,
        world_time: 6_000,
        day_phase_offset: 0,
        season_offset: 0,
        weather: domain::Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }))
    .unwrap();
    ctx.stage(RuleEffect::Actor(wire_player_actor(
        alice,
        1,
        "Alice",
        [5.5, 1.0, 5.5],
    )))
    .unwrap();
    ctx.stage(RuleEffect::Actor(wire_player_actor(
        bob,
        2,
        "Bob",
        [5.5, 1.0, 12.5],
    )))
    .unwrap();
    ctx.preload_inventory(ActorKey::Player(alice), InventoryRecord::empty());
    ctx.preload_inventory(ActorKey::Player(bob), InventoryRecord::empty());
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);

    let day_look = look_at([5.5, 2.62, 5.5], [5.5, 1.3, 3.5]);
    let far_look = look_at([5.5, 2.62, 12.5], [5.5, 1.3, 3.5]);
    let stone_look = look_at([5.5, 2.62, 5.5], [3.5, 1.5, 3.5]);
    state
        .submit(
            alice,
            protocol::PlayIntent::Sequenced {
                sequence: 1,
                command: domain::Command::SleepBed(day_look),
            },
        )
        .unwrap();
    state
        .submit(
            bob,
            protocol::PlayIntent::Sequenced {
                sequence: 1,
                command: domain::Command::SleepBed(far_look),
            },
        )
        .unwrap();
    let day_tick = state.advance_tick_full().unwrap();
    let messages = system_chat_messages(&day_tick.events);
    assert!(messages.contains(&(
        domain::EventRecipient::Session(alice.get()),
        "You may only sleep at night.".to_owned(),
    )));
    assert!(messages.contains(&(
        domain::EventRecipient::Session(bob.get()),
        "Bed is too far away.".to_owned(),
    )));
    assert_eq!(messages.len(), 2);

    state
        .submit(
            alice,
            protocol::PlayIntent::Sequenced {
                sequence: 2,
                command: domain::Command::SleepBed(stone_look),
            },
        )
        .unwrap();
    let silent_tick = state.advance_tick_full().unwrap();
    assert!(system_chat_messages(&silent_tick.events).is_empty());

    let mut residents = state.residents();
    residents.environment.as_mut().unwrap().world_time = 18_000;
    state.commit_residents(residents);
    state
        .submit(
            alice,
            protocol::PlayIntent::Sequenced {
                sequence: 3,
                command: domain::Command::PlayerInput(domain::PlayerControl::new(
                    domain::PlayerControlParts {
                        movement: domain::Movement {
                            move_x: 0,
                            move_z: 0,
                            jump: false,
                        },
                        look: day_look,
                        actions: domain::HeldActions {
                            primary: false,
                            eating: false,
                            sprinting: false,
                            sneaking: true,
                        },
                    },
                )),
            },
        )
        .unwrap();
    state
        .submit(
            alice,
            protocol::PlayIntent::Sequenced {
                sequence: 4,
                command: domain::Command::SleepBed(day_look),
            },
        )
        .unwrap();
    let sneak_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        system_chat_messages(&sneak_tick.events),
        vec![(
            domain::EventRecipient::Session(alice.get()),
            "You cannot sleep while sneaking.".to_owned(),
        )]
    );
}

#[test]
fn bed_refusal_feedback_propagates_capacity_overflow_instead_of_dropping() {
    let mut state = authority();
    let alice = admit_player(&mut state, 1, "Alice");
    let bed_foot = BlockPos::new(5, 1, 3);
    let bed_head = BlockPos::new(5, 1, 4);
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let chunk = flat_chunk_with_blocks(&[
        (bed_foot, domain::blocks::BED_FOOT_SOUTH),
        (bed_head, domain::blocks::BED_HEAD_SOUTH),
    ]);
    let mut ctx = TickContext::restage(&mut state, TickBudget::full());
    ctx.preload_ready_chunk(server::core::world::ReadyChunk::try_new(key, 1, 1, chunk).unwrap());
    ctx.stage(RuleEffect::Environment(EnvironmentState {
        seed: 0,
        next_tick: 0,
        world_time: 6_000,
        day_phase_offset: 0,
        season_offset: 0,
        weather: domain::Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }))
    .unwrap();
    ctx.stage(RuleEffect::Actor(wire_player_actor(
        alice,
        1,
        "Alice",
        [5.5, 1.0, 5.5],
    )))
    .unwrap();
    ctx.preload_inventory(ActorKey::Player(alice), InventoryRecord::empty());
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);

    let day_look = look_at([5.5, 2.62, 5.5], [5.5, 1.3, 3.5]);
    let help = domain::CommandText::try_from_canonical("/help".to_owned()).unwrap();
    for _ in 0..256 {
        state
            .submit(
                alice,
                protocol::PlayIntent::Chat(domain::ChatIntent::try_new(help.clone()).unwrap()),
            )
            .unwrap();
    }
    for seq in 1..=5 {
        state
            .submit(
                alice,
                protocol::PlayIntent::Sequenced {
                    sequence: seq,
                    command: domain::Command::SleepBed(day_look),
                },
            )
            .unwrap();
    }
    let err = state.advance_tick_full().unwrap_err();
    assert!(matches!(
        err,
        ServerError::Capacity {
            resource: Resource::Commands,
            ..
        }
    ));
}
