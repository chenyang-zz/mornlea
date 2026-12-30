use std::collections::{BTreeMap, BTreeSet, VecDeque};

use domain::blocks::{
    AIR, BIRCH_LOG, BlockId, BlockState, DIRT, GRASS, OAK_LOG, SPRUCE_LOG, STONE, WoodSpecies,
    block_id, state_of,
};
use domain::items::{ITEM_APPLE, ITEM_LEAVES, ITEM_SAPLING, ITEM_SHEARS, ITEM_STICK, ITEM_STONE};
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, Dimension, FiniteVec3,
    HeldActions, HotbarSlot, LookAngles, MAX_Y, MIN_Y, MotionState, MotionStateParts, Movement,
    PlacementIntent, PlayerControl, PlayerControlParts, PlayerId, SurvivalState,
    SurvivalStateParts, Weather, WorldPreset,
};
use engine::native::{contracts::world::WorldgenOp, worldgen::NativeWorldgen};
use protocol::{LoginStart, PlayIntent, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, AuthorityInteraction,
    BlockWrite, ChunkKey, ChunkRequestId, EnvironmentState, InteractionKind, InventoryRecord,
    RecoveredChunk, RuleCall, RuleEffect, RulePhase, RuleTunables, RuleTunablesParts, ServerLimits,
    SessionKey, SystemRule, TickBudget, TransportKind,
};
use server::core::acquisition::AcquiredChunkEvent;
use server::core::mutation::{resolve_mine, resolve_place};
use server::core::world::{PreparedChunk, ReadyChunk};
use server::rules::{
    eating, harvest, player_survival, random_blocks, supports, tools, world_mutation,
};
use server::state::{AuthorityState, TickContext};
use storage::{
    Chunk, ContainerSnapshot, DropSlot, ItemStack, PlayerLocation, PlayerSave, StorageKind,
};

const DIM: Dimension = Dimension::OVERWORLD;

fn authority(seed: i64) -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        seed,
    )
    .unwrap()
}

fn chunk_key(x: i32, z: i32) -> ChunkKey {
    ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(x, z),
    }
}

fn admit_player(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = PlayerId::try_from_bytes(bytes).unwrap();
    let start = LoginStart::new(id, name, 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    state
        .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap()
}

fn player_actor(
    session: SessionKey,
    tag: u8,
    position: [f32; 3],
    look: LookAngles,
    hunger: u8,
) -> ActorRecord {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let save = PlayerSave {
        player_id: storage::PlayerId::from_bytes(bytes),
        revision: 1,
        display_name: "Tester".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position,
        },
        yaw: look.yaw(),
        pitch: look.pitch(),
        safe: None,
        inventory: storage::Inventory::default(),
        health: 20.0,
        hunger,
        saturation: 0.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: std::array::from_fn(|_| ItemStack::default()),
    };
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        DIM,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        look,
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger,
            saturation_zero: true,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap(),
        ActorBody::Player(save),
    )
    .unwrap()
}

fn player_runtime(actor: ActorKey, eating: bool) -> ActorRuntime {
    ActorRuntime {
        key: actor,
        controls: Some(PlayerControl::new(PlayerControlParts {
            movement: Movement {
                move_x: 0,
                move_z: 0,
                jump: false,
            },
            look: LookAngles::try_new(0.0, 0.0).unwrap(),
            actions: HeldActions {
                primary: false,
                eating,
                sprinting: false,
                sneaking: false,
            },
        })),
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
        drag: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
        item_cooldowns: Default::default(),
    }
}

fn make_chunk_with_drops(blocks: &[(BlockPos, u16)], occupied_drops: usize) -> Chunk {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: Vec::new(),
            packed: Vec::new(),
        };
        24
    ];
    for &(pos, block) in blocks {
        let sec = ((pos.y() + 64) / 16) as usize;
        if sections[sec].kind == StorageKind::Single {
            sections[sec] = ContainerSnapshot {
                kind: StorageKind::Direct,
                bits: 15,
                single: 0,
                palette: Vec::new(),
                packed: vec![0; 1024],
            };
        }
        let idx = (((pos.y() + 64) % 16) * 256 + (pos.z() & 15) * 16 + (pos.x() & 15)) as usize;
        sections[sec].packed[idx / 4] &= !(0x7fffu64 << ((idx % 4) * 15));
        sections[sec].packed[idx / 4] |= u64::from(block) << ((idx % 4) * 15);
    }
    let mut drops = vec![DropSlot::default(); 32];
    for (i, slot) in drops.iter_mut().take(occupied_drops).enumerate() {
        *slot = DropSlot {
            generation: i as u32 + 1,
            active: true,
            stack: ItemStack {
                item: ITEM_STONE,
                count: 64,
                durability: 0,
                components: None,
            },
            block_index: 0,
            age_ticks: 0,
            pickup_delay_ticks: 0,
        };
    }
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops,
        furnaces: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        chests: std::iter::repeat_with(|| Default::default())
            .take(16)
            .collect(),
    }
}

fn make_chunk(blocks: &[(BlockPos, u16)]) -> Chunk {
    make_chunk_with_drops(blocks, 0)
}

