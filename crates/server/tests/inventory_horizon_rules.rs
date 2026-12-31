use domain::items::{
    ITEM_CHEST, ITEM_COAL, ITEM_COBBLESTONE, ITEM_DIRT, ITEM_DOOR, ITEM_FURNACE, ITEM_IRON_HELMET,
    ITEM_IRON_HOE, ITEM_IRON_INGOT, ITEM_OAK_LOG, ITEM_OAK_PLANKS, ITEM_RAW_IRON, ITEM_SAPLING,
    ITEM_SMOOTH_STONE, ITEM_STICK, ITEM_STONE, ITEM_STONE_HOE, ITEM_STONE_PICKAXE,
    ITEM_STONE_SWORD, ITEM_WHITE_WOOL, ITEM_WOODEN_SWORD, ITEM_WORKBENCH, fuel_burn_ticks,
    smelting_output,
};
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, ContainerKind,
    ContainerRef, CraftingSize, Dimension, DragMode, FiniteVec3, HeldActions, HotbarSlot,
    LookAngles, MenuAction, MenuClick, MenuTarget, MotionState, MotionStateParts, Movement,
    PlayerControl, PlayerControlParts, PlayerId, SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation,
    ChunkKey, ContainerRecord, ContainerSlots, DamageCause, EnvironmentState, InventoryRecord,
    RuleCall, RuleEffect, RulePhase, RuleTunables, ServerLimits, SessionKey, TickBudget,
    TransportKind, ViewLease,
};
use server::core::command_outcome::CommandDisposition;
use server::core::world::ReadyChunk;
use server::rules::{containers, crafting, furnaces, inventory, menu, mining};
use server::state::{AuthorityState, TickContext};
use storage::{
    ChestSlot, Chunk, ChunkCodec, ChunkKey as SaveChunkKey, ChunkSave, ContainerSnapshot, DropSlot,
    FurnaceSlot, ItemStack, PlayerId as SavePlayerId, PlayerLocation, PlayerSave, StorageKind,
};

fn chest_ref() -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1).unwrap()
}

fn furnace_ref() -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Furnace, 0, 1).unwrap()
}

fn stack(item: u16, count: u8, durability: u16) -> ItemStack {
    ItemStack {
        item,
        count,
        durability,
        components: None,
    }
}

fn s(item: u16, count: u8) -> ItemStack {
    stack(item, count, 0)
}

fn limits() -> ServerLimits {
    ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap()
}

fn env() -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: 1,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn air_chunk() -> Chunk {
    Chunk {
        sections: (0..24)
            .map(|_| ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: Vec::new(),
                packed: Vec::new(),
            })
            .collect(),
        biomes: storage::uniform_biome_sections(0),
        drops: vec![DropSlot::default(); 32],
        furnaces: vec![FurnaceSlot::default(); 32],
        chests: vec![ChestSlot::default(); 16],
    }
}

fn admit(state: &mut AuthorityState, seed: u8) -> SessionKey {
    let bytes = [seed, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];
    let start = LoginStart::new(PlayerId::try_from_bytes(bytes).unwrap(), "Horizon", 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    state
        .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap()
}

fn obs(pos: BlockPos, block: u16) -> BlockObservation {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    };
    BlockObservation::try_new(key, 1, 1, pos, block).unwrap()
}

fn setup_player(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    inv: InventoryRecord,
    controls: Option<PlayerControl>,
    ready_chunk: Option<Chunk>,
) -> ActorKey {
    let actor = ActorKey::Player(session);
    let look = LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap();
    let pos = [0.5, 64.0, 0.5];
    ctx.stage(RuleEffect::Environment(env())).unwrap();
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            actor,
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new(pos).unwrap(),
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
            ActorBody::Player(PlayerSave {
                player_id: SavePlayerId::from_bytes([session.get() as u8; 16]),
                revision: 1,
                display_name: "Horizon".into(),
                current: PlayerLocation {
                    dimension: 0,
                    position: pos,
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
                armor: std::array::from_fn(|_| ItemStack::default()),
            }),
        )
        .unwrap(),
    ))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        drag: None,
        key: actor,
        controls,
        locomotion: domain::LocomotionState::default(),
        has_view: true,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 300,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 0.0,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
        item_cooldowns: Default::default(),
    }))
    .unwrap();
    ctx.preload_inventory(actor, inv);
    if let Some(chunk) = ready_chunk {
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chunk).unwrap());
    }
    actor
}

