use super::*;
use domain::{CraftingState, Event, HostileId, InventoryState};
use protocol::{LoginStart, admit_login};

fn fixture(outbox: usize, players: u8) -> (AuthorityState, Vec<SessionKey>) {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, outbox, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let mut sessions = Vec::new();
    for tag in 1..=players {
        let mut bytes = [0u8; 16];
        bytes[0] = tag;
        bytes[6] = 64;
        bytes[8] = 128;
        let player = PlayerId::try_from_bytes(bytes).unwrap();
        let start = LoginStart::new(player, "Ada", 8).unwrap();
        let login =
            admit_login(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()).unwrap();
        let session = state.admit(login, TransportKind::Memory).unwrap();
        let mut context = TickContext::for_tick(&mut state, TickBudget::full());
        context.stage_login(
            seed_player(session, &canonical_player(player, "Ada").unwrap()).unwrap(),
        );
        context.commit_carried();
        drop(context);
        sessions.push(session);
    }
    (state, sessions)
}

fn project(state: &mut AuthorityState, dirty: &[SessionKey]) -> Vec<RoutedEvent> {
    // Seeded actors and empty outcome lanes qualify the real projection consumer.
    state
        .project_tick_publication(
            0,
            &TickOutcome {
                source_inputs: None,
                block_batches: vec![],
                resyncs: vec![],
                quiet_passive_removals: BTreeSet::new(),
                inventory_dirty: dirty.iter().copied().collect(),
                crafting_dirty: dirty.iter().copied().collect(),
            },
        )
        .into_iter()
        .filter(|event| {
            matches!(
                event.event(),
                Event::InventoryState(_) | Event::CraftingState(_)
            )
        })
        .collect()
}

fn publication(events: Vec<RoutedEvent>) -> TickPublication {
    TickPublication {
        tick: 0,
        events,
        control: vec![],
        counters: TickCounters::default(),
    }
}

fn records(events: &[RoutedEvent], session: SessionKey) -> (InventoryState, CraftingState) {
    let owned: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(session.get()))
        .collect();
    assert_eq!(owned.len(), 2);
    let (Event::InventoryState(inventory), Event::CraftingState(crafting)) =
        (owned[0].event(), owned[1].event())
    else {
        panic!("record order")
    };
    (*inventory, *crafting)
}

fn mirrors_empty(state: &AuthorityState, session: SessionKey) {
    let view = &state.session_views[&session];
    assert_eq!(view.last_inventory, None);
    assert_eq!(view.last_crafting, None);
}

fn mirrors_match(
    state: &AuthorityState,
    session: SessionKey,
    inventory: InventoryState,
    crafting: CraftingState,
) {
    let view = &state.session_views[&session];
    assert_eq!(view.last_inventory, Some(inventory));
    let slots: [storage::ItemStack; 9] = std::array::from_fn(|i| {
        let stack = crafting.slots()[i];
        storage::ItemStack {
            item: stack.item(),
            count: stack.count(),
            durability: stack.durability(),
        }
    });
    assert_eq!(view.last_crafting, Some((slots, crafting.size())));
}

fn frame(event: &Event) -> Vec<u8> {
    PreparedFrame::encode(
        &mut ProtocolCodec::new().unwrap(),
        &ServerPacket::try_from(event.clone()).unwrap(),
    )
    .unwrap()
    .as_bytes()
    .to_vec()
}

#[test]
fn owner_record_admission_projection_then_queued() {
    let (mut state, sessions) = fixture(512, 1);
    let owner = sessions[0];
    let events = project(&mut state, &[]);
    let (inventory, crafting) = records(&events, owner);
    mirrors_empty(&state, owner);
    assert_eq!(project(&mut state, &[]), events);
    let frames: Vec<_> = events.iter().map(|e| frame(e.event())).collect();
    state.publish(publication(events)).unwrap();
    assert_eq!(state.take_outbox(owner, 8, 4096).unwrap(), frames);
    mirrors_match(&state, owner, inventory, crafting);
    assert!(project(&mut state, &[]).is_empty());
    let equal = project(&mut state, &[owner]);
    assert_eq!(records(&equal, owner), (inventory, crafting));
    state.publish(publication(equal)).unwrap();
    assert_eq!(state.take_outbox(owner, 8, 4096).unwrap(), frames);
    mirrors_match(&state, owner, inventory, crafting);
}

#[test]
fn owner_record_admission_closed_owner_and_peer() {
    let (mut state, sessions) = fixture(512, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    state.close_outbox(owner, CloseReason::PeerGone);
    let events = project(&mut state, &[]);
    let (inventory, crafting) = records(&events, peer);
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Active);
    assert!(state.take_outbox(owner, 8, 4096).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 8, 4096).unwrap().len(), 2);
    mirrors_empty(&state, owner);
    mirrors_match(&state, peer, inventory, crafting);
    let retry = project(&mut state, &[]);
    records(&retry, owner);
    assert!(
        retry
            .iter()
            .all(|e| e.recipient() == EventRecipient::Session(owner.get()))
    );
}

fn preflight_failure(invalid_packet: bool) {
    let (mut state, sessions) = fixture(512, 1);
    let owner = sessions[0];
    let mut events = project(&mut state, &[]);
    records(&events, owner);
    let want = if invalid_packet {
        let states = (1u8..=8)
            .map(|tag| {
                let mut bytes = [0u8; 16];
                bytes[0] = tag;
                bytes[6] = 64;
                bytes[8] = 128;
                domain::RemotePlayerState::new(domain::RemotePlayerStateParts {
                    player_id: PlayerId::try_from_bytes(bytes).unwrap(),
                    dimension: Dimension::OVERWORLD,
                    position: FiniteVec3::try_new([0.0; 3]).unwrap(),
                    look: LookAngles::try_new(0.0, 0.0).unwrap(),
                    reset: false,
                })
            })
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let batch = domain::RemotePlayerStates::try_new(domain::RemotePlayerStatesParts {
            server_tick: 0,
            states,
        })
        .unwrap();
        events.push(RoutedEvent::new(
            EventRecipient::Session(owner.get()),
            Event::RemotePlayerStates(batch),
        ));
        ServerError::InvalidInput { field: "packet" }
    } else {
        let unknown = SessionKey::from_raw(u64::MAX).unwrap();
        events.push(RoutedEvent::new(
            EventRecipient::Session(unknown.get()),
            Event::CommandRejected(domain::CommandRejection::new(
                0,
                RejectReason::InvalidInput,
            )),
        ));
        ServerError::StaleSession { session: unknown }
    };
    assert_eq!(state.publish(publication(events)), Err(want));
    assert!(state.take_outbox(owner, 8, 4096).unwrap().is_empty());
    mirrors_empty(&state, owner);
    records(&project(&mut state, &[]), owner);
}

#[test]
fn owner_record_admission_preflight_recipient_failure() {
    preflight_failure(false);
}

#[test]
fn owner_record_admission_preflight_packet_failure() {
    preflight_failure(true);
}

#[test]
fn owner_record_admission_saturated_prefix_isolates_peer() {
    let (mut state, sessions) = fixture(2, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let rejection = Event::CommandRejected(domain::CommandRejection::new(
        11,
        RejectReason::InvalidInput,
    ));
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Session(owner.get()),
            rejection.clone(),
        )]))
        .unwrap();
    let events = project(&mut state, &[]);
    let (inventory, crafting) = records(&events, peer);
    let (owner_inventory, _) = records(&events, owner);
    let expected = vec![
        frame(&rejection),
        frame(&Event::InventoryState(owner_inventory)),
    ];
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(state.take_outbox(owner, 8, 4096).unwrap(), expected);
    assert_eq!(state.take_outbox(peer, 8, 4096).unwrap().len(), 2);
    mirrors_match(&state, peer, inventory, crafting);
}

fn snapshot_key() -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    }
}

fn snapshot_fixture(outbox: usize, players: u8) -> (AuthorityState, Vec<SessionKey>) {
    let (mut state, sessions) = fixture(outbox, players);
    // Prepared Ready geometry isolates the real projection and FIFO consumers.
    let chunk = Chunk {
        sections: vec![
            storage::ContainerSnapshot {
                kind: storage::StorageKind::Single,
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
    let mut context = TickContext::for_tick(&mut state, TickBudget::full());
    context.preload_ready_chunk(ReadyChunk::try_new(snapshot_key(), 1, 9, chunk).unwrap());
    context.commit_carried();
    drop(context);
    (state, sessions)
}

fn snapshot_project(
    state: &mut AuthorityState,
    resync: Option<SessionKey>,
    gap: bool,
) -> Vec<RoutedEvent> {
    state
        .project_tick_publication(
            0,
            &TickOutcome {
                source_inputs: None,
                block_batches: if gap {
                    vec![(snapshot_key(), 8, 9, vec![])]
                } else {
                    vec![]
                },
                resyncs: resync
                    .map(|s| (s, Dimension::OVERWORLD, ChunkPos::new(0, 0)))
                    .into_iter()
                    .collect(),
                quiet_passive_removals: BTreeSet::new(),
                inventory_dirty: BTreeSet::new(),
                crafting_dirty: BTreeSet::new(),
            },
        )
        .into_iter()
        .filter(|e| matches!(e.event(), Event::ChunkSnapshot(_) | Event::BlockChanges(_)))
        .collect()
}

fn chunk_mirror(
    state: &AuthorityState,
    session: SessionKey,
) -> super::super::session_view::ChunkPublication {
    state.session_views[&session].chunks[&snapshot_key()]
}

fn unsent(state: &AuthorityState, session: SessionKey) {
    let entry = chunk_mirror(state, session);
    assert!(
        !entry.snapshot_sent,
        "projection must not certify FIFO admission"
    );
    assert_eq!(entry.last_revision, 0);
}

fn sent(state: &AuthorityState, session: SessionKey) {
    let entry = chunk_mirror(state, session);
    assert!(entry.snapshot_sent);
    assert_eq!(entry.last_revision, 9);
    assert!(!entry.resync_queued);
}

#[test]
fn snapshot_admission_projection_then_queued() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let events = snapshot_project(&mut state, None, false);
    assert_eq!(events.len(), 1);
    unsent(&state, owner);
    assert_eq!(snapshot_project(&mut state, None, false), events);
    let expected = vec![frame(events[0].event())];
    state.publish(publication(events)).unwrap();
    assert_eq!(state.take_outbox(owner, 8, 1_048_576).unwrap(), expected);
    sent(&state, owner);
    assert!(snapshot_project(&mut state, None, false).is_empty());
}

#[test]
fn snapshot_admission_closed_owner_and_peer() {
    let (mut state, sessions) = snapshot_fixture(512, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    state.close_outbox(owner, CloseReason::PeerGone);
    let events = snapshot_project(&mut state, None, false);
    assert_eq!(events.len(), 2);
    let peer_frames: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(peer.get()))
        .map(|e| frame(e.event()))
        .collect();
    state.publish(publication(events)).unwrap();
    assert!(state.take_outbox(owner, 8, 1_048_576).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 8, 1_048_576).unwrap(), peer_frames);
    unsent(&state, owner);
    sent(&state, peer);
    let retry = snapshot_project(&mut state, None, false);
    assert_eq!(retry.len(), 1);
    assert_eq!(retry[0].recipient(), EventRecipient::Session(owner.get()));
}

#[test]
fn snapshot_admission_preflight_recipient_failure() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let mut events = snapshot_project(&mut state, None, false);
    let original = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    events.push(RoutedEvent::new(
        EventRecipient::Session(unknown.get()),
        Event::CommandRejected(domain::CommandRejection::new(0, RejectReason::InvalidInput)),
    ));
    assert_eq!(
        state.publish(publication(events)),
        Err(ServerError::StaleSession { session: unknown })
    );
    assert!(state.take_outbox(owner, 8, 1_048_576).unwrap().is_empty());
    unsent(&state, owner);
    assert_eq!(snapshot_project(&mut state, None, false), original);
}

#[test]
fn snapshot_admission_resync_first_send_covers_same_tick_delta() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let events = snapshot_project(&mut state, Some(owner), true);
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0].event(), Event::ChunkSnapshot(_)));
    unsent(&state, owner);
    assert!(chunk_mirror(&state, owner).resync_queued);
    assert_eq!(snapshot_project(&mut state, None, true), events);
    let expected = vec![frame(events[0].event())];
    state.publish(publication(events)).unwrap();
    assert_eq!(state.take_outbox(owner, 8, 1_048_576).unwrap(), expected);
    sent(&state, owner);
    assert!(snapshot_project(&mut state, None, true).is_empty());
}

#[test]
fn snapshot_admission_gap_retains_resync_until_queued() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let initial = snapshot_project(&mut state, None, false);
    state.publish(publication(initial)).unwrap();
    state.take_outbox(owner, 8, 1_048_576).unwrap();
    // A prepared stale mirror tests the gap consumer without inventing a producer.
    state
        .session_views
        .get_mut(&owner)
        .unwrap()
        .chunks
        .get_mut(&snapshot_key())
        .unwrap()
        .last_revision = 7;
    let events = snapshot_project(&mut state, None, true);
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0].event(), Event::ChunkSnapshot(_)));
    assert_eq!(chunk_mirror(&state, owner).last_revision, 7);
    assert!(chunk_mirror(&state, owner).resync_queued);
    assert_eq!(snapshot_project(&mut state, None, false), events);
    let expected = vec![frame(events[0].event())];
    state.publish(publication(events)).unwrap();
    assert_eq!(state.take_outbox(owner, 8, 1_048_576).unwrap(), expected);
    sent(&state, owner);
    assert!(snapshot_project(&mut state, None, false).is_empty());
}

#[test]
fn snapshot_admission_saturated_prefix_isolates_peer() {
    let (mut state, sessions) = snapshot_fixture(1, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let rejection = Event::CommandRejected(domain::CommandRejection::new(
        11,
        RejectReason::InvalidInput,
    ));
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Session(owner.get()),
            rejection.clone(),
        )]))
        .unwrap();
    let events = snapshot_project(&mut state, None, false);
    let peer_frames: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(peer.get()))
        .map(|e| frame(e.event()))
        .collect();
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(
        state.take_outbox(owner, 8, 1_048_576).unwrap(),
        vec![frame(&rejection)]
    );
    assert_eq!(state.take_outbox(peer, 8, 1_048_576).unwrap(), peer_frames);
    sent(&state, peer);
}

fn delta_fixture(outbox: usize, players: u8) -> (AuthorityState, Vec<SessionKey>) {
    let (mut state, sessions) = snapshot_fixture(outbox, players);
    let initial = snapshot_project(&mut state, None, false);
    state.publish(publication(initial)).unwrap();
    for session in &sessions {
        state.take_outbox(*session, 8, 1_048_576).unwrap();
        sent(&state, *session);
    }
    (state, sessions)
}

fn delta_project(state: &mut AuthorityState, outcome: &TickOutcome) -> Vec<RoutedEvent> {
    state
        .project_tick_publication(0, outcome)
        .into_iter()
        .filter(|e| matches!(e.event(), Event::ChunkSnapshot(_) | Event::BlockChanges(_)))
        .collect()
}

fn delta_write(state: &mut AuthorityState, block: u16) -> TickOutcome {
    // The trusted system transaction is real; staged geometry is its fixture input.
    let mut context = TickContext::for_tick(state, TickBudget::full());
    let observed = context
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(0, 64, 1))
        .unwrap();
    context
        .transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(observed, block).unwrap()],
        )
        .unwrap();
    let outcome = context.capture_publication_outcome();
    context.commit_carried();
    drop(context);
    assert_eq!(outcome.block_batches.len(), 1);
    assert_eq!(outcome.block_batches[0].3.len(), 1);
    outcome
}

fn prepared_delta(changes: Vec<BlockChange>) -> TickOutcome {
    // Synthetic barrier/count inputs qualify consumers, not aggregate tick reachability.
    TickOutcome {
        source_inputs: None,
        block_batches: vec![(snapshot_key(), 9, 10, changes)],
        resyncs: vec![],
        quiet_passive_removals: BTreeSet::new(),
        inventory_dirty: BTreeSet::new(),
        crafting_dirty: BTreeSet::new(),
    }
}

#[test]
fn delta_admission_projection_then_queued() {
    let (mut state, sessions) = delta_fixture(512, 1);
    let owner = sessions[0];
    let outcome = delta_write(&mut state, 1);
    assert_eq!(
        (outcome.block_batches[0].1, outcome.block_batches[0].2),
        (9, 10)
    );
    let events = delta_project(&mut state, &outcome);
    assert_eq!(events.len(), 1);
    let Event::BlockChanges(batch) = events[0].event() else {
        panic!("delta")
    };
    assert_eq!(
        (
            batch.base_revision(),
            batch.new_revision(),
            batch.changes().len()
        ),
        (9, 10, 1)
    );
    assert_eq!(chunk_mirror(&state, owner).last_revision, 9);
    assert_eq!(delta_project(&mut state, &outcome), events);
    let expected = vec![frame(events[0].event())];
    state.publish(publication(events)).unwrap();
    assert_eq!(state.take_outbox(owner, 8, 1_048_576).unwrap(), expected);
    assert_eq!(chunk_mirror(&state, owner).last_revision, 10);
    assert!(delta_project(&mut state, &outcome).is_empty());
    let next = delta_write(&mut state, 3);
    assert_eq!((next.block_batches[0].1, next.block_batches[0].2), (10, 11));
    let next_events = delta_project(&mut state, &next);
    assert_eq!(next_events.len(), 1);
    assert_eq!(chunk_mirror(&state, owner).last_revision, 10);
    let expected = vec![frame(next_events[0].event())];
    state.publish(publication(next_events)).unwrap();
    assert_eq!(state.take_outbox(owner, 8, 1_048_576).unwrap(), expected);
    assert_eq!(chunk_mirror(&state, owner).last_revision, 11);
}

#[test]
fn delta_admission_closed_owner_and_peer() {
    let (mut state, sessions) = delta_fixture(512, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    state.close_outbox(owner, CloseReason::PeerGone);
    let outcome = delta_write(&mut state, 1);
    let events = delta_project(&mut state, &outcome);
    assert_eq!(events.len(), 2);
    let peer_frames: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(peer.get()))
        .map(|e| frame(e.event()))
        .collect();
    state.publish(publication(events)).unwrap();
    assert!(state.take_outbox(owner, 8, 1_048_576).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 8, 1_048_576).unwrap(), peer_frames);
    assert_eq!(chunk_mirror(&state, owner).last_revision, 9);
    assert_eq!(chunk_mirror(&state, peer).last_revision, 10);
    let retry = delta_project(&mut state, &outcome);
    assert_eq!(retry.len(), 1);
    assert_eq!(retry[0].recipient(), EventRecipient::Session(owner.get()));
    let next = delta_write(&mut state, 3);
    let recovered = delta_project(&mut state, &next);
    assert_eq!(recovered.len(), 2);
    assert!(matches!(recovered[0].event(), Event::ChunkSnapshot(_)));
    assert_eq!(
        recovered[0].recipient(),
        EventRecipient::Session(owner.get())
    );
    assert!(matches!(recovered[1].event(), Event::BlockChanges(_)));
    assert_eq!(
        recovered[1].recipient(),
        EventRecipient::Session(peer.get())
    );
    state.publish(publication(recovered)).unwrap();
    assert_eq!(chunk_mirror(&state, owner).last_revision, 9);
    assert!(chunk_mirror(&state, owner).resync_queued);
    assert_eq!(chunk_mirror(&state, peer).last_revision, 11);
}

#[test]
fn delta_admission_preflight_recipient_failure() {
    let (mut state, sessions) = delta_fixture(512, 1);
    let owner = sessions[0];
    let outcome = delta_write(&mut state, 1);
    let mut events = delta_project(&mut state, &outcome);
    let original = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    events.push(RoutedEvent::new(
        EventRecipient::Session(unknown.get()),
        Event::CommandRejected(domain::CommandRejection::new(0, RejectReason::InvalidInput)),
    ));
    assert_eq!(
        state.publish(publication(events)),
        Err(ServerError::StaleSession { session: unknown })
    );
    assert!(state.take_outbox(owner, 8, 1_048_576).unwrap().is_empty());
    assert_eq!(chunk_mirror(&state, owner).last_revision, 9);
    assert_eq!(delta_project(&mut state, &outcome), original);
}

fn source_validation_publish(
    state: &mut AuthorityState,
    outcome: &TickOutcome,
    mut prefix: Vec<RoutedEvent>,
) {
    let projection = state.project_source_publication(0, outcome).unwrap();
    let provider_prefix = prefix.len();
    let before = provider_prefix + projection.before_snapshots;
    prefix.extend(projection.events);
    let mut batch = PreparedSourcePublication::new(publication(prefix));
    for (position, session) in projection.ordered_refusals {
        batch
            .refuse_at(provider_prefix + position, session)
            .unwrap();
    }
    state
        .publish_prepared_source(batch, before, projection.refused_sessions)
        .unwrap();
}