fn make_chunk_from_flat_blocks(blocks: &[u16]) -> Chunk {
    let mut sections = Vec::with_capacity(24);
    for sec in 0..24 {
        let base = sec * 4096;
        let slice = &blocks[base..base + 4096];
        if slice.iter().all(|&b| b == slice[0]) {
            sections.push(ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: slice[0],
                palette: Vec::new(),
                packed: Vec::new(),
            });
        } else {
            let mut packed = vec![0u64; 1024];
            for (i, &block) in slice.iter().enumerate() {
                packed[i / 4] |= u64::from(block) << ((i % 4) * 15);
            }
            sections.push(ContainerSnapshot {
                kind: StorageKind::Direct,
                bits: 15,
                single: 0,
                palette: Vec::new(),
                packed,
            });
        }
    }
    Chunk {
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

fn env(seed: i64, next_tick: u64, random_attempts: u8) -> EnvironmentState {
    let base = RuleTunables::source_defaults();
    let tunables = RuleTunables::try_new(RuleTunablesParts {
        physics: base.physics(),
        eating_ticks: base.eating_ticks(),
        furnace_burn_ticks: base.furnace_burn_ticks(),
        furnace_smelt_ticks: base.furnace_smelt_ticks(),
        fluid_delay: base.fluid_delay(),
        random_attempts,
        interaction_reach: base.interaction_reach(),
        eye_height: base.eye_height(),
        drop_pickup_delay_ticks: base.drop_pickup_delay_ticks(),
        player_drop_pickup_delay_ticks: base.player_drop_pickup_delay_ticks(),
        drop_lifetime_ticks: base.drop_lifetime_ticks(),
    })
    .unwrap();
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

fn look_at(eye: [f32; 3], target: [f32; 3]) -> LookAngles {
    let dx = target[0] - eye[0];
    let dy = target[1] - eye[1];
    let dz = target[2] - eye[2];
    let horiz = (dx * dx + dz * dz).sqrt();
    LookAngles::try_new((-dx).atan2(-dz), dy.atan2(horiz)).unwrap()
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: domain::durability_max(item).unwrap_or(0),
        components: None,
    }
}

fn set_block(ctx: &mut TickContext<'_>, pos: BlockPos, block: u16) {
    let obs = ctx.read().observation(DIM, pos).unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(obs, block).unwrap()],
        )
        .unwrap();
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

fn place_from(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    target: [f32; 3],
    item: u16,
) {
    let actor = ActorKey::Player(session);
    let look = look_at([pos[0], pos[1] + 1.62, pos[2]], target);
    ctx.stage(RuleEffect::Actor(player_actor(session, tag, pos, look, 20)))
        .unwrap();
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(item, 4);
    ctx.preload_inventory(actor, inv);
    let resolved = resolve_place(
        actor,
        &PlacementIntent::try_new(look, 0).unwrap(),
        &ctx.read(),
    )
    .expect("place resolves");
    ctx.transaction().try_place(resolved).unwrap();
}

fn mine_from(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    target: [f32; 3],
    tool: u16,
) {
    let actor = ActorKey::Player(session);
    let look = look_at([pos[0], pos[1] + 1.62, pos[2]], target);
    ctx.stage(RuleEffect::Actor(player_actor(session, tag, pos, look, 20)))
        .unwrap();
    let mut inv = InventoryRecord::empty();
    if tool != 0 {
        inv.slots[0] = stack(tool, 1);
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
        .expect("mine hits leaf");
    ctx.transaction().try_mine(resolved).unwrap();
}

fn load_live_chunk(
    state: &mut AuthorityState,
    wants: &[ChunkKey],
    key: ChunkKey,
    body: Chunk,
    request_id: u64,
) {
    state
        .replace_chunk_wants(wants.iter().copied().collect())
        .unwrap();
    let reservation = state.reserve_chunk_load(key).unwrap();
    let request = ChunkRequestId::try_new(request_id).unwrap();
    state.bind_chunk_load(reservation, request).unwrap();
    let prepared = PreparedChunk::try_new(
        key,
        reservation.generation(),
        RecoveredChunk {
            chunk: body,
            revision: 1,
            persisted_revision: 1,
            needs_rewrite: false,
            recovered: false,
        },
    )
    .unwrap();
    state
        .offer_acquired(AcquiredChunkEvent::Load {
            key,
            generation: reservation.generation(),
            request,
            result: Ok(Some(prepared)),
        })
        .unwrap();
}

fn exact_bfs_leaf_distances(blocks: &BTreeMap<BlockPos, u16>) -> BTreeMap<BlockPos, u8> {
    let mut dists = BTreeMap::new();
    let mut queue = VecDeque::new();
    for (&pos, &block) in blocks {
        if state_of(block).is_some_and(|s| s.block().is_log()) {
            dists.insert(pos, 0u8);
            queue.push_back(pos);
        }
    }
    while let Some(pos) = queue.pop_front() {
        let next = dists[&pos] + 1;
        if next >= 7 {
            continue;
        }
        for (dx, dy, dz) in [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ] {
            let npos = BlockPos::new(pos.x() + dx, pos.y() + dy, pos.z() + dz);
            if dists.contains_key(&npos) {
                continue;
            }
            if blocks
                .get(&npos)
                .copied()
                .and_then(state_of)
                .is_some_and(|s| s.block().is_leaves())
            {
                dists.insert(npos, next);
                if next + 1 < 7 {
                    queue.push_back(npos);
                }
            }
        }
    }
    let mut leaf_dists = BTreeMap::new();
    for (&pos, &block) in blocks {
        if state_of(block).is_some_and(|s| s.block().is_leaves()) {
            leaf_dists.insert(pos, dists.get(&pos).copied().unwrap_or(7));
        }
    }
    leaf_dists
}

#[test]
fn leaf_manhattan_chain_cardinal_only_restoration_and_cross_species_support() {
    let mut state = authority(42);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(42, 1, 3))).unwrap();

    let log_pos = BlockPos::new(2, 64, 8);
    let chain: Vec<BlockPos> = (1..=7).map(|dx| BlockPos::new(2 + dx, 64, 8)).collect();
    let diag_leaf = BlockPos::new(3, 65, 9);

    let mut cells: Vec<(BlockPos, u16)> = chain
        .iter()
        .map(|&p| (p, BlockState::leaves(7, false).unwrap().id()))
        .collect();
    cells.push((diag_leaf, BlockState::leaves(7, false).unwrap().id()));
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(chunk_key(0, 0), 1, 1, make_chunk(&cells)).unwrap(),
    );

    set_block(&mut ctx, log_pos, BIRCH_LOG);
    run_support(&mut ctx);

    for (idx, &pos) in chain.iter().enumerate() {
        let expected = (idx as u8 + 1).min(7);
        assert_eq!(
            ctx.read().block(DIM, pos),
            Some(BlockState::leaves(expected, false).unwrap().id()),
            "chain index {idx} at {pos:?}"
        );
    }
    assert_eq!(
        ctx.read().block(DIM, diag_leaf),
        Some(BlockState::leaves(7, false).unwrap().id()),
        "diagonal leaf must not receive support"
    );

    set_block(&mut ctx, log_pos, AIR);
    run_support(&mut ctx);
    for &pos in &chain {
        assert_eq!(
            ctx.read().block(DIM, pos),
            Some(BlockState::leaves(7, false).unwrap().id())
        );
    }

    set_block(&mut ctx, log_pos, SPRUCE_LOG);
    run_support(&mut ctx);
    for (idx, &pos) in chain.iter().enumerate() {
        let expected = (idx as u8 + 1).min(7);
        assert_eq!(
            ctx.read().block(DIM, pos),
            Some(BlockState::leaves(expected, false).unwrap().id())
        );
    }
}

