use domain::blocks::{
    AIR, Axis, BlockId, BlockState, ChestType, DoorHalf, DoorHinge, HorizontalFacing, OAK_LOG,
    STONE, state_of,
};
use domain::items::{
    ITEM_CHEST, ITEM_COAL, ITEM_DOOR, ITEM_FURNACE, ITEM_IRON_INGOT, ITEM_LEAVES, ITEM_OAK_LOG,
    ITEM_RAW_IRON, ITEM_SAPLING, ITEM_STONE_PICKAXE,
};
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, ContainerKind, Dimension,
    Event, FiniteVec3, HeldActions, HotbarSlot, LookAngles, MenuAction, MenuClick, MenuTarget,
    MotionState, MotionStateParts, Movement, PlacementIntent, PlayerControl, PlayerControlParts,
    SurvivalState, SurvivalStateParts, Weather,
};
use engine::native::contracts::CollisionBox;
use server::contracts::*;
use server::core::interaction::cast_target_ray;
use server::core::mutation::{resolve_mine, resolve_place};
use server::core::world::ReadyChunk;
use server::rules::{furnaces, harvest, player_motion, random_blocks, supports, world_mutation};
use server::state::{AuthorityState, TickContext};
use storage::ItemStack;

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap()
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

fn player_actor(
    session: SessionKey,
    tag: u8,
    name: &str,
    position: [f32; 3],
    look: LookAngles,
) -> ActorRecord {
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
        yaw: look.yaw(),
        pitch: look.pitch(),
        safe: None,
        inventory: storage::Inventory::default(),
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: [ItemStack::default(); 4],
    };
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        look,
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
        ActorBody::Player(save),
    )
    .unwrap()
}

fn flat_chunk(blocks: &[(BlockPos, u16)]) -> storage::Chunk {
    let mut section_cells = [[0u16; 4096]; 24];
    for x in 0..16 {
        for z in 0..16 {
            section_cells[4][z * 16 + x] = STONE;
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
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    }
}

fn look_at(eye: [f32; 3], target: [f32; 3]) -> LookAngles {
    let dx = target[0] - eye[0];
    let dy = target[1] - eye[1];
    let dz = target[2] - eye[2];
    let horiz = (dx * dx + dz * dz).sqrt();
    LookAngles::try_new((-dx).atan2(-dz), dy.atan2(horiz)).unwrap()
}

fn tunables_with(
    furnace_burn_ticks: u16,
    furnace_smelt_ticks: u8,
    random_attempts: u8,
) -> RuleTunables {
    let base = RuleTunables::source_defaults();
    RuleTunables::try_new(RuleTunablesParts {
        physics: base.physics(),
        eating_ticks: base.eating_ticks(),
        furnace_burn_ticks,
        furnace_smelt_ticks,
        fluid_delay: base.fluid_delay(),
        random_attempts,
        interaction_reach: base.interaction_reach(),
        eye_height: base.eye_height(),
        drop_pickup_delay_ticks: base.drop_pickup_delay_ticks(),
        player_drop_pickup_delay_ticks: base.player_drop_pickup_delay_ticks(),
        drop_lifetime_ticks: base.drop_lifetime_ticks(),
    })
    .unwrap()
}

fn env_with_tunables(seed: i64, next_tick: u64, tunables: RuleTunables) -> EnvironmentState {
    EnvironmentState {
        seed,
        next_tick,
        world_time: 6000,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables,
    }
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: 0,
    }
}

fn hotbar(item: u16, count: u8) -> InventoryRecord {
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(item, count);
    inv
}