fn overflow_changes() -> Vec<BlockChange> {
    (0..4097)
        .map(|i| {
            BlockChange::try_new(BlockPos::new(i % 16, -64 + i / 256, (i / 16) % 16), 1)
                .unwrap()
        })
        .collect()
}

fn aggregate_write(state: &mut AuthorityState) -> TickOutcome {
    // Two real bounded transactions share one tick-local aggregate capture.
    let mut context = TickContext::for_tick(state, TickBudget::full());
    for range in [0..4096, 4096..4097] {
        let writes = range
            .map(|i| {
                let observed = context
                    .read()
                    .observation(
                        Dimension::OVERWORLD,
                        BlockPos::new(i % 16, -64 + i / 256, (i / 16) % 16),
                    )
                    .unwrap();
                BlockWrite::try_new(observed, 1).unwrap()
            })
            .collect();
        context
            .transaction()
            .try_system(SystemRule::Support, writes)
            .unwrap();
    }
    let outcome = context.capture_publication_outcome();
    context.commit_carried();
    drop(context);
    assert_eq!(outcome.block_batches.len(), 1);
    assert_eq!(
        (
            outcome.block_batches[0].1,
            outcome.block_batches[0].2,
            outcome.block_batches[0].3.len()
        ),
        (9, 10, 4097)
    );
    let snapshot = state.chunk_snapshot_event(snapshot_key()).unwrap();
    assert_eq!(snapshot.revision(), 10);
    assert_eq!(snapshot.sections()[0].block_at(4095), Some(1));
    assert_eq!(snapshot.sections()[1].block_at(0), Some(1));
    assert_eq!(snapshot.sections()[1].block_at(1), Some(0));
    outcome
}

fn validation_retired(state: &AuthorityState, owner: SessionKey, remaining: usize) {
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert_eq!(state.phase(), ServerPhase::Running);
    assert!(!state.session_views.contains_key(&owner));
    assert!(!state.current_sessions.contains(&owner));
    assert!(!state.residents.player_slots.contains_key(&owner));
    assert_eq!(state.occupied, remaining);
}

fn invalid_delta(outcome: TickOutcome) {
    let (mut state, sessions) = delta_fixture(512, 1);
    let owner = sessions[0];
    source_validation_publish(&mut state, &outcome, vec![]);
    validation_retired(&state, owner, 0);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
}

#[test]
fn source_delta_validation_aggregate() {
    let (mut state, sessions) = delta_fixture(512, 1);
    let outcome = aggregate_write(&mut state);
    source_validation_publish(&mut state, &outcome, vec![]);
    validation_retired(&state, sessions[0], 0);
    assert!(
        state
            .take_outbox(sessions[0], 512, 2_097_152)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn source_delta_validation_equal_revision() {
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches[0].2 = 9;
    invalid_delta(outcome);
}

#[test]
fn source_delta_validation_jumped_revision() {
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches[0].2 = 11;
    invalid_delta(outcome);
}

#[test]
fn source_delta_validation_zero_revision() {
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches[0].2 = 0;
    invalid_delta(outcome);
}

#[test]
fn source_delta_validation_duplicate() {
    let change = BlockChange::try_new(BlockPos::new(0, 64, 1), 1).unwrap();
    invalid_delta(prepared_delta(vec![change, change]));
}

#[test]
fn source_delta_validation_descending() {
    invalid_delta(prepared_delta(vec![
        BlockChange::try_new(BlockPos::new(1, 64, 1), 1).unwrap(),
        BlockChange::try_new(BlockPos::new(0, 64, 1), 1).unwrap(),
    ]));
}

#[test]
fn source_delta_validation_outside_chunk() {
    invalid_delta(prepared_delta(vec![
        BlockChange::try_new(BlockPos::new(16, 64, 1), 1).unwrap(),
    ]));
}

#[test]
fn source_delta_validation_outside_height() {
    invalid_delta(prepared_delta(vec![
        BlockChange::try_new(BlockPos::new(0, 320, 1), 1).unwrap(),
    ]));
}

#[test]
fn source_delta_validation_classified_prefix() {
    let (mut state, sessions) = delta_fixture(512, 1);
    let owner = sessions[0];
    // Prepared old visibility qualifies the actual early despawn/Forget emitters.
    let mut bytes = [0u8; 16];
    bytes[0] = 99;
    bytes[6] = 64;
    bytes[8] = 128;
    let ghost = PlayerId::try_from_bytes(bytes).unwrap();
    let view = state.session_views.get_mut(&owner).unwrap();
    view.visible_remotes
        .insert(ghost, SessionKey::from_raw(999).unwrap());
    view.wanted.insert(ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(20, 20),
    });
    let mut outcome = prepared_delta(vec![]);
    outcome
        .block_batches
        .push((snapshot_key(), 9, 10, overflow_changes()));
    let rejection = RoutedEvent::new(
        EventRecipient::Session(owner.get()),
        Event::CommandRejected(domain::CommandRejection::new(
            17,
            RejectReason::InvalidInput,
        )),
    );
    source_validation_publish(&mut state, &outcome, vec![rejection.clone()]);
    validation_retired(&state, owner, 0);
    let frames = state.take_outbox(owner, 512, 2_097_152).unwrap();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0], frame(rejection.event()));
    assert_eq!(
        frames[1],
        frame(&Event::RemotePlayerDespawn(
            domain::RemotePlayerDespawn::new(ghost)
        ))
    );
    assert_eq!(
        frames[2],
        frame(&Event::ForgetChunks(
            domain::ForgetChunks::try_new(domain::ForgetChunksParts {
                dimension: Dimension::OVERWORLD,
                chunks: vec![ChunkPos::new(20, 20)].into_boxed_slice(),
            })
            .unwrap()
        ))
    );
}

#[test]
fn source_delta_validation_unsent_peer() {
    let (mut state, sessions) = snapshot_fixture(512, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let initial: Vec<_> = snapshot_project(&mut state, None, false)
        .into_iter()
        .filter(|e| e.recipient() == EventRecipient::Session(owner.get()))
        .collect();
    state.publish(publication(initial)).unwrap();
    state.take_outbox(owner, 512, 2_097_152).unwrap();
    let outcome = aggregate_write(&mut state);
    let expected = frame(&Event::ChunkSnapshot(
        state.chunk_snapshot_event(snapshot_key()).unwrap(),
    ));
    source_validation_publish(&mut state, &outcome, vec![]);
    validation_retired(&state, owner, 1);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    let frames = state.take_outbox(peer, 512, 2_097_152).unwrap();
    assert_eq!(frames.iter().filter(|f| **f == expected).count(), 1);
    assert_eq!(chunk_mirror(&state, peer).last_revision, 10);
    assert_eq!(state.session(peer).unwrap().phase, SessionPhase::Active);
}

fn validation_snapshot_bypass(resync: bool) {
    let (mut state, sessions) = delta_fixture(512, 1);
    let owner = sessions[0];
    let mut outcome = prepared_delta(overflow_changes());
    if resync {
        outcome
            .resyncs
            .push((owner, Dimension::OVERWORLD, ChunkPos::new(0, 0)));
    } else {
        state
            .session_views
            .get_mut(&owner)
            .unwrap()
            .chunks
            .get_mut(&snapshot_key())
            .unwrap()
            .last_revision = 7;
    }
    let expected = frame(&Event::ChunkSnapshot(
        state.chunk_snapshot_event(snapshot_key()).unwrap(),
    ));
    source_validation_publish(&mut state, &outcome, vec![]);
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Active);
    let frames = state.take_outbox(owner, 512, 2_097_152).unwrap();
    assert_eq!(frames.iter().filter(|f| **f == expected).count(), 1);
    assert_eq!(chunk_mirror(&state, owner).last_revision, 9);
    assert!(!chunk_mirror(&state, owner).resync_queued);
}

#[test]
fn source_delta_validation_resync_bypass() {
    validation_snapshot_bypass(true);
}

#[test]
fn source_delta_validation_gap_bypass() {
    validation_snapshot_bypass(false);
}

#[test]
fn source_delta_validation_unwanted_bypass() {
    let (mut state, sessions) = delta_fixture(512, 1);
    let mut outcome = prepared_delta(overflow_changes());
    outcome.block_batches[0].0.pos = ChunkPos::new(20, 20);
    let before = delta_project(&mut state, &outcome);
    assert!(before.is_empty());
    source_validation_publish(&mut state, &outcome, vec![]);
    assert_eq!(
        state.session(sessions[0]).unwrap().phase,
        SessionPhase::Active
    );
    assert_eq!(chunk_mirror(&state, sessions[0]).last_revision, 9);
}

fn marker_rejection(session: SessionKey, sequence: u64) -> RoutedEvent {
    RoutedEvent::new(
        EventRecipient::Session(session.get()),
        Event::CommandRejected(domain::CommandRejection::new(
            sequence,
            RejectReason::InvalidInput,
        )),
    )
}

fn marker_control(session: SessionKey) -> ControlReply {
    ControlReply {
        session,
        packet: ServerPacket::try_from(marker_rejection(session, 21).event().clone()).unwrap(),
    }
}

#[test]
fn source_marker_end_boundary_before_controls() {
    let (mut state, sessions) = delta_fixture(512, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let prefix = marker_rejection(owner, 20);
    let mut output = publication(vec![prefix.clone()]);
    output.control = vec![marker_control(owner), marker_control(peer)];
    state.publish_source(output, 1, vec![owner]).unwrap();
    validation_retired(&state, owner, 1);
    assert_eq!(
        state.take_outbox(owner, 512, 2_097_152).unwrap(),
        vec![frame(prefix.event())]
    );
    assert_eq!(
        state.take_outbox(peer, 512, 2_097_152).unwrap(),
        vec![frame(marker_rejection(peer, 21).event())]
    );
}

#[test]
fn source_marker_late_preflight_is_atomic() {
    let (mut state, sessions) = delta_fixture(512, 1);
    let owner = sessions[0];
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    let output = publication(vec![
        marker_rejection(owner, 20),
        marker_rejection(unknown, 21),
    ]);
    assert_eq!(
        state.publish_source(output, 1, vec![owner]),
        Err(ServerError::StaleSession { session: unknown })
    );
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Active);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    sent(&state, owner);
}

#[test]
fn source_marker_saturated_prefix_keeps_retirement_owner() {
    let (mut state, sessions) = delta_fixture(1, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let prefix = marker_rejection(owner, 20);
    let mut output = publication(vec![prefix.clone(), marker_rejection(owner, 22)]);
    output.control = vec![marker_control(peer)];
    state.publish_source(output, 2, vec![owner]).unwrap();
    validation_retired(&state, owner, 1);
    assert_eq!(
        state.take_outbox(owner, 512, 2_097_152).unwrap(),
        vec![frame(prefix.event())]
    );
    assert_eq!(
        state.take_outbox(peer, 512, 2_097_152).unwrap(),
        vec![frame(marker_rejection(peer, 21).event())]
    );
}

fn remote_fixture(outbox: usize) -> (AuthorityState, Vec<SessionKey>) {
    let (mut state, sessions) = snapshot_fixture(outbox, 2);
    // Prepared desired entries admit real captures without projecting discarded remote DTOs.
    let snapshot = state.chunk_snapshot_event(snapshot_key()).unwrap();
    let mut events = Vec::new();
    for session in &sessions {
        state
            .session_views
            .entry(*session)
            .or_default()
            .chunks
            .entry(snapshot_key())
            .or_default();
        events.push(RoutedEvent::new(
            EventRecipient::Session(session.get()),
            Event::ChunkSnapshot(snapshot.clone()),
        ));
    }
    state.publish(publication(events)).unwrap();
    for session in &sessions {
        assert_eq!(
            state.take_outbox(*session, 512, 2_097_152).unwrap(),
            vec![frame(&Event::ChunkSnapshot(snapshot.clone()))]
        );
        sent(&state, *session);
        remote_empty(&state, *session);
    }
    (state, sessions)
}

fn remote_project(state: &mut AuthorityState) -> Vec<RoutedEvent> {
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches.clear();
    state
        .project_tick_publication(0, &outcome)
        .into_iter()
        .filter(|event| {
            matches!(
                event.event(),
                Event::RemotePlayerSpawn(_)
                    | Event::RemotePlayerDespawn(_)
                    | Event::RemotePlayerStates(_)
            )
        })
        .collect()
}

fn remote_empty(state: &AuthorityState, session: SessionKey) {
    assert!(
        state.session_views[&session].visible_remotes.is_empty(),
        "projection must not certify remote FIFO admission"
    );
}

fn remote_member(state: &AuthorityState, observer: SessionKey, target: SessionKey) {
    let player = state.sessions[&target].player_id;
    assert_eq!(
        state.session_views[&observer].visible_remotes.get(&player),
        Some(&target)
    );
}

fn remote_initial(state: &mut AuthorityState, sessions: &[SessionKey]) {
    let events = remote_project(state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| matches!(event.event(), Event::RemotePlayerSpawn(_)))
    );
    state.publish(publication(events)).unwrap();
    for session in sessions {
        state.take_outbox(*session, 512, 2_097_152).unwrap();
    }
    remote_member(state, sessions[0], sessions[1]);
    remote_member(state, sessions[1], sessions[0]);
}

#[test]
fn remote_admission_projection_then_queued() {
    let (mut state, sessions) = remote_fixture(512);
    let events = remote_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| matches!(event.event(), Event::RemotePlayerSpawn(_)))
    );
    for session in &sessions {
        remote_empty(&state, *session);
    }
    assert_eq!(remote_project(&mut state), events);
    let expected: Vec<_> = events.iter().map(|e| frame(e.event())).collect();
    state.publish(publication(events)).unwrap();
    assert_eq!(
        state.take_outbox(sessions[0], 512, 2_097_152).unwrap(),
        vec![expected[0].clone()]
    );
    assert_eq!(
        state.take_outbox(sessions[1], 512, 2_097_152).unwrap(),
        vec![expected[1].clone()]
    );
    remote_member(&state, sessions[0], sessions[1]);
    remote_member(&state, sessions[1], sessions[0]);
    let survivors = remote_project(&mut state);
    assert_eq!(survivors.len(), 2);
    assert!(
        survivors
            .iter()
            .all(|e| matches!(e.event(), Event::RemotePlayerStates(_)))
    );
}

#[test]
fn remote_admission_closed_owner_and_peer() {
    let (mut state, sessions) = remote_fixture(512);
    let (owner, peer) = (sessions[0], sessions[1]);
    state.close_outbox(owner, CloseReason::PeerGone);
    let events = remote_project(&mut state);
    remote_empty(&state, owner);
    remote_empty(&state, peer);
    let expected: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(peer.get()))
        .map(|e| frame(e.event()))
        .collect();
    state.publish(publication(events)).unwrap();
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    remote_empty(&state, owner);
    remote_member(&state, peer, owner);
    let retry = remote_project(&mut state);
    assert_eq!(retry.len(), 2);
    assert!(
        retry
            .iter()
            .any(|e| e.recipient() == EventRecipient::Session(owner.get())
                && matches!(e.event(), Event::RemotePlayerSpawn(_)))
    );
    assert!(
        retry
            .iter()
            .any(|e| e.recipient() == EventRecipient::Session(peer.get())
                && matches!(e.event(), Event::RemotePlayerStates(_)))
    );
    assert_eq!(state.session(peer).unwrap().phase, SessionPhase::Active);
}

#[test]
fn remote_admission_late_preflight_atomic() {
    let (mut state, sessions) = remote_fixture(512);
    let events = remote_project(&mut state);
    let original = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    let mut failed = events;
    failed.push(marker_rejection(unknown, 21));
    assert_eq!(
        state.publish(publication(failed)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        remote_empty(&state, *session);
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(remote_project(&mut state), original);
    state.publish(publication(original)).unwrap();
    remote_member(&state, sessions[0], sessions[1]);
    remote_member(&state, sessions[1], sessions[0]);
}

#[test]
fn remote_admission_despawn_preflight_retry() {
    let (mut state, sessions) = remote_fixture(512);
    let (owner, target) = (sessions[0], sessions[1]);
    remote_initial(&mut state, &sessions);
    state.retire(target, CloseReason::PeerGone).unwrap();
    let events = remote_project(&mut state);
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0].event(), Event::RemotePlayerDespawn(_)));
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    let mut failed = events.clone();
    failed.push(marker_rejection(unknown, 21));
    assert_eq!(
        state.publish(publication(failed)),
        Err(ServerError::StaleSession { session: unknown })
    );
    remote_member(&state, owner, target);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    assert_eq!(remote_project(&mut state), events);
    let expected = vec![frame(events[0].event())];
    state.publish(publication(events)).unwrap();
    assert_eq!(state.take_outbox(owner, 512, 2_097_152).unwrap(), expected);
    remote_empty(&state, owner);
}

#[test]
fn remote_admission_same_uuid_replacement() {
    let (mut state, sessions) = remote_fixture(512);
    let (owner, old) = (sessions[0], sessions[1]);
    remote_initial(&mut state, &sessions);
    let player = state.sessions[&old].player_id;
    state.retire(old, CloseReason::PeerGone).unwrap();
    let start = LoginStart::new(player, "Ada", 8).unwrap();
    let login =
        admit_login(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()).unwrap();
    let replacement = state.admit(login, TransportKind::Memory).unwrap();
    assert_ne!(replacement, old);
    // Session admission/retirement is real; the canonical Ready actor body is staged input.
    let mut context = TickContext::for_tick(&mut state, TickBudget::full());
    context.stage_login(
        seed_player(replacement, &canonical_player(player, "Ada").unwrap()).unwrap(),
    );
    context.commit_carried();
    drop(context);
    let events = remote_project(&mut state);
    let owned: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(owner.get()))
        .collect();
    assert_eq!(owned.len(), 2);
    assert!(matches!(owned[0].event(), Event::RemotePlayerDespawn(_)));
    assert!(matches!(owned[1].event(), Event::RemotePlayerSpawn(_)));
    remote_member(&state, owner, old);
    let expected: Vec<_> = owned.iter().map(|e| frame(e.event())).collect();
    state.publish(publication(events)).unwrap();
    assert_eq!(state.take_outbox(owner, 512, 2_097_152).unwrap(), expected);
    remote_member(&state, owner, replacement);
    let survivors = remote_project(&mut state);
    assert!(
        survivors
            .iter()
            .filter(|e| e.recipient() == EventRecipient::Session(owner.get()))
            .all(|e| matches!(e.event(), Event::RemotePlayerStates(_)))
    );
    assert!(
        survivors
            .iter()
            .any(|e| e.recipient() == EventRecipient::Session(owner.get()))
    );
}

#[test]
fn remote_admission_saturated_prefix_peer() {
    let (mut state, sessions) = remote_fixture(1);
    let (owner, peer) = (sessions[0], sessions[1]);
    let prefix = marker_rejection(owner, 20);
    state.publish(publication(vec![prefix.clone()])).unwrap();
    let events = remote_project(&mut state);
    remote_empty(&state, owner);
    remote_empty(&state, peer);
    let expected: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(peer.get()))
        .map(|e| frame(e.event()))
        .collect();
    state.publish(publication(events)).unwrap();
    validation_retired(&state, owner, 1);
    assert_eq!(
        state.take_outbox(owner, 512, 2_097_152).unwrap(),
        vec![frame(prefix.event())]
    );
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    // This admitted captured DTO preserves the existing deferred cross-peer timing.
    remote_member(&state, peer, owner);
    assert_eq!(state.session(peer).unwrap().phase, SessionPhase::Active);
}

#[test]
fn remote_admission_unavailable_observer_preflight() {
    let (mut state, sessions) = remote_fixture(512);
    let (owner, target) = (sessions[0], sessions[1]);
    remote_initial(&mut state, &sessions);
    // Prepared unavailable lifecycle qualifies the consumer, not an ordinary death producer.
    state
        .residents
        .actors
        .iter_mut()
        .find(|actor| actor.key == ActorKey::Player(owner))
        .unwrap()
        .lifecycle = ActorLifecycle::Dead;
    let events = remote_project(&mut state);
    let owned: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(owner.get()))
        .collect();
    assert_eq!(owned.len(), 1);
    assert!(matches!(owned[0].event(), Event::RemotePlayerDespawn(_)));
    let expected: Vec<_> = owned.iter().map(|e| frame(e.event())).collect();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    let mut failed = events.clone();
    failed.push(marker_rejection(unknown, 21));
    assert_eq!(
        state.publish(publication(failed)),
        Err(ServerError::StaleSession { session: unknown })
    );
    remote_member(&state, owner, target);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    assert_eq!(remote_project(&mut state), events);
    state.publish(publication(events)).unwrap();
    assert_eq!(state.take_outbox(owner, 512, 2_097_152).unwrap(), expected);
    remote_empty(&state, owner);
}