#[test]
fn persistent_leaf_updates_distance_supports_natural_neighbor_and_never_decays() {
    let mut state = authority(17);
    let session = admit_player(&mut state, 1, "Builder");
    let key = chunk_key(0, 0);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(17, 1, 64))).unwrap();

    let log_pos = BlockPos::new(8, 64, 8);
    let persistent_pos = BlockPos::new(8, 65, 8);
    let natural_pos = BlockPos::new(9, 65, 8);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            make_chunk(&[
                (log_pos, OAK_LOG),
                (natural_pos, BlockState::leaves(7, false).unwrap().id()),
            ]),
        )
        .unwrap(),
    );

    place_from(
        &mut ctx,
        session,
        1,
        [8.5, 65.0, 6.5],
        [8.5, 65.0, 8.5],
        ITEM_LEAVES,
    );
    run_support(&mut ctx);
    assert_eq!(
        ctx.read().block(DIM, persistent_pos),
        Some(BlockState::leaves(1, true).unwrap().id())
    );
    assert_eq!(
        ctx.read().block(DIM, natural_pos),
        Some(BlockState::leaves(2, false).unwrap().id()),
        "persistent leaf must relay distance support to adjacent natural leaf"
    );

    set_block(&mut ctx, log_pos, AIR);
    run_support(&mut ctx);
    assert_eq!(
        ctx.read().block(DIM, persistent_pos),
        Some(BlockState::leaves(7, true).unwrap().id())
    );
    assert_eq!(
        ctx.read().block(DIM, natural_pos),
        Some(BlockState::leaves(7, false).unwrap().id())
    );

    for tick in 2..600u64 {
        ctx.stage(RuleEffect::Environment(env(17, tick, 64)))
            .unwrap();
        random_blocks::advance(&mut ctx, &[key]).unwrap();
        if ctx.read().block(DIM, natural_pos) == Some(AIR) {
            break;
        }
    }
    assert_eq!(ctx.read().block(DIM, natural_pos), Some(AIR));
    assert_eq!(
        ctx.read().block(DIM, persistent_pos),
        Some(BlockState::leaves(7, true).unwrap().id()),
        "player-placed persistent leaf must never decay"
    );
}

#[test]
fn placed_leaf_at_unloaded_chunk_border_defers_and_settles_on_neighbor_load() {
    let mut state = authority(42);
    state.enable_live_chunks().unwrap();
    let session = admit_player(&mut state, 2, "Border");
    let key_0_0 = chunk_key(0, 0);
    let key_1_0 = chunk_key(1, 0);
    let support_stone = BlockPos::new(15, 63, 8);
    let border_leaf = BlockPos::new(15, 64, 8);
    let neighbor_log = BlockPos::new(16, 64, 8);

    load_live_chunk(
        &mut state,
        &[key_0_0],
        key_0_0,
        make_chunk(&[(support_stone, STONE)]),
        1,
    );
    let player_pos = [13.5, 64.0, 8.5];
    let look = look_at([13.5, 65.62, 8.5], [15.5, 64.0, 8.5]);
    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(
            session, 2, player_pos, look, 20,
        )))
        .unwrap();
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = stack(ITEM_LEAVES, 4);
        ctx.preload_inventory(ActorKey::Player(session), inv);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }
    state.advance_tick_full().unwrap();

    state
        .submit(
            session,
            PlayIntent::Sequenced {
                sequence: 1,
                command: Command::PlaceBlock(PlacementIntent::try_new(look, 0).unwrap()),
            },
        )
        .unwrap();
    state.advance_tick_full().unwrap();
    assert_eq!(
        state.settled_read().unwrap().block(DIM, border_leaf),
        Some(BlockState::leaves(7, true).unwrap().id()),
        "placed border leaf starts at distance 7 while east chunk is unloaded"
    );

    load_live_chunk(
        &mut state,
        &[key_0_0, key_1_0],
        key_1_0,
        make_chunk(&[(neighbor_log, OAK_LOG)]),
        2,
    );
    state.advance_tick_full().unwrap();
    assert_eq!(
        state.settled_read().unwrap().block(DIM, border_leaf),
        Some(BlockState::leaves(1, true).unwrap().id()),
        "deferred border leaf must settle to distance 1 once neighbor chunk with log loads"
    );
}

