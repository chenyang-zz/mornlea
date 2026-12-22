//! Replay cases for the container view provider.
//!
//! Every expected value mirrors a frozen Go oracle row, cited at each case:
//! the unified view bounds from `packages/shared/core/chest.go` (inventory
//! `0..35`, chest `36..62`) and `packages/shared/core/furnace.go` (inventory
//! `0..35`, input `36`, fuel `37`, output `38`), the value-copy settlement
//! from `moveChestStack` / `moveFurnaceStack` plus the partial variants in
//! `packages/server/sim/entity/container.go` and `furnace.go`, the quick-move
//! target order in `packages/server/sim/entity/quick_move.go` (pickup phases
//! into the backpack, chest ascending fit, furnace input-before-fuel), the
//! bench repack gate `canRepackCrafting` in
//! `packages/server/sim/entity/crafting.go`, the view and generation gate in
//! `applyContainerMove` (`session.viewContainer`, exact reference match), and
//! the runtime rows in `packages/server/sim/runtime/chest_inventory_test.go`
//! and `furnace_inventory_test.go`. No case chooses a value the oracle does
//! not pin.

use std::collections::BTreeMap;

use super::*;
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, ContainerKind,
    ContainerRef, Dimension, FiniteVec3, HeldActions, LookAngles, MenuAction, MenuClick,
    MenuTarget, MotionState, MotionStateParts, Movement, PlayerControl, PlayerControlParts,
    PlayerId, SurvivalState, SurvivalStateParts,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation, ChunkKey,
    ContainerRecord, ContainerSlots, EnvironmentState, FixtureState, InventoryRecord, RuleEffect,
    RulePhase, RuleTunables, SessionKey, SleepState, TransportKind, WorkState,
};
use server::rules::containers as provider;
use storage::{ItemStack, PlayerLocation, PlayerSave};

// Stable block numbers, mirrored from the frozen const block in
// `packages/shared/core/block.go`.
const AIR: u16 = 0; // `core.AirID`
const FURNACE_BLOCK: u16 = 9; // `core.FurnaceID`
const CHEST_BLOCK: u16 = 11; // `core.ChestID`
const WORKBENCH_BLOCK: u16 = 45; // `core.WorkbenchID`

// Stable item numbers, mirrored from the frozen const block in
// `packages/shared/core/item.go`.
const ITEM_DIRT: u16 = 2; // `core.ItemDirt`
const ITEM_RAW_IRON: u16 = 6; // `core.ItemRawIron`

fn player_login(tag: u8, name: &str) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = PlayerId::try_from_bytes(bytes).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    admit_login(inbound).expect("admitted")
}

/// Mints one session identity through the real admission path. Session keys
/// are process-local nonzero ids, so a key minted on a throwaway authority is
/// a valid fixture identity for the replay authority.
fn player_session(tag: u8, name: &str) -> SessionKey {
    let mut mint = AuthorityState::try_new(limits(), 0).expect("authority");
    mint.admit(player_login(tag, name), TransportKind::Memory)
        .expect("session")
}

/// Multi-viewer fixtures share one mint so their process-local keys differ.
fn player_sessions(first: (u8, &str), second: (u8, &str)) -> (SessionKey, SessionKey) {
    let pair_limits = ServerLimits::try_new(2, 1, 1, 1, 1, 1).expect("two-player limits");
    let mut mint = AuthorityState::try_new(pair_limits, 0).expect("authority");
    let first = mint
        .admit(player_login(first.0, first.1), TransportKind::Memory)
        .expect("first session");
    let second = mint
        .admit(player_login(second.0, second.1), TransportKind::Memory)
        .expect("second session");
    (first, second)
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: 0,
    }
}

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn environment() -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: 0,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: domain::Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn player_body(position: [f32; 3]) -> PlayerSave {
    PlayerSave {
        player_id: storage::PlayerId::from_bytes(uuid(1)),
        revision: 1,
        display_name: "Tester".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position,
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: storage::Inventory::default(),
        health: 20,
        hunger: 20,
        saturation_milli: 5_000,
        exhaustion_milli: 0,
        respawn_present: false,
        respawn_position: [0.0, 0.0, 0.0],
        respawn_dimension: 0,
        armor: [ItemStack::default(); 4],
    }
}

fn player_actor(session: SessionKey, position: [f32; 3], yaw: f32, pitch: f32) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("position"),
            velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("velocity"),
            on_ground: true,
        }),
        LookAngles::try_new(yaw, pitch).expect("look"),
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .expect("survival"),
        ActorBody::Player(player_body(position)),
    )
    .expect("player actor")
}

fn overworld_key(pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    }
}

fn observation(pos: BlockPos, block: u16) -> BlockObservation {
    BlockObservation::try_new(overworld_key(pos), 1, 1, pos, block).expect("block observation")
}

fn chest_ref(slot: u8, generation: u32) -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(0, -1), ContainerKind::Chest, slot, generation)
        .expect("chest reference")
}

fn furnace_ref(slot: u8, generation: u32) -> ContainerRef {
    ContainerRef::try_new(
        ChunkPos::new(0, -1),
        ContainerKind::Furnace,
        slot,
        generation,
    )
    .expect("furnace reference")
}