/// A retires between ticks; B's next projection sees RemotePlayerDespawn
/// before any spawn/state (Go publishRemoteDespawns then spawns/states).
#[test]
fn cross_peer_retire_despawns_before_spawn_or_state() {
    let (mut state, sessions) = remote_fixture(512);
    let (watcher, leaving) = (sessions[0], sessions[1]);
    remote_initial(&mut state, &sessions);
    let leaving_player = state.sessions[&leaving].player_id;
    state.retire(leaving, CloseReason::PeerGone).unwrap();
    let events = remote_project(&mut state);
    let for_watcher: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(watcher.get()))
        .collect();
    assert!(!for_watcher.is_empty(), "watcher must learn the departure");
    let kinds: Vec<&'static str> = for_watcher
        .iter()
        .map(|e| match e.event() {
            Event::RemotePlayerDespawn(_) => "despawn",
            Event::RemotePlayerSpawn(_) => "spawn",
            Event::RemotePlayerStates(_) => "states",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds.first(), Some(&"despawn"));
    assert!(
        !kinds.iter().any(|k| *k == "spawn" || *k == "states"),
        "despawn tick must not also spawn/state the departed peer: {kinds:?}"
    );
    assert!(matches!(
        for_watcher[0].event(),
        Event::RemotePlayerDespawn(d) if d.player_id() == leaving_player
    ));
    state.publish(publication(events)).unwrap();
    let _ = state.take_outbox(watcher, 512, 2_097_152).unwrap();
    remote_empty(&state, watcher);
}

/// Same between-ticks window: A retires and C joins; watcher order is
/// despawn then spawn (then later states), matching Go generation replacement.
#[test]
fn cross_peer_retire_and_join_orders_despawn_before_spawn() {
    let (mut state, mut sessions) = remote_fixture(512);
    let watcher = sessions[0];
    let leaving = sessions[1];
    remote_initial(&mut state, &sessions);
    state.retire(leaving, CloseReason::PeerGone).unwrap();
    // Admit a third player into the same interest square.
    let joining = {
        let mut bytes = [0u8; 16];
        bytes[0] = 3;
        bytes[6] = 0x40;
        bytes[8] = 0x80;
        let id = PlayerId::try_from_bytes(bytes).unwrap();
        let start = protocol::LoginStart::new(id, "Cam", 8).unwrap();
        let inbound = protocol::LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
        let login = protocol::admit_login(inbound).unwrap();
        let key = state.admit(login, TransportKind::Memory).unwrap();
        let actor = state
            .residents
            .actors
            .iter()
            .find(|a| matches!(a.key, ActorKey::Player(s) if s == watcher))
            .cloned()
            .expect("watcher actor");
        let mut joined = actor;
        joined.key = ActorKey::Player(key);
        let slot = state.residents.actors.len();
        state.residents.actors.push(joined);
        state.residents.player_slots.insert(key, slot);
        let mut view = state
            .session_views
            .get(&watcher)
            .cloned()
            .unwrap_or_default();
        view.visible_remotes.clear();
        state.session_views.insert(key, view);
        key
    };
    sessions.push(joining);
    let events = remote_project(&mut state);
    let for_watcher: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(watcher.get()))
        .collect();
    let kinds: Vec<&'static str> = for_watcher
        .iter()
        .map(|e| match e.event() {
            Event::RemotePlayerDespawn(_) => "despawn",
            Event::RemotePlayerSpawn(_) => "spawn",
            Event::RemotePlayerStates(_) => "states",
            _ => "other",
        })
        .collect();
    let despawn = kinds.iter().position(|k| *k == "despawn");
    let spawn = kinds.iter().position(|k| *k == "spawn");
    assert!(despawn.is_some(), "expected despawn in {kinds:?}");
    assert!(spawn.is_some(), "expected spawn in {kinds:?}");
    assert!(
        despawn.unwrap() < spawn.unwrap(),
        "despawn must precede spawn: {kinds:?}"
    );
    if let Some(states) = kinds.iter().position(|k| *k == "states") {
        assert!(spawn.unwrap() < states, "spawn before states: {kinds:?}");
    }
}

/// With no Active player, the trusted observer still receives the late
/// families (Go `sortedPublicationIDsLocked` always lists the observer).
/// Chat and drops stay player-only: Go `publishChatDeliveries` and
/// `publishDrops` skip the observer, so its FIFO holds only frames
/// addressed to its own session.
#[test]
fn observer_only_publication_reaches_late_families() {
    let (mut state, sessions, hostiles) = hostile_fixture(512, 1);
    let survival = state.residents.actors[0].survival;
    let mut bytes = [0u8; 16];
    bytes[0] = 10;
    bytes[6] = 64;
    bytes[8] = 128;
    let companion = CompanionId::try_from_bytes(bytes).unwrap();
    state
        .register_source_companion(
            companion,
            ChunkPos::new(0, 0),
            Some(storage::CompanionBody {
                id: storage::PlayerId::from_bytes(bytes),
                dimension: 0,
                position: [0.5, 65.0, 0.5],
                yaw: 0.0,
                pitch: 0.0,
                inventory: storage::Inventory::default(),
            }),
        )
        .unwrap();
    companion_lifecycle(&mut state, companion, ActorLifecycle::Active);
    let passive = PassiveId::try_new(1).unwrap();
    let position = [0.5, 65.0, 0.5];
    let actor = ActorRecord::try_new(
        ActorKey::Passive(passive),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(domain::MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).unwrap(),
        survival,
        ActorBody::Passive(storage::PassiveMob {
            id: passive.get(),
            dimension: 0,
            position,
            velocity: [0.0; 3],
            on_ground: true,
            yaw: 0.0,
            health: 20,
        }),
    )
    .unwrap();
    let mut context = TickContext::for_tick(&mut state, TickBudget::full());
    context.stage(RuleEffect::Actor(actor)).unwrap();
    context.commit_carried();
    drop(context);
    let speaker = state.sessions[&sessions[0]].player_id;
    for session in &sessions {
        state.retire(*session, CloseReason::PeerGone).unwrap();
    }
    state.set_trusted_observer_enabled(true).unwrap();
    let observer = state.attach_trusted_observer().unwrap();
    state
        .set_trusted_observer_center(observer, Dimension::OVERWORLD, ChunkPos::new(0, 0))
        .unwrap();
    let mut context = TickContext::for_tick(&mut state, TickBudget::full());
    context.commit_carried();
    drop(context);
    assert!(state.active_speakers().is_empty(), "observer-only fixture");
    assert!(state.applied_trusted_observer_center(observer).is_some());
    // A broadcast chat fact must not reach the observer.
    state
        .companion_chat
        .push_decided(DecidedChatFact::broadcast(
            speaker,
            DisplayName::try_from_canonical("Ada".to_owned()).unwrap(),
            ChatBody::InvalidFormat,
        ))
        .unwrap();
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches.clear();
    let events = state.project_tick_publication(0, &outcome);
    let kinds: Vec<&'static str> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(observer.get()))
        .map(|e| match e.event() {
            Event::ChunkSnapshot(_) => "snapshot",
            Event::CompanionSpawn(_) => "companion",
            Event::HostileSpawn(_) => "hostile",
            Event::PassiveSpawn(_) => "passive",
            Event::ItemDropUpserts(_) | Event::ItemDropRemoves(_) => "drop",
            Event::InventoryState(_) | Event::CraftingState(_) => "record",
            _ => "other",
        })
        .collect();
    assert_eq!(
        kinds,
        vec!["snapshot", "companion", "hostile", "passive"],
        "observer-only tail families"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e.event(), Event::HostileSpawn(value)
            if value.spawns().iter().map(|r| r.id()).collect::<Vec<_>>() == hostiles)),
        "hostile spawn names the resident hostile"
    );
    let expected = companion_frames(&events, observer);
    state.publish(publication(events)).unwrap();
    assert_eq!(
        state.take_outbox(observer, 512, 2_097_152).unwrap(),
        expected,
        "observer FIFO holds only its own frames (no broadcast chat)"
    );
    assert!(state.is_trusted_observer(observer));
    assert_eq!(state.occupied, 0);
}

/// Maps one routed event onto its publication family.
fn event_category(
    event: &Event,
) -> Option<super::super::publication_project::PublicationCategory> {
    use super::super::publication_project::PublicationCategory as C;
    Some(match event {
        Event::ChunkSnapshot(_) => C::Snapshot,
        Event::ForgetChunks(_) | Event::BlockChanges(_) => C::Chunks,
        Event::CompanionSpawn(_) | Event::CompanionDespawn(_) | Event::CompanionStates(_) => {
            C::Companion
        }
        Event::HostileSpawn(_) | Event::HostileDespawn(_) | Event::HostileState(_) => {
            C::Hostile
        }
        Event::ProjectileSpawn(_) | Event::ProjectileDespawn(_) | Event::ProjectileState(_) => {
            C::Projectile
        }
        Event::PassiveSpawn(_) | Event::PassiveDespawn(_) | Event::PassiveState(_) => {
            C::Passive
        }
        Event::RemotePlayerSpawn(_)
        | Event::RemotePlayerDespawn(_)
        | Event::RemotePlayerStates(_) => C::Remote,
        Event::ItemDropUpserts(_) | Event::ItemDropRemoves(_) => C::Drop,
        Event::InventoryState(_)
        | Event::CraftingState(_)
        | Event::FurnaceState(_)
        | Event::ChestState(_)
        | Event::ContainerClosed(_) => C::PlayerRecord,
        Event::Chat(_) => C::Chat,
        _ => return None,
    })
}

/// Two publication ticks for the category table: tick one carries every
/// entity family, a drop, owner records and broadcast, system and
/// directed chat (the directed fact names the observer); tick two carries
/// a block delta. Returns the categories each recipient actually received
/// (session-addressed frames plus broadcast frames found in its FIFO).
fn observer_table_run(
    with_players: bool,
) -> (
    Vec<super::super::publication_project::PublicationCategory>,
    Vec<super::super::publication_project::PublicationCategory>,
) {
    use super::super::publication_project::PublicationCategory as C;
    let (mut state, sessions, _) = drop_fixture(512, 1);
    let survival = state.residents.actors[0].survival;
    let position = [0.5, 65.0, 0.5];
    let motion = || {
        MotionState::new(domain::MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        })
    };
    let hostile = HostileId::try_new(1).unwrap();
    let passive = PassiveId::try_new(1).unwrap();
    let actors = [
        ActorRecord::try_new(
            ActorKey::Hostile(hostile),
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            motion(),
            LookAngles::try_new(0.0, 0.0).unwrap(),
            survival,
            ActorBody::Hostile(storage::HostileMob {
                id: hostile.get(),
                dimension: 0,
                position,
                velocity: [0.0; 3],
                on_ground: true,
                yaw: 0.0,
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
        .unwrap(),
        ActorRecord::try_new(
            ActorKey::Passive(passive),
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            motion(),
            LookAngles::try_new(0.0, 0.0).unwrap(),
            survival,
            ActorBody::Passive(storage::PassiveMob {
                id: passive.get(),
                dimension: 0,
                position,
                velocity: [0.0; 3],
                on_ground: true,
                yaw: 0.0,
                health: 20,
            }),
        )
        .unwrap(),
    ];
    for actor in actors {
        let mut context = TickContext::for_tick(&mut state, TickBudget::full());
        context.stage(RuleEffect::Actor(actor)).unwrap();
        context.commit_carried();
    }
    let mut bytes = [0u8; 16];
    bytes[0] = 10;
    bytes[6] = 64;
    bytes[8] = 128;
    let companion = CompanionId::try_from_bytes(bytes).unwrap();
    state
        .register_source_companion(
            companion,
            ChunkPos::new(0, 0),
            Some(storage::CompanionBody {
                id: storage::PlayerId::from_bytes(bytes),
                dimension: 0,
                position,
                yaw: 0.0,
                pitch: 0.0,
                inventory: storage::Inventory::default(),
            }),
        )
        .unwrap();
    companion_lifecycle(&mut state, companion, ActorLifecycle::Active);
    projectile_presence(&mut state, domain::ProjectileId::try_new(1).unwrap(), true);
    let speaker = state.sessions[&sessions[0]].player_id;
    let name = || DisplayName::try_from_canonical("Ada".to_owned()).unwrap();
    if !with_players {
        for session in &sessions {
            state.retire(*session, CloseReason::PeerGone).unwrap();
        }
    }
    state.set_trusted_observer_enabled(true).unwrap();
    let observer = state.attach_trusted_observer().unwrap();
    state
        .set_trusted_observer_center(observer, Dimension::OVERWORLD, ChunkPos::new(0, 0))
        .unwrap();
    let mut context = TickContext::for_tick(&mut state, TickBudget::full());
    context.commit_carried();
    drop(context);
    assert_eq!(state.active_speakers().is_empty(), !with_players);
    let facts = [
        DecidedChatFact::broadcast(speaker, name(), ChatBody::InvalidFormat),
        DecidedChatFact::broadcast(
            speaker,
            name(),
            ChatBody::Task {
                companion: CompanionSpeaker::new(
                    companion,
                    CompanionName::try_from_canonical("Bo".to_owned()).unwrap(),
                ),
                command: CommandText::try_from_canonical("dig".to_owned()).unwrap(),
                state: TaskState::Started,
            },
        ),
        DecidedChatFact::sender_only(speaker, name(), observer, ChatBody::InvalidFormat),
    ];
    for fact in facts {
        state.companion_chat.push_decided(fact).unwrap();
    }
    let recipients: Vec<SessionKey> = std::iter::once(observer)
        .chain(with_players.then(|| sessions[0]))
        .collect();
    let mut received: Vec<Vec<C>> = vec![Vec::new(); recipients.len()];
    let mut first = prepared_delta(vec![]);
    first.block_batches.clear();
    let second = prepared_delta(vec![
        BlockChange::try_new(BlockPos::new(0, 64, 1), 1).unwrap(),
    ]);
    for outcome in [first, second] {
        let events = state.project_tick_publication(0, &outcome);
        let broadcast: Vec<_> = events
            .iter()
            .filter(|e| e.recipient() == EventRecipient::Broadcast)
            .map(|e| (frame(e.event()), event_category(e.event())))
            .collect();
        let addressed: Vec<Vec<C>> = recipients
            .iter()
            .map(|session| {
                events
                    .iter()
                    .filter(|e| e.recipient() == EventRecipient::Session(session.get()))
                    .filter_map(|e| event_category(e.event()))
                    .collect()
            })
            .collect();
        state.publish(publication(events)).unwrap();
        for ((session, got), addressed) in recipients.iter().zip(&mut received).zip(addressed) {
            let fifo = state.take_outbox(*session, 512, 2_097_152).unwrap();
            got.extend(addressed);
            for (bytes, category) in &broadcast {
                if fifo.contains(bytes)
                    && let Some(category) = category
                {
                    got.push(*category);
                }
            }
        }
    }
    assert!(state.is_trusted_observer(observer));
    let player = received.get(1).cloned().unwrap_or_default();
    (received.swap_remove(0), player)
}

/// The trusted-observer family table, asserted per category in both
/// scenarios. Sent rows must arrive; unsent rows must never arrive, even
/// when online players receive them in the same ticks.
#[test]
fn trusted_observer_category_table() {
    use super::super::publication_project::{
        PublicationCategory as C, TRUSTED_OBSERVER_CATEGORIES,
    };
    let expected = [
        (C::Snapshot, true),
        (C::Chunks, true),
        (C::Companion, true),
        (C::Hostile, true),
        (C::Projectile, true),
        (C::Passive, true),
        (C::Remote, false),
        (C::Drop, false),
        (C::PlayerRecord, false),
        (C::Chat, false),
    ];
    assert_eq!(TRUSTED_OBSERVER_CATEGORIES, expected);
    for with_players in [true, false] {
        let (observer, player) = observer_table_run(with_players);
        for (category, sent) in expected {
            assert_eq!(
                observer.contains(&category),
                sent,
                "observer {category:?} (players online: {with_players}); got {observer:?}"
            );
        }
        if with_players {
            // The unsent rows are live in this fixture: a player gets them.
            for category in [C::Remote, C::Drop, C::PlayerRecord, C::Chat] {
                assert!(
                    player.contains(&category),
                    "player must receive {category:?}; got {player:?}"
                );
            }
        }
    }
}

fn delta_count_boundary(changes: Vec<BlockChange>) {
    let (mut state, sessions) = delta_fixture(512, 1);
    let owner = sessions[0];
    let outcome = prepared_delta(changes.clone());
    let events = delta_project(&mut state, &outcome);
    assert_eq!(events.len(), 1);
    let Event::BlockChanges(batch) = events[0].event() else {
        panic!("delta")
    };
    assert_eq!(batch.changes(), changes);
    assert_eq!((batch.base_revision(), batch.new_revision()), (9, 10));
    assert_eq!(chunk_mirror(&state, owner).last_revision, 9);
    let expected = vec![frame(events[0].event())];
    state.publish(publication(events)).unwrap();
    assert_eq!(state.take_outbox(owner, 8, 1_048_576).unwrap(), expected);
    assert_eq!(chunk_mirror(&state, owner).last_revision, 10);
    assert!(delta_project(&mut state, &outcome).is_empty());
}

#[test]
fn delta_admission_empty_revision_barrier() {
    delta_count_boundary(vec![]);
}

#[test]
fn delta_admission_maximum_single_frame() {
    let changes = (0..4096)
        .map(|i| {
            BlockChange::try_new(BlockPos::new(i % 16, -64 + i / 256, (i / 16) % 16), 1)
                .unwrap()
        })
        .collect();
    delta_count_boundary(changes);
}

#[test]
fn delta_admission_saturated_prefix_isolates_peer() {
    let (mut state, sessions) = delta_fixture(1, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let rejection = Event::CommandRejected(domain::CommandRejection::new(
        11,
        RejectReason::InvalidInput,
    ));
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Session(owner.get()),
            rejection.clone(),
        )]))
        .unwrap();
    let outcome = delta_write(&mut state, 1);
    let events = delta_project(&mut state, &outcome);
    let peer_frames: Vec<_> = events
        .iter()
        .filter(|e| e.recipient() == EventRecipient::Session(peer.get()))
        .map(|e| frame(e.event()))
        .collect();
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(
        state.take_outbox(owner, 8, 1_048_576).unwrap(),
        vec![frame(&rejection)]
    );
    assert_eq!(state.take_outbox(peer, 8, 1_048_576).unwrap(), peer_frames);
    assert_eq!(chunk_mirror(&state, peer).last_revision, 10);
}

#[test]
fn delta_admission_stale_or_unsent_frame_cannot_seed_history() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let initial = snapshot_project(&mut state, None, false);
    // Direct manual frames qualify the receipt guard outside the normal emitter.
    let delta = Event::BlockChanges(
        domain::BlockChanges::try_new(domain::BlockChangesParts {
            dimension: Dimension::OVERWORLD,
            chunk: ChunkPos::new(0, 0),
            base_revision: 9,
            new_revision: 10,
            changes: vec![].into_boxed_slice(),
        })
        .unwrap(),
    );
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Session(owner.get()),
            delta.clone(),
        )]))
        .unwrap();
    assert_eq!(
        state.take_outbox(owner, 8, 1_048_576).unwrap(),
        vec![frame(&delta)]
    );
    unsent(&state, owner);
    state.publish(publication(initial)).unwrap();
    state.take_outbox(owner, 8, 1_048_576).unwrap();
    let outcome = delta_write(&mut state, 1);
    let events = delta_project(&mut state, &outcome);
    state.publish(publication(events)).unwrap();
    state.take_outbox(owner, 8, 1_048_576).unwrap();
    let old = Event::BlockChanges(
        domain::BlockChanges::try_new(domain::BlockChangesParts {
            dimension: Dimension::OVERWORLD,
            chunk: ChunkPos::new(0, 0),
            base_revision: 8,
            new_revision: 9,
            changes: vec![].into_boxed_slice(),
        })
        .unwrap(),
    );
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Session(owner.get()),
            old.clone(),
        )]))
        .unwrap();
    assert_eq!(
        state.take_outbox(owner, 8, 1_048_576).unwrap(),
        vec![frame(&old)]
    );
    assert_eq!(chunk_mirror(&state, owner).last_revision, 10);
}

fn companion_lifecycle(state: &mut AuthorityState, id: CompanionId, lifecycle: ActorLifecycle) {
    // Prepared lifecycle input preserves the real registration's body and runtime owners.
    let mut actor = state
        .residents
        .actors
        .iter()
        .find(|actor| actor.key == ActorKey::Companion(id))
        .unwrap()
        .clone();
    actor.lifecycle = lifecycle;
    let mut context = TickContext::for_tick(state, TickBudget::full());
    context.stage(RuleEffect::Actor(actor)).unwrap();
    context.commit_carried();
}

fn companion_fixture(
    outbox: usize,
    companions: u8,
) -> (AuthorityState, Vec<SessionKey>, Vec<CompanionId>) {
    let (mut state, sessions) = remote_fixture(outbox);
    let mut ids = Vec::new();
    for tag in 10..10 + companions {
        let mut bytes = [0u8; 16];
        bytes[0] = tag;
        bytes[6] = 64;
        bytes[8] = 128;
        let id = CompanionId::try_from_bytes(bytes).unwrap();
        state
            .register_source_companion(
                id,
                ChunkPos::new(0, 0),
                Some(storage::CompanionBody {
                    id: storage::PlayerId::from_bytes(bytes),
                    dimension: 0,
                    position: [0.5, 65.0, 0.5],
                    yaw: 0.0,
                    pitch: 0.0,
                    inventory: storage::Inventory::default(),
                }),
            )
            .unwrap();
        ids.push(id);
    }
    companion_lifecycle(&mut state, ids[0], ActorLifecycle::Active);
    (state, sessions, ids)
}