fn grow_sapling_with_bone_meal(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    root: BlockPos,
    species: WoodSpecies,
    base_seed: i64,
) {
    let actor = ActorKey::Player(session);
    let stand = [
        root.x() as f32 - 2.5,
        root.y() as f32,
        root.z() as f32 + 0.5,
    ];
    let look = look_at(
        [stand[0], stand[1] + 1.62, stand[2]],
        [
            root.x() as f32 + 0.5,
            root.y() as f32 + 0.3,
            root.z() as f32 + 0.5,
        ],
    );
    ctx.stage(RuleEffect::Actor(player_actor(
        session, tag, stand, look, 20,
    )))
    .unwrap();
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(domain::items::ITEM_BONE_MEAL, 32);
    ctx.preload_inventory(actor, inv);

    let expected_log = species.log_block().default_state_id();
    for attempt in 1..40u64 {
        ctx.stage(RuleEffect::Environment(env(
            base_seed + attempt as i64,
            1,
            3,
        )))
        .unwrap();
        let cmd = CommandEnvelope::try_new(CommandEnvelopeParts {
            tick: 1,
            session: session.get(),
            sequence: attempt,
            arrival_index: 0,
            command: Command::BoneMeal(look),
        })
        .unwrap();
        tools::run(
            ctx,
            RuleCall {
                phase: RulePhase::Interaction,
                actor: None,
                command: Some(&cmd),
                internal: None,
            },
        )
        .expect("bone meal succeeds on sapling");
        if ctx.read().block(DIM, root) == Some(expected_log) {
            return;
        }
    }
    panic!("bone meal failed to grow {species:?} sapling at {root:?}");
}