fn chest_record(slot: u8, generation: u32, items: &[(usize, ItemStack)]) -> ContainerRecord {
    let mut cells = [ItemStack::default(); 27];
    for (index, held) in items {
        cells[*index] = *held;
    }
    ContainerRecord {
        reference: chest_ref(slot, generation),
        revision: 1,
        slots: ContainerSlots::Chest(cells),
    }
}

fn furnace_record(
    slot: u8,
    generation: u32,
    input: ItemStack,
    fuel: ItemStack,
    output: ItemStack,
    progress: u32,
) -> ContainerRecord {
    ContainerRecord {
        reference: furnace_ref(slot, generation),
        revision: 1,
        slots: ContainerSlots::Furnace {
            slots: [input, fuel, output],
            fuel: 0,
            burn_total: 0,
            progress,
        },
    }
}

/// Installs the fixture's exact block and fixed slot in a compact Ready chunk.
/// Reinstallation preserves other live slots in the same chunk and replaces
/// a reused slot's generation before the command drains.
fn install_container(context: &mut TickContext<'_>, record: ContainerRecord) {
    use domain::chunk_block_index;
    use server::core::world::ReadyChunk;
    use storage::{ChestSlot, Chunk, ContainerSnapshot, FurnaceSlot, StorageKind};

    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: record.reference.chunk(),
    };
    let mut records: Vec<_> = context
        .read()
        .container_refs(key)
        .into_iter()
        .filter(|reference| {
            reference.kind() != record.reference.kind()
                || reference.slot() != record.reference.slot()
        })
        .filter_map(|reference| context.read().container(reference))
        .collect();
    records.push(record);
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
    for record in records {
        let slot = usize::from(record.reference.slot());
        let pos = BlockPos::new(slot as i32, 65, -1);
        let index = chunk_block_index(pos) as usize;
        let section = &mut chunk.sections[index / 4096];
        if section.kind == StorageKind::Single {
            *section = ContainerSnapshot {
                kind: StorageKind::Direct,
                bits: 15,
                single: 0,
                palette: vec![],
                packed: vec![0; 1024],
            };
        }
        let block = match record.slots {
            ContainerSlots::Chest(items) => {
                chunk.chests[slot] = ChestSlot {
                    active: true,
                    generation: record.reference.generation(),
                    block_index: index as u32,
                    items,
                };
                CHEST_BLOCK
            }
            ContainerSlots::Furnace {
                slots,
                fuel,
                burn_total,
                progress,
            } => {
                chunk.furnaces[slot] = FurnaceSlot {
                    active: true,
                    generation: record.reference.generation(),
                    block_index: index as u32,
                    input: slots[0],
                    fuel: slots[1],
                    output: slots[2],
                    burn_ticks: fuel as u16,
                    burn_total: burn_total as u16,
                    progress_ticks: progress as u8,
                };
                FURNACE_BLOCK
            }
        };
        section.packed[(index % 4096) / 4] |= u64::from(block) << ((index % 4) * 15);
    }
    context.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chunk).unwrap());
}

fn envelope(session: SessionKey, sequence: u64, command: Command) -> CommandEnvelope {
    CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence,
        arrival_index: 0,
        command,
    })
    .expect("envelope")
}

/// Horizontal look toward negative Z, the open intent the envelope carries:
/// look only, never a target container or revision.
fn open_command() -> Command {
    Command::OpenContainer(LookAngles::try_new(0.0, 0.0).expect("look"))
}

fn admit(
    context: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> Result<PhaseReport, ServerError> {
    provider::run(
        context,
        RuleCall {
            phase: RulePhase::PlayerCommand,
            actor: None,
            command: Some(envelope),
            internal: None,
        },
    )
}

/// The single settlement pass over the deferred container queue, in admission
/// order. Production calls this once per tick with a fresh staging context.
fn drain(context: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    provider::run(
        context,
        RuleCall {
            phase: RulePhase::ContainerMove,
            actor: None,
            command: None,
            internal: None,
        },
    )
}

/// One viewer scene: an active player at `[0.5, 64.0, 0.5]` looking toward
/// negative Z with the eye cell staged as air and the aimed cell staged by
/// the caller, plus the actor's inventory.
fn viewer_scene(
    context: &mut TickContext<'_>,
    session: SessionKey,
    aimed: (BlockPos, u16),
    slots: &[(usize, ItemStack)],
) -> ActorKey {
    let actor = ActorKey::Player(session);
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 64.0, 0.5],
            0.0,
            0.0,
        )))
        .expect("actor");
    let mut inventory = InventoryRecord::empty();
    for (index, held) in slots {
        inventory.slots[*index] = *held;
    }
    context.preload_inventory(actor, inventory);
    context.preload_block(observation(BlockPos::new(0, 65, 0), AIR));
    context.preload_block(observation(aimed.0, aimed.1));
    actor
}

fn inventory_of(context: &TickContext<'_>, actor: ActorKey) -> InventoryRecord {
    context
        .read()
        .inventory(actor)
        .copied()
        .expect("inventory staged")
}

fn container_of(context: &TickContext<'_>, reference: ContainerRef) -> ContainerRecord {
    context
        .read()
        .container(reference)
        .expect("container staged")
}

fn container_cells(container: &ContainerRecord) -> Vec<ItemStack> {
    match &container.slots {
        ContainerSlots::Chest(cells) => cells.to_vec(),
        ContainerSlots::Furnace { slots, .. } => slots.to_vec(),
    }
}

