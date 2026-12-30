use super::super::world::{reset_tick_finishes, tick_finishes};
use super::*;
use domain::{BlockPos, ChunkPos};
use storage::{ContainerSnapshot, StorageKind};

fn key(x: i32) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(x, 0),
    }
}

fn authority(chunks: i32, actor: bool) -> AuthorityState {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap();
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    for x in 0..chunks {
        let chunk = Chunk {
            sections: vec![
                ContainerSnapshot {
                    kind: StorageKind::Single,
                    bits: 0,
                    single: 0,
                    palette: Vec::new(),
                    packed: Vec::new()
                };
                24
            ],
            biomes: storage::uniform_biome_sections(0),
            drops: std::iter::repeat_with(Default::default).take(32).collect(),
            furnaces: std::iter::repeat_with(Default::default).take(32).collect(),
            chests: std::iter::repeat_with(Default::default).take(16).collect(),
        };
        context.preload_ready_chunk(ReadyChunk::try_new(key(x), 7, 5, chunk).unwrap());
    }
    if actor {
        let player =
            PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap();
        let mut seeded = seed_player(
            SessionKey::from_raw(1).unwrap(),
            &canonical_player(player, "Ada").unwrap(),
        )
        .unwrap();
        seeded.actor.lifecycle = ActorLifecycle::Pending;
        context.stage_login(seeded);
    }
    let residents = context.resident_snapshot();
    drop(context);
    authority.commit_residents(residents);
    authority.residents.sleep_record = None;
    authority
}

fn addresses(residents: &ResidentTickState) -> [usize; 5] {
    [
        residents.actors.as_ptr() as usize,
        std::ptr::from_ref(residents.inventories.values().next().unwrap()) as usize,
        std::ptr::from_ref(residents.ready.values().next().unwrap()) as usize,
        std::ptr::from_ref(residents.drops.values().next().unwrap()) as usize,
        std::ptr::from_ref(residents.container_chunks.values().next().unwrap()) as usize,
    ]
}

#[test]
fn live_commit_captures_all_slots_once_and_pins_old_blocks() {
    use super::super::world::{materializations, reset_materializations};
    use domain::FiniteVec3;
    use storage::ItemStack;
    let mut authority = authority(1, false);
    let old = authority
        .capture_chunk_snapshot(key(0), SaveUrgency::Autosave)
        .unwrap();
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    for (pos, block) in [
        (BlockPos::new(1, -64, 1), 4),
        (BlockPos::new(2, 319, 2), 5),
        (BlockPos::new(3, 64, 3), 11),
        (BlockPos::new(4, 80, 4), 9),
    ] {
        let observed = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(observed, block).unwrap()],
            )
            .unwrap();
    }
    for reference in ctx.container_chunks[&key(0)].references(key(0)) {
        let before = ctx.read().container(reference).unwrap();
        let mut after = before.clone();
        match &mut after.slots {
            ContainerSlots::Chest(items) => {
                items[0] = ItemStack {
                    components: None,
                    item: 2,
                    count: 3,
                    durability: 0,
                }
            }
            ContainerSlots::Furnace {
                slots,
                fuel,
                burn_total,
                progress,
            } => {
                slots[0] = ItemStack {
                    components: None,
                    item: 6,
                    count: 2,
                    durability: 0,
                };
                *fuel = 20;
                *burn_total = 20;
                *progress = 3;
            }
        }
        ctx.stage(RuleEffect::Container { before, after }).unwrap();
    }
    let drops = DropBatch::try_new(
        DropSource::System {
            rule: SystemRule::Support,
            tick: ctx.read().tick(),
            target: BlockPos::new(5, 64, 5),
        },
        Dimension::OVERWORLD,
        FiniteVec3::try_new([5.5, 64.5, 5.5]).unwrap(),
        vec![ItemStack {
            components: None,
            item: 2,
            count: 4,
            durability: 0,
        }],
        5,
    )
    .unwrap();
    ctx.transaction()
        .try_system_with_drops(SystemRule::Support, Vec::new(), drops)
        .unwrap();
    reset_tick_finishes();
    reset_materializations();
    ctx.commit_carried();
    drop(ctx);
    let new = authority
        .capture_chunk_snapshot(key(0), SaveUrgency::Autosave)
        .unwrap();
    assert_eq!(materializations(), 0);
    assert_eq!(tick_finishes(), 1);
    assert_eq!(new.revision, 6);
    let SaveValue::ChunkView(old_view) = &old.value else {
        unreachable!()
    };
    let SaveValue::ChunkView(new_view) = &new.value else {
        unreachable!()
    };
    assert_ne!(old_view, new_view);
    let saved = new_view.materialize();
    assert!(saved.chunk.drops[0].active);
    assert_eq!(saved.chunk.drops[0].stack.count, 4);
    assert_eq!(saved.chunk.chests[0].items[0].count, 3);
    assert_eq!(saved.chunk.furnaces[0].input.item, 6);
    assert_eq!(saved.chunk.furnaces[0].progress_ticks, 3);
    assert_eq!(saved.chunk.furnaces[0].burn_ticks, 20);
    assert_eq!(authority.residents.ready_snapshot()[0].3, saved.chunk);
    assert!(
        old_view
            .materialize()
            .chunk
            .sections
            .iter()
            .all(|section| section.single == 0)
    );
    authority.remember_dirty(old.clone()).unwrap();
    let selected = authority.select(SaveMode::All, SaveBudget::default());
    let equal_new = authority
        .capture_chunk_snapshot(key(0), SaveUrgency::Autosave)
        .unwrap();
    authority.remember_dirty(equal_new.clone()).unwrap();
    let ack = authority.apply_completion(SaveCompletion {
        ticket: SaveTicket::try_from_raw(1).unwrap(),
        snapshots: selected,
        submitted: vec![(old.key.clone(), old.revision)],
        committed: vec![(old.key.clone(), old.revision)],
        error: None,
    });
    assert_eq!(ack.acked, 1);
    assert_eq!(authority.dirty, vec![equal_new]);
    assert_eq!(new_view.materialize(), saved);
}