#[test]
fn sapling_trees_and_overworld_trees_emit_accurate_distances_and_touching_canopies_decay_selectively()
 {
    let key_0_0 = chunk_key(0, 0);
    let key_1_0 = chunk_key(1, 0);

    for (idx, species) in WoodSpecies::ALL.into_iter().enumerate() {
        let mut state = authority(77);
        let session = admit_player(&mut state, 20 + idx as u8, "Gardener");
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(env(77, 1, 3))).unwrap();
        let root = BlockPos::new(8, 64, 8);
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(
                key_0_0,
                1,
                1,
                make_chunk(&[
                    (BlockPos::new(8, 63, 8), GRASS),
                    (root, species.sapling_block().default_state_id()),
                ]),
            )
            .unwrap(),
        );
        grow_sapling_with_bone_meal(&mut ctx, session, 20 + idx as u8, root, species, 77);

        let mut tree_blocks = BTreeMap::new();
        for dy in 0..=15 {
            for dz in -5..=5 {
                for dx in -5..=5 {
                    let p = BlockPos::new(root.x() + dx, root.y() + dy, root.z() + dz);
                    if let Some(b) = ctx.read().block(DIM, p)
                        && state_of(b).is_some_and(|s| s.block().is_log() || s.block().is_leaves())
                    {
                        tree_blocks.insert(p, b);
                    }
                }
            }
        }
        let expected_dists = exact_bfs_leaf_distances(&tree_blocks);
        assert!(!expected_dists.is_empty(), "{species:?} produced no leaves");
        let mut saw_dist_1 = false;
        let mut saw_outer = false;
        for (&pos, &expected_dist) in &expected_dists {
            let st = state_of(tree_blocks[&pos]).unwrap();
            assert_eq!(st.persistent(), Some(false), "{species:?} at {pos:?}");
            assert_eq!(
                st.leaf_distance(),
                Some(expected_dist),
                "{species:?} at {pos:?}"
            );
            assert!((1..=6).contains(&expected_dist), "{species:?} at {pos:?}");
            saw_dist_1 |= expected_dist == 1;
            saw_outer |= expected_dist >= 2;
        }
        assert!(
            saw_dist_1 && saw_outer,
            "{species:?} missing dist 1 or outer"
        );
    }

    let params = world::worldgen_params(42, WorldPreset::Default, DIM, true).unwrap();
    let mut found_tree_chunk = None;
    'find_tree: for cz in -8..8 {
        for cx in -8..8 {
            let mut raw = vec![0u16; ((MAX_Y - MIN_Y) * 256) as usize];
            NativeWorldgen
                .generate_chunk(&params, [cx, cz], &mut raw)
                .unwrap();
            let mut logs = Vec::new();
            let mut leaves = Vec::new();
            for y in 64..115 {
                let row = ((y - MIN_Y) as usize) * 256;
                for lz in 3..13 {
                    for lx in 3..13 {
                        let b = raw[row + lz * 16 + lx];
                        let pos = BlockPos::new(cx * 16 + lx as i32, y, cz * 16 + lz as i32);
                        if block_id(b).is_some_and(BlockId::is_log) {
                            logs.push(pos);
                        } else if let Some(st) = state_of(b)
                            && st.block().is_leaves()
                        {
                            leaves.push((pos, st));
                        }
                    }
                }
            }
            let has_outer = leaves
                .iter()
                .any(|(_, st)| st.leaf_distance().unwrap_or(0) >= 2);
            if !logs.is_empty() && has_outer {
                found_tree_chunk = Some((cx, cz, raw));
                break 'find_tree;
            }
        }
    }
    let (tcx, tcz, center_raw) = found_tree_chunk.expect("overworld chunk with tree");
    let mut ow_state = authority(42);
    let mut center_leaves = Vec::new();
    {
        let mut ow_ctx = TickContext::restage(&mut ow_state, TickBudget::full());
        ow_ctx
            .stage(RuleEffect::Environment(env(42, 1, 3)))
            .unwrap();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let k = chunk_key(tcx + dx, tcz + dz);
                let raw = if dx == 0 && dz == 0 {
                    center_raw.clone()
                } else {
                    let mut buf = vec![0u16; ((MAX_Y - MIN_Y) * 256) as usize];
                    NativeWorldgen
                        .generate_chunk(&params, [tcx + dx, tcz + dz], &mut buf)
                        .unwrap();
                    buf
                };
                ow_ctx.preload_ready_chunk(
                    ReadyChunk::try_new(k, 1, 1, make_chunk_from_flat_blocks(&raw)).unwrap(),
                );
            }
        }
        for dz in -1..=1 {
            for dx in -1..=1 {
                let bx = (tcx + dx) * 16;
                let bz = (tcz + dz) * 16;
                for y in 60..120 {
                    for lz in 0..16 {
                        for lx in 0..16 {
                            let p = BlockPos::new(bx + lx, y, bz + lz);
                            if let Some(b) = ow_ctx.read().block(DIM, p) {
                                if block_id(b).is_some_and(BlockId::is_log) {
                                    set_block(&mut ow_ctx, p, AIR);
                                } else if dx == 0
                                    && dz == 0
                                    && let Some(st) = state_of(b)
                                    && st.block().is_leaves()
                                {
                                    assert_eq!(st.persistent(), Some(false));
                                    assert!((1..=6).contains(&st.leaf_distance().unwrap()));
                                    center_leaves.push(p);
                                }
                            }
                        }
                    }
                }
            }
        }
        run_support(&mut ow_ctx);
        let residents = ow_ctx.resident_snapshot();
        drop(ow_ctx);
        ow_state.commit_residents(residents);
    }
    assert!(!center_leaves.is_empty());
    for _ in 0..16 {
        let mut ow_ctx = TickContext::restage(&mut ow_state, TickBudget::full());
        let report = supports::run(
            &mut ow_ctx,
            RuleCall {
                phase: RulePhase::Support,
                actor: None,
                command: None,
                internal: None,
            },
        )
        .unwrap();
        let residents = ow_ctx.resident_snapshot();
        drop(ow_ctx);
        ow_state.commit_residents(residents);
        if report.carried == 0 {
            break;
        }
    }
    {
        let mut ow_ctx = TickContext::restage_full(&mut ow_state);
        for &leaf in &center_leaves {
            assert_eq!(
                ow_ctx
                    .read()
                    .block(DIM, leaf)
                    .and_then(state_of)
                    .and_then(BlockState::leaf_distance),
                Some(7),
                "overworld leaf at {leaf:?} should cascade to 7 after chopping logs"
            );
        }
        let sample_leaf = center_leaves[0];
        for tick in 2..800u64 {
            ow_ctx
                .stage(RuleEffect::Environment(env(42, tick, 64)))
                .unwrap();
            random_blocks::advance(&mut ow_ctx, &[chunk_key(tcx, tcz)]).unwrap();
            if ow_ctx.read().block(DIM, sample_leaf) == Some(AIR) {
                break;
            }
        }
        assert_eq!(
            ow_ctx.read().block(DIM, sample_leaf),
            Some(AIR),
            "disconnected Overworld tree leaf must decay naturally"
        );
    }

    let mut pair_state = authority(123);
    let pair_session = admit_player(&mut pair_state, 30, "PairGardener");
    let mut pair_ctx = TickContext::harness_full(&mut pair_state);
    pair_ctx
        .stage(RuleEffect::Environment(env(123, 1, 64)))
        .unwrap();
    let root_a = BlockPos::new(6, 64, 8);
    let root_b = BlockPos::new(14, 64, 8);
    pair_ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key_0_0,
            1,
            1,
            make_chunk(&[
                (BlockPos::new(6, 63, 8), DIRT),
                (BlockPos::new(14, 63, 8), DIRT),
            ]),
        )
        .unwrap(),
    );
    pair_ctx.preload_ready_chunk(ReadyChunk::try_new(key_1_0, 1, 1, make_chunk(&[])).unwrap());

    let oak_sapling = WoodSpecies::Oak.sapling_block().default_state_id();
    set_block(&mut pair_ctx, root_a, oak_sapling);
    grow_sapling_with_bone_meal(
        &mut pair_ctx,
        pair_session,
        30,
        root_a,
        WoodSpecies::Oak,
        10,
    );

    set_block(&mut pair_ctx, root_b, oak_sapling);
    grow_sapling_with_bone_meal(
        &mut pair_ctx,
        pair_session,
        30,
        root_b,
        WoodSpecies::Oak,
        10,
    );

    let bridge_y = (65..72)
        .find(|&y| {
            pair_ctx
                .read()
                .block(DIM, BlockPos::new(8, y, 8))
                .and_then(block_id)
                .is_some_and(BlockId::is_leaves)
                && pair_ctx
                    .read()
                    .block(DIM, BlockPos::new(12, y, 8))
                    .and_then(block_id)
                    .is_some_and(BlockId::is_leaves)
        })
        .expect("shared canopy layer between tree A and tree B");
    for x in 9..=11 {
        set_block(
            &mut pair_ctx,
            BlockPos::new(x, bridge_y, 8),
            BlockState::leaves(7, false).unwrap().id(),
        );
    }
    run_support(&mut pair_ctx);

    let mut tree_a_logs = Vec::new();
    let mut tree_b_logs = Vec::new();
    for y in 64..74 {
        for z in 4..=12 {
            for x in 2..=18 {
                let p = BlockPos::new(x, y, z);
                if pair_ctx.read().block(DIM, p) == Some(OAK_LOG) {
                    if x < 10 {
                        tree_a_logs.push(p);
                    } else {
                        tree_b_logs.push(p);
                    }
                }
            }
        }
    }
    assert!(!tree_a_logs.is_empty() && !tree_b_logs.is_empty());

    for &log in &tree_a_logs {
        set_block(&mut pair_ctx, log, AIR);
    }
    run_support(&mut pair_ctx);

    let mut chopped_leaves = Vec::new();
    let mut standing_leaves = Vec::new();
    for y in 64..74 {
        for z in 4..=12 {
            for x in 2..=18 {
                let p = BlockPos::new(x, y, z);
                if let Some(st) = pair_ctx.read().block(DIM, p).and_then(state_of)
                    && st.block().is_leaves()
                {
                    let dist = st.leaf_distance().unwrap();
                    if x <= 6 {
                        assert_eq!(dist, 7, "chopped tree A leaf at {p:?} should reach dist 7");
                        chopped_leaves.push(p);
                    } else if x >= 12 {
                        assert!(
                            (1..=6).contains(&dist),
                            "standing tree B leaf at {p:?} must stay supported (got {dist})"
                        );
                        standing_leaves.push(p);
                    }
                }
            }
        }
    }
    assert!(!chopped_leaves.is_empty() && !standing_leaves.is_empty());

    for tick in 2..1200u64 {
        pair_ctx
            .stage(RuleEffect::Environment(env(123, tick, 64)))
            .unwrap();
        random_blocks::advance(&mut pair_ctx, &[key_0_0, key_1_0]).unwrap();
        if chopped_leaves
            .iter()
            .all(|&p| pair_ctx.read().block(DIM, p) == Some(AIR))
        {
            break;
        }
    }
    for &p in &chopped_leaves {
        assert_eq!(
            pair_ctx.read().block(DIM, p),
            Some(AIR),
            "chopped tree A leaf at {p:?} should decay"
        );
    }
    for &p in &standing_leaves {
        assert!(
            pair_ctx
                .read()
                .block(DIM, p)
                .and_then(block_id)
                .is_some_and(BlockId::is_leaves),
            "standing tree B leaf at {p:?} must stay alive"
        );
    }
}