/// The conservation invariant: the multiset of item counts keyed by item,
/// count and durability over the player slots plus the container cells. A
/// settlement may regroup stacks but never mints or destroys a count; a
/// refusal keeps every cell identical.
fn item_totals(
    inventory: &InventoryRecord,
    container: &ContainerRecord,
) -> BTreeMap<(u16, u16), u64> {
    let mut totals: BTreeMap<(u16, u16), u64> = BTreeMap::new();
    for held in inventory
        .slots
        .iter()
        .chain(container_cells(container).iter())
    {
        if held.item != 0 {
            *totals.entry((held.item, held.durability)).or_insert(0) += u64::from(held.count);
        }
    }
    totals.into_iter().collect()
}

/// A no-settlement observation for the same fixture state, the baseline
/// `assert_no_effect` compares a refusal against.
fn baseline_observed(state: &FixtureState) -> Observed {
    Observed {
        events: Vec::new(),
        counters: TickCounters::default(),
        state_sha256: canonical_state_sha256(state),
        class: None,
    }
}

fn air_chunk(context: &mut TickContext<'_>, key: ChunkKey) {
    use server::core::world::ReadyChunk;
    use storage::{Chunk, ContainerSnapshot, StorageKind};
    let chunk = Chunk {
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
    context.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chunk).unwrap());
}

#[test]
fn lease_close_and_commit_do_not_resurrect_previous_view() {
    let session = player_session(91, "lease-commit");
    let target = BlockPos::new(0, 65, -1);
    let reference = chest_ref(0, 1);
    let mut authority = AuthorityState::try_new(limits(), 7).unwrap();
    {
        let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
        viewer_scene(&mut ctx, session, (target, CHEST_BLOCK), &[]);
        install_container(&mut ctx, chest_record(0, 1, &[(0, stack(ITEM_DIRT, 2))]));
        provider::settle_command(&mut ctx, &envelope(session, 1, open_command())).unwrap();
        let leases = ctx.viewer_leases();
        assert_eq!(leases[&session].reference(), reference);
        drop(ctx);
        authority.commit_viewers(leases);
    }
    {
        let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
        viewer_scene(&mut ctx, session, (target, CHEST_BLOCK), &[]);
        install_container(&mut ctx, chest_record(0, 1, &[(0, stack(ITEM_DIRT, 2))]));
        assert_eq!(ctx.read().viewer(session).unwrap().reference(), reference);
        provider::settle_command(&mut ctx, &envelope(session, 2, Command::CloseContainer)).unwrap();
        assert!(ctx.read().viewer(session).is_none());
        assert!(
            provider::settle_command(
                &mut ctx,
                &envelope(
                    session,
                    3,
                    Command::MenuClick(
                        MenuClick::try_new(
                            MenuTarget::Container(reference),
                            MenuAction::QuickMove { slot: 36 }
                        )
                        .unwrap()
                    )
                )
            )
            .is_err()
        );
        let leases = ctx.viewer_leases();
        assert!(leases.is_empty());
        drop(ctx);
        authority.commit_viewers(leases);
    }
    assert!(
        TickContext::harness(&mut authority, TickBudget::full())
            .read()
            .viewer(session)
            .is_none()
    );
}

#[test]
fn ready_open_binds_exact_slot_before_first_move() {
    use domain::chunk_block_index;
    use server::core::world::ReadyChunk;
    use storage::{ChestSlot, Chunk, ContainerSnapshot, StorageKind};

    let session = player_session(90, "exact-open");
    let target = BlockPos::new(0, 65, -1);
    let mut authority = AuthorityState::try_new(limits(), 7).unwrap();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    let actor = viewer_scene(
        &mut ctx,
        session,
        (target, CHEST_BLOCK),
        &[(0, stack(ITEM_DIRT, 3))],
    );
    assert_eq!(
        provider::settle_command(&mut ctx, &envelope(session, 1, open_command())),
        Err(server::contracts::RuleReject::Wire(
            domain::RejectReason::ChunkNotReady
        ))
    );
    assert!(ctx.read().viewer(session).is_none());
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
    let index = chunk_block_index(target) as usize;
    let mut packed = vec![0; 1024];
    packed[(index % 4096) / 4] = u64::from(CHEST_BLOCK) << ((index % 4) * 15);
    chunk.sections[index / 4096] = ContainerSnapshot {
        kind: StorageKind::Direct,
        bits: 15,
        single: 0,
        palette: vec![],
        packed,
    };
    chunk.chests[7] = ChestSlot {
        active: true,
        generation: 9,
        block_index: index as u32,
        ..Default::default()
    };
    let key = overworld_key(target);
    let mut without_slot = chunk.clone();
    without_slot.chests[7] = ChestSlot::default();
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, without_slot).unwrap());
    assert_eq!(
        provider::settle_command(&mut ctx, &envelope(session, 1, open_command())),
        Err(server::contracts::RuleReject::Wire(
            domain::RejectReason::NoTarget
        ))
    );
    assert!(ctx.read().viewer(session).is_none());
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chunk).unwrap());
    let exact = ContainerRef::try_new(key.pos, ContainerKind::Chest, 7, 9).unwrap();
    assert_eq!(
        provider::settle_command(&mut ctx, &envelope(session, 1, open_command()))
            .unwrap()
            .applied,
        1
    );
    assert_eq!(ctx.read().viewer(session).unwrap().reference(), exact);
    assert_eq!(
        provider::settle_command(
            &mut ctx,
            &envelope(
                session,
                2,
                Command::OpenContainer(LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap())
            )
        ),
        Err(server::contracts::RuleReject::Wire(
            domain::RejectReason::ChunkNotReady
        ))
    );
    assert_eq!(ctx.read().viewer(session).unwrap().reference(), exact);
    let wrong = ContainerRef::try_new(key.pos, ContainerKind::Chest, 0, 1).unwrap();
    let before = inventory_of(&ctx, actor);
    assert!(
        provider::settle_command(
            &mut ctx,
            &envelope(
                session,
                2,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(wrong),
                        MenuAction::QuickMove { slot: 0 }
                    )
                    .unwrap()
                )
            )
        )
        .is_err()
    );
    assert_eq!(inventory_of(&ctx, actor), before);
    assert_eq!(ctx.read().viewer(session).unwrap().reference(), exact);
}

