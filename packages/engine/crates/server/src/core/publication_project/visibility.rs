use super::*;

/// One observer's inputs: identity plus per-session wanted derived from its
/// player actor and the authoritative session radius. The session view keeps
/// the previous tick's wanted set until the closing commit, so the forget
/// diff can read it.
pub(super) fn observer_of(
    actors: &[ActorRecord],
    speaker: &Speaker,
    entities: &Entities,
    radius: Option<u8>,
    captured: Option<&SourceInputs>,
) -> Result<Observer, ServerError> {
    let active = entities.players.iter().copied().find(|&index| {
        actors[index].key == ActorKey::Player(speaker.session)
            && actors[index].lifecycle == ActorLifecycle::Active
    });
    let subscription = captured
        .map(|inputs| inputs.player_subscription(speaker.session))
        .transpose()?
        .flatten();
    let (center, wanted) = if let Some((center, wanted)) = subscription {
        (Some(center), wanted)
    } else {
        // Unregistered raw fixtures retain their established Active actor basis.
        let center = active.map(|index| {
            position_chunk(
                actors[index].dimension,
                actors[index].motion.position().get(),
            )
        });
        let wanted = active
            .zip(radius)
            .map(|(index, radius)| wanted_columns(&actors[index], radius))
            .unwrap_or_default();
        (center, wanted)
    };
    Ok(Observer {
        session: speaker.session,
        wanted,
        center,
        has_actor: active.is_some(),
        trusted: false,
    })
}

/// Copies only physical Ready drop slots in the Active players' source interest.
/// Eight players contribute at most two hundred keys and thirty-two slots per key.
pub(super) fn source_drop_values(
    state: &AuthorityState,
    actors: &[ActorRecord],
    entities: &Entities,
    speakers: &[Speaker],
) -> Vec<ItemDrop> {
    let mut keys = BTreeSet::new();
    for speaker in speakers {
        if let Some(&index) = entities
            .players
            .iter()
            .find(|&&index| actors[index].key == ActorKey::Player(speaker.session))
        {
            keys.extend(wanted_columns(&actors[index], 2));
        }
    }
    // Projection runs only after the healthy reducer has committed its exclusive loan.
    let view = state.settled_read().expect("healthy publication authority");
    let mut records = Vec::new();
    for key in keys {
        if view.ready_chunk(key) {
            records.extend(view.drop_publication_values(key));
        }
    }
    records
}

/// The per-session wanted chunk columns around one actor's foot position in
/// its own dimension: the inclusive square centered on floor(X/Z) >> 4 with
/// the given radius.
fn wanted_columns(actor: &ActorRecord, radius: u8) -> BTreeSet<ChunkKey> {
    let position = actor.motion.position().get();
    let center = ChunkPos::new(
        (position[0].floor() as i32) >> 4,
        (position[2].floor() as i32) >> 4,
    );
    // The foot center stays inside the physical chunk range (+/- 134217728)
    // and the session radius ceiling (33) keeps every offset far from the
    // i32 limits, so the shared checked square cannot refuse here.
    wanted_square(actor.dimension, center, radius).expect("physical chunk square")
}

/// The inclusive square of chunk columns around one center in one dimension,
/// shared by publication projection and automatic source acquisition. Every
/// offset is a checked add: a center no physical chunk can move away from
/// refuses instead of saturating into a wrapped square.
pub(crate) fn wanted_square(
    dimension: Dimension,
    center: ChunkPos,
    radius: u8,
) -> Result<BTreeSet<ChunkKey>, ServerError> {
    let bound = i32::from(radius);
    let mut keys = BTreeSet::new();
    for dz in -bound..=bound {
        for dx in -bound..=bound {
            let x = center.x().checked_add(dx).ok_or_else(square_refusal)?;
            let z = center.z().checked_add(dz).ok_or_else(square_refusal)?;
            keys.insert(ChunkKey {
                dimension,
                pos: ChunkPos::new(x, z),
            });
        }
    }
    Ok(keys)
}