#[test]
fn chunk_capture_recipe_does_not_materialize_on_authority() {
    use super::super::world::{materializations, reset_materializations};
    let authority = authority(1, false);
    reset_materializations();
    let captured = authority.residents.ready_snapshot();
    assert_eq!(captured.len(), 1);
    assert_eq!(
        materializations(),
        1,
        "explicit off-tick recipe clones the actual Ready base"
    );
    reset_materializations();
    let captured = authority
        .capture_chunk_snapshot(key(0), SaveUrgency::Autosave)
        .unwrap();
    let SaveValue::ChunkView(view) = captured.value else {
        unreachable!()
    };
    assert_eq!(view, view.clone());
    assert_eq!(materializations(), 0);
}

#[test]
fn disabled_legacy_payload_capture_retains_maximum_reservation() {
    let authority = authority(1, false);
    assert_eq!(
        authority
            .capture_chunk_snapshot(key(0), SaveUrgency::Autosave)
            .unwrap()
            .estimated_bytes,
        crate::store::mailbox::CHUNK_MAX_RESERVATION
    );
}

#[test]
fn disabled_legacy_payload_capture_retains_private_unregistered_body() {
    let mut authority = authority(1, false);
    let ready = authority.residents.ready.get_mut(&key(0)).unwrap();
    ready.set_block(BlockPos::new(0, -64, 0), domain::blocks::BLOCK_ID_MAX);
    ready.mark_blocks_dirty();
    ready.finish_tick(false);
    assert_eq!(ready.payload_estimate(), None);
    let captured = authority
        .capture_chunk_snapshot(key(0), SaveUrgency::Autosave)
        .unwrap();
    assert_eq!(captured.revision, 6);
    assert_eq!(
        captured.estimated_bytes,
        crate::store::mailbox::CHUNK_MAX_RESERVATION
    );
}

#[test]
fn chunk_select_recipe_shares_inflight_body() {
    let mut authority = authority(1, false);
    let mut context = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut context, 1, 4);
    context.commit_carried();
    drop(context);
    use super::super::world::{materializations, reset_materializations};
    let captured = authority
        .capture_chunk_snapshot(key(0), SaveUrgency::Autosave)
        .unwrap();
    reset_materializations();
    authority.remember_dirty(captured).unwrap();
    let selected = authority.select(SaveMode::All, SaveBudget::default());
    let SaveValue::ChunkView(chosen) = &selected[0].value else {
        unreachable!()
    };
    let SaveValue::ChunkView(held) = &authority.in_flight[0].value else {
        unreachable!()
    };
    assert_eq!(chosen, held);
    assert_eq!(materializations(), 0);
}

#[test]
fn compound_clones_only_touched_ready_owners() {
    use super::super::world::{ready_clones, reset_ready_clones};
    let mut authority = authority(128, true);
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    let chunks: Vec<_> = ctx.authority.residents.ready.values().cloned().collect();
    for chunk in chunks {
        ctx.preload_ready_chunk(chunk);
    }
    ctx.inventories = ctx.authority.residents.inventories.clone();
    let observed = ctx
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(1, 64, 1))
        .unwrap();
    reset_ready_clones();
    ctx.stage(RuleEffect::Compound(vec![RuleEffect::Blocks(
        BlockTxn::system(
            SystemRule::Support,
            ctx.read().tick(),
            vec![BlockWrite::try_new(observed, 4).unwrap()],
        ),
    )]))
    .unwrap();
    assert_eq!(ready_clones(), 1);
    let (&actor, before_ref) = ctx.inventories.iter().next().unwrap();
    let before = before_ref.clone();
    reset_ready_clones();
    ctx.stage(RuleEffect::Compound(vec![RuleEffect::Inventory(
        InventoryPatch {
            actor,
            before: before.clone(),
            after: before,
        },
    )]))
    .unwrap();
    assert_eq!(ready_clones(), 0);
}