fn try_click(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    seq: u64,
    target: MenuTarget,
    action: MenuAction,
) -> Result<CommandDisposition, server::contracts::ServerError> {
    let envelope = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence: seq,
        arrival_index: seq,
        command: Command::MenuClick(MenuClick::try_new(target, action).unwrap()),
    })
    .unwrap();
    if matches!(target, MenuTarget::Container(_)) {
        menu::settle_container_click(ctx, &envelope)
    } else {
        menu::admit_click(ctx, &envelope)
    }
}

fn click(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    seq: u64,
    target: MenuTarget,
    action: MenuAction,
) {
    try_click(ctx, session, seq, target, action).unwrap();
}

fn furnace_record(
    input: ItemStack,
    fuel: ItemStack,
    output: ItemStack,
    burn: u32,
    burn_total: u32,
    progress: u32,
) -> ContainerRecord {
    ContainerRecord {
        reference: furnace_ref(),
        revision: 1,
        slots: ContainerSlots::Furnace {
            slots: [input, fuel, output],
            fuel: burn,
            burn_total,
            progress,
        },
    }
}

fn furnace_parts(ctx: &TickContext<'_>) -> ([ItemStack; 3], u32, u32, u32) {
    match ctx.read().container(furnace_ref()).unwrap().slots {
        ContainerSlots::Furnace {
            slots,
            fuel,
            burn_total,
            progress,
        } => (slots, fuel, burn_total, progress),
        ContainerSlots::Chest(_) => panic!("expected furnace"),
    }
}