#[test]
fn late_close_and_generation() {
    let session = player_session(11, "late-close");
    let target = BlockPos::new(0, 65, -1);

    // A delayed move that arrives after the close settles against a cleared
    // view, so the drain refuses it with every cell unchanged
    // (`applyContainerMove` requires `session.viewContainer`, and the Go close
    // row `CommandCloseFurnace` in `packages/server/sim/entity/tick.go`
    // clears it).
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = viewer_scene(
        &mut context,
        session,
        (target, FURNACE_BLOCK),
        &[(0, stack(ITEM_DIRT, 10))],
    );
    let reference = furnace_ref(0, 1);
    install_container(
        &mut context,
        furnace_record(
            0,
            1,
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            0,
        ),
    );
    let before_inventory = inventory_of(&context, actor);
    let before_container = container_of(&context, reference);
    let before_totals = item_totals(&before_inventory, &before_container);
    assert!(admit(&mut context, &envelope(session, 1, open_command())).is_ok());
    assert!(admit(&mut context, &envelope(session, 2, Command::CloseContainer),).is_ok());
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                3,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(reference),
                        MenuAction::QuickMove { slot: 0 }
                    )
                    .unwrap()
                ),
            ),
        )
        .is_ok()
    );
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!(report.examined, 3);
    assert_eq!(report.applied, 2);
    assert_eq!(report.rejected, 1);
    let after_inventory = inventory_of(&context, actor);
    let after_container = container_of(&context, reference);
    assert_eq!(after_inventory, before_inventory);
    assert_eq!(after_container, before_container);
    assert_eq!(
        item_totals(&after_inventory, &after_container),
        before_totals
    );
    assert!(context.events().is_empty());

    // The same deferred move against a replaced generation refuses: the slot
    // was reused and its generation advanced, so the old reference no longer
    // names it (`furnaceView` / `chestView` generation mismatch in
    // `packages/server/sim/entity/container.go` and `furnace.go`, pinned by
    // `TestMoveRejectsStaleFurnaceReference` and
    // `TestMoveRejectsStaleChestReference`).
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = viewer_scene(
        &mut context,
        session,
        (target, FURNACE_BLOCK),
        &[(0, stack(ITEM_DIRT, 10))],
    );
    install_container(
        &mut context,
        furnace_record(
            0,
            1,
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            0,
        ),
    );
    let stale = MenuClick::try_new(
        MenuTarget::Container(reference),
        MenuAction::QuickMove { slot: 0 },
    )
    .unwrap();
    assert!(admit(&mut context, &envelope(session, 1, open_command())).is_ok());
    assert!(
        admit(
            &mut context,
            &envelope(session, 2, Command::MenuClick(stale)),
        )
        .is_ok()
    );
    install_container(
        &mut context,
        furnace_record(
            0,
            2,
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            0,
        ),
    );
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!(report.examined, 2);
    assert_eq!(report.applied, 1);
    assert_eq!(report.rejected, 1);
    let after_inventory = inventory_of(&context, actor);
    assert_eq!(after_inventory.slots[0], stack(ITEM_DIRT, 10));
    let current = container_of(&context, furnace_ref(0, 2));
    assert_eq!(container_cells(&current)[0], ItemStack::default());
    assert_eq!(
        current,
        furnace_record(
            0,
            2,
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            0,
        )
    );
    assert_eq!(
        item_totals(&after_inventory, &current),
        item_totals(&before_inventory, &before_container)
    );

    // An open aimed at a workbench never reaches the container drain: the
    // workbench is an ordinary block rather than a container, so its opens
    // route through the crafting node (`openContainer` workbench arm in
    // `packages/server/sim/entity/container.go`).
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    viewer_scene(
        &mut context,
        session,
        (target, WORKBENCH_BLOCK),
        &[(0, stack(ITEM_DIRT, 10))],
    );
    assert!(admit(&mut context, &envelope(session, 1, open_command())).is_ok());
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!(report.examined, 1);
    assert_eq!(report.applied, 0);
    assert_eq!(report.rejected, 1);

    // An open with no container in reach refuses the same way
    // (`RejectNoTarget` in the same Go open row).
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    viewer_scene(
        &mut context,
        session,
        (target, AIR),
        &[(0, stack(ITEM_DIRT, 10))],
    );
    assert!(admit(&mut context, &envelope(session, 1, open_command())).is_ok());
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!(report.examined, 1);
    assert_eq!(report.applied, 0);
    assert_eq!(report.rejected, 1);

    // Open binds immediately, and a later close removes the same lease.
    // Replaying an already drained queue is not a new command admission.
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = viewer_scene(
        &mut context,
        session,
        (target, FURNACE_BLOCK),
        &[(0, stack(ITEM_RAW_IRON, 4))],
    );
    let reference = furnace_ref(0, 1);
    install_container(
        &mut context,
        furnace_record(
            0,
            1,
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            0,
        ),
    );
    provider::settle_command(&mut context, &envelope(session, 1, open_command())).unwrap();
    assert_eq!(
        context.read().viewer(session).unwrap().reference(),
        reference
    );
    provider::settle_command(
        &mut context,
        &envelope(
            session,
            2,
            Command::MenuClick(
                MenuClick::try_new(
                    MenuTarget::Container(reference),
                    MenuAction::QuickMove { slot: 30 },
                )
                .unwrap(),
            ),
        ),
    )
    .unwrap();
    assert_eq!(inventory_of(&context, actor).slots[0], ItemStack::default());
    let settled_container = container_of(&context, reference);
    assert_eq!(
        container_cells(&settled_container)[0],
        stack(ITEM_RAW_IRON, 4)
    );
    provider::settle_command(&mut context, &envelope(session, 3, Command::CloseContainer)).unwrap();
    assert!(context.read().viewer(session).is_none());
    assert!(
        provider::settle_command(
            &mut context,
            &envelope(
                session,
                4,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(reference),
                        MenuAction::QuickMove { slot: 36 }
                    )
                    .unwrap()
                ),
            )
        )
        .is_err()
    );
    assert_eq!(container_of(&context, reference), settled_container);
    assert_eq!(inventory_of(&context, actor).slots[1], ItemStack::default());
}