#[test]
fn compound_failure_preserves_unrelated_allocations_and_prior_dirty_work() {
    let mut authority = authority(2, true);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut ctx, 1, 4);
    let changed = ctx.changed.clone();
    let inventory_pointer = std::ptr::from_ref(ctx.inventories.values().next().unwrap()) as usize;
    let ready_pointer = std::ptr::from_ref(&ctx.ready[&key(1)]) as usize;
    let observed = ctx
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(2, 65, 1))
        .unwrap();
    assert_eq!(
        ctx.apply_effect(RuleEffect::Compound(vec![
            RuleEffect::Blocks(BlockTxn::system(
                SystemRule::Support,
                ctx.read().tick(),
                vec![BlockWrite::try_new(observed, 4).unwrap()]
            )),
            RuleEffect::Projectile {
                before: None,
                after: None
            },
        ])),
        Err(RuleReject::Wire(RejectReason::InvalidInput))
    );
    assert_eq!(
        std::ptr::from_ref(ctx.inventories.values().next().unwrap()) as usize,
        inventory_pointer
    );
    assert_eq!(
        std::ptr::from_ref(&ctx.ready[&key(1)]) as usize,
        ready_pointer
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, observed.pos),
        Some(0)
    );
    assert_eq!(ctx.ready[&key(0)].height(1, 1), 64);
    assert_eq!(ctx.ready[&key(0)].height(2, 1), -65);
    assert_eq!(ctx.ready[&key(0)].revision, 5);
    assert_eq!(ctx.changed, changed);
    assert_eq!(ctx.dirty_chunks, BTreeSet::from([key(0)]));
    ctx.commit_carried();
    drop(ctx);
    assert_eq!(authority.residents.ready[&key(0)].revision, 6);
    assert_eq!(authority.residents.ready[&key(1)].revision, 5);
}

fn rejected_apply(ctx: &mut TickContext<'_>, mut parts: Vec<RuleEffect>) {
    parts.push(RuleEffect::Projectile {
        before: None,
        after: None,
    });
    assert_eq!(
        ctx.apply_effect(RuleEffect::Compound(parts)),
        Err(RuleReject::Wire(RejectReason::InvalidInput))
    );
}

#[test]
fn chunk_cell_cas_survives_multiwrite_commit_and_unrelated_dirty_ticks() {
    let mut authority = authority(1, false);
    let original_capture = authority
        .capture_chunk_snapshot(key(0), SaveUrgency::Autosave)
        .unwrap();
    let SaveValue::ChunkView(original_view) = &original_capture.value else {
        unreachable!()
    };
    let original_body = original_view.materialize();
    assert_eq!(original_capture.revision, 5);
    let pos = BlockPos::new(1, 64, 1);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    let initial = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
    assert_eq!(
        (initial.generation, initial.revision, initial.block),
        (7, 5, 0)
    );
    write(&mut ctx, 1, 4);
    let first = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
    assert_eq!((first.generation, first.revision, first.block), (7, 6, 4));
    write(&mut ctx, 1, 5);
    let twice = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
    assert_eq!((twice.generation, twice.revision, twice.block), (7, 7, 5));
    ctx.commit_carried();
    drop(ctx);
    assert_eq!(authority.residents.ready[&key(0)].revision, 6);
    assert_eq!(authority.residents.blocks[&(key(0), pos)], twice);
    for (x, durable) in [(2, 7), (3, 8)] {
        let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
        assert_eq!(
            ctx.read().observation(Dimension::OVERWORLD, pos),
            Some(twice)
        );
        assert_eq!(
            ctx.transaction().try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(first, 4).unwrap()],
            ),
            Err(RuleReject::StaleObservation)
        );
        write(&mut ctx, x, 4);
        ctx.commit_carried();
        drop(ctx);
        assert_eq!(authority.residents.ready[&key(0)].revision, durable);
        assert_eq!(authority.residents.blocks[&(key(0), pos)], twice);
        assert_eq!(original_view.materialize(), original_body);
    }
}

#[test]
fn chunk_local_observation_compound_failure_restores_empty_owner() {
    let mut authority = authority(1, true);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    let pos = BlockPos::new(1, 64, 1);
    let original = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
    let original_height = ctx.ready[&key(0)].height(1, 1);
    assert!(ctx.blocks.is_empty());
    assert!(ctx.changed.is_empty());
    assert!(ctx.dirty_chunks.is_empty());
    let tick = ctx.read().tick();
    rejected_apply(
        &mut ctx,
        vec![RuleEffect::Blocks(BlockTxn::system(
            SystemRule::Support,
            tick,
            vec![BlockWrite::try_new(original, 4).unwrap()],
        ))],
    );
    assert_eq!(ctx.blocks.len(), 0);
    assert!(ctx.blocks.is_empty());
    assert_eq!(ctx.blocks.take_chunk(key(0)), None);
    assert_eq!(
        ctx.read().observation(Dimension::OVERWORLD, pos),
        Some(original)
    );
    assert_eq!(ctx.ready[&key(0)].height(1, 1), original_height);
    assert!(ctx.changed.is_empty());
    assert!(ctx.dirty_chunks.is_empty());
    write(&mut ctx, 1, 4);
    let accepted = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
    assert_eq!(ctx.blocks.len(), 1);
    assert_eq!(ctx.blocks[&(key(0), pos)], accepted);
    assert_eq!(
        (accepted.generation, accepted.revision, accepted.block),
        (7, 6, 4)
    );
    assert_eq!(ctx.changed.len(), 1);
    assert_eq!(ctx.dirty_chunks, BTreeSet::from([key(0)]));
}