#[test]
fn decay_and_non_shears_mining_share_sapling_stick_apple_loot_while_shears_drop_only_leaves() {
    let key = chunk_key(0, 0);
    let leaf_pos = BlockPos::new(8, 65, 8);
    let find_seed = |pred: fn(i64, BlockPos) -> bool| {
        (1i64..20_000)
            .find(|&s| pred(s, leaf_pos))
            .expect("matching leaf loot seed")
    };

    let oak_sapling_seed = find_seed(|s, p| harvest::leaf_sapling(WoodSpecies::Oak, s, 0, p));
    let oak_stick_seed = find_seed(|s, p| harvest::leaf_sticks(s, 0, p) > 0);
    let oak_apple_seed = find_seed(|s, p| harvest::leaf_apple(WoodSpecies::Oak, s, 0, p));

    for (seed, expected_item) in [
        (oak_sapling_seed, ITEM_SAPLING),
        (oak_stick_seed, ITEM_STICK),
        (oak_apple_seed, ITEM_APPLE),
    ] {
        let expected = harvest::leaf_drops(WoodSpecies::Oak, seed, 0, leaf_pos);
        assert!(expected.iter().any(|s| s.item == expected_item));

        let mut decay_state = authority(seed);
        let mut decay_ctx = TickContext::harness_full(&mut decay_state);
        let decaying = BlockState::leaves(7, false).unwrap().id();
        decay_ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, make_chunk(&[(leaf_pos, decaying)])).unwrap(),
        );
        for tick in 1..600u64 {
            decay_ctx
                .stage(RuleEffect::Environment(env(seed, tick, 64)))
                .unwrap();
            random_blocks::advance(&mut decay_ctx, &[key]).unwrap();
            if decay_ctx.read().block(DIM, leaf_pos) == Some(AIR) {
                break;
            }
        }
        assert_eq!(decay_ctx.read().block(DIM, leaf_pos), Some(AIR));
        let decay_stacks: Vec<ItemStack> = decay_ctx
            .read()
            .drops(key)
            .iter()
            .map(|d| d.stack.clone())
            .collect();
        assert_eq!(decay_stacks, expected);

        let mut mine_state = authority(seed);
        let session = admit_player(&mut mine_state, 3, "Miner");
        let mut mine_ctx = TickContext::harness_full(&mut mine_state);
        mine_ctx
            .stage(RuleEffect::Environment(env(seed, 1, 3)))
            .unwrap();
        mine_ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, make_chunk(&[(leaf_pos, decaying)])).unwrap(),
        );
        mine_from(
            &mut mine_ctx,
            session,
            3,
            [8.5, 64.0, 6.5],
            [8.5, 65.5, 8.5],
            0,
        );
        let mine_stacks: Vec<ItemStack> = mine_ctx
            .read()
            .drops(key)
            .iter()
            .map(|d| d.stack.clone())
            .collect();
        assert_eq!(mine_stacks, expected);
    }

    let mut shear_state = authority(oak_apple_seed);
    let session = admit_player(&mut shear_state, 4, "Shearer");
    let mut shear_ctx = TickContext::harness_full(&mut shear_state);
    shear_ctx
        .stage(RuleEffect::Environment(env(oak_apple_seed, 1, 3)))
        .unwrap();
    shear_ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            make_chunk(&[(leaf_pos, BlockState::leaves(1, false).unwrap().id())]),
        )
        .unwrap(),
    );
    mine_from(
        &mut shear_ctx,
        session,
        4,
        [8.5, 64.0, 6.5],
        [8.5, 65.5, 8.5],
        ITEM_SHEARS,
    );
    let sheared: Vec<ItemStack> = shear_ctx
        .read()
        .drops(key)
        .iter()
        .map(|d| d.stack.clone())
        .collect();
    assert_eq!(
        sheared,
        vec![ItemStack {
            item: ITEM_LEAVES,
            count: 1,
            durability: 0,
            components: None,
        }]
    );

    for species in [
        WoodSpecies::Birch,
        WoodSpecies::Spruce,
        WoodSpecies::Jungle,
        WoodSpecies::Acacia,
    ] {
        let leaf_block = BlockState::wood_leaves(species, 7, false).unwrap().id();
        let mut s_state = authority(oak_apple_seed);
        let sess = admit_player(&mut s_state, 5, "NonOak");
        let mut s_ctx = TickContext::harness_full(&mut s_state);
        s_ctx
            .stage(RuleEffect::Environment(env(oak_apple_seed, 1, 3)))
            .unwrap();
        s_ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, make_chunk(&[(leaf_pos, leaf_block)])).unwrap(),
        );
        mine_from(&mut s_ctx, sess, 5, [8.5, 64.0, 6.5], [8.5, 65.5, 8.5], 0);
        assert!(
            s_ctx
                .read()
                .drops(key)
                .iter()
                .all(|d| d.stack.item != ITEM_APPLE),
            "{species:?} must never drop apples"
        );

        let both_seed = (1i64..40_000)
            .find(|&s| {
                harvest::leaf_sapling(species, s, 0, leaf_pos)
                    && harvest::leaf_sticks(s, 0, leaf_pos) > 0
            })
            .expect("seed with both sapling and stick");
        let mut d_state = authority(both_seed);
        let mut d_ctx = TickContext::harness_full(&mut d_state);
        d_ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, make_chunk(&[(leaf_pos, leaf_block)])).unwrap(),
        );
        for tick in 1..600u64 {
            d_ctx
                .stage(RuleEffect::Environment(env(both_seed, tick, 64)))
                .unwrap();
            random_blocks::advance(&mut d_ctx, &[key]).unwrap();
            if d_ctx.read().block(DIM, leaf_pos) == Some(AIR) {
                break;
            }
        }
        let dropped: Vec<ItemStack> = d_ctx
            .read()
            .drops(key)
            .iter()
            .map(|d| d.stack.clone())
            .collect();
        assert_eq!(dropped.len(), 2);
        assert_eq!(dropped[0].item, species.sapling_item());
        assert_eq!(dropped[0].count, 1);
        assert_eq!(dropped[1].item, ITEM_STICK);
        assert!((1..=2).contains(&dropped[1].count));
    }
}