#[test]
fn stale_view_and_unauthorized() {
    let (session, other) = player_sessions((14, "stale-view"), (15, "other-viewer"));
    assert_ne!(session, other);
    let target = BlockPos::new(0, 65, -1);

    // A move naming a retired generation refuses with every cell unchanged
    // (the `chestView` generation mismatch row in
    // `packages/server/sim/entity/container.go`, pinned by
    // `TestMoveRejectsStaleChestReference`).
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = viewer_scene(
        &mut context,
        session,
        (target, CHEST_BLOCK),
        &[(0, stack(ITEM_DIRT, 5))],
    );
    let live = chest_ref(0, 1);
    install_container(&mut context, chest_record(0, 1, &[]));
    let before_inventory = inventory_of(&context, actor);
    let before_container = container_of(&context, live);
    let retired = chest_ref(0, 9);
    assert!(admit(&mut context, &envelope(session, 1, open_command())).is_ok());
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                2,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(retired),
                        MenuAction::QuickMove { slot: 0 }
                    )
                    .unwrap()
                ),
            ),
        )
        .is_ok()
    );
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!((report.applied, report.rejected), (1, 1));
    let after_inventory = inventory_of(&context, actor);
    assert_eq!(after_inventory, before_inventory);
    assert_eq!(container_of(&context, live), before_container);
    assert_eq!(
        item_totals(&after_inventory, &before_container),
        item_totals(&before_inventory, &before_container)
    );

    // A move with no open view refuses: the session never established the
    // viewed container the move names (`!session.viewContainer` in
    // `applyContainerMove`, pinned by
    // `TestStackSplitChestRejectsWhenNotViewing`).
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = viewer_scene(
        &mut context,
        session,
        (target, CHEST_BLOCK),
        &[(0, stack(ITEM_DIRT, 5))],
    );
    let live = chest_ref(0, 1);
    install_container(&mut context, chest_record(0, 1, &[]));
    let _before_inventory = inventory_of(&context, actor);
    let _before_container = container_of(&context, live);
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                2,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(live),
                        MenuAction::QuickMove { slot: 0 }
                    )
                    .unwrap()
                ),
            ),
        )
        .is_ok()
    );
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!((report.applied, report.rejected), (0, 1));
    assert_eq!(inventory_of(&context, actor), before_inventory);
    assert_eq!(container_of(&context, live), before_container);

    // A move naming a live container the session did not open refuses as
    // well: the first settled view binds the viewer, and a different
    // reference is not that view (`session.container != command.Furnace` in
    // the same Go gate).
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = viewer_scene(
        &mut context,
        session,
        (target, CHEST_BLOCK),
        &[(0, stack(ITEM_DIRT, 5))],
    );
    let first = chest_ref(0, 1);
    let second = chest_ref(1, 1);
    install_container(&mut context, chest_record(0, 1, &[]));
    install_container(&mut context, chest_record(1, 1, &[]));
    let before_inventory = inventory_of(&context, actor);
    let before_first = container_of(&context, first);
    assert!(admit(&mut context, &envelope(session, 1, open_command())).is_ok());
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                2,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(first),
                        MenuAction::QuickMove { slot: 54 }
                    )
                    .unwrap()
                ),
            ),
        )
        .is_ok()
    );
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                3,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(second),
                        MenuAction::QuickMove { slot: 54 }
                    )
                    .unwrap()
                ),
            ),
        )
        .is_ok()
    );
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!(report.examined, 3);
    assert_eq!(report.applied, 2);
    assert_eq!(report.rejected, 1);
    let after_inventory = inventory_of(&context, actor);
    let after_first = container_of(&context, first);
    assert_eq!(after_inventory.slots[0], ItemStack::default());
    assert_eq!(container_cells(&after_first)[0], stack(ITEM_DIRT, 5));
    assert_eq!(after_first, chest_record(0, 1, &[(0, stack(ITEM_DIRT, 5))]));
    assert_eq!(
        container_cells(&container_of(&context, second))[0],
        ItemStack::default()
    );
    assert_eq!(after_inventory.slots[1], ItemStack::default());
    assert_eq!(
        item_totals(&after_inventory, &after_first),
        item_totals(&before_inventory, &before_first)
    );

    // A merge into a full destination refuses with both sides unchanged
    // (the at-cap refusal of `mergeStacks`, pinned by
    // `TestMoveIntoChestFailsToMergeAtStackLimit`); the same move into a
    // nearly-full cell merges and keeps the remainder.
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = viewer_scene(
        &mut context,
        session,
        (target, CHEST_BLOCK),
        &[(0, stack(ITEM_DIRT, 5))],
    );
    let live = chest_ref(0, 1);
    install_container(
        &mut context,
        chest_record(0, 1, &[(0, stack(ITEM_DIRT, 64))]),
    );
    let _before_inventory = inventory_of(&context, actor);
    let _before_container = container_of(&context, live);
    assert!(admit(&mut context, &envelope(session, 1, open_command())).is_ok());
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                2,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(live),
                        MenuAction::QuickMove { slot: 0 }
                    )
                    .unwrap()
                ),
            ),
        )
        .is_ok()
    );
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!((report.applied, report.rejected), (2, 0));
    assert_eq!(inventory_of(&context, actor).slots[0], stack(ITEM_DIRT, 64));
    assert_eq!(inventory_of(&context, actor).slots[8], stack(ITEM_DIRT, 5));
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = viewer_scene(
        &mut context,
        session,
        (target, CHEST_BLOCK),
        &[(0, stack(ITEM_DIRT, 5))],
    );
    let live = chest_ref(0, 1);
    install_container(
        &mut context,
        chest_record(0, 1, &[(0, stack(ITEM_DIRT, 60))]),
    );
    assert!(admit(&mut context, &envelope(session, 1, open_command())).is_ok());
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                2,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(live),
                        MenuAction::QuickMove { slot: 0 }
                    )
                    .unwrap()
                ),
            ),
        )
        .is_ok()
    );
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!((report.applied, report.rejected), (2, 0));
    assert_eq!(inventory_of(&context, actor).slots[0], stack(ITEM_DIRT, 64));
    assert_eq!(inventory_of(&context, actor).slots[8], stack(ITEM_DIRT, 1));
    assert_eq!(
        container_cells(&container_of(&context, live))[0],
        ItemStack::default()
    );

    // A duplicate delivery settles once: the second identical envelope sees
    // the emptied source and refuses, so the multiset still balances
    // (duplicate-visible remainder of the ordering-layer skip the inventory
    // provider pins, applied here to the container view).
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = viewer_scene(
        &mut context,
        session,
        (target, CHEST_BLOCK),
        &[(0, stack(ITEM_DIRT, 5))],
    );
    let live = chest_ref(0, 1);
    install_container(&mut context, chest_record(0, 1, &[]));
    let start = (inventory_of(&context, actor), container_of(&context, live));
    let duplicate = envelope(
        session,
        2,
        Command::MenuClick(
            MenuClick::try_new(
                MenuTarget::Container(live),
                MenuAction::QuickMove { slot: 54 },
            )
            .unwrap(),
        ),
    );
    assert!(admit(&mut context, &envelope(session, 1, open_command())).is_ok());
    assert!(admit(&mut context, &duplicate).is_ok());
    assert!(admit(&mut context, &duplicate).is_ok());
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!(report.examined, 3);
    assert_eq!(report.applied, 3);
    assert_eq!(report.rejected, 0);
    let after_inventory = inventory_of(&context, actor);
    let after_container = container_of(&context, live);
    assert_eq!(after_inventory.slots[0], ItemStack::default());
    assert_eq!(container_cells(&after_container)[0], stack(ITEM_DIRT, 5));
    assert_eq!(
        item_totals(&after_inventory, &after_container),
        item_totals(&start.0, &start.1)
    );

    // Same-tick multi-player moves settle in admission order: the first
    // viewer takes the chest stack and the second sees an empty source
    // (stable session order in `TestMoveChestMultiPlayerSameTickStableOrder`).
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let first_actor = viewer_scene(&mut context, session, (target, CHEST_BLOCK), &[]);
    let second_actor = viewer_scene(&mut context, other, (target, CHEST_BLOCK), &[]);
    assert_ne!(first_actor, second_actor);
    let live = chest_ref(0, 1);
    install_container(
        &mut context,
        chest_record(0, 1, &[(0, stack(ITEM_DIRT, 10))]),
    );
    assert!(admit(&mut context, &envelope(session, 1, open_command())).is_ok());
    assert!(admit(&mut context, &envelope(other, 1, open_command())).is_ok());
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                2,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(live),
                        MenuAction::QuickMove { slot: 0 }
                    )
                    .unwrap()
                ),
            ),
        )
        .is_ok()
    );
    assert!(
        admit(
            &mut context,
            &envelope(
                other,
                2,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(live),
                        MenuAction::QuickMove { slot: 0 }
                    )
                    .unwrap()
                ),
            ),
        )
        .is_ok()
    );
    let report = drain(&mut context).expect("drain settles the queue");
    assert_eq!(report.examined, 4);
    assert_eq!(report.applied, 4);
    assert_eq!(report.rejected, 0);
    assert_eq!(
        inventory_of(&context, first_actor).slots[8],
        stack(ITEM_DIRT, 10)
    );
    assert_eq!(
        inventory_of(&context, second_actor).slots[1],
        ItemStack::default()
    );
    assert_eq!(
        container_cells(&container_of(&context, live))[0],
        ItemStack::default()
    );

    // Foreign shapes refuse through the canonical harness without effect:
    // the provider owns only the container family on its two phases.
    let shape_fixture = Fixture {
        seed: 0,
        initial: FixtureState {
            runtime: Vec::new(),
            actors: Vec::new(),
            chunks: Vec::new(),
            inventories: Vec::new(),
            containers: Vec::new(),
            work: WorkState::default(),
            sleep: SleepState {
                beds: Vec::new(),
                day_phase_offset: 0,
                pending_offset: None,
            },
            projectiles: Vec::new(),
            drops: Vec::new(),
            world: domain::WorldState::try_new(domain::WorldStateParts {
                day_phase_offset: 0,
                world_time_ticks: 0,
                weather: domain::Weather::Clear,
                season: domain::Season::Spring,
                season_progress: 0,
                temperature: 0,
            })
            .expect("world"),
        },
        schedule: Vec::new(),
        expected: Expected {
            events: Vec::new(),
            state_sha256: [0; 32],
            class: None,
            counters: TickCounters::default(),
        },
        budgets: Vec::new(),
    };
    let before = baseline_observed(&shape_fixture.initial);
    let foreign = envelope(session, 9, Command::CloseContainer);
    let observed = run_phase(
        &shape_fixture,
        provider::run,
        RuleCall {
            phase: RulePhase::CompanionIntent,
            actor: None,
            command: Some(&foreign),
            internal: None,
        },
        TickBudget::full(),
    );
    assert_no_effect(&before, &observed, RuleReject::StaleObservation);
}