#[test]
fn furnace_combustion_decay_fuels_guards_and_codec_round_trip() {
    for (item, dur) in [
        (ITEM_COAL, 1600),
        (ITEM_OAK_LOG, 300),
        (ITEM_OAK_PLANKS, 300),
        (ITEM_WORKBENCH, 300),
        (ITEM_CHEST, 300),
        (ITEM_DOOR, 200),
        (ITEM_WOODEN_SWORD, 200),
        (ITEM_STICK, 100),
        (ITEM_SAPLING, 100),
        (ITEM_WHITE_WOOL, 100),
    ] {
        assert_eq!(fuel_burn_ticks(item), Some(dur));
    }
    assert_eq!(smelting_output(ITEM_COBBLESTONE), Some(ITEM_STONE));
    assert_eq!(smelting_output(ITEM_STONE), Some(ITEM_SMOOTH_STONE));

    let mut auth = AuthorityState::try_new(limits(), 7).unwrap();
    let session = admit(&mut auth, 1);
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    setup_player(&mut ctx, session, InventoryRecord::empty(), None, None);
    let fref = furnace_ref();
    ctx.preload_container(furnace_record(
        s(ITEM_RAW_IRON, 16),
        s(ITEM_COAL, 1),
        ItemStack::default(),
        0,
        0,
        0,
    ));
    for _ in 0..1601 {
        furnaces::advance(&mut ctx, &[fref]).unwrap();
    }
    let (slots, burn, burn_total, progress) = furnace_parts(&ctx);
    assert_eq!(
        (slots[0].count, slots[2].count, burn, burn_total, progress),
        (8, 8, 0, 0, 0)
    );

    ctx.preload_container(furnace_record(
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
        5,
        100,
        10,
    ));
    furnaces::advance(&mut ctx, &[fref]).unwrap();
    assert_eq!((furnace_parts(&ctx).1, furnace_parts(&ctx).3), (4, 0));

    ctx.preload_container(furnace_record(
        s(ITEM_RAW_IRON, 1),
        s(ITEM_STICK, 1),
        ItemStack::default(),
        0,
        0,
        0,
    ));
    for _ in 0..100 {
        furnaces::advance(&mut ctx, &[fref]).unwrap();
    }
    assert_eq!(
        (
            furnace_parts(&ctx).1,
            furnace_parts(&ctx).2,
            furnace_parts(&ctx).3
        ),
        (1, 100, 100)
    );
    furnaces::advance(&mut ctx, &[fref]).unwrap();
    assert_eq!(
        (
            furnace_parts(&ctx).1,
            furnace_parts(&ctx).2,
            furnace_parts(&ctx).3
        ),
        (0, 0, 98)
    );

    let mut gauth = AuthorityState::try_new(limits(), 7).unwrap();
    let gsession = admit(&mut gauth, 5);
    let mut gctx = TickContext::harness(&mut gauth, TickBudget::full());
    let mut fchunk = air_chunk();
    fchunk.sections[0].single = 9;
    fchunk.furnaces[0] = FurnaceSlot {
        generation: 1,
        active: true,
        block_index: 0,
        input: s(ITEM_DIRT, 1),
        fuel: ItemStack::default(),
        output: ItemStack::default(),
        burn_ticks: 50,
        burn_total: 100,
        progress_ticks: 42,
    };
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_STONE_SWORD, 1, 50);
    inv.slots[1] = s(ITEM_DIRT, 1);
    setup_player(&mut gctx, gsession, inv, None, Some(fchunk));
    gctx.stage(RuleEffect::Viewer {
        session: gsession,
        view: Some(ViewLease::new(gsession, fref)),
    })
    .unwrap();
    click(
        &mut gctx,
        gsession,
        1,
        MenuTarget::Container(fref),
        MenuAction::Swap {
            slot: 0,
            hotbar: HotbarSlot::new(0).unwrap(),
        },
    );
    assert_eq!(
        (furnace_parts(&gctx).3, furnace_parts(&gctx).0[0].clone()),
        (0, stack(ITEM_STONE_SWORD, 1, 50))
    );
    click(
        &mut gctx,
        gsession,
        2,
        MenuTarget::Container(fref),
        MenuAction::Swap {
            slot: 1,
            hotbar: HotbarSlot::new(1).unwrap(),
        },
    );
    click(
        &mut gctx,
        gsession,
        3,
        MenuTarget::Container(fref),
        MenuAction::Swap {
            slot: 2,
            hotbar: HotbarSlot::new(1).unwrap(),
        },
    );
    assert_eq!(
        (
            furnace_parts(&gctx).0[1].clone(),
            furnace_parts(&gctx).0[2].clone()
        ),
        (ItemStack::default(), ItemStack::default())
    );

    let mut chunk = air_chunk();
    chunk.sections[0].single = 9;
    chunk.furnaces[0] = FurnaceSlot {
        generation: 1,
        active: true,
        block_index: 0,
        input: stack(ITEM_STONE_SWORD, 1, 77),
        fuel: stack(ITEM_WOODEN_SWORD, 1, 19),
        output: stack(ITEM_IRON_INGOT, 3, 0),
        burn_ticks: 120,
        burn_total: 200,
        progress_ticks: 55,
    };
    let save = ChunkSave {
        key: SaveChunkKey {
            dimension: 0,
            x: 0,
            z: 0,
        },
        revision: 1,
        chunk,
    };
    let mut codec = ChunkCodec::try_new().unwrap();
    let mut buf = vec![0u8; 65536];
    let n = codec.encode_into(&save, &mut buf).unwrap();
    let decoded = codec.decode(save.key, save.revision, &buf[..n]).unwrap();
    assert_eq!(decoded.chunk.furnaces[0], save.chunk.furnaces[0]);
}