fn set_sneaking(ctx: &mut TickContext<'_>, session: SessionKey, look: LookAngles, sneaking: bool) {
    let cmd = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: ctx.read().tick(),
        session: session.get(),
        sequence: 1,
        arrival_index: 0,
        command: Command::PlayerInput(PlayerControl::new(PlayerControlParts {
            movement: Movement {
                move_x: 0,
                move_z: 0,
                jump: false,
            },
            look,
            actions: HeldActions {
                primary: false,
                eating: false,
                sprinting: false,
                sneaking,
            },
        })),
    })
    .unwrap();
    player_motion::run(
        ctx,
        RuleCall {
            phase: RulePhase::PlayerCommand,
            actor: None,
            command: Some(&cmd),
            internal: None,
        },
    )
    .unwrap();
}

fn place_from(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    target_point: [f32; 3],
    item: u16,
) -> MutationOutcome {
    let eye = [pos[0], pos[1] + 1.62, pos[2]];
    let look = look_at(eye, target_point);
    place_with_look(ctx, session, tag, pos, look, item)
}

fn place_with_look(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    look: LookAngles,
    item: u16,
) -> MutationOutcome {
    let actor = ActorKey::Player(session);
    ctx.stage(RuleEffect::Actor(player_actor(
        session, tag, "P", pos, look,
    )))
    .unwrap();
    ctx.preload_inventory(actor, hotbar(item, 4));
    let intent = PlacementIntent::try_new(look, 0).unwrap();
    let resolved = resolve_place(actor, &intent, &ctx.read()).expect("place resolves");
    ctx.transaction()
        .try_place(resolved)
        .expect("place commits")
}

fn mine_from(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    target_point: [f32; 3],
    tool: u16,
) -> MutationOutcome {
    let actor = ActorKey::Player(session);
    let eye = [pos[0], pos[1] + 1.62, pos[2]];
    let look = look_at(eye, target_point);
    ctx.stage(RuleEffect::Actor(player_actor(
        session, tag, "P", pos, look,
    )))
    .unwrap();
    let mut inv = InventoryRecord::empty();
    if tool != 0 {
        inv.slots[0] = ItemStack {
            item: tool,
            count: 1,
            durability: domain::durability_max(tool).unwrap_or(0),
        };
    }
    ctx.preload_inventory(actor, inv);
    let ctrl = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look,
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    let resolved = resolve_mine(actor, &ctrl, &ctx.read())
        .expect("mine resolves")
        .expect("mine target");
    ctx.transaction().try_mine(resolved).expect("mine commits")
}

fn run_support(ctx: &mut TickContext<'_>) {
    supports::run(
        ctx,
        RuleCall {
            phase: RulePhase::Support,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .unwrap();
}

#[test]
fn oak_log_axis_placement_and_mining_drop() {
    let mut state = authority();
    let session = admit_player(&mut state, 1, "Logger");
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let anchor = BlockPos::new(8, 3, 8);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_with_tunables(
        42,
        1,
        RuleTunables::source_defaults(),
    )))
    .unwrap();
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(key, 1, 1, flat_chunk(&[(anchor, STONE)])).unwrap(),
    );

    // PosY -> Axis::Y, NegY -> Axis::Y, PosX/NegX -> Axis::X, PosZ/NegZ -> Axis::Z.
    let cases = [
        (
            [8.5, 4.0, 6.5],
            [8.5, 4.0, 8.5],
            BlockPos::new(8, 4, 8),
            Axis::Y,
        ),
        (
            [8.5, 1.0, 6.5],
            [8.5, 3.0, 8.5],
            BlockPos::new(8, 2, 8),
            Axis::Y,
        ),
        (
            [11.5, 2.0, 8.5],
            [9.0, 3.5, 8.5],
            BlockPos::new(9, 3, 8),
            Axis::X,
        ),
        (
            [5.5, 2.0, 8.5],
            [8.0, 3.5, 8.5],
            BlockPos::new(7, 3, 8),
            Axis::X,
        ),
        (
            [8.5, 2.0, 11.5],
            [8.5, 3.5, 9.0],
            BlockPos::new(8, 3, 9),
            Axis::Z,
        ),
        (
            [8.5, 2.0, 5.5],
            [8.5, 3.5, 8.0],
            BlockPos::new(8, 3, 7),
            Axis::Z,
        ),
    ];
    for (player_pos, hit_point, expected_pos, expected_axis) in cases {
        place_from(&mut ctx, session, 1, player_pos, hit_point, ITEM_OAK_LOG);
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, expected_pos),
            Some(BlockState::oak_log(expected_axis).id()),
            "placed oak log at {expected_pos:?} expected axis {expected_axis:?}"
        );
    }

    // Mining rotated Axis::X and Axis::Z oak logs drops ITEM_OAK_LOG.
    mine_from(&mut ctx, session, 1, [11.5, 2.0, 8.5], [9.5, 3.5, 8.5], 0);
    mine_from(&mut ctx, session, 1, [8.5, 2.0, 11.5], [8.5, 3.5, 9.5], 0);
    let read = ctx.read();
    let drops = read.drops(key);
    assert_eq!(
        drops
            .iter()
            .filter(|d| d.stack.item == ITEM_OAK_LOG)
            .map(|d| u32::from(d.stack.count))
            .sum::<u32>(),
        2
    );
}