#[test]
fn exhausted_chunk_revision_cannot_debit_container_transfer() {
    use domain::chunk_block_index;
    use server::core::world::ReadyChunk;
    use storage::{Chunk, ContainerSnapshot, FurnaceSlot, StorageKind};
    let session = player_session(61, "exhausted-transfer");
    let target = BlockPos::new(0, 65, -1);
    let mut authority = AuthorityState::try_new(limits(), 0).unwrap();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    let actor = viewer_scene(
        &mut ctx,
        session,
        (target, FURNACE_BLOCK),
        &[(0, stack(ITEM_RAW_IRON, 3))],
    );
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
    let index = chunk_block_index(target) as usize;
    let mut packed = vec![0; 1024];
    packed[(index % 4096) / 4] = u64::from(FURNACE_BLOCK) << ((index % 4) * 15);
    chunk.sections[index / 4096] = ContainerSnapshot {
        kind: StorageKind::Direct,
        bits: 15,
        single: 0,
        palette: vec![],
        packed,
    };
    chunk.furnaces[0] = FurnaceSlot {
        active: true,
        generation: 1,
        block_index: index as u32,
        ..Default::default()
    };
    let key = overworld_key(target);
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, u64::MAX, chunk).unwrap());
    let reference = ContainerRef::try_new(key.pos, ContainerKind::Furnace, 0, 1).unwrap();
    let before = inventory_of(&ctx, actor);
    let stored = container_of(&ctx, reference);
    admit(&mut ctx, &envelope(session, 1, open_command())).unwrap();
    admit(
        &mut ctx,
        &envelope(
            session,
            2,
            Command::MenuClick(
                MenuClick::try_new(
                    MenuTarget::Container(
                        ContainerRef::try_new(key.pos, ContainerKind::Furnace, 0, 1).unwrap(),
                    ),
                    MenuAction::QuickMove { slot: 30 },
                )
                .unwrap(),
            ),
        ),
    )
    .unwrap();
    assert_eq!(drain(&mut ctx).unwrap().rejected, 1);
    assert_eq!(
        provider::settle_command(
            &mut ctx,
            &envelope(
                session,
                3,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Container(
                            ContainerRef::try_new(key.pos, ContainerKind::Furnace, 0, 1).unwrap()
                        ),
                        MenuAction::QuickMove { slot: 30 },
                    )
                    .unwrap()
                )
            )
        ),
        Err(server::contracts::RuleReject::Wire(
            domain::RejectReason::InvalidInput
        ))
    );
    assert_eq!(inventory_of(&ctx, actor), before);
    assert_eq!(container_of(&ctx, reference), stored);
}