#[test]
fn cobblestone_loop_mirrored_hoes_and_repair_crafting() {
    let mut auth = AuthorityState::try_new(limits(), 7).unwrap();
    let session = admit(&mut auth, 2);
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    let mut inv = InventoryRecord::empty();
    inv.crafting_size = CraftingSize::Workbench;
    inv.crafting = [
        s(ITEM_COBBLESTONE, 1),
        s(ITEM_COBBLESTONE, 1),
        s(ITEM_COBBLESTONE, 1),
        s(ITEM_COBBLESTONE, 1),
        ItemStack::default(),
        s(ITEM_COBBLESTONE, 1),
        s(ITEM_COBBLESTONE, 1),
        s(ITEM_COBBLESTONE, 1),
        s(ITEM_COBBLESTONE, 1),
    ];
    let actor = setup_player(&mut ctx, session, inv, None, None);
    click(
        &mut ctx,
        session,
        1,
        MenuTarget::Workbench,
        MenuAction::QuickMove { slot: 0 },
    );
    assert_eq!(
        ctx.read().inventory(actor).unwrap().slots[8],
        s(ITEM_FURNACE, 1)
    );

    for (mat, out, max_d) in [
        (ITEM_COBBLESTONE, ITEM_STONE_HOE, 131),
        (ITEM_IRON_INGOT, ITEM_IRON_HOE, 250),
    ] {
        for mirrored in [false, true] {
            let mut inv = InventoryRecord::empty();
            inv.crafting_size = CraftingSize::Workbench;
            inv.crafting = if mirrored {
                [
                    s(mat, 1),
                    s(mat, 1),
                    ItemStack::default(),
                    s(ITEM_STICK, 1),
                    ItemStack::default(),
                    ItemStack::default(),
                    s(ITEM_STICK, 1),
                    ItemStack::default(),
                    ItemStack::default(),
                ]
            } else {
                [
                    s(mat, 1),
                    s(mat, 1),
                    ItemStack::default(),
                    ItemStack::default(),
                    s(ITEM_STICK, 1),
                    ItemStack::default(),
                    ItemStack::default(),
                    s(ITEM_STICK, 1),
                    ItemStack::default(),
                ]
            };
            ctx.preload_inventory(actor, inv);
            click(
                &mut ctx,
                session,
                2,
                MenuTarget::Workbench,
                MenuAction::QuickMove { slot: 0 },
            );
            assert_eq!(
                ctx.read().inventory(actor).unwrap().slots[8],
                stack(out, 1, max_d)
            );
        }
    }

    for (item, grid_size, target) in [
        (
            ITEM_STONE_PICKAXE,
            CraftingSize::Personal,
            MenuTarget::Inventory,
        ),
        (
            ITEM_STONE_SWORD,
            CraftingSize::Workbench,
            MenuTarget::Workbench,
        ),
    ] {
        let mut inv = InventoryRecord::empty();
        inv.crafting_size = grid_size;
        inv.crafting[0] = stack(item, 1, 40);
        inv.crafting[1] = stack(item, 1, 50);
        ctx.preload_inventory(actor, inv);
        click(
            &mut ctx,
            session,
            3,
            target,
            MenuAction::QuickMove { slot: 0 },
        );
        assert_eq!(
            ctx.read().inventory(actor).unwrap().slots[8],
            stack(item, 1, 40 + 50 + 131 * 5 / 100)
        );
    }

    let mut mine_auth = AuthorityState::try_new(limits(), 7).unwrap();
    let mine_session = admit(&mut mine_auth, 3);
    let mut mctx = TickContext::harness(&mut mine_auth, TickBudget::full());
    let mut minv = InventoryRecord::empty();
    minv.slots[0] = stack(ITEM_STONE_PICKAXE, 1, 100);
    let controls = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap(),
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    let mactor = setup_player(&mut mctx, mine_session, minv, Some(controls), None);
    mctx.preload_block(obs(BlockPos::new(0, 65, 0), 0));
    mctx.preload_block(obs(BlockPos::new(0, 65, 1), 2));
    let call = RuleCall {
        phase: RulePhase::MiningStep,
        actor: Some(mactor),
        command: None,
        internal: None,
    };
    for _ in 0..12 {
        mining::run(&mut mctx, call).unwrap();
    }
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    assert_eq!(
        mctx.read().drops(key).first().map(|d| d.stack.item),
        Some(ITEM_COBBLESTONE)
    );
}