fn companion_project(state: &mut AuthorityState) -> Vec<RoutedEvent> {
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches.clear();
    state
        .project_tick_publication(0, &outcome)
        .into_iter()
        .filter(|event| {
            matches!(
                event.event(),
                Event::CompanionSpawn(_)
                    | Event::CompanionDespawn(_)
                    | Event::CompanionStates(_)
            )
        })
        .collect()
}

fn companion_members(state: &AuthorityState, session: SessionKey, ids: &[CompanionId]) {
    assert_eq!(
        state.session_views[&session].visible_companions,
        ids.iter().copied().collect::<BTreeSet<_>>(),
        "companion membership must reflect exact FIFO admission"
    );
}

fn companion_frames(events: &[RoutedEvent], session: SessionKey) -> Vec<Vec<u8>> {
    events
        .iter()
        .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
        .map(|event| frame(event.event()))
        .collect()
}

fn companion_initial(state: &mut AuthorityState, sessions: &[SessionKey], id: CompanionId) {
    let events = companion_project(state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(
        |event| matches!(event.event(), Event::CompanionSpawn(value) if value.id() == id)
    ));
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        companion_members(state, *session, &[id]);
    }
}

#[test]
fn companion_admission_projection_then_queued() {
    let (mut state, sessions, ids) = companion_fixture(512, 1);
    let events = companion_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| matches!(event.event(), Event::CompanionSpawn(_)))
    );
    for session in &sessions {
        companion_members(&state, *session, &[]);
    }
    assert_eq!(companion_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        companion_members(&state, *session, &ids);
    }
    let next = companion_project(&mut state);
    assert_eq!(next.len(), 2);
    assert!(
        next.iter()
            .all(|event| matches!(event.event(), Event::CompanionStates(_)))
    );
}

#[test]
fn companion_admission_closed_owner_and_peer() {
    let (mut state, sessions, ids) = companion_fixture(512, 1);
    let (owner, peer) = (sessions[0], sessions[1]);
    state.close_outbox(owner, CloseReason::PeerGone);
    let events = companion_project(&mut state);
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    companion_members(&state, owner, &[]);
    companion_members(&state, peer, &ids);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    let next = companion_project(&mut state);
    assert!(next.iter().any(
        |event| event.recipient() == EventRecipient::Session(owner.get())
            && matches!(event.event(), Event::CompanionSpawn(_))
    ));
    assert!(next.iter().any(
        |event| event.recipient() == EventRecipient::Session(peer.get())
            && matches!(event.event(), Event::CompanionStates(_))
    ));
}

#[test]
fn companion_admission_late_preflight_atomic() {
    let (mut state, sessions, ids) = companion_fixture(512, 1);
    let events = companion_project(&mut state);
    let mut refused = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
        companion_members(&state, *session, &[]);
    }
    assert_eq!(companion_project(&mut state), events);
    state.publish(publication(events)).unwrap();
    for session in &sessions {
        companion_members(&state, *session, &ids);
    }
}

#[test]
fn companion_admission_despawn_preflight_retry() {
    let (mut state, sessions, ids) = companion_fixture(512, 1);
    companion_initial(&mut state, &sessions, ids[0]);
    companion_lifecycle(&mut state, ids[0], ActorLifecycle::Dead);
    let events = companion_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(
        |event| matches!(event.event(), Event::CompanionDespawn(value) if value.id() == ids[0])
    ));
    let mut refused = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        companion_members(&state, *session, &ids);
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(companion_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        companion_members(&state, *session, &[]);
    }
}

#[test]
fn companion_admission_departure_and_arrival() {
    let (mut state, sessions, ids) = companion_fixture(512, 2);
    companion_initial(&mut state, &sessions, ids[0]);
    companion_lifecycle(&mut state, ids[0], ActorLifecycle::Dead);
    companion_lifecycle(&mut state, ids[1], ActorLifecycle::Active);
    let events = companion_project(&mut state);
    assert_eq!(events.len(), 4);
    for session in &sessions {
        let owned: Vec<_> = events
            .iter()
            .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
            .map(|event| event.event())
            .collect();
        assert!(
            matches!(owned.as_slice(), [Event::CompanionDespawn(old), Event::CompanionSpawn(new)] if old.id() == ids[0] && new.id() == ids[1])
        );
        companion_members(&state, *session, &ids[..1]);
    }
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        companion_members(&state, *session, &ids[1..]);
    }
    assert!(
        companion_project(&mut state)
            .iter()
            .all(|event| matches!(event.event(), Event::CompanionStates(_)))
    );
}

#[test]
fn companion_admission_saturated_prefix_peer() {
    let (mut state, sessions, ids) = companion_fixture(1, 1);
    let (owner, peer) = (sessions[0], sessions[1]);
    let prefix = marker_rejection(owner, 1);
    state.publish(publication(vec![prefix.clone()])).unwrap();
    let events = companion_project(&mut state);
    for session in &sessions {
        companion_members(&state, *session, &[]);
    }
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(
        state.take_outbox(owner, 512, 2_097_152).unwrap(),
        vec![frame(prefix.event())]
    );
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    companion_members(&state, peer, &ids);
}

#[test]
fn companion_admission_targeted_and_broadcast_ownership() {
    let (mut state, sessions, ids) = companion_fixture(512, 1);
    // A checked manual DTO isolates targeted versus Broadcast receipt ownership.
    let spawn = Event::CompanionSpawn(
        domain::CompanionSpawn::try_new(domain::CompanionSpawnParts {
            id: ids[0],
            name: domain::CompanionName::try_from_canonical("Companion".into()).unwrap(),
            server_tick: 0,
            dimension: Dimension::OVERWORLD,
            position: FiniteVec3::try_new([0.5, 65.0, 0.5]).unwrap(),
            look: LookAngles::try_new(0.0, 0.0).unwrap(),
        })
        .unwrap(),
    );
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Broadcast,
            spawn.clone(),
        )]))
        .unwrap();
    for session in &sessions {
        assert_eq!(
            state.take_outbox(*session, 512, 2_097_152).unwrap(),
            vec![frame(&spawn)]
        );
        companion_members(&state, *session, &[]);
    }
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Session(sessions[0].get()),
            spawn.clone(),
        )]))
        .unwrap();
    assert_eq!(
        state.take_outbox(sessions[0], 512, 2_097_152).unwrap(),
        vec![frame(&spawn)]
    );
    companion_members(&state, sessions[0], &ids);
    companion_members(&state, sessions[1], &[]);
    assert!(
        state
            .take_outbox(sessions[1], 512, 2_097_152)
            .unwrap()
            .is_empty()
    );
}

fn hostile_fixture(
    outbox: usize,
    count: u64,
) -> (AuthorityState, Vec<SessionKey>, Vec<HostileId>) {
    let (mut state, sessions) = remote_fixture(outbox);
    let survival = state.residents.actors[0].survival;
    let ids: Vec<_> = (1..=count)
        .map(|id| HostileId::try_new(id).unwrap())
        .collect();
    // Prepared bodies isolate the real publication consumer without native mob creation.
    for id in &ids {
        let position = [0.5, 65.0, 0.5];
        let actor = ActorRecord::try_new(
            ActorKey::Hostile(*id),
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(domain::MotionStateParts {
                position: FiniteVec3::try_new(position).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground: true,
            }),
            LookAngles::try_new(0.0, 0.0).unwrap(),
            survival,
            ActorBody::Hostile(storage::HostileMob {
                id: id.get(),
                dimension: 0,
                position,
                velocity: [0.0; 3],
                on_ground: true,
                yaw: 0.0,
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
        .unwrap();
        let mut context = TickContext::for_tick(&mut state, TickBudget::full());
        context.stage(RuleEffect::Actor(actor)).unwrap();
        context.commit_carried();
    }
    (state, sessions, ids)
}

fn hostile_lifecycle(state: &mut AuthorityState, id: HostileId, lifecycle: ActorLifecycle) {
    // Prepared disappearance or arrival preserves the canonical identity and body fields.
    let mut actor = state
        .residents
        .actors
        .iter()
        .find(|actor| actor.key == ActorKey::Hostile(id))
        .unwrap()
        .clone();
    actor.lifecycle = lifecycle;
    let mut context = TickContext::for_tick(state, TickBudget::full());
    context.stage(RuleEffect::Actor(actor)).unwrap();
    context.commit_carried();
}

fn hostile_project(state: &mut AuthorityState) -> Vec<RoutedEvent> {
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches.clear();
    state
        .project_tick_publication(0, &outcome)
        .into_iter()
        .filter(|event| {
            matches!(
                event.event(),
                Event::HostileSpawn(_) | Event::HostileDespawn(_) | Event::HostileState(_)
            )
        })
        .collect()
}

fn hostile_members(state: &AuthorityState, session: SessionKey, ids: &[HostileId]) {
    assert_eq!(
        state.session_views[&session].visible_hostiles,
        ids.iter().copied().collect::<BTreeSet<_>>(),
        "hostile membership must reflect complete FIFO-admitted batches"
    );
}

fn hostile_spawn_event(ids: &[HostileId]) -> Event {
    Event::HostileSpawn(
        domain::HostileSpawn::try_new(domain::HostileSpawnParts {
            server_tick: 0,
            spawns: ids
                .iter()
                .map(|id| {
                    domain::HostileSpawnRecord::try_new(domain::HostileSpawnRecordParts {
                        id: *id,
                        dimension: Dimension::OVERWORLD,
                        position: FiniteVec3::try_new([0.5, 65.0, 0.5]).unwrap(),
                        yaw: 0.0,
                        health: 20,
                        kind: domain::HostileKind::Nightwalker,
                    })
                    .unwrap()
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        })
        .unwrap(),
    )
}

fn hostile_initial(state: &mut AuthorityState, sessions: &[SessionKey], ids: &[HostileId]) {
    let events = hostile_project(state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|event| matches!(event.event(), Event::HostileSpawn(value) if value.spawns().iter().map(|record| record.id()).collect::<Vec<_>>() == ids)));
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        hostile_members(state, *session, ids);
    }
}

#[test]
fn hostile_admission_projection_then_queued() {
    let (mut state, sessions, ids) = hostile_fixture(512, 1);
    let events = hostile_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| matches!(event.event(), Event::HostileSpawn(_)))
    );
    for session in &sessions {
        hostile_members(&state, *session, &[]);
    }
    assert_eq!(hostile_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        hostile_members(&state, *session, &ids);
    }
    let next = hostile_project(&mut state);
    assert_eq!(next.len(), 2);
    assert!(
        next.iter()
            .all(|event| matches!(event.event(), Event::HostileState(_)))
    );
}

#[test]
fn hostile_admission_closed_owner_and_peer() {
    let (mut state, sessions, ids) = hostile_fixture(512, 1);
    let (owner, peer) = (sessions[0], sessions[1]);
    state.close_outbox(owner, CloseReason::PeerGone);
    let events = hostile_project(&mut state);
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    hostile_members(&state, owner, &[]);
    hostile_members(&state, peer, &ids);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    let next = hostile_project(&mut state);
    assert!(next.iter().any(
        |event| event.recipient() == EventRecipient::Session(owner.get())
            && matches!(event.event(), Event::HostileSpawn(_))
    ));
    assert!(next.iter().any(
        |event| event.recipient() == EventRecipient::Session(peer.get())
            && matches!(event.event(), Event::HostileState(_))
    ));
}

#[test]
fn hostile_admission_late_preflight_atomic() {
    let (mut state, sessions, ids) = hostile_fixture(512, 1);
    let events = hostile_project(&mut state);
    let mut refused = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
        hostile_members(&state, *session, &[]);
    }
    assert_eq!(hostile_project(&mut state), events);
    state.publish(publication(events)).unwrap();
    for session in &sessions {
        hostile_members(&state, *session, &ids);
    }
}

#[test]
fn hostile_admission_despawn_preflight_retry() {
    let (mut state, sessions, ids) = hostile_fixture(512, 1);
    hostile_initial(&mut state, &sessions, &ids);
    hostile_lifecycle(&mut state, ids[0], ActorLifecycle::Dead);
    let events = hostile_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(
        |event| matches!(event.event(), Event::HostileDespawn(value) if value.ids() == ids)
    ));
    let mut refused = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        hostile_members(&state, *session, &ids);
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(hostile_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        hostile_members(&state, *session, &[]);
    }
}

#[test]
fn hostile_admission_departure_and_arrival() {
    let (mut state, sessions, ids) = hostile_fixture(512, 2);
    hostile_lifecycle(&mut state, ids[1], ActorLifecycle::Pending);
    hostile_initial(&mut state, &sessions, &ids[..1]);
    hostile_lifecycle(&mut state, ids[0], ActorLifecycle::Dead);
    hostile_lifecycle(&mut state, ids[1], ActorLifecycle::Active);
    let events = hostile_project(&mut state);
    assert_eq!(events.len(), 4);
    for session in &sessions {
        let owned: Vec<_> = events
            .iter()
            .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
            .map(|event| event.event())
            .collect();
        assert!(
            matches!(owned.as_slice(), [Event::HostileDespawn(old), Event::HostileSpawn(new)] if old.ids() == &ids[..1] && new.spawns().len() == 1 && new.spawns()[0].id() == ids[1])
        );
        hostile_members(&state, *session, &ids[..1]);
    }
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        hostile_members(&state, *session, &ids[1..]);
    }
    assert!(
        hostile_project(&mut state)
            .iter()
            .all(|event| matches!(event.event(), Event::HostileState(_)))
    );
}

#[test]
fn hostile_admission_saturated_prefix_peer() {
    let (mut state, sessions, ids) = hostile_fixture(1, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let prefix = marker_rejection(owner, 1);
    state.publish(publication(vec![prefix.clone()])).unwrap();
    let events = hostile_project(&mut state);
    for session in &sessions {
        hostile_members(&state, *session, &[]);
    }
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(
        state.take_outbox(owner, 512, 2_097_152).unwrap(),
        vec![frame(prefix.event())]
    );
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    hostile_members(&state, peer, &ids);
}

#[test]
fn hostile_admission_maximum_batch_and_packet_preflight() {
    let (mut state, sessions, ids) = hostile_fixture(512, 64);
    let events = hostile_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|event| matches!(event.event(), Event::HostileSpawn(value) if value.spawns().len() == 64 && value.spawns()[0].id() == ids[0] && value.spawns()[63].id() == ids[63])));
    for session in &sessions {
        hostile_members(&state, *session, &[]);
    }
    // Domain acceptance permits this complete batch; wire preflight must refuse it atomically.
    let too_many: Vec<_> = (1..=65).map(|id| HostileId::try_new(id).unwrap()).collect();
    let bad_spawn = hostile_spawn_event(&too_many);
    let bad_despawn = Event::HostileDespawn(
        domain::HostileDespawn::try_new(domain::HostileDespawnParts {
            server_tick: 0,
            ids: too_many.into_boxed_slice(),
        })
        .unwrap(),
    );
    for bad in [bad_spawn, bad_despawn] {
        let mut refused = events.clone();
        refused.push(RoutedEvent::new(
            EventRecipient::Session(sessions[0].get()),
            bad,
        ));
        assert_eq!(
            state.publish(publication(refused)),
            Err(ServerError::InvalidInput { field: "packet" })
        );
        for session in &sessions {
            assert!(
                state
                    .take_outbox(*session, 512, 2_097_152)
                    .unwrap()
                    .is_empty()
            );
            hostile_members(&state, *session, &[]);
        }
    }
    assert_eq!(hostile_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        hostile_members(&state, *session, &ids);
    }
    for id in &ids {
        hostile_lifecycle(&mut state, *id, ActorLifecycle::Dead);
    }
    let departures = hostile_project(&mut state);
    assert_eq!(departures.len(), 2);
    assert!(departures.iter().all(
        |event| matches!(event.event(), Event::HostileDespawn(value) if value.ids() == ids)
    ));
    for session in &sessions {
        hostile_members(&state, *session, &ids);
    }
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&departures, *session))
        .collect();
    state.publish(publication(departures)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        hostile_members(&state, *session, &[]);
    }
    assert!(hostile_project(&mut state).is_empty());
}

#[test]
fn hostile_admission_targeted_and_broadcast_ownership() {
    let (mut state, sessions, ids) = hostile_fixture(512, 2);
    // Manual frames qualify receipt ownership independently of source actor production.
    let spawn = hostile_spawn_event(&ids);
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Broadcast,
            spawn.clone(),
        )]))
        .unwrap();
    for session in &sessions {
        assert_eq!(
            state.take_outbox(*session, 512, 2_097_152).unwrap(),
            vec![frame(&spawn)]
        );
        hostile_members(&state, *session, &[]);
    }
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Session(sessions[0].get()),
            spawn.clone(),
        )]))
        .unwrap();
    assert_eq!(
        state.take_outbox(sessions[0], 512, 2_097_152).unwrap(),
        vec![frame(&spawn)]
    );
    hostile_members(&state, sessions[0], &ids);
    hostile_members(&state, sessions[1], &[]);
    assert!(
        state
            .take_outbox(sessions[1], 512, 2_097_152)
            .unwrap()
            .is_empty()
    );
}
fn passive_fixture(
    outbox: usize,
    count: u64,
) -> (AuthorityState, Vec<SessionKey>, Vec<PassiveId>) {
    let (mut state, sessions) = remote_fixture(outbox);
    let survival = state.residents.actors[0].survival;
    let ids: Vec<_> = (1..=count)
        .map(|id| PassiveId::try_new(id).unwrap())
        .collect();
    // Prepared bodies isolate the real publication consumer without native mob creation.
    for id in &ids {
        let position = [0.5, 65.0, 0.5];
        let actor = ActorRecord::try_new(
            ActorKey::Passive(*id),
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(domain::MotionStateParts {
                position: FiniteVec3::try_new(position).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground: true,
            }),
            LookAngles::try_new(0.0, 0.0).unwrap(),
            survival,
            ActorBody::Passive(storage::PassiveMob {
                id: id.get(),
                dimension: 0,
                position,
                velocity: [0.0; 3],
                on_ground: true,
                yaw: 0.0,
                health: 20,
            }),
        )
        .unwrap();
        let mut context = TickContext::for_tick(&mut state, TickBudget::full());
        context.stage(RuleEffect::Actor(actor)).unwrap();
        context.commit_carried();
    }
    (state, sessions, ids)
}

fn passive_lifecycle(state: &mut AuthorityState, id: PassiveId, lifecycle: ActorLifecycle) {
    // Prepared disappearance or arrival preserves the canonical identity and body fields.
    let mut actor = state
        .residents
        .actors
        .iter()
        .find(|actor| actor.key == ActorKey::Passive(id))
        .unwrap()
        .clone();
    actor.lifecycle = lifecycle;
    let mut context = TickContext::for_tick(state, TickBudget::full());
    context.stage(RuleEffect::Actor(actor)).unwrap();
    context.commit_carried();
}

fn passive_project(state: &mut AuthorityState) -> Vec<RoutedEvent> {
    passive_project_with_quiet(state, &[])
}

fn passive_project_with_quiet(
    state: &mut AuthorityState,
    quiet: &[PassiveId],
) -> Vec<RoutedEvent> {
    let mut outcome = prepared_delta(vec![]);
    outcome.quiet_passive_removals.extend(quiet.iter().copied());
    outcome.block_batches.clear();
    state
        .project_tick_publication(0, &outcome)
        .into_iter()
        .filter(|event| {
            matches!(
                event.event(),
                Event::PassiveSpawn(_) | Event::PassiveDespawn(_) | Event::PassiveState(_)
            )
        })
        .collect()
}

fn passive_members(state: &AuthorityState, session: SessionKey, ids: &[PassiveId]) {
    assert_eq!(
        state.session_views[&session].visible_passives,
        ids.iter().copied().collect::<BTreeSet<_>>(),
        "passive membership must reflect complete FIFO-admitted batches"
    );
}

fn passive_spawn_event(ids: &[PassiveId]) -> Event {
    Event::PassiveSpawn(
        domain::PassiveSpawn::try_new(domain::PassiveSpawnParts {
            server_tick: 0,
            spawns: ids
                .iter()
                .map(|id| {
                    domain::PassiveSpawnRecord::try_new(domain::PassiveSpawnRecordParts {
                        id: *id,
                        dimension: Dimension::OVERWORLD,
                        position: FiniteVec3::try_new([0.5, 65.0, 0.5]).unwrap(),
                        yaw: 0.0,
                        health: 20,
                    })
                    .unwrap()
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        })
        .unwrap(),
    )
}

fn passive_departure_matches(
    batch: &domain::PassiveDespawn,
    ids: &[PassiveId],
    reason: domain::PassiveDespawnReason,
) -> bool {
    batch
        .despawns()
        .iter()
        .map(|record| record.id())
        .collect::<Vec<_>>()
        == ids
        && batch
            .despawns()
            .iter()
            .all(|record| record.reason() == reason)
}

fn passive_initial(state: &mut AuthorityState, sessions: &[SessionKey], ids: &[PassiveId]) {
    let events = passive_project(state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|event| matches!(event.event(), Event::PassiveSpawn(value) if value.spawns().iter().map(|record| record.id()).collect::<Vec<_>>() == ids)));
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        passive_members(state, *session, ids);
    }
}

