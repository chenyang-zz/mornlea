use super::*;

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
    let view = state.settled_read().expect("healthy publication authority");
    let mut records = Vec::new();
    for key in keys {
        if view.ready_chunk(key) {
            records.extend(view.drop_publication_values(key));
        }
    }
    records
}

fn wanted_columns(actor: &ActorRecord, radius: u8) -> BTreeSet<ChunkKey> {
    let position = actor.motion.position().get();
    let center = ChunkPos::new(
        (position[0].floor() as i32) >> 4,
        (position[2].floor() as i32) >> 4,
    );
    wanted_square(actor.dimension, center, radius).expect("physical chunk square")
}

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

fn square_refusal() -> ServerError {
    ServerError::InvalidInput {
        field: "source_acquisition_geometry",
    }
}

pub(crate) fn position_chunk(dimension: Dimension, position: [f32; 3]) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(
            (position[0].floor() as i32) >> 4,
            (position[2].floor() as i32) >> 4,
        ),
    }
}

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
                if let ActorBody::Passive(body) = &actor.body
                    && let Some(kind) = passive_kind_of(body.kind)
                {
                    entities.passives.push((id, kind, index));
                }
            }
            ActorKey::Companion(_) | ActorKey::Hostile(_) | ActorKey::Passive(_) => {}
        }
    }
    entities.companions.sort_by_key(|(id, _)| *id);
    entities.hostiles.sort_by_key(|(id, _, _)| *id);
    entities.passives.sort_by_key(|(id, _, _)| *id);
    entities
}

fn hostile_kind_of(kind: u8) -> Option<HostileKind> {
    match crate::rules::mobs::HostileKind::from_wire(kind)? {
        crate::rules::mobs::HostileKind::Nightwalker => Some(HostileKind::Nightwalker),
        crate::rules::mobs::HostileKind::BoneThrower => Some(HostileKind::BoneThrower),
        crate::rules::mobs::HostileKind::Creeper => Some(HostileKind::Creeper),
    }
}

fn passive_kind_of(kind: u8) -> Option<PassiveKind> {
    match crate::rules::mobs::PassiveKind::from_wire(kind)? {
        crate::rules::mobs::PassiveKind::Cow => Some(PassiveKind::Cow),
        crate::rules::mobs::PassiveKind::Chicken => Some(PassiveKind::Chicken),
    }
}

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
        falling_blocks,
        primed_tnts,
        drops,
    } = inputs;
    let mut visibility = Visibility {
        remotes: BTreeMap::new(),
        companions: BTreeSet::new(),
        hostiles: BTreeSet::new(),
        passives: BTreeSet::new(),
        projectiles: BTreeSet::new(),
        falling_blocks: BTreeSet::new(),
        primed_tnts: BTreeSet::new(),
        drops: BTreeSet::new(),
    };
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
    for (id, _, index) in &entities.passives {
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
    for record in *falling_blocks {
        if receives(observer, PublicationCategory::FallingBlock)
            && actor_foot_visible(
                observer,
                view,
                record.dimension,
                record.position.get(),
                snapshots,
            )
        {
            visibility.falling_blocks.insert(record.id);
        }
    }
    for record in *primed_tnts {
        if receives(observer, PublicationCategory::PrimedTnt)
            && actor_foot_visible(
                observer,
                view,
                record.dimension,
                record.position.get(),
                snapshots,
            )
        {
            visibility.primed_tnts.insert(record.id);
        }
    }
    if !observer.has_actor || !receives(observer, PublicationCategory::Drop) {
        return visibility;
    }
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

fn observer_dimension(actors: &[ActorRecord], observer: &Observer) -> Dimension {
    actors
        .iter()
        .find(|actor| actor.key == ActorKey::Player(observer.session))
        .map_or(Dimension::OVERWORLD, |actor| actor.dimension)
}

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