#[test]
fn menu_click_actions_drag_pickup_all_armor_break_and_close_overflow() {
    let mut auth = AuthorityState::try_new(limits(), 7).unwrap();
    let session = admit(&mut auth, 4);
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = s(ITEM_DIRT, 5);
    inv.slots[1] = stack(ITEM_IRON_HELMET, 1, 165);
    let mut chunk = air_chunk();
    chunk.sections[0].single = 11;
    chunk.chests[0] = ChestSlot {
        generation: 1,
        active: true,
        block_index: 0,
        items: std::array::from_fn(|_| ItemStack::default()),
    };
    let actor = setup_player(&mut ctx, session, inv, None, Some(chunk));

    click(
        &mut ctx,
        session,
        1,
        MenuTarget::Inventory,
        MenuAction::Pickup {
            slot: 36,
            primary: false,
        },
    );
    assert_eq!(
        (
            ctx.read().inventory(actor).unwrap().carried.clone(),
            ctx.read().inventory(actor).unwrap().slots[0].clone()
        ),
        (s(ITEM_DIRT, 3), s(ITEM_DIRT, 2))
    );
    click(
        &mut ctx,
        session,
        2,
        MenuTarget::Inventory,
        MenuAction::ThrowCarried { primary: false },
    );
    assert_eq!(
        ctx.read().inventory(actor).unwrap().carried,
        s(ITEM_DIRT, 2)
    );
    click(
        &mut ctx,
        session,
        3,
        MenuTarget::Inventory,
        MenuAction::QuickCraftStart {
            mode: DragMode::SingleEach,
        },
    );
    click(
        &mut ctx,
        session,
        4,
        MenuTarget::Inventory,
        MenuAction::QuickCraftAdd { slot: 9 },
    );
    click(
        &mut ctx,
        session,
        5,
        MenuTarget::Inventory,
        MenuAction::QuickCraftAdd { slot: 10 },
    );
    click(
        &mut ctx,
        session,
        6,
        MenuTarget::Inventory,
        MenuAction::QuickCraftEnd,
    );
    let after = ctx.read().inventory(actor).unwrap();
    assert_eq!(
        (
            after.slots[9].clone(),
            after.slots[10].clone(),
            after.carried.clone(),
        ),
        (s(ITEM_DIRT, 1), s(ITEM_DIRT, 1), ItemStack::default())
    );

    click(
        &mut ctx,
        session,
        7,
        MenuTarget::Inventory,
        MenuAction::Pickup {
            slot: 36,
            primary: true,
        },
    );
    click(
        &mut ctx,
        session,
        8,
        MenuTarget::Inventory,
        MenuAction::PickupAll { slot: 36 },
    );
    assert_eq!(
        ctx.read().inventory(actor).unwrap().carried,
        s(ITEM_DIRT, 4)
    );
    click(
        &mut ctx,
        session,
        9,
        MenuTarget::Inventory,
        MenuAction::ThrowCarried { primary: true },
    );
    assert_eq!(
        ctx.read().inventory(actor).unwrap().carried,
        ItemStack::default()
    );

    click(
        &mut ctx,
        session,
        10,
        MenuTarget::Inventory,
        MenuAction::QuickMove { slot: 37 },
    );
    assert_eq!(
        ctx.read().inventory(actor).unwrap().armor[0],
        stack(ITEM_IRON_HELMET, 1, 165)
    );

    let mut worn = std::array::from_fn(|_| ItemStack::default());
    worn[0] = stack(ITEM_IRON_HELMET, 1, 1);
    let reduced = inventory::settle_damage(DamageCause::Melee, 5.0, 2, &mut worn);
    assert!((reduced - 4.92).abs() < 1e-5);
    assert_eq!(worn[0], ItemStack::default());

    let cref = chest_ref();
    ctx.stage(RuleEffect::Viewer {
        session,
        view: Some(ViewLease::new(session, cref)),
    })
    .unwrap();
    let mut full = InventoryRecord::empty();
    full.slots = std::array::from_fn(|_| s(ITEM_STONE, 64));
    full.carried = s(ITEM_DIRT, 3);
    full.crafting[0] = s(ITEM_COBBLESTONE, 2);
    ctx.preload_inventory(actor, full);
    let close = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence: 11,
        arrival_index: 11,
        command: Command::CloseContainer,
    })
    .unwrap();
    containers::settle_command(&mut ctx, &close).unwrap();
    let closed = ctx.read().inventory(actor).unwrap();
    assert_eq!(
        (closed.carried.clone(), closed.crafting[0].clone()),
        (ItemStack::default(), ItemStack::default())
    );
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let drop_items: Vec<(u16, u8)> = ctx
        .read()
        .drops(key)
        .iter()
        .map(|d| (d.stack.item, d.stack.count))
        .collect();
    assert_eq!(drop_items, vec![(ITEM_DIRT, 8), (ITEM_COBBLESTONE, 2)]);
}

fn chunk_with_filled_drops(filled: usize) -> Chunk {
    let mut chunk = air_chunk();
    for slot in chunk.drops.iter_mut().take(filled) {
        *slot = DropSlot {
            generation: 1,
            active: true,
            block_index: 0,
            stack: stack(ITEM_STONE_SWORD, 1, 100),
            age_ticks: 0,
            pickup_delay_ticks: 0,
        };
    }
    chunk
}