#[test]
fn compound_restores_first_actor_inventory_runtime_and_mining_preimages() {
    use domain::HotbarSlot;
    let mut authority = authority(1, true);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    let actor = ctx.actors[0].key;
    let new_session = SessionKey::from_raw(2).unwrap();
    let new_key = ActorKey::Player(new_session);
    let ActorKey::Player(session) = actor else {
        unreachable!()
    };
    for session in [session, new_session] {
        ctx.authority.sessions.insert(
            session,
            SessionRecord {
                player_id: PlayerId::try_from_bytes([
                    1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1,
                ])
                .unwrap(),
                display_name: "Ada".into(),
                view_distance: 8,
                phase: SessionPhase::Active,
                last_applied_sequence: 0,
                last_input_sequence: 0,
                next_arrival: 0,
                body: None,
                loaded_current: false,
                outbox: VecDeque::new(),
                outbox_closed: false,
            },
        );
    }
    ctx.authority
        .current_sessions
        .extend([session, new_session]);
    ctx.player_slots.insert(session, 0);
    let mut unrelated = ctx.actors[0].clone();
    unrelated.key = ActorKey::Player(SessionKey::from_raw(3).unwrap());
    ctx.actors.push(unrelated);
    let actors = ctx.actors.clone();
    let slots = ctx.player_slots.clone();
    let inventory = ctx.inventories[&actor].clone();
    let mut after_inventory = inventory.clone();
    after_inventory.selected = HotbarSlot::new(1).unwrap();
    let runtime = ActorRuntime {
        item_cooldowns: domain::ItemCooldowns::default(),
        drag: None,
        key: actor,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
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
    };
    ctx.runtimes.insert(actor, runtime.clone());
    let mut last_inventory = after_inventory.clone();
    last_inventory.selected = HotbarSlot::new(2).unwrap();
    let mut after_runtime = runtime.clone();
    after_runtime.reset = !runtime.reset;
    let progress = MiningProgress {
        actor,
        dimension: Dimension::OVERWORLD,
        state: MiningEntry::Active {
            target: BlockPos::new(1, 64, 1),
            observed_block: 4,
            tool_slot: HotbarSlot::new(0).unwrap(),
            tool: Default::default(),
            progress: 0.25,
            last_delta: 0.25,
            harvestable: true,
            ticks: 1,
        },
        last_tick: ctx.read().tick(),
    };
    ctx.mining.insert(actor, progress.clone());
    let mut later_progress = progress.clone();
    later_progress.state = MiningEntry::Active {
        target: BlockPos::new(1, 64, 1),
        observed_block: 4,
        tool_slot: HotbarSlot::new(0).unwrap(),
        tool: Default::default(),
        progress: 0.5,
        last_delta: 0.25,
        harvestable: true,
        ticks: 2,
    };
    let mut replacement = actors[0].clone();
    replacement.lifecycle = ActorLifecycle::Dead;
    let mut appended = actors[0].clone();
    appended.key = new_key;
    let mut new_runtime = runtime.clone();
    new_runtime.key = new_key;
    rejected_apply(
        &mut ctx,
        vec![
            RuleEffect::Actor(replacement.clone()),
            RuleEffect::Actor(appended.clone()),
            RuleEffect::Actor(replacement),
            RuleEffect::Actor(appended),
            RuleEffect::Inventory(InventoryPatch {
                actor,
                before: inventory.clone(),
                after: after_inventory.clone(),
            }),
            RuleEffect::Inventory(InventoryPatch {
                actor,
                before: after_inventory,
                after: last_inventory,
            }),
            RuleEffect::Inventory(InventoryPatch {
                actor: new_key,
                before: inventory.clone(),
                after: inventory.clone(),
            }),
            RuleEffect::Runtime(after_runtime.clone()),
            RuleEffect::Runtime(after_runtime),
            RuleEffect::Runtime(new_runtime),
            RuleEffect::Mining {
                actor,
                progress: None,
            },
            RuleEffect::Mining {
                actor,
                progress: Some(later_progress),
            },
            RuleEffect::Mining {
                actor: new_key,
                progress: Some(progress.clone()),
            },
        ],
    );
    assert_eq!(ctx.actors, actors);
    assert_eq!(ctx.player_slots, slots);
    assert_eq!(ctx.inventories[&actor], inventory);
    assert!(!ctx.inventories.contains_key(&new_key));
    assert_eq!(ctx.runtimes[&actor], runtime);
    assert!(!ctx.runtimes.contains_key(&new_key));
    assert_eq!(ctx.mining[&actor], progress);
    assert!(!ctx.mining.contains_key(&new_key));
}