#[test]
fn multi_stack_leaf_decay_defers_atomically_on_tight_capacity_and_retries_identically() {
    let key = chunk_key(0, 0);
    let decaying_leaf = BlockState::leaves(7, false).unwrap().id();
    let seed = 99i64;

    let (tick1, pos, expected) = (1u64..100_000)
        .find_map(|tick| {
            let cell = random_blocks::sample_cells(seed, tick, key, 8, 1).unwrap()[0];
            let pos = BlockPos::new(
                i32::from(cell & 15),
                64 + i32::from(cell >> 8),
                i32::from((cell >> 4) & 15),
            );
            let stacks = harvest::leaf_drops(WoodSpecies::Oak, seed, 0, pos);
            (stacks.len() >= 2).then_some((tick, pos, stacks))
        })
        .expect("sampled oak leaf rolling >= 2 stacks");

    let mut state = authority(seed);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            make_chunk_with_drops(&[(pos, decaying_leaf)], 31),
        )
        .unwrap(),
    );
    ctx.stage(RuleEffect::Environment(env(seed, tick1, 1)))
        .unwrap();
    let deferred = random_blocks::advance(&mut ctx, &[key]).unwrap();
    assert_eq!(deferred.applied, 0);
    assert_eq!(
        ctx.read().block(DIM, pos),
        Some(decaying_leaf),
        "leaf must remain intact when drop batch cannot fit"
    );
    assert_eq!(ctx.read().drops(key).len(), 31);
    assert!(
        ctx.read()
            .drops(key)
            .iter()
            .all(|d| d.stack.item == ITEM_STONE),
        "no partial leaf drop may be spawned on deferral"
    );

    let tick2 = ((tick1 + 1)..(tick1 + 200_000))
        .find(|&t| {
            let cell = random_blocks::sample_cells(seed, t, key, 8, 1).unwrap()[0];
            let sampled = BlockPos::new(
                i32::from(cell & 15),
                64 + i32::from(cell >> 8),
                i32::from((cell >> 4) & 15),
            );
            sampled == pos
        })
        .expect("later tick sampling same cell");

    let mut retry_state = authority(seed);
    let mut retry_ctx = TickContext::harness_full(&mut retry_state);
    let occupied = 32 - expected.len();
    retry_ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            make_chunk_with_drops(&[(pos, decaying_leaf)], occupied),
        )
        .unwrap(),
    );
    retry_ctx
        .stage(RuleEffect::Environment(env(seed, tick2, 1)))
        .unwrap();
    let settled = random_blocks::advance(&mut retry_ctx, &[key]).unwrap();
    assert_eq!(settled.applied, 1);
    assert_eq!(retry_ctx.read().block(DIM, pos), Some(AIR));
    let leaf_drops: Vec<ItemStack> = retry_ctx
        .read()
        .drops(key)
        .iter()
        .filter(|d| d.stack.item != ITEM_STONE)
        .map(|d| d.stack.clone())
        .collect();
    assert_eq!(leaf_drops, expected);
}