#[test]
fn throw_slot_whole_craft_refuses_cumulatively_without_fencing() {
    let mut auth = AuthorityState::try_new(limits(), 7).unwrap();
    let session = admit(&mut auth, 10);
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    let mut inv = InventoryRecord::empty();
    inv.crafting[0] = s(ITEM_OAK_LOG, 64);
    let actor = setup_player(
        &mut ctx,
        session,
        inv,
        None,
        Some(chunk_with_filled_drops(31)),
    );
    let result = try_click(
        &mut ctx,
        session,
        1,
        MenuTarget::Inventory,
        MenuAction::ThrowSlot {
            slot: 0,
            whole: true,
        },
    );
    assert_eq!(
        result,
        Ok(CommandDisposition::Refused(
            domain::RejectReason::DropCapacity
        ))
    );
    assert_eq!(
        ctx.read().inventory(actor).unwrap().crafting[0],
        s(ITEM_OAK_LOG, 64)
    );
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    assert_eq!(ctx.read().drops(key).len(), 31);
}

#[test]
fn close_container_refuses_cumulatively_when_overflow_exceeds_drop_capacity() {
    let mut auth = AuthorityState::try_new(limits(), 7).unwrap();
    let session = admit(&mut auth, 11);
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    let mut chunk = chunk_with_filled_drops(31);
    chunk.sections[0].single = 11;
    chunk.chests[0] = ChestSlot {
        generation: 1,
        active: true,
        block_index: 0,
        items: std::array::from_fn(|_| ItemStack::default()),
    };
    let mut full = InventoryRecord::empty();
    full.slots = std::array::from_fn(|_| s(ITEM_STONE, 64));
    full.carried = s(ITEM_DIRT, 3);
    full.crafting[0] = s(ITEM_COBBLESTONE, 2);
    let actor = setup_player(&mut ctx, session, full, None, Some(chunk));
    ctx.stage(RuleEffect::Viewer {
        session,
        view: Some(ViewLease::new(session, chest_ref())),
    })
    .unwrap();
    let close = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence: 1,
        arrival_index: 1,
        command: Command::CloseContainer,
    })
    .unwrap();
    assert_eq!(
        containers::settle_command(&mut ctx, &close),
        Err(server::contracts::RuleReject::Wire(
            domain::RejectReason::DropCapacity
        ))
    );
    let after = ctx.read().inventory(actor).unwrap();
    assert_eq!(
        (after.carried.clone(), after.crafting[0].clone()),
        (s(ITEM_DIRT, 3), s(ITEM_COBBLESTONE, 2))
    );
}

#[test]
fn automatic_workbench_close_retains_items_when_drops_full_then_closes_when_space_frees() {
    let mut auth = AuthorityState::try_new(limits(), 7).unwrap();
    let session = admit(&mut auth, 12);
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    let mut full = InventoryRecord::empty();
    full.slots = std::array::from_fn(|_| s(ITEM_STONE, 64));
    full.crafting_size = CraftingSize::Workbench;
    full.crafting[0] = s(ITEM_DIRT, 3);
    let actor = setup_player(
        &mut ctx,
        session,
        full,
        None,
        Some(chunk_with_filled_drops(32)),
    );
    let mut rt = ctx.read().runtime(actor).unwrap().clone();
    rt.aux = ActorAux::Player {
        respawn: None,
        workbench: Some(BlockPos::new(0, 64, 0)),
    };
    ctx.stage(RuleEffect::Runtime(rt)).unwrap();
    let call = RuleCall {
        phase: RulePhase::WorkbenchLifecycle,
        actor: None,
        command: None,
        internal: None,
    };
    let deferred = crafting::run(&mut ctx, call).unwrap();
    assert_eq!((deferred.applied, deferred.carried), (0, 1));
    let retained = ctx.read().inventory(actor).unwrap();
    assert_eq!(retained.crafting_size, CraftingSize::Workbench);
    assert_eq!(retained.crafting[0], s(ITEM_DIRT, 3));

    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let first_drop = ctx.read().drops(key)[0].clone();
    ctx.stage(RuleEffect::DropPatch {
        before: first_drop,
        after: None,
    })
    .unwrap();
    let closed = crafting::run(&mut ctx, call).unwrap();
    assert_eq!((closed.applied, closed.carried), (1, 0));
    let after = ctx.read().inventory(actor).unwrap();
    assert_eq!(after.crafting_size, CraftingSize::Personal);
    assert_eq!(after.crafting[0], ItemStack::default());
    assert!(
        ctx.read()
            .drops(key)
            .iter()
            .any(|d| d.stack == s(ITEM_DIRT, 3))
    );
}