#[test]
fn passive_admission_projection_then_queued() {
    let (mut state, sessions, ids) = passive_fixture(512, 1);
    let events = passive_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| matches!(event.event(), Event::PassiveSpawn(_)))
    );
    for session in &sessions {
        passive_members(&state, *session, &[]);
    }
    assert_eq!(passive_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        passive_members(&state, *session, &ids);
    }
    let next = passive_project(&mut state);
    assert_eq!(next.len(), 2);
    assert!(
        next.iter()
            .all(|event| matches!(event.event(), Event::PassiveState(_)))
    );
}

#[test]
fn passive_admission_closed_owner_and_peer() {
    let (mut state, sessions, ids) = passive_fixture(512, 1);
    let (owner, peer) = (sessions[0], sessions[1]);
    state.close_outbox(owner, CloseReason::PeerGone);
    let events = passive_project(&mut state);
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    passive_members(&state, owner, &[]);
    passive_members(&state, peer, &ids);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    let next = passive_project(&mut state);
    assert!(next.iter().any(
        |event| event.recipient() == EventRecipient::Session(owner.get())
            && matches!(event.event(), Event::PassiveSpawn(_))
    ));
    assert!(next.iter().any(
        |event| event.recipient() == EventRecipient::Session(peer.get())
            && matches!(event.event(), Event::PassiveState(_))
    ));
}

#[test]
fn passive_admission_late_preflight_atomic() {
    let (mut state, sessions, ids) = passive_fixture(512, 1);
    let events = passive_project(&mut state);
    let mut refused = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
        passive_members(&state, *session, &[]);
    }
    assert_eq!(passive_project(&mut state), events);
    state.publish(publication(events)).unwrap();
    for session in &sessions {
        passive_members(&state, *session, &ids);
    }
}

#[test]
fn passive_admission_despawn_died_preflight_retry() {
    let (mut state, sessions, ids) = passive_fixture(512, 1);
    passive_initial(&mut state, &sessions, &ids);
    passive_lifecycle(&mut state, ids[0], ActorLifecycle::Dead);
    let events = passive_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(
        |event| matches!(event.event(), Event::PassiveDespawn(value) if passive_departure_matches(value, &ids, domain::PassiveDespawnReason::Died))
    ));
    let mut refused = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        passive_members(&state, *session, &ids);
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(passive_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        passive_members(&state, *session, &[]);
    }
}

#[test]
fn passive_admission_despawn_quiet_vanished_preflight_retry() {
    let (mut state, sessions, ids) = passive_fixture(512, 1);
    passive_initial(&mut state, &sessions, &ids);
    // The same prepared quiet outcome is reused; no ordinary next-tick retry is asserted.
    passive_lifecycle(&mut state, ids[0], ActorLifecycle::Dead);
    let events = passive_project_with_quiet(&mut state, &ids);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(
        |event| matches!(event.event(), Event::PassiveDespawn(value) if passive_departure_matches(value, &ids, domain::PassiveDespawnReason::Vanished))
    ));
    let mut refused = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        passive_members(&state, *session, &ids);
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(passive_project_with_quiet(&mut state, &ids), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        passive_members(&state, *session, &[]);
    }
}

#[test]
fn passive_admission_departure_and_arrival() {
    let (mut state, sessions, ids) = passive_fixture(512, 2);
    passive_lifecycle(&mut state, ids[1], ActorLifecycle::Pending);
    passive_initial(&mut state, &sessions, &ids[..1]);
    passive_lifecycle(&mut state, ids[0], ActorLifecycle::Dead);
    passive_lifecycle(&mut state, ids[1], ActorLifecycle::Active);
    let events = passive_project(&mut state);
    assert_eq!(events.len(), 4);
    for session in &sessions {
        let owned: Vec<_> = events
            .iter()
            .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
            .map(|event| event.event())
            .collect();
        assert!(
            matches!(owned.as_slice(), [Event::PassiveDespawn(old), Event::PassiveSpawn(new)] if passive_departure_matches(old, &ids[..1], domain::PassiveDespawnReason::Died) && new.spawns().len() == 1 && new.spawns()[0].id() == ids[1])
        );
        passive_members(&state, *session, &ids[..1]);
    }
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        passive_members(&state, *session, &ids[1..]);
    }
    assert!(
        passive_project(&mut state)
            .iter()
            .all(|event| matches!(event.event(), Event::PassiveState(_)))
    );
}

#[test]
fn passive_admission_saturated_prefix_peer() {
    let (mut state, sessions, ids) = passive_fixture(1, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let prefix = marker_rejection(owner, 1);
    state.publish(publication(vec![prefix.clone()])).unwrap();
    let events = passive_project(&mut state);
    for session in &sessions {
        passive_members(&state, *session, &[]);
    }
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(
        state.take_outbox(owner, 512, 2_097_152).unwrap(),
        vec![frame(prefix.event())]
    );
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    passive_members(&state, peer, &ids);
}

#[test]
fn passive_admission_maximum_batch_and_packet_preflight() {
    // This prepared population qualifies the wire cap, not the native population cap.
    let (mut state, sessions, ids) = passive_fixture(512, 64);
    let events = passive_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|event| matches!(event.event(), Event::PassiveSpawn(value) if value.spawns().len() == 64 && value.spawns()[0].id() == ids[0] && value.spawns()[63].id() == ids[63])));
    for session in &sessions {
        passive_members(&state, *session, &[]);
    }
    // Domain acceptance permits this complete batch; wire preflight must refuse it atomically.
    let too_many: Vec<_> = (1..=65).map(|id| PassiveId::try_new(id).unwrap()).collect();
    let bad_spawn = passive_spawn_event(&too_many);
    let bad_despawn = Event::PassiveDespawn(
        domain::PassiveDespawn::try_new(domain::PassiveDespawnParts {
            server_tick: 0,
            despawns: too_many
                .into_iter()
                .map(|id| {
                    domain::PassiveDespawnRecord::new(id, domain::PassiveDespawnReason::Died)
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        })
        .unwrap(),
    );
    for bad in [bad_spawn, bad_despawn] {
        let mut refused = events.clone();
        refused.push(RoutedEvent::new(
            EventRecipient::Session(sessions[0].get()),
            bad,
        ));
        assert_eq!(
            state.publish(publication(refused)),
            Err(ServerError::InvalidInput { field: "packet" })
        );
        for session in &sessions {
            assert!(
                state
                    .take_outbox(*session, 512, 2_097_152)
                    .unwrap()
                    .is_empty()
            );
            passive_members(&state, *session, &[]);
        }
    }
    assert_eq!(passive_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        passive_members(&state, *session, &ids);
    }
    for id in &ids {
        passive_lifecycle(&mut state, *id, ActorLifecycle::Dead);
    }
    let departures = passive_project(&mut state);
    assert_eq!(departures.len(), 2);
    assert!(departures.iter().all(
        |event| matches!(event.event(), Event::PassiveDespawn(value) if passive_departure_matches(value, &ids, domain::PassiveDespawnReason::Died))
    ));
    for session in &sessions {
        passive_members(&state, *session, &ids);
    }
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&departures, *session))
        .collect();
    state.publish(publication(departures)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        passive_members(&state, *session, &[]);
    }
    assert!(passive_project(&mut state).is_empty());
}

#[test]
fn passive_admission_targeted_and_broadcast_ownership() {
    let (mut state, sessions, ids) = passive_fixture(512, 2);
    // Manual frames qualify receipt ownership independently of source actor production.
    let spawn = passive_spawn_event(&ids);
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Broadcast,
            spawn.clone(),
        )]))
        .unwrap();
    for session in &sessions {
        assert_eq!(
            state.take_outbox(*session, 512, 2_097_152).unwrap(),
            vec![frame(&spawn)]
        );
        passive_members(&state, *session, &[]);
    }
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Session(sessions[0].get()),
            spawn.clone(),
        )]))
        .unwrap();
    assert_eq!(
        state.take_outbox(sessions[0], 512, 2_097_152).unwrap(),
        vec![frame(&spawn)]
    );
    passive_members(&state, sessions[0], &ids);
    passive_members(&state, sessions[1], &[]);
    assert!(
        state
            .take_outbox(sessions[1], 512, 2_097_152)
            .unwrap()
            .is_empty()
    );
}
fn projectile_record(id: domain::ProjectileId, owner: SessionKey) -> ProjectileRecord {
    ProjectileRecord {
        id,
        owner: ActorKey::Player(owner),
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([0.5, 65.0, 0.5]).unwrap(),
        velocity: FiniteVec3::try_new([0.25, 0.0, 0.0]).unwrap(),
        kind: domain::ProjectileKind::Arrow,
        damage: 3,
        age: 0,
    }
}

fn projectile_presence(state: &mut AuthorityState, id: domain::ProjectileId, present: bool) {
    // Exact prepared edits exercise publication without bow or ranged-action production.
    let (before, after) = if present {
        (
            None,
            Some(projectile_record(
                id,
                *state.current_sessions.first().unwrap(),
            )),
        )
    } else {
        (
            Some(
                state
                    .residents
                    .projectiles
                    .iter()
                    .find(|record| record.id == id)
                    .unwrap()
                    .clone(),
            ),
            None,
        )
    };
    let mut context = TickContext::for_tick(state, TickBudget::full());
    context
        .stage(RuleEffect::Projectile { before, after })
        .unwrap();
    context.commit_carried();
}

fn projectile_fixture(
    outbox: usize,
    count: u64,
) -> (AuthorityState, Vec<SessionKey>, Vec<domain::ProjectileId>) {
    let (mut state, sessions) = remote_fixture(outbox);
    let ids: Vec<_> = (1..=count)
        .map(|id| domain::ProjectileId::try_new(id).unwrap())
        .collect();
    for id in &ids {
        projectile_presence(&mut state, *id, true);
    }
    (state, sessions, ids)
}

fn projectile_project(state: &mut AuthorityState) -> Vec<RoutedEvent> {
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches.clear();
    state
        .project_tick_publication(0, &outcome)
        .into_iter()
        .filter(|event| {
            matches!(
                event.event(),
                Event::ProjectileSpawn(_)
                    | Event::ProjectileDespawn(_)
                    | Event::ProjectileState(_)
            )
        })
        .collect()
}

fn projectile_members(
    state: &AuthorityState,
    session: SessionKey,
    ids: &[domain::ProjectileId],
) {
    assert_eq!(
        state.session_views[&session].visible_projectiles,
        ids.iter().copied().collect::<BTreeSet<_>>(),
        "projectile membership must reflect complete FIFO-admitted batches"
    );
}

fn projectile_spawn_event(ids: &[domain::ProjectileId]) -> Event {
    Event::ProjectileSpawn(
        domain::ProjectileSpawn::try_new(domain::ProjectileSpawnParts {
            server_tick: 0,
            spawns: ids
                .iter()
                .map(|id| {
                    domain::ProjectileSpawnRecord::new(domain::ProjectileSpawnRecordParts {
                        id: *id,
                        kind: domain::ProjectileKind::Arrow,
                        dimension: Dimension::OVERWORLD,
                        position: FiniteVec3::try_new([0.5, 65.0, 0.5]).unwrap(),
                        velocity: FiniteVec3::try_new([0.25, 0.0, 0.0]).unwrap(),
                    })
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        })
        .unwrap(),
    )
}

fn projectile_initial(
    state: &mut AuthorityState,
    sessions: &[SessionKey],
    ids: &[domain::ProjectileId],
) {
    let events = projectile_project(state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|event| matches!(event.event(), Event::ProjectileSpawn(value) if value.spawns().iter().map(|record| record.id()).collect::<Vec<_>>() == ids)));
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        projectile_members(state, *session, ids);
    }
}

#[test]
fn projectile_admission_projection_then_queued() {
    let (mut state, sessions, ids) = projectile_fixture(512, 1);
    let events = projectile_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| matches!(event.event(), Event::ProjectileSpawn(_)))
    );
    for session in &sessions {
        projectile_members(&state, *session, &[]);
    }
    assert_eq!(projectile_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        projectile_members(&state, *session, &ids);
    }
    let next = projectile_project(&mut state);
    assert_eq!(next.len(), 2);
    assert!(
        next.iter()
            .all(|event| matches!(event.event(), Event::ProjectileState(_)))
    );
}

#[test]
fn projectile_admission_closed_owner_and_peer() {
    let (mut state, sessions, ids) = projectile_fixture(512, 1);
    let (owner, peer) = (sessions[0], sessions[1]);
    state.close_outbox(owner, CloseReason::PeerGone);
    let events = projectile_project(&mut state);
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    projectile_members(&state, owner, &[]);
    projectile_members(&state, peer, &ids);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    let next = projectile_project(&mut state);
    assert!(next.iter().any(
        |event| event.recipient() == EventRecipient::Session(owner.get())
            && matches!(event.event(), Event::ProjectileSpawn(_))
    ));
    assert!(next.iter().any(
        |event| event.recipient() == EventRecipient::Session(peer.get())
            && matches!(event.event(), Event::ProjectileState(_))
    ));
}

#[test]
fn projectile_admission_late_preflight_atomic() {
    let (mut state, sessions, ids) = projectile_fixture(512, 1);
    let events = projectile_project(&mut state);
    let mut refused = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
        projectile_members(&state, *session, &[]);
    }
    assert_eq!(projectile_project(&mut state), events);
    state.publish(publication(events)).unwrap();
    for session in &sessions {
        projectile_members(&state, *session, &ids);
    }
}

#[test]
fn projectile_admission_despawn_preflight_retry() {
    let (mut state, sessions, ids) = projectile_fixture(512, 1);
    projectile_initial(&mut state, &sessions, &ids);
    projectile_presence(&mut state, ids[0], false);
    let events = projectile_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(
        |event| matches!(event.event(), Event::ProjectileDespawn(value) if value.ids() == ids)
    ));
    let mut refused = events.clone();
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        projectile_members(&state, *session, &ids);
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(projectile_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        projectile_members(&state, *session, &[]);
    }
}

#[test]
fn projectile_admission_departure_and_arrival() {
    let (mut state, sessions, ids) = projectile_fixture(512, 2);
    projectile_presence(&mut state, ids[1], false);
    projectile_initial(&mut state, &sessions, &ids[..1]);
    projectile_presence(&mut state, ids[0], false);
    projectile_presence(&mut state, ids[1], true);
    let events = projectile_project(&mut state);
    assert_eq!(events.len(), 4);
    for session in &sessions {
        let owned: Vec<_> = events
            .iter()
            .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
            .map(|event| event.event())
            .collect();
        assert!(
            matches!(owned.as_slice(), [Event::ProjectileDespawn(old), Event::ProjectileSpawn(new)] if old.ids() == &ids[..1] && new.spawns().len() == 1 && new.spawns()[0].id() == ids[1])
        );
        projectile_members(&state, *session, &ids[..1]);
    }
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        projectile_members(&state, *session, &ids[1..]);
    }
    assert!(
        projectile_project(&mut state)
            .iter()
            .all(|event| matches!(event.event(), Event::ProjectileState(_)))
    );
}

#[test]
fn projectile_admission_saturated_prefix_peer() {
    let (mut state, sessions, ids) = projectile_fixture(1, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let prefix = marker_rejection(owner, 1);
    state.publish(publication(vec![prefix.clone()])).unwrap();
    let events = projectile_project(&mut state);
    for session in &sessions {
        projectile_members(&state, *session, &[]);
    }
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(
        state.take_outbox(owner, 512, 2_097_152).unwrap(),
        vec![frame(prefix.event())]
    );
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    projectile_members(&state, peer, &ids);
}

#[test]
fn projectile_admission_maximum_batch_and_packet_preflight() {
    let (mut state, sessions, ids) = projectile_fixture(512, 128);
    let events = projectile_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|event| matches!(event.event(), Event::ProjectileSpawn(value) if value.spawns().len() == 128 && value.spawns()[0].id() == ids[0] && value.spawns()[127].id() == ids[127])));
    for session in &sessions {
        projectile_members(&state, *session, &[]);
    }
    // Domain acceptance permits this complete batch; wire preflight must refuse it atomically.
    let too_many: Vec<_> = (1..=129)
        .map(|id| domain::ProjectileId::try_new(id).unwrap())
        .collect();
    let bad_spawn = projectile_spawn_event(&too_many);
    let bad_despawn = Event::ProjectileDespawn(
        domain::ProjectileDespawn::try_new(domain::ProjectileDespawnParts {
            server_tick: 0,
            ids: too_many.into_boxed_slice(),
        })
        .unwrap(),
    );
    for bad in [bad_spawn, bad_despawn] {
        let mut refused = events.clone();
        refused.push(RoutedEvent::new(
            EventRecipient::Session(sessions[0].get()),
            bad,
        ));
        assert_eq!(
            state.publish(publication(refused)),
            Err(ServerError::InvalidInput { field: "packet" })
        );
        for session in &sessions {
            assert!(
                state
                    .take_outbox(*session, 512, 2_097_152)
                    .unwrap()
                    .is_empty()
            );
            projectile_members(&state, *session, &[]);
        }
    }
    assert_eq!(projectile_project(&mut state), events);
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        projectile_members(&state, *session, &ids);
    }
    for id in &ids {
        projectile_presence(&mut state, *id, false);
    }
    let departures = projectile_project(&mut state);
    assert_eq!(departures.len(), 2);
    assert!(departures.iter().all(
        |event| matches!(event.event(), Event::ProjectileDespawn(value) if value.ids() == ids)
    ));
    for session in &sessions {
        projectile_members(&state, *session, &ids);
    }
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&departures, *session))
        .collect();
    state.publish(publication(departures)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        projectile_members(&state, *session, &[]);
    }
    assert!(projectile_project(&mut state).is_empty());
}

#[test]
fn projectile_admission_targeted_and_broadcast_ownership() {
    let (mut state, sessions, ids) = projectile_fixture(512, 2);
    // Manual frames qualify receipt ownership independently of source actor production.
    let spawn = projectile_spawn_event(&ids);
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Broadcast,
            spawn.clone(),
        )]))
        .unwrap();
    for session in &sessions {
        assert_eq!(
            state.take_outbox(*session, 512, 2_097_152).unwrap(),
            vec![frame(&spawn)]
        );
        projectile_members(&state, *session, &[]);
    }
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Session(sessions[0].get()),
            spawn.clone(),
        )]))
        .unwrap();
    assert_eq!(
        state.take_outbox(sessions[0], 512, 2_097_152).unwrap(),
        vec![frame(&spawn)]
    );
    projectile_members(&state, sessions[0], &ids);
    projectile_members(&state, sessions[1], &[]);
    assert!(
        state
            .take_outbox(sessions[1], 512, 2_097_152)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn projectile_admission_saturated_departure_prefix_peer() {
    let (mut state, sessions, ids) = projectile_fixture(2, 1);
    let (owner, peer) = (sessions[0], sessions[1]);
    projectile_initial(&mut state, &sessions, &ids);
    projectile_presence(&mut state, ids[0], false);
    let next = domain::ProjectileId::try_new(2).unwrap();
    projectile_presence(&mut state, next, true);
    let prefix = marker_rejection(owner, 1);
    state.publish(publication(vec![prefix.clone()])).unwrap();
    let events = projectile_project(&mut state);
    assert_eq!(events.len(), 4);
    for session in &sessions {
        projectile_members(&state, *session, &ids);
    }
    let expected = companion_frames(&events, peer);
    let departure = events
        .iter()
        .find(|event| {
            event.recipient() == EventRecipient::Session(owner.get())
                && matches!(event.event(), Event::ProjectileDespawn(_))
        })
        .unwrap();
    let retained = vec![frame(prefix.event()), frame(departure.event())];
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(state.take_outbox(owner, 512, 2_097_152).unwrap(), retained);
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    projectile_members(&state, peer, &[next]);
    let survivors = projectile_project(&mut state);
    assert_eq!(survivors.len(), 1);
    assert!(
        survivors
            .iter()
            .all(|event| matches!(event.event(), Event::ProjectileState(_)))
    );
}

fn drop_key(id: domain::DropId) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: id.chunk(),
    }
}

fn drop_id(ordinal: usize) -> domain::DropId {
    domain::DropId::try_new(
        0,
        ChunkPos::new((ordinal / 32) as i32, 0),
        (ordinal % 32) as u8,
        1,
    )
    .unwrap()
}

fn drop_value(id: domain::DropId, durability: u16) -> domain::ItemDrop {
    domain::ItemDrop::try_new(domain::ItemDropParts {
        id,
        block_index: 32_775,
        stack: domain::ItemStack::try_new(protocol::ITEM_STONE_PICKAXE, 1, durability).unwrap(),
    })
    .unwrap()
}