/// The one refusal the shared checked square produces.
fn square_refusal() -> ServerError {
    ServerError::InvalidInput {
        field: "source_acquisition_geometry",
    }
}

/// The chunk column one world position sits in.
pub(crate) fn position_chunk(dimension: Dimension, position: [f32; 3]) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(
            (position[0].floor() as i32) >> 4,
            (position[2].floor() as i32) >> 4,
        ),
    }
}

/// Classifies the resident actors into the entity families the visibility
/// diff consumes. Every non-player family is ascending by identity and
/// restricted to the dimensions its wire records admit.
pub(super) fn classify_entities(actors: &[ActorRecord]) -> Entities {
    let mut entities = Entities {
        players: Vec::new(),
        companions: Vec::new(),
        hostiles: Vec::new(),
        passives: Vec::new(),
    };
    for (index, actor) in actors.iter().enumerate() {
        if actor.lifecycle != ActorLifecycle::Active {
            continue;
        }
        match actor.key {
            // Not `online_players()`: this one pass needs actor indices for
            // every family; its Active-player filter is the same roster.
            ActorKey::Player(_) => entities.players.push(index),
            ActorKey::Companion(id) if actor.dimension == Dimension::OVERWORLD => {
                entities.companions.push((id, index));
            }
            ActorKey::Hostile(id) if actor.dimension == Dimension::OVERWORLD => {
                if let ActorBody::Hostile(body) = &actor.body
                    && let Some(kind) = hostile_kind_of(body.kind)
                {
                    entities.hostiles.push((id, kind, index));
                }
            }
            ActorKey::Passive(id) if actor.dimension == Dimension::OVERWORLD => {
                entities.passives.push((id, index));
            }
            ActorKey::Companion(_) | ActorKey::Hostile(_) | ActorKey::Passive(_) => {}
        }
    }
    entities.companions.sort_by_key(|(id, _)| *id);
    entities.hostiles.sort_by_key(|(id, _, _)| *id);
    entities.passives.sort_by_key(|(id, _)| *id);
    entities
}

/// Maps the storage hostile kind byte onto the closed domain kind through
/// the shared mob kind table.
fn hostile_kind_of(kind: u8) -> Option<HostileKind> {
    match crate::rules::mobs::HostileKind::from_wire(kind)? {
        crate::rules::mobs::HostileKind::Nightwalker => Some(HostileKind::Nightwalker),
        crate::rules::mobs::HostileKind::BoneThrower => Some(HostileKind::BoneThrower),
    }
}

/// A foot snapshot belongs to this observer, independently of global Ready state.
fn actor_foot_visible(
    observer: &Observer,
    view: &SessionView,
    dimension: Dimension,
    position: [f32; 3],
    snapshots: Option<&BTreeSet<(SessionKey, ChunkKey)>>,
) -> bool {
    let key = position_chunk(dimension, position);
    observer.wanted.contains(&key)
        && (view
            .chunks
            .get(&key)
            .is_some_and(|entry| entry.snapshot_sent)
            || snapshots.is_some_and(|selected| selected.contains(&(observer.session, key))))
}