#[test]
fn sneaking_open_preserves_previous_exact_lease() {
    let session = player_session(100, "sneak-open");
    let target = BlockPos::new(0, 65, -1);
    let mut authority = AuthorityState::try_new(limits(), 7).unwrap();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    let actor = viewer_scene(&mut ctx, session, (target, CHEST_BLOCK), &[]);
    install_container(&mut ctx, chest_record(0, 1, &[]));
    provider::settle_command(&mut ctx, &envelope(session, 1, open_command())).unwrap();
    let lease = ctx.read().viewer(session).unwrap();
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        drag: None,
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
                eating: false,
                sprinting: false,
                sneaking: true,
            },
        })),
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        attack_cooldown: 0,
        hurt_cooldown: 0,
        burn_cooldown: 0,
        oxygen: 300,
        peak_y: 64.0,
        exhaustion_milli: 0,
        saturation_milli: 5_000,
        since_damage_ticks: 0,
        drown_ticks: 0,
        starvation_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
    }))
    .unwrap();
    assert_eq!(
        provider::settle_command(&mut ctx, &envelope(session, 2, open_command())),
        Err(server::contracts::RuleReject::Wire(
            domain::RejectReason::InvalidInput
        ))
    );
    assert_eq!(ctx.read().viewer(session), Some(lease));
}