#[test]
fn furnace_facing_lit_sync_emission_item_preservation_and_mining() {
    let mut state = authority();
    let session = admit_player(&mut state, 2, "Smelter");
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let fast = tunables_with(3, 2, 3);
    let furnace_pos = BlockPos::new(6, 1, 8);
    let wall_pos = BlockPos::new(7, 1, 8);

    // Stage world and place furnace while facing East (+X) so furnace faces West.
    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, flat_chunk(&[(wall_pos, STONE)])).unwrap(),
        );
        ctx.stage(RuleEffect::Environment(env_with_tunables(42, 0, fast)))
            .unwrap();
        let look_east = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, -0.5).unwrap();
        place_with_look(
            &mut ctx,
            session,
            2,
            [4.5, 1.0, 8.5],
            look_east,
            ITEM_FURNACE,
        );
        let placed = ctx.read().block(Dimension::OVERWORLD, furnace_pos).unwrap();
        assert_eq!(
            placed,
            BlockState::furnace(HorizontalFacing::West, false).id()
        );
        assert_eq!(world::block_emission(placed), 0);
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = stack(ITEM_RAW_IRON, 1);
        inv.slots[1] = stack(ITEM_COAL, 1);
        ctx.preload_inventory(ActorKey::Player(session), inv);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }
    let fref = state
        .settled_read()
        .unwrap()
        .container_at(Dimension::OVERWORLD, furnace_pos, ContainerKind::Furnace)
        .expect("furnace slot allocated")
        .reference;

    // Tick 0: deliver and drain initial ChunkSnapshot so subsequent block mutations emit BlockChanges.
    let init_tick = state.advance_tick_full().unwrap();
    assert!(
        init_tick
            .events
            .iter()
            .any(|routed| matches!(routed.event(), Event::ChunkSnapshot(_))),
        "initial tick should deliver ChunkSnapshot"
    );
    let _ = state.take_outbox(session, 64, 1_048_576).unwrap();

    // Tick 1: open rotated furnace and move raw iron + coal into input/fuel slots over wire.
    let look_furnace = look_at([4.5, 2.62, 8.5], [6.5, 1.5, 8.5]);
    for (seq, command) in [
        (1, Command::OpenContainer(look_furnace)),
        (
            2,
            Command::MenuClick(
                MenuClick::try_new(
                    MenuTarget::Container(fref),
                    MenuAction::Swap {
                        slot: 0,
                        hotbar: HotbarSlot::new(0).unwrap(),
                    },
                )
                .unwrap(),
            ),
        ),
        (
            3,
            Command::MenuClick(
                MenuClick::try_new(
                    MenuTarget::Container(fref),
                    MenuAction::Swap {
                        slot: 1,
                        hotbar: HotbarSlot::new(1).unwrap(),
                    },
                )
                .unwrap(),
            ),
        ),
    ] {
        state
            .submit(
                session,
                protocol::PlayIntent::Sequenced {
                    sequence: seq,
                    command,
                },
            )
            .unwrap();
    }
    state.advance_tick_full().unwrap();
    let _ = state.take_outbox(session, 64, 1_048_576).unwrap();

    // Tick 2 (ignition): furnace consumes coal, flips block to lit=true preserving West facing,
    // emits BlockChanges, and preserves container slot + generation + open viewer lease.
    let tick2 = state.advance_tick_full().unwrap();
    let _ = state.take_outbox(session, 64, 1_048_576).unwrap();
    let settled_lit = state.settled_read().unwrap();
    let lit_block = settled_lit
        .block(Dimension::OVERWORLD, furnace_pos)
        .unwrap();
    assert_eq!(
        lit_block,
        BlockState::furnace(HorizontalFacing::West, true).id()
    );
    assert_eq!(world::block_emission(lit_block), 13);
    assert!(
        tick2.events.iter().any(|routed| matches!(
            routed.event(),
            Event::BlockChanges(batch) if batch.changes().iter().any(|c| c.block() == lit_block)
        )),
        "ignition must publish BlockChanges for the lit furnace"
    );
    let active_record = settled_lit
        .container_at(Dimension::OVERWORLD, furnace_pos, ContainerKind::Furnace)
        .expect("furnace slot preserved across lit flip");
    assert_eq!(active_record.reference, fref);
    assert_eq!(
        settled_lit.viewer(session).map(|lease| lease.reference()),
        Some(fref),
        "viewer lease stays open across lit flip"
    );

    // Advance 3 more ticks: smelting completes and fuel expires -> lit=false with BlockChanges.
    let mut burnout_events = Vec::new();
    for _ in 0..3 {
        burnout_events.extend(state.advance_tick_full().unwrap().events);
        let _ = state.take_outbox(session, 64, 1_048_576).unwrap();
    }
    let settled = state.settled_read().unwrap();
    let unlit_block = settled.block(Dimension::OVERWORLD, furnace_pos).unwrap();
    assert_eq!(
        unlit_block,
        BlockState::furnace(HorizontalFacing::West, false).id()
    );
    assert_eq!(world::block_emission(unlit_block), 0);
    assert!(
        burnout_events.iter().any(|routed| matches!(
            routed.event(),
            Event::BlockChanges(batch) if batch.changes().iter().any(|c| c.block() == unlit_block)
        )),
        "burnout must publish BlockChanges for the unlit furnace"
    );
    let done_record = settled
        .container_at(Dimension::OVERWORLD, furnace_pos, ContainerKind::Furnace)
        .unwrap();
    assert!(matches!(
        done_record.slots,
        ContainerSlots::Furnace { slots, fuel: 0, .. }
            if slots[2].item == ITEM_IRON_INGOT && slots[2].count == 1
    ));

    // Also test furnaces::advance lit sync + mining a lit rotated furnace drops furnace + items.
    let mut ctx = TickContext::restage(&mut state, TickBudget::full());
    let reload_before = ctx
        .read()
        .container_at(Dimension::OVERWORLD, furnace_pos, ContainerKind::Furnace)
        .unwrap();
    let reload_after = ContainerRecord {
        slots: ContainerSlots::Furnace {
            slots: [
                stack(ITEM_RAW_IRON, 1),
                stack(ITEM_COAL, 1),
                stack(ITEM_IRON_INGOT, 1),
            ],
            fuel: 0,
            burn_total: 0,
            progress: 0,
        },
        ..reload_before.clone()
    };
    ctx.stage(RuleEffect::Container {
        before: reload_before.clone(),
        after: reload_after,
    })
    .unwrap();
    furnaces::advance(&mut ctx, &[reload_before.reference]).unwrap();
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, furnace_pos),
        Some(BlockState::furnace(HorizontalFacing::West, true).id())
    );
    mine_from(
        &mut ctx,
        session,
        2,
        [4.5, 1.0, 8.5],
        [6.5, 1.5, 8.5],
        ITEM_STONE_PICKAXE,
    );
    let drop_items: Vec<u16> = ctx.read().drops(key).iter().map(|d| d.stack.item).collect();
    assert!(drop_items.contains(&ITEM_FURNACE));
    assert!(drop_items.contains(&ITEM_RAW_IRON));
    assert!(drop_items.contains(&ITEM_IRON_INGOT));
}

