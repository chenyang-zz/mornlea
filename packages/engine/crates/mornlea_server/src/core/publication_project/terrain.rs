use super::*;

/// Remote-player and companion despawn diffs. A remote authority incarnation
/// change despawns the old identity even when interest remains unchanged;
/// companions retain their interest-exit boundary. Both memberships advance
/// only after queue admission, so refused departures remain retryable. Other
/// visibility families retain their projection-owned migration state.
pub(super) fn emit_despawns(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    events: &mut Vec<RoutedEvent>,
) {
    for ((observer, view), visibility) in
        observers.iter().zip(view_list.iter_mut()).zip(visibilities)
    {
        for (id, previous) in &view.visible_remotes {
            if visibility.remotes.get(id) == Some(previous) {
                continue;
            }
            events.push(RoutedEvent::new(
                EventRecipient::Session(observer.session.get()),
                Event::RemotePlayerDespawn(RemotePlayerDespawn::new(*id)),
            ));
        }
        for id in view.visible_companions.difference(&visibility.companions) {
            events.push(RoutedEvent::new(
                EventRecipient::Session(observer.session.get()),
                Event::CompanionDespawn(CompanionDespawn::new(*id)),
            ));
        }
    }
}

/// One forget batch per dimension per session for the columns that left
/// the interest set, chunks sorted x-then-z and split at the wire cap.
pub(super) fn emit_forgets(
    view_list: &mut [SessionView],
    observers: &[Observer],
    events: &mut Vec<RoutedEvent>,
) {
    for (observer, view) in observers.iter().zip(view_list.iter_mut()) {
        if !receives(observer, PublicationCategory::Chunks) {
            continue;
        }
        let mut by_dimension: BTreeMap<Dimension, Vec<ChunkPos>> = BTreeMap::new();
        for key in &view.wanted {
            if !observer.wanted.contains(key) {
                by_dimension.entry(key.dimension).or_default().push(key.pos);
            }
        }
        for (dimension, mut columns) in by_dimension {
            columns.sort();
            for group in columns.chunks(FORGET_CHUNKS_CAP) {
                if let Ok(batch) = ForgetChunks::try_new(ForgetChunksParts {
                    dimension,
                    chunks: group.to_vec().into_boxed_slice(),
                }) {
                    events.push(RoutedEvent::new(
                        EventRecipient::Session(observer.session.get()),
                        Event::ForgetChunks(batch),
                    ));
                }
            }
        }
    }
}

/// Selects each recipient's resyncs before first sends, by center distance
/// then chunk key. Exact section-payload budgets allow one oversized first
/// column; later oversized work stops the pass without bypassing priority.
/// Selection is delta coverage only; actual queue admission owns history.
pub(super) fn snapshot_candidates(observer: &Observer, view: &SessionView) -> Vec<ChunkKey> {
    let center = observer.center;
    let mut candidates: Vec<ChunkKey> = observer
        .wanted
        .iter()
        .copied()
        .filter(|key| {
            view.chunks
                .get(key)
                .is_none_or(|entry| entry.resync_queued || !entry.snapshot_sent)
        })
        .collect();
    candidates.sort_unstable_by_key(|key| {
        let resync = view
            .chunks
            .get(key)
            .is_some_and(|entry| entry.resync_queued);
        let distance = center
            .filter(|center| center.dimension == key.dimension)
            .map_or(i64::MAX, |center| {
                // Wanted keys share the checked bounded square, so differences cannot overflow.
                let dx = i64::from(key.pos.x()) - i64::from(center.pos.x());
                let dz = i64::from(key.pos.z()) - i64::from(center.pos.z());
                dx * dx + dz * dz
            });
        (!resync, distance, *key)
    });
    candidates
}