#[test]
fn apple_eating_and_composter_follow_vanilla_values() {
    let props = player_survival::food_properties(ITEM_APPLE).expect("apple food properties");
    assert_eq!(props.nutrition, 4);
    assert!((props.saturation - 2.4).abs() < 1e-6);
    assert!(!props.can_always_eat);

    let mut state = authority(7);
    let session = admit_player(&mut state, 10, "Eater");
    let actor = ActorKey::Player(session);
    let look = LookAngles::try_new(0.0, 0.0).unwrap();
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(7, 1, 3))).unwrap();
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        10,
        [0.5, 64.0, 0.5],
        look,
        14,
    )))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(player_runtime(actor, true)))
        .unwrap();
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_APPLE, 2);
    ctx.preload_inventory(actor, inv);

    for _ in 0..32 {
        eating::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::Eating,
                actor: Some(actor),
                command: None,
                internal: None,
            },
        )
        .unwrap();
    }
    assert_eq!(ctx.read().actor(actor).unwrap().survival.hunger(), 18);
    assert!((ctx.read().runtime(actor).unwrap().saturation - 2.4).abs() < 1e-5);
    assert_eq!(ctx.read().inventory(actor).unwrap().slots[0].count, 1);

    let mut full_state = authority(7);
    let full_sess = admit_player(&mut full_state, 11, "Full");
    let full_actor = ActorKey::Player(full_sess);
    let mut full_ctx = TickContext::harness_full(&mut full_state);
    full_ctx
        .stage(RuleEffect::Environment(env(7, 1, 3)))
        .unwrap();
    full_ctx
        .stage(RuleEffect::Actor(player_actor(
            full_sess,
            11,
            [0.5, 64.0, 0.5],
            look,
            20,
        )))
        .unwrap();
    full_ctx
        .stage(RuleEffect::Runtime(player_runtime(full_actor, true)))
        .unwrap();
    let mut full_inv = InventoryRecord::empty();
    full_inv.slots[0] = stack(ITEM_APPLE, 2);
    full_ctx.preload_inventory(full_actor, full_inv);
    for _ in 0..32 {
        eating::run(
            &mut full_ctx,
            RuleCall {
                phase: RulePhase::Eating,
                actor: Some(full_actor),
                command: None,
                internal: None,
            },
        )
        .unwrap();
    }
    assert_eq!(
        full_ctx.read().actor(full_actor).unwrap().survival.hunger(),
        20
    );
    assert_eq!(
        full_ctx.read().inventory(full_actor).unwrap().slots[0].count,
        2
    );

    assert_eq!(domain::mining::compost_chance_percent(ITEM_APPLE), Some(65));
    let comp_pos = BlockPos::new(8, 64, 8);
    let comp_look = look_at([6.5, 65.62, 8.5], [8.5, 64.5, 8.5]);
    let mut saw_fill = false;
    let mut saw_miss = false;
    for seed in 1i64..200 {
        let mut c_state = authority(seed);
        let c_sess = admit_player(&mut c_state, 12, "Composter");
        let c_actor = ActorKey::Player(c_sess);
        let mut c_ctx = TickContext::harness_full(&mut c_state);
        c_ctx
            .stage(RuleEffect::Environment(env(seed, 1, 3)))
            .unwrap();
        c_ctx.preload_ready_chunk(
            ReadyChunk::try_new(
                chunk_key(0, 0),
                1,
                1,
                make_chunk(&[(comp_pos, BlockState::composter(0).unwrap().id())]),
            )
            .unwrap(),
        );
        c_ctx
            .stage(RuleEffect::Actor(player_actor(
                c_sess,
                12,
                [6.5, 64.0, 8.5],
                comp_look,
                20,
            )))
            .unwrap();
        c_ctx
            .stage(RuleEffect::Runtime(player_runtime(c_actor, false)))
            .unwrap();
        let mut c_inv = InventoryRecord::empty();
        c_inv.selected = HotbarSlot::new(0).unwrap();
        c_inv.slots[0] = stack(ITEM_APPLE, 2);
        c_ctx.preload_inventory(c_actor, c_inv);

        let interaction = AuthorityInteraction {
            session: c_sess,
            kind: InteractionKind::Door,
            look: comp_look,
            sequence: 1,
        };
        world_mutation::run(
            &mut c_ctx,
            RuleCall {
                phase: RulePhase::Interaction,
                actor: None,
                command: None,
                internal: Some(&interaction),
            },
        )
        .unwrap();
        assert_eq!(
            c_ctx.read().block(DIM, comp_pos),
            Some(BlockState::composter(1).unwrap().id())
        );
        assert_eq!(c_ctx.read().inventory(c_actor).unwrap().slots[0].count, 1);

        let second = AuthorityInteraction {
            session: c_sess,
            kind: InteractionKind::Door,
            look: comp_look,
            sequence: 2,
        };
        world_mutation::run(
            &mut c_ctx,
            RuleCall {
                phase: RulePhase::Interaction,
                actor: None,
                command: None,
                internal: Some(&second),
            },
        )
        .unwrap();
        assert_eq!(c_ctx.read().inventory(c_actor).unwrap().slots[0].count, 0);
        let level_after = state_of(c_ctx.read().block(DIM, comp_pos).unwrap())
            .and_then(BlockState::composter_level)
            .unwrap();
        let expected_fill = harvest::composter_fill(seed, 0, 0, comp_pos, 1, 65);
        assert_eq!(level_after == 2, expected_fill);
        saw_fill |= expected_fill;
        saw_miss |= !expected_fill;
        if saw_fill && saw_miss {
            break;
        }
    }
    assert!(saw_fill && saw_miss);
}

#[test]
fn random_tick_sapling_growth_sets_non_persistent_outer_leaf_distances() {
    let key = chunk_key(0, 0);
    let root = BlockPos::new(8, 64, 8);
    let mut state = authority(91);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            make_chunk(&[
                (BlockPos::new(8, 63, 8), GRASS),
                (root, WoodSpecies::Oak.sapling_block().default_state_id()),
            ]),
        )
        .unwrap(),
    );

    let mut grew = false;
    for tick in 1..4000u64 {
        ctx.stage(RuleEffect::Environment(env(91, tick, 64)))
            .unwrap();
        random_blocks::advance(&mut ctx, &[key]).unwrap();
        if ctx.read().block(DIM, root) == Some(OAK_LOG) {
            grew = true;
            break;
        }
    }
    assert!(grew);

    let mut seen_distances = BTreeSet::new();
    for dy in 1..=10 {
        for dz in -3..=3 {
            for dx in -3..=3 {
                let p = BlockPos::new(root.x() + dx, root.y() + dy, root.z() + dz);
                if let Some(st) = ctx.read().block(DIM, p).and_then(state_of)
                    && st.block().is_leaves()
                {
                    assert_eq!(st.persistent(), Some(false));
                    let d = st.leaf_distance().unwrap();
                    assert!((1..=6).contains(&d));
                    seen_distances.insert(d);
                }
            }
        }
    }
    assert!(seen_distances.contains(&1) && seen_distances.iter().any(|&d| d >= 2));
}