#[test]
fn chest_facing_pairing_sneak_pairing_unpairing_and_mining() {
    let mut state = authority();
    let session = admit_player(&mut state, 3, "Quartermaster");
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let chest_a = BlockPos::new(8, 1, 8);
    let chest_b = BlockPos::new(7, 1, 8);
    let chest_c = BlockPos::new(9, 1, 8);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_with_tunables(
        42,
        1,
        RuleTunables::source_defaults(),
    )))
    .unwrap();
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, flat_chunk(&[])).unwrap());

    // Look with yaw = PI (yaw_to_facing = North) -> chest faces opposite = South, Single.
    let look_north = LookAngles::try_new(std::f32::consts::PI, -0.7).unwrap();
    place_with_look(
        &mut ctx,
        session,
        3,
        [8.5, 1.0, 6.5],
        look_north,
        ITEM_CHEST,
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, chest_a),
        Some(BlockState::chest(HorizontalFacing::South, ChestType::Single).id())
    );

    // Put coal inside chest A so pairing and unpairing must preserve its slot and items.
    let a_before = ctx
        .read()
        .container_at(Dimension::OVERWORLD, chest_a, ContainerKind::Chest)
        .expect("chest A container");
    let mut a_items = [ItemStack::default(); 27];
    a_items[0] = stack(ITEM_COAL, 5);
    ctx.stage(RuleEffect::Container {
        before: a_before.clone(),
        after: ContainerRecord {
            slots: ContainerSlots::Chest(a_items),
            ..a_before
        },
    })
    .unwrap();

    // Non-sneak placement at chest_b (West = South.clockwise() from A) pairs atomically.
    place_with_look(
        &mut ctx,
        session,
        3,
        [7.5, 1.0, 6.5],
        look_north,
        ITEM_CHEST,
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, chest_a),
        Some(BlockState::chest(HorizontalFacing::South, ChestType::Left).id())
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, chest_b),
        Some(BlockState::chest(HorizontalFacing::South, ChestType::Right).id())
    );
    let a_after_pair = ctx
        .read()
        .container_at(Dimension::OVERWORLD, chest_a, ContainerKind::Chest)
        .expect("chest A slot survives pairing");
    assert_eq!(a_after_pair.slots, ContainerSlots::Chest(a_items));

    // Store raw iron in chest B, mine B, and run Support -> drops chest + iron, A resets to Single.
    let b_before = ctx
        .read()
        .container_at(Dimension::OVERWORLD, chest_b, ContainerKind::Chest)
        .expect("chest B container");
    let mut b_items = [ItemStack::default(); 27];
    b_items[0] = stack(ITEM_RAW_IRON, 3);
    ctx.stage(RuleEffect::Container {
        before: b_before.clone(),
        after: ContainerRecord {
            slots: ContainerSlots::Chest(b_items),
            ..b_before
        },
    })
    .unwrap();
    mine_from(&mut ctx, session, 3, [7.5, 1.0, 6.5], [7.5, 1.5, 8.5], 0);
    run_support(&mut ctx);
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, chest_a),
        Some(BlockState::chest(HorizontalFacing::South, ChestType::Single).id())
    );
    assert_eq!(
        ctx.read()
            .container_at(Dimension::OVERWORLD, chest_a, ContainerKind::Chest)
            .expect("chest A slot survives unpairing")
            .slots,
        ContainerSlots::Chest(a_items)
    );
    let dropped_items: Vec<u16> = ctx.read().drops(key).iter().map(|d| d.stack.item).collect();
    assert!(dropped_items.contains(&ITEM_CHEST));
    assert!(dropped_items.contains(&ITEM_RAW_IRON));

    // Sneak-placing against the East (PosX) face of A adopts A's South facing and pairs.
    let sneak_look = look_at([11.5, 2.62, 8.5], [9.0, 1.5, 8.5]);
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        3,
        "P",
        [11.5, 1.0, 8.5],
        sneak_look,
    )))
    .unwrap();
    set_sneaking(&mut ctx, session, sneak_look, true);
    place_with_look(
        &mut ctx,
        session,
        3,
        [11.5, 1.0, 8.5],
        sneak_look,
        ITEM_CHEST,
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, chest_c),
        Some(BlockState::chest(HorizontalFacing::South, ChestType::Left).id())
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, chest_a),
        Some(BlockState::chest(HorizontalFacing::South, ChestType::Right).id())
    );
    assert_eq!(
        ctx.read()
            .container_at(Dimension::OVERWORLD, chest_a, ContainerKind::Chest)
            .expect("chest A slot survives sneak pairing")
            .slots,
        ContainerSlots::Chest(a_items)
    );
}