fn drop_seed(state: &mut AuthorityState, id: domain::DropId) {
    let mut context = TickContext::for_tick(state, TickBudget::full());
    context.preload_drop(DropRecord {
        id,
        position: FiniteVec3::try_new([id.chunk().x() as f32 * 16.0 + 7.5, 64.5, 0.5]).unwrap(),
        stack: storage::ItemStack {
            item: protocol::ITEM_STONE_PICKAXE,
            count: 1,
            durability: 73,
        },
        pickup_delay: 200,
        age: 0,
    });
    context.commit_carried();
}

fn drop_fixture(
    outbox: usize,
    count: usize,
) -> (AuthorityState, Vec<SessionKey>, Vec<domain::ItemDrop>) {
    let (mut state, sessions) = remote_fixture(outbox);
    if count > 32 {
        let (_, _, _, mut chunk) = state
            .residents
            .ready_snapshot()
            .into_iter()
            .find(|record| record.0 == snapshot_key())
            .unwrap();
        chunk.drops.fill(Default::default());
        let mut context = TickContext::for_tick(&mut state, TickBudget::full());
        context.preload_ready_chunk(
            ReadyChunk::try_new(drop_key(drop_id(32)), 1, 9, chunk).unwrap(),
        );
        context.commit_carried();
    }
    let values: Vec<_> = (0..count)
        .map(|ordinal| drop_value(drop_id(ordinal), 73))
        .collect();
    for value in &values {
        drop_seed(&mut state, value.id());
    }
    (state, sessions, values)
}

fn drop_edit(
    state: &mut AuthorityState,
    id: domain::DropId,
    edit: impl FnOnce(&mut storage::DropSlot),
) {
    // Prepared physical inputs preserve the canonical refresh and existing dirty owner.
    let key = drop_key(id);
    let previous = &state.residents.drops[&key];
    let mut slots = previous.slots;
    let dirty = previous.dirty;
    edit(&mut slots[usize::from(id.slot())]);
    let mut replacement = DropState::new(key, slots);
    replacement.dirty = dirty;
    state.residents.drops.insert(key, replacement);
}

fn drop_remove(state: &mut AuthorityState, id: domain::DropId) {
    drop_edit(state, id, |slot| {
        *slot = storage::DropSlot {
            generation: slot.generation,
            ..Default::default()
        }
    });
    assert_eq!(
        state.residents.drops[&drop_key(id)].slots[usize::from(id.slot())].generation,
        id.generation()
    );
}

fn drop_project(state: &mut AuthorityState) -> Vec<RoutedEvent> {
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches.clear();
    state
        .project_tick_publication(0, &outcome)
        .into_iter()
        .filter(|event| {
            matches!(
                event.event(),
                Event::ItemDropUpserts(_) | Event::ItemDropRemoves(_)
            )
        })
        .collect()
}

fn drop_book(state: &AuthorityState, session: SessionKey, values: &[domain::ItemDrop]) {
    assert_eq!(
        state.session_views[&session].visible_drops,
        values
            .iter()
            .map(|value| (value.id(), *value))
            .collect::<BTreeMap<_, _>>(),
        "complete drop values must reflect actual FIFO admission"
    );
}

fn drop_upserts(values: &[domain::ItemDrop]) -> Event {
    Event::ItemDropUpserts(
        domain::ItemDropUpserts::try_new(domain::ItemDropUpsertsParts {
            server_tick: 0,
            drops: values.to_vec().into_boxed_slice(),
        })
        .unwrap(),
    )
}

fn drop_removes(values: &[domain::ItemDrop]) -> Event {
    Event::ItemDropRemoves(
        domain::ItemDropRemoves::try_new(domain::ItemDropRemovesParts {
            server_tick: 0,
            ids: values
                .iter()
                .map(|value| value.id())
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        })
        .unwrap(),
    )
}

fn drop_queue(
    state: &mut AuthorityState,
    sessions: &[SessionKey],
    events: Vec<RoutedEvent>,
    values: &[domain::ItemDrop],
) {
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
        drop_book(state, *session, values);
    }
}

fn drop_initial(
    state: &mut AuthorityState,
    sessions: &[SessionKey],
    values: &[domain::ItemDrop],
) {
    let events = drop_project(state);
    assert_eq!(events.len(), sessions.len());
    assert!(
        events
            .iter()
            .all(|event| event.event() == &drop_upserts(values))
    );
    drop_queue(state, sessions, events, values);
    assert!(drop_project(state).is_empty());
}

#[test]
fn drop_admission_projection_then_queued() {
    let (mut state, sessions, values) = drop_fixture(512, 2);
    let events = drop_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| event.event() == &drop_upserts(&values))
    );
    for session in &sessions {
        drop_book(&state, *session, &[]);
    }
    assert_eq!(drop_project(&mut state), events);
    drop_queue(&mut state, &sessions, events, &values);
    assert!(drop_project(&mut state).is_empty());
}

#[test]
fn drop_admission_closed_owner_and_peer() {
    let (mut state, sessions, values) = drop_fixture(512, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    state.close_outbox(owner, CloseReason::PeerGone);
    let events = drop_project(&mut state);
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    drop_book(&state, owner, &[]);
    drop_book(&state, peer, &values);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    let next = drop_project(&mut state);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].recipient(), EventRecipient::Session(owner.get()));
    assert_eq!(next[0].event(), &drop_upserts(&values));
}

#[test]
fn drop_admission_durability_change_and_counter_quiet() {
    let (mut state, sessions, values) = drop_fixture(512, 1);
    drop_initial(&mut state, &sessions, &values);
    drop_edit(&mut state, values[0].id(), |slot| {
        slot.age_ticks = 1;
        slot.pickup_delay_ticks = 199;
    });
    assert!(drop_project(&mut state).is_empty());
    drop_edit(&mut state, values[0].id(), |slot| {
        slot.stack.durability = 72
    });
    let changed = [drop_value(values[0].id(), 72)];
    let events = drop_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| event.event() == &drop_upserts(&changed))
    );
    for session in &sessions {
        drop_book(&state, *session, &values);
    }
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    let mut refused = events.clone();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        drop_book(&state, *session, &values);
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(drop_project(&mut state), events);
    drop_queue(&mut state, &sessions, events, &changed);
    assert!(drop_project(&mut state).is_empty());
}

#[test]
fn drop_admission_late_preflight_atomic() {
    let (mut state, sessions, values) = drop_fixture(512, 2);
    let events = drop_project(&mut state);
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    let mut refused = events.clone();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    for session in &sessions {
        drop_book(&state, *session, &[]);
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(drop_project(&mut state), events);
    drop_queue(&mut state, &sessions, events, &values);
}

#[test]
fn drop_admission_removal_preflight_retry() {
    let (mut state, sessions, values) = drop_fixture(512, 2);
    drop_initial(&mut state, &sessions, &values);
    for value in &values {
        drop_remove(&mut state, value.id());
    }
    let events = drop_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| event.event() == &drop_removes(&values))
    );
    for session in &sessions {
        drop_book(&state, *session, &values);
    }
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    let mut refused = events.clone();
    refused.push(marker_rejection(unknown, 1));
    assert_eq!(
        state.publish(publication(refused)),
        Err(ServerError::StaleSession { session: unknown })
    );
    assert_eq!(drop_project(&mut state), events);
    drop_queue(&mut state, &sessions, events, &[]);
    assert!(drop_project(&mut state).is_empty());
}

fn drop_replacement(state: &mut AuthorityState, old: domain::ItemDrop) -> domain::ItemDrop {
    drop_remove(state, old.id());
    let next = drop_value(drop_id(1), 73);
    drop_seed(state, next.id());
    next
}

#[test]
fn drop_admission_removes_before_new_upserts() {
    let (mut state, sessions, values) = drop_fixture(512, 1);
    drop_initial(&mut state, &sessions, &values);
    let next = drop_replacement(&mut state, values[0]);
    let events = drop_project(&mut state);
    assert_eq!(events.len(), 4);
    for session in &sessions {
        let owned: Vec<_> = events
            .iter()
            .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
            .map(|event| event.event())
            .collect();
        assert_eq!(owned, vec![&drop_removes(&values), &drop_upserts(&[next])]);
        drop_book(&state, *session, &values);
    }
    drop_queue(&mut state, &sessions, events, &[next]);
    assert!(drop_project(&mut state).is_empty());
}

#[test]
fn drop_admission_saturated_prefix_peer() {
    let (mut state, sessions, values) = drop_fixture(1, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let prefix = marker_rejection(owner, 1);
    state.publish(publication(vec![prefix.clone()])).unwrap();
    let events = drop_project(&mut state);
    for session in &sessions {
        drop_book(&state, *session, &[]);
    }
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(
        state.take_outbox(owner, 512, 2_097_152).unwrap(),
        vec![frame(prefix.event())]
    );
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    drop_book(&state, peer, &values);
    assert!(drop_project(&mut state).is_empty());
}

#[test]
fn drop_admission_saturated_removal_prefix_peer() {
    let (mut state, sessions, values) = drop_fixture(2, 1);
    let (owner, peer) = (sessions[0], sessions[1]);
    drop_initial(&mut state, &sessions, &values);
    let next = drop_replacement(&mut state, values[0]);
    let prefix = marker_rejection(owner, 1);
    state.publish(publication(vec![prefix.clone()])).unwrap();
    let events = drop_project(&mut state);
    assert_eq!(events.len(), 4);
    for session in &sessions {
        drop_book(&state, *session, &values);
    }
    let expected = companion_frames(&events, peer);
    let departure = events
        .iter()
        .find(|event| {
            event.recipient() == EventRecipient::Session(owner.get())
                && matches!(event.event(), Event::ItemDropRemoves(_))
        })
        .unwrap();
    let retained = vec![frame(prefix.event()), frame(departure.event())];
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(state.take_outbox(owner, 512, 2_097_152).unwrap(), retained);
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    drop_book(&state, peer, &[next]);
    assert!(drop_project(&mut state).is_empty());
}

#[test]
fn drop_admission_maximum_batch_and_packet_preflight() {
    let (mut state, sessions, values) = drop_fixture(512, 32);
    let events = drop_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| event.event() == &drop_upserts(&values))
    );
    for session in &sessions {
        drop_book(&state, *session, &[]);
    }
    let mut oversized = values.clone();
    oversized.push(drop_value(drop_id(32), 73));
    for invalid in [drop_upserts(&oversized), drop_removes(&oversized)] {
        let mut refused = events.clone();
        refused.push(RoutedEvent::new(
            EventRecipient::Session(sessions[0].get()),
            invalid,
        ));
        assert_eq!(
            state.publish(publication(refused)),
            Err(ServerError::InvalidInput { field: "packet" })
        );
        for session in &sessions {
            drop_book(&state, *session, &[]);
            assert!(
                state
                    .take_outbox(*session, 512, 2_097_152)
                    .unwrap()
                    .is_empty()
            );
        }
    }
    assert_eq!(drop_project(&mut state), events);
    drop_queue(&mut state, &sessions, events, &values);
    for value in &values {
        drop_remove(&mut state, value.id());
    }
    let events = drop_project(&mut state);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| event.event() == &drop_removes(&values))
    );
    for session in &sessions {
        drop_book(&state, *session, &values);
    }
    drop_queue(&mut state, &sessions, events, &[]);
    assert!(drop_project(&mut state).is_empty());
}

#[test]
fn drop_admission_targeted_and_broadcast_ownership() {
    let (mut state, sessions, values) = drop_fixture(512, 2);
    // Manual frames qualify receipt ownership separately from physical production.
    let event = drop_upserts(&values);
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Broadcast,
            event.clone(),
        )]))
        .unwrap();
    for session in &sessions {
        drop_book(&state, *session, &[]);
        assert_eq!(
            state.take_outbox(*session, 512, 2_097_152).unwrap(),
            vec![frame(&event)]
        );
    }
    state
        .publish(publication(vec![RoutedEvent::new(
            EventRecipient::Session(sessions[0].get()),
            event.clone(),
        )]))
        .unwrap();
    drop_book(&state, sessions[0], &values);
    drop_book(&state, sessions[1], &[]);
    assert_eq!(
        state.take_outbox(sessions[0], 512, 2_097_152).unwrap(),
        vec![frame(&event)]
    );
    assert!(
        state
            .take_outbox(sessions[1], 512, 2_097_152)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn drop_admission_two_batches_saturated_prefix_peer() {
    let (mut state, sessions, values) = drop_fixture(2, 33);
    let (owner, peer) = (sessions[0], sessions[1]);
    let second = drop_key(drop_id(32));
    for session in &sessions {
        assert!(
            !state.session_views[session]
                .chunks
                .get(&second)
                .is_some_and(|entry| entry.snapshot_sent)
        );
    }
    let prefix = marker_rejection(owner, 1);
    state.publish(publication(vec![prefix.clone()])).unwrap();
    let events = drop_project(&mut state);
    assert_eq!(events.len(), 4);
    for session in &sessions {
        let owned: Vec<_> = events
            .iter()
            .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
            .map(|event| event.event())
            .collect();
        assert_eq!(
            owned,
            vec![&drop_upserts(&values[..32]), &drop_upserts(&values[32..])]
        );
        drop_book(&state, *session, &[]);
    }
    let expected = companion_frames(&events, peer);
    let first = events
        .iter()
        .find(|event| event.recipient() == EventRecipient::Session(owner.get()))
        .unwrap();
    let retained = vec![frame(prefix.event()), frame(first.event())];
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(state.take_outbox(owner, 512, 2_097_152).unwrap(), retained);
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    drop_book(&state, peer, &values);
    assert!(drop_project(&mut state).is_empty());
}

fn far_drop_projection(chunk: ChunkPos, block_index: u32) {
    let (mut state, sessions) = remote_fixture(512);
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: chunk,
    };
    let (_, _, _, mut body) = state
        .residents
        .ready_snapshot()
        .into_iter()
        .find(|record| record.0 == snapshot_key())
        .unwrap();
    body.drops[0] = storage::DropSlot {
        generation: 1,
        active: true,
        stack: storage::ItemStack {
            item: protocol::ITEM_STONE_PICKAXE,
            count: 1,
            durability: 73,
        },
        block_index,
        age_ticks: 9,
        pickup_delay_ticks: 191,
    };
    let actors: Vec<_> = sessions
        .iter()
        .map(|session| {
            let mut actor = state
                .residents
                .actors
                .iter()
                .find(|actor| actor.key == ActorKey::Player(*session))
                .unwrap()
                .clone();
            // Prepared far geometry qualifies physical publication without a movement producer.
            actor.motion = MotionState::new(domain::MotionStateParts {
                position: FiniteVec3::try_new([
                    chunk.x() as f32 * 16.0,
                    65.0,
                    chunk.z() as f32 * 16.0,
                ])
                .unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground: true,
            });
            actor
        })
        .collect();
    let mut context = TickContext::for_tick(&mut state, TickBudget::full());
    context.preload_ready_chunk(ReadyChunk::try_new(key, 1, 9, body).unwrap());
    for actor in actors {
        context.stage(RuleEffect::Actor(actor)).unwrap();
    }
    context.commit_carried();
    drop(context);
    let records = state.residents.drop_records();
    assert_eq!(records.len(), 1);
    let center = records[0].position.get();
    let rounded = domain::chunk_block_index(BlockPos::new(
        center[0].floor() as i32,
        center[1].floor() as i32,
        center[2].floor() as i32,
    ));
    assert_ne!(
        rounded, block_index,
        "fixture must expose the lossy center round trip"
    );
    let before = state
        .residents
        .ready_snapshot()
        .into_iter()
        .find(|record| record.0 == key)
        .unwrap()
        .3
        .drops;
    let expected = domain::ItemDrop::try_new(domain::ItemDropParts {
        id: domain::DropId::try_new(0, chunk, 0, 1).unwrap(),
        block_index,
        stack: domain::ItemStack::try_new(protocol::ITEM_STONE_PICKAXE, 1, 73).unwrap(),
    })
    .unwrap();
    let events = drop_project(&mut state);
    assert_eq!(events.len(), 2);
    for event in &events {
        assert_eq!(
            event.event(),
            &drop_upserts(&[expected]),
            "publication must copy the authoritative integer cell"
        );
    }
    for session in &sessions {
        drop_book(&state, *session, &[]);
    }
    drop_queue(&mut state, &sessions, events, &[expected]);
    assert!(drop_project(&mut state).is_empty());
    assert_eq!(
        state.residents.drop_records(),
        records,
        "publication must not alter numerical centers or lifecycle counters"
    );
    assert_eq!(
        state
            .residents
            .ready_snapshot()
            .into_iter()
            .find(|record| record.0 == key)
            .unwrap()
            .3
            .drops,
        before
    );
}

#[test]
fn drop_physical_index_far_x() {
    far_drop_projection(ChunkPos::new(1_048_576, 0), 128 * 256 + 1);
}

#[test]
fn drop_physical_index_far_z() {
    far_drop_projection(ChunkPos::new(0, 1_048_576), 128 * 256 + 16);
}

#[test]
fn drop_physical_index_far_xz() {
    far_drop_projection(ChunkPos::new(1_048_576, 1_048_576), 128 * 256 + 17);
}
fn selection_key(x: i32, z: i32) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(x, z),
    }
}

fn selection_limits(state: &mut AuthorityState, chunks: usize, bytes: usize) {
    // Prepared limits qualify the selection consumer, not a configuration loader.
    let previous = state.limits;
    state.limits = ServerLimits::try_new(
        previous.max_players(),
        previous.queued_commands(),
        previous.session_outbox(),
        previous.ready_chunk_results(),
        chunks,
        bytes,
    )
    .unwrap()
    .with_view_radius(previous.view_radius());
}

fn selection_ready(state: &mut AuthorityState, keys: &[ChunkKey], large: Option<ChunkKey>) {
    let (_, _, _, body) = state
        .residents
        .ready_snapshot()
        .into_iter()
        .find(|record| record.0 == snapshot_key())
        .unwrap();
    let mut context = TickContext::for_tick(state, TickBudget::full());
    for key in keys {
        let mut prepared = body.clone();
        if Some(*key) == large {
            // An unchanged loaded indexed section has a hand-counted payload charge.
            let mut words = vec![0; 256];
            words[0] = 1;
            prepared.sections[0] = storage::ContainerSnapshot {
                kind: storage::StorageKind::Indexed,
                bits: 4,
                single: 0,
                palette: vec![0, 1],
                packed: words,
            };
        }
        context.preload_ready_chunk(ReadyChunk::try_new(*key, 1, 9, prepared).unwrap());
    }
    context.commit_carried();
}

fn selection_project(
    state: &mut AuthorityState,
    resyncs: &[(SessionKey, ChunkKey)],
) -> Vec<RoutedEvent> {
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches.clear();
    outcome.resyncs = resyncs
        .iter()
        .map(|(session, key)| (*session, key.dimension, key.pos))
        .collect();
    state
        .project_tick_publication(0, &outcome)
        .into_iter()
        .filter(|event| matches!(event.event(), Event::ChunkSnapshot(_)))
        .collect()
}

fn selection_keys(events: &[RoutedEvent], session: SessionKey) -> Vec<ChunkKey> {
    events
        .iter()
        .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
        .map(|event| {
            let Event::ChunkSnapshot(snapshot) = event.event() else {
                panic!("snapshot event")
            };
            assert_eq!(snapshot.revision(), 9);
            ChunkKey {
                dimension: snapshot.dimension(),
                pos: snapshot.chunk(),
            }
        })
        .collect()
}

fn selection_unsent(state: &AuthorityState, session: SessionKey, keys: &[ChunkKey]) {
    for key in keys {
        let entry = state.session_views[&session].chunks[key];
        assert!(
            !entry.snapshot_sent,
            "selection must not certify queued history"
        );
        assert_eq!(entry.last_revision, 0);
    }
}

fn selection_queue(
    state: &mut AuthorityState,
    events: Vec<RoutedEvent>,
    sessions: &[SessionKey],
) {
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| {
            (
                *session,
                companion_frames(&events, *session),
                selection_keys(&events, *session),
            )
        })
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames, keys) in expected {
        assert_eq!(state.take_outbox(session, 512, 2_097_152).unwrap(), frames);
        for key in keys {
            let entry = state.session_views[&session].chunks[&key];
            assert!(entry.snapshot_sent);
            assert_eq!(entry.last_revision, 9);
            assert!(!entry.resync_queued);
        }
    }
}

#[test]
fn snapshot_selection_count_distance_and_queued_continuation() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let keys = [
        selection_key(0, 0),
        selection_key(-1, 0),
        selection_key(1, 0),
        selection_key(2, 0),
    ];
    selection_ready(&mut state, &keys[1..], None);
    selection_limits(&mut state, 1, 1_048_576);
    for (index, key) in keys.iter().enumerate() {
        let events = selection_project(&mut state, &[]);
        assert_eq!(
            selection_keys(&events, owner),
            [*key],
            "count and distance select one pending column"
        );
        selection_unsent(&state, owner, &keys[index..]);
        assert_eq!(selection_project(&mut state, &[]), events);
        selection_queue(&mut state, events, &sessions);
    }
    assert!(selection_project(&mut state, &[]).is_empty());
}