#[test]
fn actual_furnace_open_replaces_chest_lease() {
    let session = player_session(101, "reopen-kind");
    let target = BlockPos::new(0, 65, -1);
    let mut authority = AuthorityState::try_new(limits(), 7).unwrap();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    viewer_scene(&mut ctx, session, (target, CHEST_BLOCK), &[]);
    install_container(&mut ctx, chest_record(0, 1, &[]));
    install_container(
        &mut ctx,
        furnace_record(
            1,
            3,
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            0,
        ),
    );
    air_chunk(&mut ctx, overworld_key(BlockPos::new(0, 65, 0)));
    provider::settle_command(&mut ctx, &envelope(session, 1, open_command())).unwrap();
    assert_eq!(
        ctx.read().viewer(session).unwrap().reference(),
        chest_ref(0, 1)
    );
    let look = LookAngles::try_new(-0.8, 0.0).unwrap();
    provider::settle_command(
        &mut ctx,
        &envelope(session, 2, Command::OpenContainer(look)),
    )
    .unwrap();
    assert_eq!(
        ctx.read().viewer(session).unwrap().reference(),
        furnace_ref(1, 3)
    );
}

#[test]
fn transfer_uses_live_lease_without_per_command_reach_veto() {
    let session = player_session(106, "reach-publication");
    let target = BlockPos::new(0, 65, -1);
    let reference = chest_ref(0, 1);
    let mut authority = AuthorityState::try_new(limits(), 7).unwrap();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    let actor = viewer_scene(
        &mut ctx,
        session,
        (target, CHEST_BLOCK),
        &[(0, stack(ITEM_DIRT, 2))],
    );
    install_container(&mut ctx, chest_record(0, 1, &[]));
    provider::settle_command(&mut ctx, &envelope(session, 1, open_command())).unwrap();
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        [40.5, 64.0, 40.5],
        0.0,
        0.0,
    )))
    .unwrap();
    provider::settle_command(
        &mut ctx,
        &envelope(
            session,
            2,
            Command::MenuClick(
                MenuClick::try_new(
                    MenuTarget::Container(reference),
                    MenuAction::QuickMove { slot: 54 },
                )
                .unwrap(),
            ),
        ),
    )
    .unwrap();
    assert_eq!(inventory_of(&ctx, actor).slots[0], ItemStack::default());
    assert_eq!(
        container_cells(&container_of(&ctx, reference))[0],
        stack(ITEM_DIRT, 2)
    );
}

#[test]
fn ready_container_ray_passes_fluids_and_open_door_halves() {
    use domain::chunk_block_index;
    use server::core::world::ReadyChunk;
    use storage::{ChestSlot, Chunk, ContainerSnapshot, StorageKind};

    for obstruction in [27, 28, 34, 63, 70, 62] {
        let session = player_session(96, "ray-target");
        let target = BlockPos::new(0, 65, -3);
        let key = overworld_key(target);
        let mut authority = AuthorityState::try_new(limits(), 7).unwrap();
        let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
        viewer_scene(&mut ctx, session, (target, CHEST_BLOCK), &[]);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 64.0, -0.5],
            0.0,
            0.0,
        )))
        .unwrap();
        let mut chunk = Chunk {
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
            furnaces: vec![Default::default(); 32],
            chests: vec![Default::default(); 16],
        };
        for (pos, block) in [
            (target, CHEST_BLOCK),
            (BlockPos::new(0, 65, -2), obstruction),
            (BlockPos::new(0, 64, -2), 63),
        ] {
            let index = chunk_block_index(pos) as usize;
            let section = &mut chunk.sections[index / 4096];
            if section.kind == StorageKind::Single {
                *section = ContainerSnapshot {
                    kind: StorageKind::Direct,
                    bits: 15,
                    single: 0,
                    palette: vec![],
                    packed: vec![0; 1024],
                };
            }
            section.packed[(index % 4096) / 4] |= u64::from(block) << ((index % 4) * 15);
        }
        chunk.chests[7] = ChestSlot {
            active: true,
            generation: 9,
            block_index: chunk_block_index(target),
            ..Default::default()
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chunk).unwrap());
        let result = provider::settle_command(&mut ctx, &envelope(session, 1, open_command()));
        if obstruction == 62 {
            assert!(result.is_err(), "a closed door still blocks the container");
            assert!(ctx.read().viewer(session).is_none());
        } else {
            assert!(
                result.is_ok(),
                "transparent interaction block {obstruction}: {result:?}"
            );
            assert_eq!(
                ctx.read().viewer(session).unwrap().reference(),
                chest_ref(7, 9)
            );
        }
    }
}