#[test]
fn leaves_persistent_placement_distance_cascade_and_random_tick_decay() {
    let mut state = authority();
    let session = admit_player(&mut state, 4, "Forester");
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let trunk = BlockPos::new(8, 2, 8);
    let leaf1 = BlockPos::new(9, 2, 8);
    let leaf2 = BlockPos::new(10, 2, 8);
    let leaf3 = BlockPos::new(11, 2, 8);
    let seed = (1i64..200)
        .find(|&s| harvest::leaf_sapling(s, 0, leaf1) && !harvest::leaf_sapling(s, 0, leaf2))
        .expect("seed with one sapling hit and one miss");
    let tunables = tunables_with(1600, 200, 64);

    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_with_tunables(
        seed, 1, tunables,
    )))
    .unwrap();
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            flat_chunk(&[
                (trunk, OAK_LOG),
                (leaf1, BlockState::leaves(1, false).unwrap().id()),
                (leaf2, BlockState::leaves(2, false).unwrap().id()),
                (leaf3, BlockState::leaves(3, false).unwrap().id()),
            ]),
        )
        .unwrap(),
    );

    // Player-placed leaves set persistent=true with computed distance (1 next to log, 7 isolated).
    let placed_near = BlockPos::new(8, 3, 8);
    let placed_far = BlockPos::new(3, 1, 3);
    place_from(
        &mut ctx,
        session,
        4,
        [8.5, 3.0, 6.5],
        [8.5, 3.0, 8.5],
        ITEM_LEAVES,
    );
    place_from(
        &mut ctx,
        session,
        4,
        [3.5, 1.0, 5.5],
        [3.5, 1.0, 3.5],
        ITEM_LEAVES,
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, placed_near),
        Some(BlockState::leaves(1, true).unwrap().id())
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, placed_far),
        Some(BlockState::leaves(7, true).unwrap().id())
    );

    // Breaking the trunk cascades all disconnected leaves to distance=7 preserving persistent.
    let trunk_obs = ctx.read().observation(Dimension::OVERWORLD, trunk).unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(trunk_obs, AIR).unwrap()],
        )
        .unwrap();
    run_support(&mut ctx);
    for pos in [leaf1, leaf2, leaf3] {
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, pos),
            Some(BlockState::leaves(7, false).unwrap().id()),
            "natural leaf at {pos:?} cascades to distance 7"
        );
    }
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, placed_near),
        Some(BlockState::leaves(7, true).unwrap().id()),
        "player-placed leaf updates distance while staying persistent"
    );

    // Random ticks decay natural distance=7 leaves (dropping sapling on hit) and spare persistent.
    for tick in 2..400u64 {
        ctx.stage(RuleEffect::Environment(env_with_tunables(
            seed, tick, tunables,
        )))
        .unwrap();
        random_blocks::advance(&mut ctx, &[key]).unwrap();
        if ctx.read().block(Dimension::OVERWORLD, leaf1) == Some(AIR)
            && ctx.read().block(Dimension::OVERWORLD, leaf2) == Some(AIR)
        {
            break;
        }
    }
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, leaf1), Some(AIR));
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, leaf2), Some(AIR));
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, placed_near),
        Some(BlockState::leaves(7, true).unwrap().id())
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, placed_far),
        Some(BlockState::leaves(7, true).unwrap().id())
    );
    assert!(
        ctx.read()
            .drops(key)
            .iter()
            .any(|d| d.stack.item == ITEM_SAPLING),
        "decaying leaf with positive harvest roll drops sapling"
    );
}