#[test]
fn snapshot_selection_resync_priority_and_distance() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let (far, near, ordinary) = (
        selection_key(-2, 0),
        selection_key(1, 0),
        selection_key(0, 1),
    );
    selection_ready(&mut state, &[far, near], None);
    let initial = selection_project(&mut state, &[]);
    selection_queue(&mut state, initial, &sessions);
    selection_ready(&mut state, &[ordinary], None);
    selection_limits(&mut state, 2, 1_048_576);
    let events = selection_project(&mut state, &[(owner, far), (owner, near)]);
    assert_eq!(
        selection_keys(&events, owner),
        [near, far],
        "resync priority precedes nearer ordinary work"
    );
    selection_unsent(&state, owner, &[ordinary]);
    for key in [near, far] {
        assert!(state.session_views[&owner].chunks[&key].resync_queued);
    }
    assert_eq!(selection_project(&mut state, &[]), events);
    selection_queue(&mut state, events, &sessions);
    let next = selection_project(&mut state, &[]);
    assert_eq!(selection_keys(&next, owner), [ordinary]);
    selection_queue(&mut state, next, &sessions);
    assert!(selection_project(&mut state, &[]).is_empty());
}

#[test]
fn snapshot_selection_section_bytes_exact_boundary() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let keys = [
        selection_key(0, 0),
        selection_key(1, 0),
        selection_key(2, 0),
    ];
    selection_ready(&mut state, &keys[1..], None);
    for key in keys {
        assert_eq!(
            state.residents.ready[&key]
                .capture(None, None)
                .network_snapshot()
                .unwrap()
                .1,
            48
        );
    }
    selection_limits(&mut state, 64, 96);
    let events = selection_project(&mut state, &[]);
    assert_eq!(
        selection_keys(&events, owner),
        keys[..2],
        "two section payloads exactly fill the byte budget"
    );
    assert!(events.iter().all(|event| frame(event.event()).len() > 48));
    selection_unsent(&state, owner, &keys);
    selection_queue(&mut state, events, &sessions);
    let next = selection_project(&mut state, &[]);
    assert_eq!(selection_keys(&next, owner), keys[2..]);
    selection_queue(&mut state, next, &sessions);
    assert!(selection_project(&mut state, &[]).is_empty());
}

#[test]
fn snapshot_selection_oversized_first_progress() {
    for bytes in [0, 1] {
        let (mut state, sessions) = snapshot_fixture(512, 1);
        let owner = sessions[0];
        let keys = [
            selection_key(0, 0),
            selection_key(1, 0),
            selection_key(2, 0),
        ];
        selection_ready(&mut state, &keys[1..], None);
        selection_limits(&mut state, 64, bytes);
        for (index, key) in keys.iter().enumerate() {
            let events = selection_project(&mut state, &[]);
            assert_eq!(
                selection_keys(&events, owner),
                [*key],
                "one oversized first snapshot makes progress"
            );
            selection_unsent(&state, owner, &keys[index..]);
            selection_queue(&mut state, events, &sessions);
        }
        assert!(selection_project(&mut state, &[]).is_empty());
    }
}

#[test]
fn snapshot_selection_later_oversize_stops_without_skipping() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let keys = [
        selection_key(0, 0),
        selection_key(1, 0),
        selection_key(2, 0),
    ];
    selection_ready(&mut state, &keys[1..], Some(keys[1]));
    assert_eq!(
        state.residents.ready[&keys[1]]
            .capture(None, None)
            .network_snapshot()
            .unwrap()
            .1,
        2098
    );
    selection_limits(&mut state, 64, 96);
    for (index, key) in keys.iter().enumerate() {
        let events = selection_project(&mut state, &[]);
        assert_eq!(
            selection_keys(&events, owner),
            [*key],
            "the next oversized candidate stops the ordered pass"
        );
        selection_unsent(&state, owner, &keys[index..]);
        selection_queue(&mut state, events, &sessions);
    }
    assert!(selection_project(&mut state, &[]).is_empty());
}

#[test]
fn snapshot_selection_unavailable_costs_nothing() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let missing = selection_key(-1, 0);
    let keys = [selection_key(0, 0), selection_key(1, 0)];
    selection_ready(&mut state, &keys[1..], None);
    // A retained desired flag qualifies unavailable capture cleanup without a producer claim.
    state
        .session_views
        .entry(owner)
        .or_default()
        .chunks
        .entry(missing)
        .or_default()
        .resync_queued = true;
    selection_limits(&mut state, 1, 1_048_576);
    let events = selection_project(&mut state, &[]);
    assert_eq!(selection_keys(&events, owner), keys[..1]);
    assert!(!state.session_views[&owner].chunks[&missing].resync_queued);
    selection_unsent(&state, owner, &keys);
    selection_queue(&mut state, events, &sessions);
    let next = selection_project(&mut state, &[]);
    assert_eq!(selection_keys(&next, owner), keys[1..]);
}

#[test]
fn snapshot_selection_zero_chunk_limit_retains_desire() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let keys = [selection_key(0, 0), selection_key(1, 0)];
    selection_ready(&mut state, &keys[1..], None);
    selection_limits(&mut state, 0, 1_048_576);
    let events = selection_project(&mut state, &[(owner, keys[0])]);
    assert!(events.is_empty(), "zero chunk budget selects no frames");
    selection_unsent(&state, owner, &keys);
    assert!(state.session_views[&owner].chunks[&keys[0]].resync_queued);
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    selection_limits(&mut state, 1, 1_048_576);
    let next = selection_project(&mut state, &[]);
    assert_eq!(selection_keys(&next, owner), keys[..1]);
    selection_queue(&mut state, next, &sessions);
    selection_unsent(&state, owner, &keys[1..]);
}

#[test]
fn snapshot_selection_closed_receiver_keeps_peer_budget() {
    let (mut state, sessions) = snapshot_fixture(512, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    let keys = [selection_key(0, 0), selection_key(1, 0)];
    selection_ready(&mut state, &keys[1..], None);
    selection_limits(&mut state, 1, 1_048_576);
    state.close_outbox(owner, CloseReason::PeerGone);
    let events = selection_project(&mut state, &[]);
    for session in &sessions {
        assert_eq!(selection_keys(&events, *session), keys[..1]);
        selection_unsent(&state, *session, &keys);
    }
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    selection_unsent(&state, owner, &keys);
    assert!(state.session_views[&peer].chunks[&keys[0]].snapshot_sent);
    selection_unsent(&state, peer, &keys[1..]);
    let retry = selection_project(&mut state, &[]);
    assert_eq!(selection_keys(&retry, owner), keys[..1]);
    assert_eq!(selection_keys(&retry, peer), keys[1..]);
    let expected = companion_frames(&retry, peer);
    state.publish(publication(retry)).unwrap();
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    assert!(state.session_views[&peer].chunks[&keys[1]].snapshot_sent);
    selection_unsent(&state, owner, &keys);
}

#[derive(Clone, Copy, Debug)]
enum FootFamily {
    Remote,
    Companion,
    Hostile,
    Passive,
    Projectile,
}

fn foot_fixture(family: FootFamily) -> (AuthorityState, Vec<SessionKey>, Option<ActorKey>) {
    match family {
        FootFamily::Remote => {
            let (state, sessions) = remote_fixture(512);
            let key = ActorKey::Player(sessions[1]);
            (state, sessions, Some(key))
        }
        FootFamily::Companion => {
            let (state, sessions, ids) = companion_fixture(512, 1);
            (state, sessions, Some(ActorKey::Companion(ids[0])))
        }
        FootFamily::Hostile => {
            let (state, sessions, ids) = hostile_fixture(512, 1);
            (state, sessions, Some(ActorKey::Hostile(ids[0])))
        }
        FootFamily::Passive => {
            let (state, sessions, ids) = passive_fixture(512, 1);
            (state, sessions, Some(ActorKey::Passive(ids[0])))
        }
        FootFamily::Projectile => {
            let (state, sessions, _) = projectile_fixture(512, 1);
            (state, sessions, None)
        }
    }
}

fn foot_move(state: &mut AuthorityState, key: Option<ActorKey>) {
    // Prepared motion qualifies the publication consumer independently of native movement.
    let position = FiniteVec3::try_new([16.5, 65.0, 0.5]).unwrap();
    let effect = if let Some(key) = key {
        let mut actor = state
            .residents
            .actors
            .iter()
            .find(|actor| actor.key == key)
            .unwrap()
            .clone();
        actor.motion = MotionState::new(domain::MotionStateParts {
            position,
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        });
        RuleEffect::Actor(actor)
    } else {
        let before = state.residents.projectiles[0].clone();
        let mut after = before.clone();
        after.position = position;
        RuleEffect::Projectile {
            before: Some(before),
            after: Some(after),
        }
    };
    let mut context = TickContext::for_tick(state, TickBudget::full());
    context.stage(effect).unwrap();
    context.commit_carried();
}

fn foot_project(state: &mut AuthorityState) -> Vec<RoutedEvent> {
    let mut outcome = prepared_delta(vec![]);
    outcome.block_batches.clear();
    state.project_tick_publication(0, &outcome)
}

fn foot_queue(state: &mut AuthorityState, sessions: &[SessionKey], events: Vec<RoutedEvent>) {
    let expected: Vec<_> = sessions
        .iter()
        .map(|session| companion_frames(&events, *session))
        .collect();
    state.publish(publication(events)).unwrap();
    for (session, frames) in sessions.iter().zip(expected) {
        assert_eq!(state.take_outbox(*session, 512, 2_097_152).unwrap(), frames);
    }
}

fn foot_members(state: &AuthorityState, session: SessionKey, family: FootFamily) -> usize {
    let view = &state.session_views[&session];
    match family {
        FootFamily::Remote => view.visible_remotes.len(),
        FootFamily::Companion => view.visible_companions.len(),
        FootFamily::Hostile => view.visible_hostiles.len(),
        FootFamily::Passive => view.visible_passives.len(),
        FootFamily::Projectile => view.visible_projectiles.len(),
    }
}

fn foot_order(
    events: &[RoutedEvent],
    session: SessionKey,
    family: FootFamily,
) -> Vec<&'static str> {
    // Only assertion classification is filtered; publication always receives the whole vector.
    events
        .iter()
        .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
        .filter_map(|event| match (family, event.event()) {
            (_, Event::ChunkSnapshot(snapshot)) if snapshot.chunk() == ChunkPos::new(1, 0) => {
                Some("snapshot")
            }
            (FootFamily::Remote, Event::RemotePlayerSpawn(_))
            | (FootFamily::Companion, Event::CompanionSpawn(_))
            | (FootFamily::Hostile, Event::HostileSpawn(_))
            | (FootFamily::Passive, Event::PassiveSpawn(_))
            | (FootFamily::Projectile, Event::ProjectileSpawn(_)) => Some("spawn"),
            (FootFamily::Remote, Event::RemotePlayerDespawn(_))
            | (FootFamily::Companion, Event::CompanionDespawn(_))
            | (FootFamily::Hostile, Event::HostileDespawn(_))
            | (FootFamily::Passive, Event::PassiveDespawn(_))
            | (FootFamily::Projectile, Event::ProjectileDespawn(_)) => Some("despawn"),
            (FootFamily::Remote, Event::RemotePlayerStates(_))
            | (FootFamily::Companion, Event::CompanionStates(_))
            | (FootFamily::Hostile, Event::HostileState(_))
            | (FootFamily::Passive, Event::PassiveState(_))
            | (FootFamily::Projectile, Event::ProjectileState(_)) => Some("state"),
            _ => None,
        })
        .collect()
}

fn foot_waits(family: FootFamily) {
    let (mut state, sessions, key) = foot_fixture(family);
    let (owner, peer) = (sessions[0], sessions[1]);
    let target = selection_key(1, 0);
    selection_ready(&mut state, &[target], None);
    foot_move(&mut state, key);
    selection_limits(&mut state, 0, 1_048_576);
    let events = foot_project(&mut state);
    assert_eq!(
        foot_order(&events, owner, family),
        Vec::<&str>::new(),
        "Ready alone must not reveal an unsent foot"
    );
    foot_queue(&mut state, &sessions, events);
    assert_eq!(foot_members(&state, owner, family), 0);
    selection_unsent(&state, owner, &[target]);
    selection_limits(&mut state, 1, 1_048_576);
    let events = foot_project(&mut state);
    assert_eq!(foot_order(&events, owner, family), ["snapshot", "spawn"]);
    assert_eq!(foot_members(&state, owner, family), 0);
    selection_unsent(&state, owner, &[target]);
    let mut invalid = events.clone();
    invalid.push(marker_rejection(
        SessionKey::from_raw(u64::MAX).unwrap(),
        21,
    ));
    assert!(matches!(
        state.publish(publication(invalid)),
        Err(ServerError::StaleSession { .. })
    ));
    for session in &sessions {
        assert!(
            state
                .take_outbox(*session, 512, 2_097_152)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(foot_members(&state, owner, family), 0);
    selection_unsent(&state, owner, &[target]);
    assert_eq!(foot_project(&mut state), events);
    state.close_outbox(owner, CloseReason::PeerGone);
    let expected = companion_frames(&events, peer);
    state.publish(publication(events.clone())).unwrap();
    assert!(state.take_outbox(owner, 512, 2_097_152).unwrap().is_empty());
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    assert!(state.session_views[&peer].chunks[&target].snapshot_sent);
    assert_eq!(foot_members(&state, owner, family), 0);
    selection_unsent(&state, owner, &[target]);
    assert_eq!(
        foot_order(&foot_project(&mut state), owner, family),
        ["snapshot", "spawn"]
    );
    if !matches!(family, FootFamily::Remote) {
        assert_eq!(foot_members(&state, peer, family), 1);
    }
}

#[test]
fn actor_foot_remote_waits_for_snapshot() {
    foot_waits(FootFamily::Remote);
}
#[test]
fn actor_foot_companion_waits_for_snapshot() {
    foot_waits(FootFamily::Companion);
}
#[test]
fn actor_foot_hostile_waits_for_snapshot() {
    foot_waits(FootFamily::Hostile);
}
#[test]
fn actor_foot_passive_waits_for_snapshot() {
    foot_waits(FootFamily::Passive);
}
#[test]
fn actor_foot_projectile_waits_for_snapshot() {
    foot_waits(FootFamily::Projectile);
}

fn foot_reappears(family: FootFamily, delayed: bool) {
    let (mut state, sessions, key) = foot_fixture(family);
    let owner = sessions[0];
    let initial = foot_project(&mut state);
    foot_queue(&mut state, &sessions, initial);
    assert_eq!(foot_members(&state, owner, family), 1);
    selection_ready(&mut state, &[selection_key(1, 0)], None);
    foot_move(&mut state, key);
    selection_limits(&mut state, usize::from(!delayed), 1_048_576);
    let events = foot_project(&mut state);
    let want = if delayed {
        vec!["despawn"]
    } else {
        vec!["despawn", "snapshot", "spawn"]
    };
    assert_eq!(foot_order(&events, owner, family), want);
    assert_eq!(
        foot_members(&state, owner, family),
        1,
        "projection cannot remove admitted membership"
    );
    let retry = foot_project(&mut state);
    assert_eq!(
        companion_frames(&retry, owner),
        companion_frames(&events, owner)
    );
    foot_queue(&mut state, &sessions, events);
    assert_eq!(foot_members(&state, owner, family), usize::from(!delayed));
    if delayed {
        selection_limits(&mut state, 1, 1_048_576);
        let events = foot_project(&mut state);
        assert_eq!(foot_order(&events, owner, family), ["snapshot", "spawn"]);
        foot_queue(&mut state, &sessions, events);
        assert_eq!(foot_members(&state, owner, family), 1);
    }
    assert_eq!(
        foot_order(&foot_project(&mut state), owner, family),
        ["state"]
    );
}

#[test]
fn actor_foot_remote_reappears_after_snapshot() {
    foot_reappears(FootFamily::Remote, false);
}
#[test]
fn actor_foot_companion_reappears_after_snapshot() {
    foot_reappears(FootFamily::Companion, false);
}
#[test]
fn actor_foot_remote_departure_waits_for_later_snapshot() {
    foot_reappears(FootFamily::Remote, true);
}
#[test]
fn actor_foot_companion_departure_waits_for_later_snapshot() {
    foot_reappears(FootFamily::Companion, true);
}

#[test]
fn actor_foot_saturated_departure_prefix_peer() {
    let family = FootFamily::Companion;
    let (mut state, sessions, key) = foot_fixture(family);
    let (owner, peer) = (sessions[0], sessions[1]);
    let initial = foot_project(&mut state);
    foot_queue(&mut state, &sessions, initial);
    selection_ready(&mut state, &[selection_key(1, 0)], None);
    foot_move(&mut state, key);
    selection_limits(&mut state, 1, 1_048_576);
    let previous = state.limits;
    // Prepared legal capacity isolates FIFO prefix failure from transport scheduling.
    state.limits = ServerLimits::try_new(
        previous.max_players(),
        previous.queued_commands(),
        16,
        previous.ready_chunk_results(),
        previous.snapshot_chunks(),
        previous.snapshot_bytes(),
    )
    .unwrap()
    .with_view_radius(previous.view_radius());
    let markers: Vec<_> = (1..=15).map(|seq| marker_rejection(owner, seq)).collect();
    let mut retained: Vec<_> = markers.iter().map(|event| frame(event.event())).collect();
    state.publish(publication(markers)).unwrap();
    let events = foot_project(&mut state);
    for session in &sessions {
        assert_eq!(
            foot_order(&events, *session, family),
            ["despawn", "snapshot", "spawn"]
        );
    }
    retained.push(frame(
        events
            .iter()
            .find(|event| event.recipient() == EventRecipient::Session(owner.get()))
            .unwrap()
            .event(),
    ));
    let expected = companion_frames(&events, peer);
    state.publish(publication(events)).unwrap();
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    assert_eq!(state.take_outbox(owner, 512, 2_097_152).unwrap(), retained);
    assert_eq!(state.take_outbox(peer, 512, 2_097_152).unwrap(), expected);
    assert!(state.session_views[&peer].chunks[&selection_key(1, 0)].snapshot_sent);
    assert_eq!(foot_members(&state, peer, family), 1);
    assert_eq!(
        foot_order(&foot_project(&mut state), peer, family),
        ["state"]
    );
}

#[test]
fn actor_foot_admitted_does_not_require_global_ready() {
    let (mut state, sessions, _) = foot_fixture(FootFamily::Remote);
    let initial = foot_project(&mut state);
    foot_queue(&mut state, &sessions, initial);
    // Prepared Active geometry removal does not model the native recovery producer.
    assert!(state.residents.ready.remove(&snapshot_key()).is_some());
    selection_limits(&mut state, 0, 1_048_576);
    let events = foot_project(&mut state);
    assert_eq!(
        foot_order(&events, sessions[0], FootFamily::Remote),
        ["state"]
    );
    foot_queue(&mut state, &sessions, events);
    remote_member(&state, sessions[0], sessions[1]);
}

#[test]
fn actor_foot_drops_keep_physical_policy() {
    let (mut state, sessions, values) = drop_fixture(512, 33);
    selection_limits(&mut state, 0, 1_048_576);
    let events = foot_project(&mut state);
    for session in &sessions {
        assert!(!events.iter().any(|event| event.recipient()
            == EventRecipient::Session(session.get())
            && matches!(event.event(), Event::ChunkSnapshot(_))));
        let drops: Vec<_> = events
            .iter()
            .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
            .filter_map(|event| {
                if let Event::ItemDropUpserts(batch) = event.event() {
                    Some(batch.drops())
                } else {
                    None
                }
            })
            .flatten()
            .copied()
            .collect();
        assert_eq!(drops, values);
    }
    foot_queue(&mut state, &sessions, events);
    for session in &sessions {
        drop_book(&state, *session, &values);
        selection_unsent(&state, *session, &[selection_key(1, 0)]);
    }
}

fn encoded_admission_capture(state: &AuthorityState) -> super::super::world::ChunkSaveView {
    let snapshot = state
        .capture_chunk_snapshot(snapshot_key(), SaveUrgency::Autosave)
        .unwrap();
    let SaveValue::ChunkView(capture) = snapshot.value else {
        panic!("expected immutable live capture");
    };
    capture
}

fn encoded_admission_cpu(
    capture: &super::super::world::ChunkSaveView,
) -> super::super::chunk_encoding::EncodedChunkSnapshot {
    use super::super::chunk_encoding::{ChunkEncodePoll, ChunkEncodePort};
    use super::super::encoding_worker::ChunkEncodingPool;
    use std::time::{Duration, Instant};
    let mut pool = ChunkEncodingPool::try_new(1).unwrap();
    let request = pool.start_encode(capture.clone()).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let result = loop {
        match pool.poll_encode(request) {
            ChunkEncodePoll::Ready(encoded) => break encoded,
            ChunkEncodePoll::Failed(error) => panic!("actual CPU encode failed: {error:?}"),
            ChunkEncodePoll::Pending => {
                assert!(Instant::now() < until, "actual CPU completion deadline");
                std::thread::yield_now();
            }
        }
    };
    assert_eq!(result.capture(), capture);
    assert_eq!(
        (capture.key(), capture.generation(), capture.revision()),
        (snapshot_key(), 1, 9)
    );
    assert_eq!(result.section_payload_bytes(), 48);
    let wire = protocol::read_frame_ref(result.frame().as_bytes()).unwrap();
    assert_eq!(wire.consumed, result.frame().byte_len());
    let decoded = ProtocolCodec::new()
        .unwrap()
        .decode_snapshot(wire.payload)
        .unwrap();
    assert_eq!(decoded.revision, 9);
    assert_eq!(
        (decoded.dimension, decoded.chunk_x, decoded.chunk_z),
        (Dimension::OVERWORLD, 0, 0)
    );
    assert_eq!(decoded.sections.len(), 24);
    assert!(decoded.sections.iter().all(|section| section.single == 0));
    pool.stop_new().unwrap();
    let deadline = Deadline::after(Instant::now(), Duration::from_secs(10)).unwrap();
    pool.wait(deadline).unwrap();
    pool.close(deadline).unwrap();
    result
}

fn encoded_admission_drain(
    state: &mut AuthorityState,
    session: SessionKey,
    pointer: *const u8,
    bytes: &[u8],
) {
    use crate::transport::memory::MemoryTransport;
    let received = MemoryTransport::drain_prepared_session(state, session, 8, 1).unwrap();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].as_bytes().as_ptr(), pointer);
    assert_eq!(received[0].as_bytes(), bytes);
    assert!(
        MemoryTransport::drain_prepared_session(state, session, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn encoded_snapshot_admission_queued_owns_frame_and_mirror() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    assert_eq!(snapshot_project(&mut state, None, false).len(), 1);
    unsent(&state, owner);
    let capture = encoded_admission_capture(&state);
    let encoded = encoded_admission_cpu(&capture);
    let pointer = encoded.frame().as_bytes().as_ptr();
    let bytes = encoded.frame().as_bytes().to_vec();
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded),
        Ok(EnqueueOutcome::Queued)
    );
    sent(&state, owner);
    encoded_admission_drain(&mut state, owner, pointer, &bytes);
    assert!(snapshot_project(&mut state, None, false).is_empty());
}