#[test]
fn compound_restores_sparse_container_and_viewer_presence() {
    use domain::ContainerKind;
    let mut authority = authority(1, true);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    let reference = ContainerRef::try_new(key(2).pos, ContainerKind::Chest, 0, 1).unwrap();
    let missing = ContainerRef::try_new(key(3).pos, ContainerKind::Chest, 0, 1).unwrap();
    let record = ContainerRecord {
        reference,
        revision: 5,
        slots: ContainerSlots::Chest(std::array::from_fn(|_| Default::default())),
    };
    let mut after = record.clone();
    let ContainerSlots::Chest(items) = &mut after.slots else {
        unreachable!()
    };
    items[0].item = 2;
    items[0].count = 1;
    let mut absent = record.clone();
    absent.reference = missing;
    ctx.containers.insert(reference, record.clone());
    let session = SessionKey::from_raw(1).unwrap();
    let missing_session = SessionKey::from_raw(2).unwrap();
    let lease = ViewLease::new(session, reference);
    ctx.viewers.insert(session, lease);
    let mut removal = BlockTxn::system(SystemRule::Support, ctx.read().tick(), Vec::new());
    removal.containers.push(CapturedContainer {
        key: key(2),
        record: record.clone(),
    });
    rejected_apply(
        &mut ctx,
        vec![
            RuleEffect::Blocks(removal),
            RuleEffect::Container {
                before: record.clone(),
                after,
            },
            RuleEffect::WorldContainer {
                dimension: Dimension::OVERWORLD,
                before: absent.clone(),
                after: absent,
            },
            RuleEffect::Viewer {
                session,
                view: None,
            },
            RuleEffect::Viewer {
                session,
                view: Some(ViewLease::new(session, missing)),
            },
            RuleEffect::Viewer {
                session: missing_session,
                view: Some(ViewLease::new(missing_session, missing)),
            },
        ],
    );
    assert_eq!(ctx.containers.get(&reference), Some(&record));
    assert!(!ctx.containers.contains_key(&missing));
    assert_eq!(ctx.viewers.get(&session), Some(&lease));
    assert!(!ctx.viewers.contains_key(&missing_session));
}

#[test]
fn compound_restores_scalar_presence_sleep_bit_projectile_order_and_damage_length() {
    use domain::{FiniteVec3, ProjectileId, ProjectileKind, Season, WorldStateParts};
    for initially_present in [false, true] {
        let mut authority = authority(1, true);
        let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
        let actor = ctx.actors[0].key;
        let world = WorldState::try_new(WorldStateParts {
            day_phase_offset: 0,
            world_time_ticks: 7,
            weather: Weather::Clear,
            season: Season::Spring,
            season_progress: 0,
            temperature: 0,
        })
        .unwrap();
        ctx.freeze_environment(1);
        let environment = ctx.environment.clone().unwrap();
        if initially_present {
            ctx.world = Some(world);
            ctx.sleep_record_touched = true;
        } else {
            ctx.environment = None;
        }
        let old_world = ctx.world;
        let old_environment = ctx.environment.clone();
        let old_sleep = ctx.sleep_record.clone();
        let mut after_environment = environment;
        after_environment.world_time += 99;
        let after_world = WorldState::try_new(WorldStateParts {
            day_phase_offset: 0,
            world_time_ticks: 11,
            weather: Weather::Clear,
            season: Season::Spring,
            season_progress: 0,
            temperature: 0,
        })
        .unwrap();
        let projectile = |id| ProjectileRecord {
            id: ProjectileId::try_new(id).unwrap(),
            owner: actor,
            dimension: Dimension::OVERWORLD,
            position: FiniteVec3::try_new([0.0, 64.0, 0.0]).unwrap(),
            velocity: FiniteVec3::try_new([0.0, 0.0, 1.0]).unwrap(),
            kind: ProjectileKind::Arrow,
            base_damage: 1.0,
            critical: false,
            stuck: None,
            age: 0,
        };
        ctx.projectiles = vec![projectile(8), projectile(2), projectile(5)];
        let projectiles = ctx.projectiles.clone();
        let damage = DamageIntent {
            source: actor,
            target: actor,
            dimension: Dimension::OVERWORLD,
            amount: 1,
            cause: DamageCause::Fall,
            projectile: None,
            tick: ctx.read().tick(),
        };
        ctx.damage_intents.push(damage);
        rejected_apply(
            &mut ctx,
            vec![
                RuleEffect::World(after_world),
                RuleEffect::Environment(after_environment),
                RuleEffect::Sleep(SleepState::try_new(Vec::new(), 23, None).unwrap()),
                RuleEffect::Sleep(SleepState::try_new(Vec::new(), 24, None).unwrap()),
                RuleEffect::Projectile {
                    before: Some(projectile(2)),
                    after: None,
                },
                RuleEffect::Projectile {
                    before: None,
                    after: Some(projectile(7)),
                },
                RuleEffect::Damage(damage),
                RuleEffect::Damage(damage),
            ],
        );
        assert_eq!(ctx.world, old_world);
        assert_eq!(ctx.environment, old_environment);
        assert_eq!(ctx.sleep_record, old_sleep);
        assert_eq!(ctx.sleep_record_touched, initially_present);
        assert_eq!(ctx.projectiles, projectiles);
        assert_eq!(ctx.damage_intents, vec![damage]);
    }
}