#[test]
fn door_hinge_selection_dual_half_toggle_and_collision_raycast() {
    let mut state = authority();
    let session = admit_player(&mut state, 5, "Builder");
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_with_tunables(
        42,
        1,
        RuleTunables::source_defaults(),
    )))
    .unwrap();
    // Place a solid wall at (3, 1..=2, 8) (West = right side when facing South) and an existing
    // lower door at (11, 1, 8) (East = left side when facing South).
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            flat_chunk(&[
                (BlockPos::new(3, 1, 8), STONE),
                (BlockPos::new(3, 2, 8), STONE),
                (
                    BlockPos::new(11, 1, 8),
                    BlockState::door(
                        HorizontalFacing::South,
                        DoorHalf::Lower,
                        DoorHinge::Left,
                        false,
                    )
                    .id(),
                ),
                (
                    BlockPos::new(11, 2, 8),
                    BlockState::door(
                        HorizontalFacing::South,
                        DoorHalf::Upper,
                        DoorHinge::Left,
                        false,
                    )
                    .id(),
                ),
            ]),
        )
        .unwrap(),
    );

    // 1. Click-position hinge bias (yaw near 0 -> facing South; East=+X is left, West=-X is right).
    let click_left = BlockPos::new(7, 1, 8);
    let click_right = BlockPos::new(13, 1, 8);
    place_from(
        &mut ctx,
        session,
        5,
        [7.75, 1.0, 10.5],
        [7.75, 1.0, 8.5],
        ITEM_DOOR,
    );
    place_from(
        &mut ctx,
        session,
        5,
        [13.25, 1.0, 10.5],
        [13.25, 1.0, 8.5],
        ITEM_DOOR,
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, click_left),
        Some(
            BlockState::door(
                HorizontalFacing::South,
                DoorHalf::Lower,
                DoorHinge::Left,
                false
            )
            .id()
        )
    );
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(7, 2, 8)),
        Some(
            BlockState::door(
                HorizontalFacing::South,
                DoorHalf::Upper,
                DoorHinge::Left,
                false
            )
            .id()
        )
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, click_right),
        Some(
            BlockState::door(
                HorizontalFacing::South,
                DoorHalf::Lower,
                DoorHinge::Right,
                false
            )
            .id()
        )
    );
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(13, 2, 8)),
        Some(
            BlockState::door(
                HorizontalFacing::South,
                DoorHalf::Upper,
                DoorHinge::Right,
                false
            )
            .id()
        )
    );

    // 2. Adjacent solid wall on right side forces Right hinge even when clicking left half.
    let wall_door = BlockPos::new(4, 1, 8);
    place_from(
        &mut ctx,
        session,
        5,
        [4.75, 1.0, 10.5],
        [4.75, 1.0, 8.5],
        ITEM_DOOR,
    );
    assert_eq!(
        state_of(ctx.read().block(Dimension::OVERWORLD, wall_door).unwrap())
            .and_then(BlockState::door_hinge),
        Some(DoorHinge::Right)
    );

    // 3. Adjacent lower door on left side (11,1,8) forces Right hinge for double-door symmetry.
    let pair_door = BlockPos::new(10, 1, 8);
    place_from(
        &mut ctx,
        session,
        5,
        [10.75, 1.0, 10.5],
        [10.75, 1.0, 8.5],
        ITEM_DOOR,
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, pair_door),
        Some(
            BlockState::door(
                HorizontalFacing::South,
                DoorHalf::Lower,
                DoorHinge::Right,
                false
            )
            .id()
        )
    );
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(10, 2, 8)),
        Some(
            BlockState::door(
                HorizontalFacing::South,
                DoorHalf::Upper,
                DoorHinge::Right,
                false
            )
            .id()
        )
    );

    // 4. Toggling by hitting the UPPER half flips open on BOTH halves atomically.
    let toggle_pos = [13.5, 1.0, 10.5];
    let toggle_look = look_at([13.5, 2.62, 10.5], [13.5, 2.5, 8.9]);
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        5,
        "P",
        toggle_pos,
        toggle_look,
    )))
    .unwrap();
    let interaction = AuthorityInteraction {
        session,
        kind: InteractionKind::Door,
        look: toggle_look,
        sequence: 1,
    };
    world_mutation::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::Interaction,
            actor: None,
            command: None,
            internal: Some(&interaction),
        },
    )
    .unwrap();
    let open_right_lower = BlockState::door(
        HorizontalFacing::South,
        DoorHalf::Lower,
        DoorHinge::Right,
        true,
    )
    .id();
    let open_right_upper = BlockState::door(
        HorizontalFacing::South,
        DoorHalf::Upper,
        DoorHinge::Right,
        true,
    )
    .id();
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, click_right),
        Some(open_right_lower)
    );
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(13, 2, 8)),
        Some(open_right_upper)
    );

    // 5. Right-hinge open South door swings clockwise to West (-X), opposite of Left-hinge (+X).
    let open_left_lower = BlockState::door(
        HorizontalFacing::South,
        DoorHalf::Lower,
        DoorHinge::Left,
        true,
    )
    .id();
    let right_box = world::block_collision_box(open_right_lower, || None).unwrap();
    let left_box = world::block_collision_box(open_left_lower, || None).unwrap();
    assert_eq!(
        right_box,
        CollisionBox::new([0.0, 0.0, 0.0], [3.0 / 16.0, 1.0, 1.0])
    );
    assert_eq!(
        left_box,
        CollisionBox::new([13.0 / 16.0, 0.0, 0.0], [1.0, 1.0, 1.0])
    );
    assert_eq!(
        world::block_collision_box(open_right_upper, || None),
        Some(right_box)
    );

    let view = ctx.read();
    let hit_west_slab = cast_target_ray(
        &view,
        Dimension::OVERWORLD,
        [13.1, 2.5, 10.5],
        [0.0, 0.0, -1.0],
        4.0,
    )
    .unwrap();
    assert_eq!(
        hit_west_slab.map(|h| h.observed.pos),
        Some(BlockPos::new(13, 2, 8)),
        "right-hinge open upper door blocks the West (-X) edge"
    );
    let miss_east_side = cast_target_ray(
        &view,
        Dimension::OVERWORLD,
        [13.9, 2.5, 10.5],
        [0.0, 0.0, -1.0],
        4.0,
    )
    .unwrap();
    assert_eq!(
        miss_east_side, None,
        "right-hinge open upper door leaves the East (+X) side open"
    );
    assert_eq!(
        state_of(open_right_lower).map(BlockState::block),
        Some(BlockId::Door)
    );
}