#[test]
fn encoded_snapshot_admission_closed_retry_and_peer() {
    let (mut state, sessions) = snapshot_fixture(512, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    assert_eq!(snapshot_project(&mut state, None, false).len(), 2);
    state.close_outbox(owner, CloseReason::PeerGone);
    let capture = encoded_admission_capture(&state);
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded_admission_cpu(&capture)),
        Ok(EnqueueOutcome::Closed)
    );
    unsent(&state, owner);
    assert!(
        state
            .take_prepared_outbox(owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
    let encoded = encoded_admission_cpu(&capture);
    let pointer = encoded.frame().as_bytes().as_ptr();
    let bytes = encoded.frame().as_bytes().to_vec();
    assert_eq!(
        state.enqueue_encoded_snapshot(peer, &capture, encoded),
        Ok(EnqueueOutcome::Queued)
    );
    sent(&state, peer);
    encoded_admission_drain(&mut state, peer, pointer, &bytes);
    // A prepared reopening qualifies admission, not transport reconnection.
    state.sessions.get_mut(&owner).unwrap().outbox_closed = false;
    let encoded = encoded_admission_cpu(&capture);
    let pointer = encoded.frame().as_bytes().as_ptr();
    let bytes = encoded.frame().as_bytes().to_vec();
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded),
        Ok(EnqueueOutcome::Queued)
    );
    sent(&state, owner);
    encoded_admission_drain(&mut state, owner, pointer, &bytes);
}

#[test]
fn encoded_snapshot_admission_saturated_retains_prefix_and_peer() {
    let (mut state, sessions) = snapshot_fixture(1, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    assert_eq!(snapshot_project(&mut state, None, false).len(), 2);
    let marker = PreparedFrame::encode(
        &mut ProtocolCodec::new().unwrap(),
        &ServerPacket::CommandRejected(protocol::CommandRejected::new(11, 1).unwrap()),
    )
    .unwrap();
    let pointer = marker.as_bytes().as_ptr();
    let bytes = marker.as_bytes().to_vec();
    assert_eq!(
        state.enqueue_prepared(owner, marker),
        Ok(EnqueueOutcome::Queued)
    );
    let capture = encoded_admission_capture(&state);
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded_admission_cpu(&capture)),
        Ok(EnqueueOutcome::Closed)
    );
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    encoded_admission_drain(&mut state, owner, pointer, &bytes);
    let encoded = encoded_admission_cpu(&capture);
    let pointer = encoded.frame().as_bytes().as_ptr();
    let bytes = encoded.frame().as_bytes().to_vec();
    assert_eq!(
        state.enqueue_encoded_snapshot(peer, &capture, encoded),
        Ok(EnqueueOutcome::Queued)
    );
    sent(&state, peer);
    encoded_admission_drain(&mut state, peer, pointer, &bytes);
}

#[test]
fn encoded_snapshot_admission_resync_changes_only_on_queued() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    snapshot_project(&mut state, None, false);
    let entry = state
        .session_views
        .get_mut(&owner)
        .unwrap()
        .chunks
        .get_mut(&snapshot_key())
        .unwrap();
    entry.snapshot_sent = true;
    entry.last_revision = 7;
    entry.resync_queued = true;
    let previous = *entry;
    state.close_outbox(owner, CloseReason::PeerGone);
    let capture = encoded_admission_capture(&state);
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded_admission_cpu(&capture)),
        Ok(EnqueueOutcome::Closed)
    );
    assert_eq!(chunk_mirror(&state, owner), previous);
    assert!(
        state
            .take_prepared_outbox(owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
    state.sessions.get_mut(&owner).unwrap().outbox_closed = false;
    let encoded = encoded_admission_cpu(&capture);
    let pointer = encoded.frame().as_bytes().as_ptr();
    let bytes = encoded.frame().as_bytes().to_vec();
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded),
        Ok(EnqueueOutcome::Queued)
    );
    sent(&state, owner);
    encoded_admission_drain(&mut state, owner, pointer, &bytes);
}

#[test]
fn encoded_snapshot_admission_equal_numbers_do_not_correlate() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    snapshot_project(&mut state, None, false);
    let expected = encoded_admission_capture(&state);
    let different = encoded_admission_capture(&state);
    assert_eq!(
        (expected.key(), expected.generation(), expected.revision()),
        (
            different.key(),
            different.generation(),
            different.revision()
        )
    );
    assert_ne!(expected, different);
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &expected, encoded_admission_cpu(&different)),
        Err(ServerError::InvalidInput {
            field: "chunk_encode_capture"
        })
    );
    unsent(&state, owner);
    assert!(
        state
            .take_prepared_outbox(owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    assert_eq!(
        state.enqueue_encoded_snapshot(unknown, &expected, encoded_admission_cpu(&different)),
        Err(ServerError::InvalidInput {
            field: "chunk_encode_capture"
        })
    );
}

#[test]
fn encoded_snapshot_admission_session_errors_keep_history() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    snapshot_project(&mut state, None, false);
    let previous = chunk_mirror(&state, owner);
    let capture = encoded_admission_capture(&state);
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    assert_eq!(
        state.enqueue_encoded_snapshot(unknown, &capture, encoded_admission_cpu(&capture)),
        Err(ServerError::StaleSession { session: unknown })
    );
    // Prepared phase/context controls preserve the actual queue provider.
    state.sessions.get_mut(&owner).unwrap().phase = SessionPhase::Prepared;
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded_admission_cpu(&capture)),
        Ok(EnqueueOutcome::Closed)
    );
    assert_eq!(chunk_mirror(&state, owner), previous);
    state.sessions.get_mut(&owner).unwrap().phase = SessionPhase::Active;
    state.sessions.get_mut(&owner).unwrap().outbox_closed = true;
    state.session_views.remove(&owner);
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded_admission_cpu(&capture)),
        Ok(EnqueueOutcome::Closed)
    );
    assert!(
        state
            .take_prepared_outbox(owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn encoded_snapshot_admission_requires_existing_wanted_context() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    snapshot_project(&mut state, None, false);
    let capture = encoded_admission_capture(&state);
    let previous = chunk_mirror(&state, owner);
    state
        .session_views
        .get_mut(&owner)
        .unwrap()
        .wanted
        .remove(&snapshot_key());
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded_admission_cpu(&capture)),
        Err(ServerError::InvalidInput {
            field: "chunk_snapshot_publication"
        })
    );
    assert_eq!(chunk_mirror(&state, owner), previous);
    assert!(
        state
            .take_prepared_outbox(owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
    let view = state.session_views.get_mut(&owner).unwrap();
    view.wanted.insert(snapshot_key());
    view.chunks.remove(&snapshot_key());
    let others = view.chunks.clone();
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded_admission_cpu(&capture)),
        Err(ServerError::InvalidInput {
            field: "chunk_snapshot_publication"
        })
    );
    assert_eq!(state.session_views[&owner].chunks, others);
    assert!(
        state
            .take_prepared_outbox(owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
    state.session_views.remove(&owner);
    assert_eq!(
        state.enqueue_encoded_snapshot(owner, &capture, encoded_admission_cpu(&capture)),
        Err(ServerError::InvalidInput {
            field: "chunk_snapshot_publication"
        })
    );
    assert!(!state.session_views.contains_key(&owner));
    assert!(
        state
            .take_prepared_outbox(owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn encoded_snapshot_admission_opaque_frames_do_not_certify_snapshot() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    snapshot_project(&mut state, None, false);
    let capture = encoded_admission_capture(&state);
    let encoded = encoded_admission_cpu(&capture);
    let pointer = encoded.frame().as_bytes().as_ptr();
    let bytes = encoded.frame().as_bytes().to_vec();
    assert_eq!(
        state.enqueue_prepared(owner, encoded.into_frame()),
        Ok(EnqueueOutcome::Queued)
    );
    encoded_admission_drain(&mut state, owner, pointer, &bytes);
    unsent(&state, owner);
    assert_eq!(snapshot_project(&mut state, None, false).len(), 1);
}

use super::super::publication::PreparedSourcePublication;

fn prepared_source_append(
    batch: &mut PreparedSourcePublication,
    state: &AuthorityState,
    session: SessionKey,
) -> (*const domain::PalettedSection, *const u8, Vec<u8>) {
    let capture = encoded_admission_capture(state);
    let encoded = encoded_admission_cpu(&capture);
    let semantic = encoded.snapshot().sections().as_ptr();
    let pointer = encoded.frame().as_bytes().as_ptr();
    let bytes = encoded.frame().as_bytes().to_vec();
    batch
        .append_encoded_snapshot(session, &capture, encoded)
        .unwrap();
    (semantic, pointer, bytes)
}

fn prepared_source_semantic(
    output: &TickPublication,
    index: usize,
    pointer: *const domain::PalettedSection,
) {
    let Event::ChunkSnapshot(snapshot) = output.events[index].event() else {
        panic!("expected complete semantic snapshot")
    };
    assert_eq!(snapshot.sections().as_ptr(), pointer);
    assert_eq!(
        (snapshot.dimension(), snapshot.chunk(), snapshot.revision()),
        (Dimension::OVERWORLD, ChunkPos::new(0, 0), 9)
    );
    assert_eq!(snapshot.sections().len(), 24);
    assert!(snapshot.sections().iter().all(|s| s.as_single() == Some(0)));
}

#[test]
fn prepared_source_queued_moves_semantic_and_frame() {
    use crate::transport::memory::MemoryTransport;
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    snapshot_project(&mut state, None, false);
    let prefix = marker_rejection(owner, 11);
    let suffix = marker_rejection(owner, 12);
    let mut output = publication(vec![prefix.clone()]);
    output.tick = 37;
    let mut batch = PreparedSourcePublication::new(output);
    let (semantic, pointer, bytes) = prepared_source_append(&mut batch, &state, owner);
    batch.append_event(suffix.clone());
    prepared_source_semantic(batch.publication(), 1, semantic);
    let expected = batch.publication().clone();
    let returned = state.publish_prepared(batch).unwrap();
    assert_eq!(returned, expected);
    prepared_source_semantic(&returned, 1, semantic);
    sent(&state, owner);
    let frames =
        MemoryTransport::drain_prepared_session(&mut state, owner, 8, usize::MAX).unwrap();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].as_bytes(), frame(prefix.event()));
    assert_eq!(frames[1].as_bytes().as_ptr(), pointer);
    assert_eq!(frames[1].as_bytes(), bytes);
    assert_eq!(frames[2].as_bytes(), frame(suffix.event()));
    assert!(
        MemoryTransport::drain_prepared_session(&mut state, owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn prepared_source_closed_owner_preserves_peer() {
    let (mut state, sessions) = snapshot_fixture(512, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    snapshot_project(&mut state, None, false);
    let previous = chunk_mirror(&state, owner);
    state.close_outbox(owner, CloseReason::PeerGone);
    let mut batch = PreparedSourcePublication::new(publication(vec![]));
    let (owner_semantic, _, _) = prepared_source_append(&mut batch, &state, owner);
    let (peer_semantic, pointer, bytes) = prepared_source_append(&mut batch, &state, peer);
    let returned = state.publish_prepared(batch).unwrap();
    prepared_source_semantic(&returned, 0, owner_semantic);
    prepared_source_semantic(&returned, 1, peer_semantic);
    assert_eq!(chunk_mirror(&state, owner), previous);
    assert!(
        state
            .take_prepared_outbox(owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
    sent(&state, peer);
    encoded_admission_drain(&mut state, peer, pointer, &bytes);
}

#[test]
fn prepared_source_saturated_prefix_and_peer() {
    let (mut state, sessions) = snapshot_fixture(1, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    snapshot_project(&mut state, None, false);
    let prefix = PreparedFrame::encode(
        &mut ProtocolCodec::new().unwrap(),
        &ServerPacket::try_from(marker_rejection(owner, 11).event().clone()).unwrap(),
    )
    .unwrap();
    let prefix_pointer = prefix.as_bytes().as_ptr();
    let prefix_bytes = prefix.as_bytes().to_vec();
    assert_eq!(
        state.enqueue_prepared(owner, prefix),
        Ok(EnqueueOutcome::Queued)
    );
    let mut batch = PreparedSourcePublication::new(publication(vec![]));
    prepared_source_append(&mut batch, &state, owner);
    let (semantic, pointer, bytes) = prepared_source_append(&mut batch, &state, peer);
    let returned = state.publish_prepared(batch).unwrap();
    prepared_source_semantic(&returned, 1, semantic);
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Retired);
    assert!(!state.session_views.contains_key(&owner));
    encoded_admission_drain(&mut state, owner, prefix_pointer, &prefix_bytes);
    assert_eq!(state.session(peer).unwrap().phase, SessionPhase::Active);
    sent(&state, peer);
    encoded_admission_drain(&mut state, peer, pointer, &bytes);
}

#[test]
fn prepared_source_late_stale_event_is_atomic() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let unknown = SessionKey::from_raw(u64::MAX).unwrap();
    snapshot_project(&mut state, None, false);
    let previous = chunk_mirror(&state, owner);
    let mut batch = PreparedSourcePublication::new(publication(vec![]));
    prepared_source_append(&mut batch, &state, owner);
    batch.append_event(marker_rejection(unknown, 12));
    assert_eq!(
        state.publish_prepared_source(batch, 0, vec![owner]),
        Err(ServerError::StaleSession { session: unknown })
    );
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Active);
    assert_eq!(chunk_mirror(&state, owner), previous);
    assert!(
        state
            .take_prepared_outbox(owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn prepared_source_late_invalid_control_is_atomic() {
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    snapshot_project(&mut state, None, false);
    let previous = chunk_mirror(&state, owner);
    let capture = encoded_admission_capture(&state);
    let encoded = encoded_admission_cpu(&capture);
    let wire = protocol::read_frame_ref(encoded.frame().as_bytes()).unwrap();
    let mut invalid = ProtocolCodec::new()
        .unwrap()
        .decode_snapshot(wire.payload)
        .unwrap();
    invalid.revision = 0;
    let mut output = publication(vec![]);
    output.control.push(ControlReply {
        session: owner,
        packet: ServerPacket::ChunkSnapshot(invalid),
    });
    let mut batch = PreparedSourcePublication::new(output);
    batch
        .append_encoded_snapshot(owner, &capture, encoded)
        .unwrap();
    assert_eq!(
        state.publish_prepared(batch),
        Err(ServerError::InvalidInput { field: "packet" })
    );
    assert_eq!(state.session(owner).unwrap().phase, SessionPhase::Active);
    assert_eq!(chunk_mirror(&state, owner), previous);
    assert!(
        state
            .take_prepared_outbox(owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn prepared_source_refusal_boundary_keeps_prefix_and_peer() {
    let (mut state, sessions) = snapshot_fixture(512, 2);
    let (owner, peer) = (sessions[0], sessions[1]);
    snapshot_project(&mut state, None, false);
    let prefix = marker_rejection(owner, 11);
    let mut batch = PreparedSourcePublication::new(publication(vec![prefix.clone()]));
    prepared_source_append(&mut batch, &state, owner);
    let (semantic, pointer, bytes) = prepared_source_append(&mut batch, &state, peer);
    let returned = state
        .publish_prepared_source(batch, 1, vec![owner])
        .unwrap();
    prepared_source_semantic(&returned, 2, semantic);
    validation_retired(&state, owner, 1);
    assert_eq!(
        state.take_outbox(owner, 8, usize::MAX).unwrap(),
        vec![frame(prefix.event())]
    );
    sent(&state, peer);
    encoded_admission_drain(&mut state, peer, pointer, &bytes);
}

#[test]
fn prepared_source_builder_token_and_capacity_refuse_without_mutation() {
    let (state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let expected = encoded_admission_capture(&state);
    let different = encoded_admission_capture(&state);
    assert_eq!(
        (expected.key(), expected.generation(), expected.revision()),
        (
            different.key(),
            different.generation(),
            different.revision()
        )
    );
    assert_ne!(expected, different);
    let mut batch = PreparedSourcePublication::new(publication(vec![]));
    assert_eq!(
        batch.append_encoded_snapshot(owner, &expected, encoded_admission_cpu(&different)),
        Err(ServerError::InvalidInput {
            field: "chunk_encode_capture"
        })
    );
    assert!(batch.publication().events.is_empty());
    for _ in 0..8 {
        batch
            .append_encoded_snapshot(owner, &expected, encoded_admission_cpu(&expected))
            .unwrap();
    }
    let previous = batch.publication().clone();
    assert_eq!(previous.events.len(), 8);
    assert_eq!(
        batch.append_encoded_snapshot(owner, &expected, encoded_admission_cpu(&expected)),
        Err(ServerError::Capacity {
            resource: Resource::Snapshots,
            limit: 8,
            observed: 9
        })
    );
    assert_eq!(batch.publication(), &previous);
    assert_eq!(
        batch.append_encoded_snapshot(owner, &expected, encoded_admission_cpu(&different)),
        Err(ServerError::InvalidInput {
            field: "chunk_encode_capture"
        })
    );
    assert_eq!(batch.publication(), &previous);
}

#[test]
fn prepared_source_ordinary_publication_remains_compatible() {
    use crate::transport::memory::MemoryTransport;
    let (mut state, sessions) = snapshot_fixture(512, 1);
    let owner = sessions[0];
    let events = snapshot_project(&mut state, None, false);
    let Event::ChunkSnapshot(snapshot) = events[0].event() else {
        panic!("expected ordinary snapshot")
    };
    let pointer = snapshot.sections().as_ptr();
    let snapshot_bytes = frame(events[0].event());
    let mut output = publication(events);
    output.events.push(marker_rejection(owner, 11));
    output.control.push(marker_control(owner));
    let expected = output.clone();
    let returned = state
        .publish_prepared(PreparedSourcePublication::new(output))
        .unwrap();
    assert_eq!(returned, expected);
    prepared_source_semantic(&returned, 0, pointer);
    sent(&state, owner);
    let frames =
        MemoryTransport::drain_prepared_session(&mut state, owner, 8, usize::MAX).unwrap();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].as_bytes(), snapshot_bytes);
    assert_eq!(
        frames[1].as_bytes(),
        frame(marker_rejection(owner, 11).event())
    );
    assert_eq!(
        frames[2].as_bytes(),
        frame(marker_rejection(owner, 21).event())
    );
    assert!(
        MemoryTransport::drain_prepared_session(&mut state, owner, 8, usize::MAX)
            .unwrap()
            .is_empty()
    );
}

include!("../../state_source_snapshot_refusal_tests.rs");
include!("../../state_source_encoded_tests.rs");