#[test]
fn compound_repeated_cells_restore_initial_absence_and_height_column() {
    let mut authority = authority(1, true);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut ctx, 1, 4);
    let blocks = ctx.blocks.clone();
    let changed = ctx.changed.clone();
    let low = ctx
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(1, 64, 1))
        .unwrap();
    let high = ctx
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(1, 65, 1))
        .unwrap();
    let mut updated_high = high;
    updated_high.block = 4;
    updated_high.revision += 1;
    let tick = ctx.read().tick();
    rejected_apply(
        &mut ctx,
        vec![
            RuleEffect::Blocks(BlockTxn::system(
                SystemRule::Support,
                tick,
                vec![
                    BlockWrite::try_new(low, 0).unwrap(),
                    BlockWrite::try_new(high, 4).unwrap(),
                ],
            )),
            RuleEffect::Blocks(BlockTxn::system(
                SystemRule::Support,
                tick,
                vec![BlockWrite::try_new(updated_high, 0).unwrap()],
            )),
        ],
    );
    assert_eq!(ctx.blocks, blocks);
    assert_eq!(ctx.changed, changed);
    assert_eq!(ctx.ready[&key(0)].height(1, 1), 64);
    assert_eq!(ctx.dirty_chunks, BTreeSet::from([key(0)]));
}

#[test]
fn compound_work_bounds_precede_validation_and_mutation() {
    use domain::ContainerKind;
    let mut authority = authority(1, true);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    let observed = ctx
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(1, 64, 1))
        .unwrap();
    let txn = |count| {
        BlockTxn::system(
            SystemRule::Support,
            0,
            vec![BlockWrite::try_new(observed, 4).unwrap(); count],
        )
    };
    ctx.stage(RuleEffect::Compound(Vec::new())).unwrap();
    ctx.apply_effect(RuleEffect::Compound(Vec::new())).unwrap();
    let rejection = Err(RuleReject::ResourceFull(Resource::RuleEffects));
    let actor = ctx.actors[0].clone();
    let mut captures = txn(0);
    captures.containers = vec![
        CapturedContainer {
            key: key(2),
            record: ContainerRecord {
                reference: ContainerRef::try_new(key(2).pos, ContainerKind::Chest, 0, 1).unwrap(),
                revision: 5,
                slots: ContainerSlots::Chest(std::array::from_fn(|_| Default::default())),
            },
        };
        4097
    ];
    ctx.freeze_environment(1);
    let mut basis = txn(0);
    basis.read_basis = Some(MutationReadBasis {
        actor: actor.key,
        dimension: actor.dimension,
        motion: actor.motion,
        look: actor.look,
        seed: 0,
        tunables: RuleTunables::source_defaults(),
        cells: vec![(Dimension::OVERWORLD, observed.pos, Some(observed)); 4097],
    });
    let mut first_captures = captures.clone();
    first_captures.containers.truncate(2048);
    let mut second_captures = captures.clone();
    second_captures.containers.truncate(2049);
    let mut first_basis = basis.clone();
    first_basis
        .read_basis
        .as_mut()
        .unwrap()
        .cells
        .truncate(2048);
    let mut second_basis = basis.clone();
    second_basis
        .read_basis
        .as_mut()
        .unwrap()
        .cells
        .truncate(2049);
    let effects = vec![
        RuleEffect::Compound(vec![RuleEffect::Compound(Vec::new())]),
        RuleEffect::Compound(vec![RuleEffect::Actor(actor); 4097]),
        RuleEffect::Compound(vec![
            RuleEffect::Blocks(txn(2048)),
            RuleEffect::Blocks(txn(2049)),
        ]),
        RuleEffect::Blocks(captures.clone()),
        RuleEffect::Blocks(basis.clone()),
        RuleEffect::Compound(vec![
            RuleEffect::Blocks(first_captures),
            RuleEffect::Blocks(second_captures),
        ]),
        RuleEffect::Compound(vec![
            RuleEffect::Blocks(first_basis),
            RuleEffect::Blocks(second_basis),
        ]),
        RuleEffect::Compound(vec![RuleEffect::Blocks(captures)]),
        RuleEffect::Compound(vec![RuleEffect::Blocks(basis)]),
    ];
    for effect in effects {
        assert_eq!(ctx.stage(effect.clone()), rejection);
        assert_eq!(ctx.apply_effect(effect), rejection);
        assert!(ctx.blocks.is_empty());
        assert!(ctx.changed.is_empty());
        assert!(ctx.dirty_chunks.is_empty());
    }
    let mut accepted = txn(4096);
    accepted.tick = ctx.read().tick();
    let mut independent = accepted.clone();
    independent.containers = vec![
        CapturedContainer {
            key: key(2),
            record: ContainerRecord {
                reference: ContainerRef::try_new(key(2).pos, ContainerKind::Chest, 0, 1).unwrap(),
                revision: 5,
                slots: ContainerSlots::Chest(std::array::from_fn(|_| Default::default())),
            },
        };
        4096
    ];
    independent.read_basis = Some(MutationReadBasis {
        actor: ctx.actors[0].key,
        dimension: ctx.actors[0].dimension,
        motion: ctx.actors[0].motion,
        look: ctx.actors[0].look,
        seed: 0,
        tunables: RuleTunables::source_defaults(),
        cells: vec![(Dimension::OVERWORLD, observed.pos, Some(observed)); 4096],
    });
    assert_eq!(
        checked_effect_parts(&RuleEffect::Compound(vec![RuleEffect::Blocks(independent)]))
            .map(|parts| parts.len()),
        Ok(1)
    );
    ctx.stage(RuleEffect::Compound(vec![RuleEffect::Blocks(accepted)]))
        .unwrap();
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, observed.pos),
        Some(4)
    );
}