#[test]
fn cobbled_deepslate_crafting_and_new_ore_smelting_loops() {
    use domain::items::{
        ITEM_COBBLED_DEEPSLATE, ITEM_COPPER_INGOT, ITEM_DEEPSLATE, ITEM_GOLD_INGOT,
        ITEM_RAW_COPPER, ITEM_RAW_GOLD, ITEM_STONE_SHOVEL,
    };

    let mut auth = AuthorityState::try_new(limits(), 7).unwrap();
    let session = admit(&mut auth, 20);
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    let actor = setup_player(&mut ctx, session, InventoryRecord::empty(), None, None);

    let recipe_cases = [
        (
            [
                s(ITEM_COBBLED_DEEPSLATE, 1),
                s(ITEM_COBBLED_DEEPSLATE, 1),
                s(ITEM_COBBLED_DEEPSLATE, 1),
                s(ITEM_COBBLED_DEEPSLATE, 1),
                ItemStack::default(),
                s(ITEM_COBBLED_DEEPSLATE, 1),
                s(ITEM_COBBLED_DEEPSLATE, 1),
                s(ITEM_COBBLED_DEEPSLATE, 1),
                s(ITEM_COBBLED_DEEPSLATE, 1),
            ],
            s(ITEM_FURNACE, 1),
        ),
        (
            [
                s(ITEM_COBBLED_DEEPSLATE, 1),
                s(ITEM_COBBLED_DEEPSLATE, 1),
                s(ITEM_COBBLED_DEEPSLATE, 1),
                ItemStack::default(),
                s(ITEM_STICK, 1),
                ItemStack::default(),
                ItemStack::default(),
                s(ITEM_STICK, 1),
                ItemStack::default(),
            ],
            stack(ITEM_STONE_PICKAXE, 1, 131),
        ),
        (
            [
                s(ITEM_COBBLED_DEEPSLATE, 1),
                s(ITEM_COBBLED_DEEPSLATE, 1),
                ItemStack::default(),
                ItemStack::default(),
                s(ITEM_STICK, 1),
                ItemStack::default(),
                ItemStack::default(),
                s(ITEM_STICK, 1),
                ItemStack::default(),
            ],
            stack(ITEM_STONE_HOE, 1, 131),
        ),
        (
            [
                s(ITEM_COBBLED_DEEPSLATE, 1),
                ItemStack::default(),
                ItemStack::default(),
                s(ITEM_COBBLED_DEEPSLATE, 1),
                ItemStack::default(),
                ItemStack::default(),
                s(ITEM_STICK, 1),
                ItemStack::default(),
                ItemStack::default(),
            ],
            stack(ITEM_STONE_SWORD, 1, 131),
        ),
        (
            [
                s(ITEM_COBBLED_DEEPSLATE, 1),
                ItemStack::default(),
                ItemStack::default(),
                s(ITEM_STICK, 1),
                ItemStack::default(),
                ItemStack::default(),
                s(ITEM_STICK, 1),
                ItemStack::default(),
                ItemStack::default(),
            ],
            stack(ITEM_STONE_SHOVEL, 1, 131),
        ),
    ];

    for (seq, (grid, expected)) in recipe_cases.into_iter().enumerate() {
        let mut inv = InventoryRecord::empty();
        inv.crafting_size = CraftingSize::Workbench;
        inv.crafting = grid;
        ctx.preload_inventory(actor, inv);
        click(
            &mut ctx,
            session,
            (seq as u64) + 1,
            MenuTarget::Workbench,
            MenuAction::QuickMove { slot: 0 },
        );
        assert_eq!(
            ctx.read().inventory(actor).unwrap().slots[8],
            expected,
            "cobbled deepslate recipe {seq}"
        );
    }

    let fref = furnace_ref();
    for (input, output) in [
        (ITEM_COBBLED_DEEPSLATE, ITEM_DEEPSLATE),
        (ITEM_RAW_COPPER, ITEM_COPPER_INGOT),
        (ITEM_RAW_GOLD, ITEM_GOLD_INGOT),
    ] {
        assert_eq!(smelting_output(input), Some(output));
        ctx.preload_container(furnace_record(
            s(input, 1),
            s(ITEM_COAL, 1),
            ItemStack::default(),
            0,
            0,
            0,
        ));
        for _ in 0..200 {
            furnaces::advance(&mut ctx, &[fref]).unwrap();
        }
        assert_eq!(
            furnace_parts(&ctx).0[2],
            s(output, 1),
            "smelting {input} -> {output}"
        );
    }
}