/// Actor cuts use admitted or preceding selected foot snapshots; drops keep physical interest.
pub(super) fn visibility_of(
    observer: &Observer,
    view: &SessionView,
    inputs: &VisibilityInputs<'_>,
    snapshots: Option<&BTreeSet<(SessionKey, ChunkKey)>>,
) -> Visibility {
    let VisibilityInputs {
        actors,
        entities,
        speakers,
        projectiles,
        drops,
    } = inputs;
    let mut visibility = Visibility {
        remotes: BTreeMap::new(),
        companions: BTreeSet::new(),
        hostiles: BTreeSet::new(),
        passives: BTreeSet::new(),
        projectiles: BTreeSet::new(),
        drops: BTreeSet::new(),
    };
    // Remote players go only to a receiver with an Active player actor
    // (Go `visibleCandidates`); the table keeps them off a trusted observer.
    if observer.has_actor && receives(observer, PublicationCategory::Remote) {
        for &index in &entities.players {
            let actor = &actors[index];
            let ActorKey::Player(target) = actor.key else {
                continue;
            };
            if target == observer.session {
                continue;
            }
            if actor.dimension == observer_dimension(actors, observer)
                && actor_foot_visible(
                    observer,
                    view,
                    actor.dimension,
                    actor.motion.position().get(),
                    snapshots,
                )
                && let Some(speaker) = speakers.iter().find(|speaker| speaker.session == target)
            {
                visibility.remotes.insert(speaker.player_id, target);
            }
        }
    }
    for (id, index) in &entities.companions {
        if receives(observer, PublicationCategory::Companion)
            && actor_foot_visible(
                observer,
                view,
                actors[*index].dimension,
                actors[*index].motion.position().get(),
                snapshots,
            )
        {
            visibility.companions.insert(*id);
        }
    }
    for (id, _, index) in &entities.hostiles {
        if receives(observer, PublicationCategory::Hostile)
            && actor_foot_visible(
                observer,
                view,
                actors[*index].dimension,
                actors[*index].motion.position().get(),
                snapshots,
            )
        {
            visibility.hostiles.insert(*id);
        }
    }
    for (id, index) in &entities.passives {
        if receives(observer, PublicationCategory::Passive)
            && actor_foot_visible(
                observer,
                view,
                actors[*index].dimension,
                actors[*index].motion.position().get(),
                snapshots,
            )
        {
            visibility.passives.insert(*id);
        }
    }
    for record in *projectiles {
        if receives(observer, PublicationCategory::Projectile)
            && actor_foot_visible(
                observer,
                view,
                record.dimension,
                record.position.get(),
                snapshots,
            )
        {
            visibility.projectiles.insert(record.id);
        }
    }
    // Four entity families consume subscription history while the player is Pending.
    // Physical drops retain their separate Active-observer interest contract.
    if !observer.has_actor || !receives(observer, PublicationCategory::Drop) {
        return visibility;
    }
    // Drops use physical radius two even when snapshot interest is narrower or wider.
    let drop_wanted = entities
        .players
        .iter()
        .copied()
        .find(|&index| actors[index].key == ActorKey::Player(observer.session))
        .map(|index| wanted_columns(&actors[index], 2))
        .unwrap_or_default();
    for record in *drops {
        if let Some(dimension) = u8::try_from(record.id().dimension())
            .ok()
            .and_then(|raw| Dimension::new(raw).ok())
            && drop_wanted.contains(&ChunkKey {
                dimension,
                pos: record.id().chunk(),
            })
        {
            visibility.drops.insert(record.id());
        }
    }
    visibility
}

/// The observer's own actor dimension, overworld when the actor is missing.
fn observer_dimension(actors: &[ActorRecord], observer: &Observer) -> Dimension {
    actors
        .iter()
        .find(|actor| actor.key == ActorKey::Player(observer.session))
        .map_or(Dimension::OVERWORLD, |actor| actor.dimension)
}

/// Records the provider resync requests that name a wanted, Ready column.
/// `HaveRevision` is deliberately ignored, mirroring the provider leg: the
/// reply is always the full current snapshot. Other requests are silently
/// dropped.
pub(super) fn apply_resync_requests(
    view_list: &mut [SessionView],
    observers: &[Observer],
    state: &AuthorityState,
    outcome: &TickOutcome,
) {
    for (session, dimension, chunk) in &outcome.resyncs {
        let Some(position) = observers
            .iter()
            .position(|observer| observer.session == *session)
        else {
            continue;
        };
        let key = ChunkKey {
            dimension: *dimension,
            pos: *chunk,
        };
        if !observers[position].wanted.contains(&key)
            || state.ready_chunk_current_revision(key).is_none()
        {
            continue;
        }
        view_list[position]
            .chunks
            .entry(key)
            .or_default()
            .resync_queued = true;
    }
}