#[test]
fn for_tick_carries_existing_resident_allocations() {
    let mut authority = authority(1, true);
    let pointers = addresses(&authority.residents);
    let actors = authority.residents.actors.clone();
    let inventories = authority.residents.inventories.clone();
    let context = TickContext::for_tick(&mut authority, TickBudget::full());
    assert_eq!(context.actors.as_ptr() as usize, pointers[0]);
    assert_eq!(
        std::ptr::from_ref(context.inventories.values().next().unwrap()) as usize,
        pointers[1]
    );
    assert_eq!(
        std::ptr::from_ref(context.ready.values().next().unwrap()) as usize,
        pointers[2]
    );
    assert_eq!(
        std::ptr::from_ref(context.drops.values().next().unwrap()) as usize,
        pointers[3]
    );
    assert_eq!(
        std::ptr::from_ref(context.container_chunks.values().next().unwrap()) as usize,
        pointers[4]
    );
    assert_eq!(context.actors, actors);
    assert_eq!(context.inventories, inventories);
}

#[test]
fn live_idle_tick_preserves_resident_allocations_and_values() {
    let mut authority = authority(1, true);
    let pointers = addresses(&authority.residents);
    let actors = authority.residents.actors.clone();
    let inventories = authority.residents.inventories.clone();
    let chunks = authority.residents.ready_snapshot();
    authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(addresses(&authority.residents), pointers);
    assert_eq!(authority.residents.actors, actors);
    assert_eq!(authority.residents.inventories, inventories);
    assert_eq!(authority.residents.ready_snapshot(), chunks);
}

fn write(context: &mut TickContext<'_>, x: i32, block: u16) {
    let observed = context
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(x, 64, 1))
        .unwrap();
    context
        .transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(observed, block).unwrap()],
        )
        .unwrap();
}

#[test]
fn abandoned_read_only_loan_restores_allocations_values_and_absent_sleep() {
    let mut authority = authority(1, true);
    let pointers = addresses(&authority.residents);
    let actors = authority.residents.actors.clone();
    let inventories = authority.residents.inventories.clone();
    let chunks = authority.residents.ready_snapshot();
    reset_tick_finishes();
    drop(TickContext::for_tick(&mut authority, TickBudget::full()));
    assert_eq!(addresses(&authority.residents), pointers);
    assert_eq!(authority.residents.actors, actors);
    assert_eq!(authority.residents.inventories, inventories);
    assert_eq!(authority.residents.ready_snapshot(), chunks);
    assert!(authority.residents.sleep_record.is_none());
    assert_eq!(tick_finishes(), 0);
}

#[test]
fn detached_harness_drop_preserves_authority_residents() {
    let mut authority = authority(1, true);
    let pointers = addresses(&authority.residents);
    let context = TickContext::harness(&mut authority, TickBudget::full());
    drop(context);
    assert_eq!(addresses(&authority.residents), pointers);
    assert!(authority.residents.sleep_record.is_none());
}

#[test]
fn unwind_recovers_accepted_write_for_next_live_commit() {
    let mut authority = authority(1, true);
    let pointers = addresses(&authority.residents);
    reset_tick_finishes();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut context = TickContext::for_tick(&mut authority, TickBudget::full());
        write(&mut context, 1, 4);
        panic!("abandon the exclusive resident loan");
    }));
    assert!(result.is_err());
    assert_eq!(addresses(&authority.residents), pointers);
    assert_eq!(authority.residents.ready[&key(0)].revision, 5);
    assert_eq!(
        authority.residents.blocks[&(key(0), BlockPos::new(1, 64, 1))].block,
        4
    );
    assert_eq!(tick_finishes(), 0);
    authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(tick_finishes(), 1);
    assert_eq!(authority.residents.ready[&key(0)].revision, 6);
    reset_tick_finishes();
    authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(tick_finishes(), 0);
}

#[test]
fn abandoned_sleep_writes_restore_some_record() {
    for staged in [false, true] {
        let mut authority = authority(1, false);
        let record = SleepState::try_new(Vec::new(), 23, None).unwrap();
        let mut context = TickContext::for_tick(&mut authority, TickBudget::full());
        if staged {
            context.stage(RuleEffect::Sleep(record.clone())).unwrap();
        } else {
            context.set_sleep_record(record.clone());
        }
        drop(context);
        assert_eq!(authority.residents.sleep_record, Some(record));
    }
}

#[test]
fn one_changed_chunk_finishes_once_among_many_ready_chunks() {
    let mut authority = authority(128, false);
    reset_tick_finishes();
    let mut context = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut context, 1, 4);
    write(&mut context, 2, 4);
    assert_eq!(context.dirty_chunks, BTreeSet::from([key(0)]));
    context.commit_carried();
    drop(context);
    assert_eq!(tick_finishes(), 1);
    assert_eq!(authority.residents.ready[&key(0)].revision, 6);
    assert!(
        authority
            .residents
            .ready
            .iter()
            .filter(|(key, _)| **key != self::key(0))
            .all(|(_, chunk)| chunk.revision == 5)
    );
    assert!(authority.residents.dirty_chunks.is_empty());
    reset_tick_finishes();
    authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(tick_finishes(), 0);
}

