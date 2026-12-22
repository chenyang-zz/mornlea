use super::*;
use crate::core::step::AuthoritativeFinalReducer;
use crate::core::world::PreparedChunk;
use protocol::{LoginStart, admit_login};

fn fixture() -> AuthorityState {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    state.enable_source_player_restoration(1).unwrap();
    state.enable_live_chunks().unwrap();
    state.enable_actor_saves().unwrap();
    state.enable_player_persistence().unwrap();
    state
}
fn add(state: &mut AuthorityState, tag: u8) -> (PlayerId, SessionKey) {
    let (player, session, cached) = connect(state, tag);
    assert!(!cached);
    (player, session)
}
/// Admits one player and reports whether its body was already cached.
fn connect(state: &mut AuthorityState, tag: u8) -> (PlayerId, SessionKey, bool) {
    let mut bytes = [0; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let player = PlayerId::try_from_bytes(bytes).unwrap();
    let login = admit_login(
        LoginStart::decode_inbound(&LoginStart::new(player, "Ada", 8).unwrap().encode().unwrap())
            .unwrap(),
    )
    .unwrap();
    let session = state.prepare(login, TransportKind::Memory).unwrap();
    let cached = state.prepare_player_cache(session).unwrap();
    state.install(session, None).unwrap();
    state.activate(session).unwrap();
    (player, session, cached)
}
fn body(state: &AuthorityState, player: PlayerId) -> &PlayerSave {
    let (_, SaveValue::Player(body)) = state.actor_save_current(&SaveKey::Player(player)).unwrap()
    else {
        panic!("player body")
    };
    body
}
// The source lifecycle bit is a prepared control, not an executed death producer.
#[test]
fn post_death_pending_final_capture_keeps_empty_inventory_and_current_pose() {
    let mut state = fixture();
    let (player, session) = add(&mut state, 1);
    let mut previous = body(&state, player).clone();
    previous.inventory.hotbar.slots[0] = storage::ItemStack {
        item: 1,
        count: 7,
        durability: 0,
    };
    state
        .observe_actor_save(SaveValue::Player(previous), true, false)
        .unwrap();
    state
        .source_players
        .entries
        .get_mut(&session)
        .unwrap()
        .ever_spawned = true;
    let slot = state.residents.player_slots[&session];
    let actor = &mut state.residents.actors[slot];
    actor.motion = domain::MotionState::new(domain::MotionStateParts {
        position: domain::FiniteVec3::try_new([9.5, 65.0, 8.5]).unwrap(),
        velocity: domain::FiniteVec3::try_new([0.; 3]).unwrap(),
        on_ground: false,
    });
    assert_eq!(actor.lifecycle, ActorLifecycle::Pending);
    state.begin_close();
    assert_eq!(state.run_final(&mut AuthoritativeFinalReducer).unwrap(), 0);
    assert_eq!(
        body(&state, player).inventory,
        storage::Inventory::default()
    );
    assert_eq!(body(&state, player).current.position, [9.5, 65.0, 8.5]);
    assert_eq!(state.select(SaveMode::All, SaveBudget::default()).len(), 1);
    assert!(
        state
            .observe_actor_save(SaveValue::Player(body(&state, player).clone()), true, false)
            .is_err()
    );
}
fn assert_slots_match(state: &AuthorityState) {
    for (slot, actor) in state.residents.actors.iter().enumerate() {
        if let ActorKey::Player(session) = actor.key {
            assert_eq!(state.residents.player_slots[&session], slot);
        }
    }
}
/// With persistence on, retirement captures the final body first and the
/// core lifecycle then releases the actor, so a replacement fills the
/// eighth slot and the following ticks succeed.
#[test]
fn persisted_full_server_retirement_snapshots_then_frees_slot_for_replacement() {
    let mut state = fixture();
    let players: Vec<_> = (1..=8).map(|tag| add(&mut state, tag)).collect();
    state.advance_tick(TickBudget::full()).unwrap();
    let (retired_player, retired) = players[0];
    let key = ActorKey::Player(retired);
    state
        .source_players
        .entries
        .get_mut(&retired)
        .unwrap()
        .ever_spawned = true;
    state.residents.inventories.get_mut(&key).unwrap().selected =
        domain::HotbarSlot::new(4).unwrap();
    state.retire(retired, CloseReason::PeerGone).unwrap();
    assert_eq!(body(&state, retired_player).inventory.hotbar.selected, 4);
    assert!(state.residents.actors.iter().all(|actor| actor.key != key));
    assert!(!state.residents.inventories.contains_key(&key));
    assert!(!state.residents.runtimes.contains_key(&key));
    assert_eq!(state.residents.actors.len(), 7);
    assert_slots_match(&state);
    let (_, replacement) = add(&mut state, 9);
    assert!(state.residents.player_slots.contains_key(&replacement));
    for _ in 0..3 {
        state.advance_tick(TickBudget::full()).unwrap();
    }
    assert_eq!(state.residents.actors.len(), 8);
    assert_eq!(state.residents.player_slots.len(), 8);
    assert_slots_match(&state);
}
/// Repeated connect and leave cycles below the player limit never
/// accumulate resident actors, with persistence on. Same-identity cached
/// reconnects run through the real transports in the persistence suite.
#[test]
fn persisted_reconnect_loop_below_full_keeps_one_actor_per_live_session() {
    let mut state = fixture();
    let (_, stayer) = add(&mut state, 1);
    // Stay under the sixteen-body cache, which this unit test never flushes.
    for tag in 2..=12 {
        let (_, session, _) = connect(&mut state, tag);
        assert_eq!(state.residents.actors.len(), 2);
        state
            .source_players
            .entries
            .get_mut(&session)
            .unwrap()
            .ever_spawned = true;
        state.advance_tick(TickBudget::full()).unwrap();
        state.retire(session, CloseReason::PeerGone).unwrap();
        assert_eq!(state.residents.actors.len(), 1);
        assert_eq!(state.residents.actors[0].key, ActorKey::Player(stayer));
        assert_slots_match(&state);
    }
    state.advance_tick(TickBudget::full()).unwrap();
}
thread_local! {
    static MID_TICK: std::cell::Cell<Option<(SessionKey, Result<(), ServerError>)>> =
        const { std::cell::Cell::new(None) };
}
fn retire_mid_tick(context: &mut TickContext<'_>) -> Result<(), ServerError> {
    let session = MID_TICK.with(|slot| slot.get()).unwrap().0;
    let result = context.authority.retire(session, CloseReason::PeerGone);
    MID_TICK.with(|slot| slot.set(Some((session, result))));
    Ok(())
}
/// With persistence on, a mid-tick retirement refuses before the cache
/// snapshot reads the loaned (empty) slots, so it never fences the server.
#[test]
fn persisted_mid_tick_retirement_refuses_without_failing_the_server() {
    let mut state = fixture();
    let (_, session) = add(&mut state, 1);
    state.advance_tick(TickBudget::full()).unwrap();
    MID_TICK.with(|slot| slot.set(Some((session, Ok(())))));
    crate::core::step::set_dispatch_hook(Some(retire_mid_tick));
    state.advance_tick(TickBudget::full()).unwrap();
    crate::core::step::set_dispatch_hook(None);
    assert_eq!(
        MID_TICK.with(|slot| slot.take()).unwrap().1,
        Err(ServerError::InvalidState {
            phase: ServerPhase::Running
        })
    );
    assert!(state.tick_failure.is_none());
    assert!(state.residents.player_slots.contains_key(&session));
    state.retire(session, CloseReason::PeerGone).unwrap();
    assert!(state.residents.actors.is_empty());
    state.advance_tick(TickBudget::full()).unwrap();
}
#[test]
fn retirement_repairs_moved_player_slot_and_ordinary_capture_reads_current_owner() {
    let mut state = fixture();
    let (_, first) = add(&mut state, 1);
    let (player, second) = add(&mut state, 2);
    assert_eq!(state.residents.player_slots[&second], 1);
    state.retire(first, CloseReason::PeerGone).unwrap();
    assert_eq!(state.residents.player_slots[&second], 0);
    assert_eq!(state.residents.actors.len(), 1);
    state
        .source_players
        .entries
        .get_mut(&second)
        .unwrap()
        .ever_spawned = true;
    state
        .residents
        .inventories
        .get_mut(&ActorKey::Player(second))
        .unwrap()
        .selected = domain::HotbarSlot::new(6).unwrap();
    state.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(body(&state, player).inventory.hotbar.selected, 6);
    assert_eq!(state.residents.actors[0].key, ActorKey::Player(second));
}

fn acquire_ready_chunk_for_player(state: &mut AuthorityState, session: SessionKey) -> ChunkKey {
    let slot = state.residents.player_slots[&session];
    let actor = &mut state.residents.actors[slot];
    actor.motion = domain::MotionState::new(domain::MotionStateParts {
        position: domain::FiniteVec3::try_new([0.5, 65.0, 0.5]).unwrap(),
        velocity: domain::FiniteVec3::try_new([0.0; 3]).unwrap(),
        on_ground: true,
    });
    let chunk_key = ChunkKey {
        dimension: actor.dimension,
        pos: domain::ChunkPos::new(0, 0),
    };
    let chunk = Chunk {
        sections: (0..24)
            .map(|_| storage::ContainerSnapshot {
                kind: storage::StorageKind::Single,
                bits: 0,
                single: 0,
                palette: Vec::new(),
                packed: Vec::new(),
            })
            .collect(),
        drops: vec![storage::DropSlot::default(); 32],
        furnaces: vec![storage::FurnaceSlot::default(); 32],
        chests: vec![storage::ChestSlot::default(); 16],
    };
    state
        .replace_chunk_wants(BTreeSet::from([chunk_key]))
        .unwrap();
    let res = state.reserve_chunk_load(chunk_key).unwrap();
    let req = ChunkRequestId::try_new(1).unwrap();
    state.bind_chunk_load(res, req).unwrap();
    let prepared = PreparedChunk::try_new(
        chunk_key,
        res.generation(),
        RecoveredChunk {
            chunk,
            revision: 5,
            persisted_revision: 5,
            needs_rewrite: false,
            recovered: false,
        },
    )
    .unwrap();
    state
        .offer_acquired(AcquiredChunkEvent::Load {
            key: chunk_key,
            generation: res.generation(),
            request: req,
            result: Ok(Some(prepared)),
        })
        .unwrap();
    let mut ctx = TickContext::for_tick(state, TickBudget::full());
    ctx.apply_live_acquisition();
    ctx.commit_carried();
    chunk_key
}

fn overflow_inventory() -> InventoryRecord {
    let mut inv = InventoryRecord::empty();
    inv.slots = [storage::ItemStack {
        item: 1,
        count: 64,
        durability: 0,
    }; 36];
    inv.carried = storage::ItemStack {
        item: 2,
        count: 3,
        durability: 0,
    };
    inv.crafting[0] = storage::ItemStack {
        item: 16,
        count: 2,
        durability: 0,
    };
    inv
}

#[test]
fn retire_settles_overflow_into_ready_chunk_drops_and_marks_dirty() {
    let mut state = fixture();
    let (player, session) = add(&mut state, 1);
    let chunk_key = acquire_ready_chunk_for_player(&mut state, session);
    state
        .source_players
        .entries
        .get_mut(&session)
        .unwrap()
        .ever_spawned = true;
    state
        .residents
        .inventories
        .insert(ActorKey::Player(session), overflow_inventory());
    let before_rev = state.residents.ready[&chunk_key].revision;
    state.retire(session, CloseReason::PeerGone).unwrap();
    assert_eq!(body(&state, player).inventory.hotbar.slots[0].count, 64);
    let drops: Vec<(u16, u8)> = state
        .residents
        .drop_records()
        .into_iter()
        .map(|d| (d.stack.item, d.stack.count))
        .collect();
    assert_eq!(drops, vec![(2, 3), (16, 2)]);
    assert!(state.residents.dirty_chunks.is_empty());
    assert!(state.residents.ready[&chunk_key].revision > before_rev);
    let mut saved = state.select(SaveMode::All, SaveBudget::default());
    saved.extend(state.select(SaveMode::All, SaveBudget::default()));
    assert!(saved.iter().any(|s| s.key == SaveKey::Player(player)));
    assert!(saved.iter().any(|s| s.key == SaveKey::Chunk(chunk_key)));
}

#[test]
fn retire_refuses_and_preserves_inventory_when_overflow_cannot_drop() {
    let mut state = fixture();
    let (_, session) = add(&mut state, 1);
    let slot = state.residents.player_slots[&session];
    state.residents.actors[slot].motion = domain::MotionState::new(domain::MotionStateParts {
        position: domain::FiniteVec3::try_new([0.5, 65.0, 0.5]).unwrap(),
        velocity: domain::FiniteVec3::try_new([0.0; 3]).unwrap(),
        on_ground: true,
    });
    state
        .source_players
        .entries
        .get_mut(&session)
        .unwrap()
        .ever_spawned = true;
    let inv = overflow_inventory();
    state
        .residents
        .inventories
        .insert(ActorKey::Player(session), inv);
    let error = state.retire(session, CloseReason::PeerGone);
    assert_eq!(
        error,
        Err(ServerError::Internal {
            invariant: "source player exit overflow"
        })
    );
    assert_eq!(state.residents.inventories[&ActorKey::Player(session)], inv);
}