pub(super) fn emit_snapshots(
    view_list: &mut [SessionView],
    observers: &[Observer],
    state: &AuthorityState,
    events: &mut Vec<RoutedEvent>,
    refused_sessions: &[SessionKey],
) -> (BTreeSet<(SessionKey, ChunkKey)>, SourceRefusals) {
    let mut emitted = BTreeSet::new();
    let mut refusals = Vec::new();
    let limits = state.limits();
    for (observer, view) in observers.iter().zip(view_list.iter_mut()) {
        // A pre-snapshot delta refusal has already stopped this recipient's source pass.
        if refused_sessions.contains(&observer.session)
            || !receives(observer, PublicationCategory::Snapshot)
        {
            continue;
        }
        let candidates = snapshot_candidates(observer, view);
        let mut selected_chunks = 0;
        let mut selected_bytes = 0;
        for key in candidates {
            if selected_chunks >= limits.snapshot_chunks() {
                break;
            }
            let (snapshot, charge) = match state.chunk_snapshot_publication(key) {
                Ok(Some(value)) => value,
                Ok(None) => {
                    // Unavailable desired requests cost nothing and discard their resync flag.
                    if let Some(entry) = view.chunks.get_mut(&key) {
                        entry.resync_queued = false;
                    }
                    continue;
                }
                Err(_) => {
                    // A malformed Ready column closes only this recipient after its valid prefix.
                    refusals.push((events.len(), observer.session));
                    break;
                }
            };
            // Checked columns have twenty-four bounded sections, so totals fit usize.
            if selected_chunks > 0 && selected_bytes + charge > limits.snapshot_bytes() {
                break;
            }
            emitted.insert((observer.session, key));
            events.push(RoutedEvent::new(
                EventRecipient::Session(observer.session.get()),
                Event::ChunkSnapshot(snapshot),
            ));
            selected_chunks += 1;
            selected_bytes += charge;
        }
    }
    (emitted, refusals)
}

/// Validate eligible whole revisions before snapshots. One invalid batch
/// discards all classified deltas for its recipient, preserving earlier families.
pub(super) fn classify_block_batches(
    view_list: &mut [SessionView],
    observers: &[Observer],
    outcome: &TickOutcome,
) -> (Vec<Vec<BlockChanges>>, Vec<SessionKey>) {
    let mut classified = Vec::with_capacity(observers.len());
    let mut refused = Vec::new();
    for (observer, view) in observers.iter().zip(view_list.iter_mut()) {
        let mut deltas = Vec::new();
        // An empty entry keeps the per-recipient alignment for unrouted chunks.
        if !receives(observer, PublicationCategory::Chunks) {
            classified.push(deltas);
            continue;
        }
        for (key, base, new, changes) in &outcome.block_batches {
            if !observer.wanted.contains(key) {
                continue;
            }
            let Some(entry) = view.chunks.get_mut(key) else {
                continue;
            };
            if !entry.snapshot_sent {
                continue;
            }
            if entry.last_revision == *new && entry.last_revision != *base {
                continue;
            }
            if entry.resync_queued || entry.last_revision != *base {
                entry.resync_queued = true;
                continue;
            }
            // Count-first refusal bounds the allocation and never splits one revision.
            let batch = (changes.len() <= BLOCK_CHANGES_CAP).then(|| {
                BlockChanges::try_new(BlockChangesParts {
                    dimension: key.dimension,
                    chunk: key.pos,
                    base_revision: *base,
                    new_revision: *new,
                    changes: changes.clone().into_boxed_slice(),
                })
            });
            let Some(Ok(batch)) = batch else {
                deltas.clear();
                refused.push(observer.session);
                break;
            };
            deltas.push(batch);
        }
        classified.push(deltas);
    }
    (classified, refused)
}

/// A same-pass settled full capture covers every classified delta for that key.
pub(super) fn emit_block_batches(
    observers: &[Observer],
    classified: Vec<Vec<BlockChanges>>,
    snapshots: &BTreeSet<(SessionKey, ChunkKey)>,
    events: &mut Vec<RoutedEvent>,
) {
    for (observer, deltas) in observers.iter().zip(classified) {
        for batch in deltas {
            let key = ChunkKey {
                dimension: batch.dimension(),
                pos: batch.chunk(),
            };
            if !snapshots.contains(&(observer.session, key)) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::BlockChanges(batch),
                ));
            }
        }
    }
}