#[test]
fn explicit_commit_repeated_commit_and_drop_preserve_returned_state() {
    let mut authority = authority(1, true);
    let pointers = addresses(&authority.residents);
    let mut context = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut context, 1, 4);
    reset_tick_finishes();
    context.commit_carried();
    assert_eq!(tick_finishes(), 1);
    assert_eq!(addresses(&context.authority.residents), pointers);
    assert!(context.authority.residents.sleep_record.is_some());
    context.authority.residents.actors[0].lifecycle = ActorLifecycle::Dead;
    context.commit_carried();
    drop(context);
    assert_eq!(tick_finishes(), 1);
    assert_eq!(
        authority.residents.actors[0].lifecycle,
        ActorLifecycle::Dead
    );
    assert_eq!(authority.residents.ready[&key(0)].revision, 6);
}

#[test]
fn abandoned_read_only_loan_preserves_existing_sleep_allocation() {
    let mut authority = authority(1, false);
    let record = SleepState::try_new(
        vec![(
            SessionKey::from_raw(1).unwrap(),
            Dimension::OVERWORLD,
            BlockPos::new(1, 64, 1),
        )],
        23,
        None,
    )
    .unwrap();
    authority.residents.sleep_record = Some(record.clone());
    let pointer = authority
        .residents
        .sleep_record
        .as_ref()
        .unwrap()
        .beds
        .as_ptr() as usize;
    let context = TickContext::for_tick(&mut authority, TickBudget::full());
    assert_eq!(context.sleep_record.beds.as_ptr() as usize, pointer);
    drop(context);
    assert_eq!(authority.residents.sleep_record, Some(record));
    assert_eq!(
        authority
            .residents
            .sleep_record
            .as_ref()
            .unwrap()
            .beds
            .as_ptr() as usize,
        pointer
    );
}

#[test]
fn no_op_block_write_finishes_no_chunks() {
    let mut authority = authority(1, false);
    reset_tick_finishes();
    let mut context = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut context, 1, 0);
    assert!(context.dirty_chunks.is_empty());
    context.commit_carried();
    drop(context);
    assert_eq!(tick_finishes(), 0);
    assert_eq!(authority.residents.ready[&key(0)].revision, 5);
}

#[test]
fn ready_fixture_replacement_clears_pending_dirty_key() {
    let mut authority = authority(1, false);
    let chunk = authority.residents.ready_snapshot()[0].3.clone();
    reset_tick_finishes();
    let mut context = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut context, 1, 4);
    assert_eq!(context.dirty_chunks, BTreeSet::from([key(0)]));
    context.preload_ready_chunk(ReadyChunk::try_new(key(0), 8, 17, chunk).unwrap());
    assert!(context.dirty_chunks.is_empty());
    context.commit_carried();
    drop(context);
    assert_eq!(tick_finishes(), 0);
    assert_eq!(authority.residents.ready[&key(0)].revision, 17);
}

#[test]
fn counter_only_drop_patch_preserves_revision_without_finish() {
    let mut authority = authority(1, false);
    let mut chunk = authority.residents.ready_snapshot()[0].3.clone();
    chunk.drops[0] = storage::DropSlot {
        generation: 1,
        active: true,
        stack: storage::ItemStack {
            components: None,
            item: 2,
            count: 3,
            durability: 0,
        },
        block_index: domain::chunk_block_index(BlockPos::new(1, 64, 1)),
        age_ticks: 10,
        pickup_delay_ticks: 5,
    };
    let mut context = TickContext::for_tick(&mut authority, TickBudget::full());
    context.preload_ready_chunk(ReadyChunk::try_new(key(0), 7, 5, chunk).unwrap());
    let old_view = context.ready[&key(0)].capture(
        context.drops.get(&key(0)),
        context.container_chunks.get(&key(0)),
    );
    let before = context.drops[&key(0)].records()[0].clone();
    let mut after = before.clone();
    after.age += 1;
    after.pickup_delay -= 1;
    context
        .stage(RuleEffect::DropPatch {
            before,
            after: Some(after.clone()),
        })
        .unwrap();
    assert!(context.dirty_chunks.is_empty());
    assert!(!context.drops[&key(0)].dirty);
    reset_tick_finishes();
    context.commit_carried();
    drop(context);
    assert_eq!(tick_finishes(), 0);
    assert_eq!(authority.residents.ready[&key(0)].revision, 5);
    assert_eq!(authority.residents.drops[&key(0)].records(), &[after]);
    let latest = authority
        .capture_chunk_snapshot(key(0), SaveUrgency::Autosave)
        .unwrap();
    let SaveValue::ChunkView(latest) = latest.value else {
        unreachable!()
    };
    assert_eq!(latest.revision(), old_view.revision());
    assert_ne!(latest, old_view);
    assert_eq!(old_view.materialize().chunk.drops[0].age_ticks, 10);
    assert_eq!(latest.materialize().chunk.drops[0].age_ticks, 11);
}

#[test]
fn live_idle_tick_finishes_no_ready_chunks() {
    let mut authority = authority(128, false);
    reset_tick_finishes();
    authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(tick_finishes(), 0);
    assert!(
        authority
            .residents
            .ready
            .values()
            .all(|chunk| chunk.revision == 5)
    );
}
