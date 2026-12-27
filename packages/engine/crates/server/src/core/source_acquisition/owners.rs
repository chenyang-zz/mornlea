use super::*;

fn player_pending_facts(scan: &PendingRestore, center: ChunkPos) -> BTreeMap<ChunkKey, i64> {
    scan.pending_keys()
        .into_iter()
        .map(|key| {
            let dx = i64::from(key.pos.x()) - i64::from(center.x());
            let dz = i64::from(key.pos.z()) - i64::from(center.z());
            (key, dx * dx + dz * dz)
        })
        .collect()
}

fn companion_pending_facts(scan: &PendingRestore) -> BTreeMap<ChunkKey, i64> {
    scan.pending_keys()
        .into_iter()
        .filter_map(|key| scan.pending_distance_squared(key).map(|d| (key, d)))
        .collect()
}

pub(super) fn owner_distance(owner: &SourceOwner, key: &ChunkKey) -> Option<i64> {
    owner_want_distance(
        matches!(owner.key, OwnerKey::Player(_)),
        owner.active,
        owner.dimension,
        owner.center,
        owner.radius,
        &owner.pending,
        key,
    )
}

pub(super) fn owner_want_distance(
    player: bool,
    active: bool,
    owner_dimension: Dimension,
    center: ChunkPos,
    radius: u8,
    pending: &BTreeMap<ChunkKey, i64>,
    key: &ChunkKey,
) -> Option<i64> {
    if let Some(distance) = pending.get(key) {
        return Some(*distance);
    }
    if !active && !player {
        return None;
    }
    let dx = (i64::from(key.pos.x()) - i64::from(center.x())).abs();
    let dz = (i64::from(key.pos.z()) - i64::from(center.z())).abs();
    let bound = i64::from(radius);
    if dx > bound || dz > bound || key.dimension != owner_dimension {
        return None;
    }
    Some(dx * dx + dz * dz)
}

pub(super) fn rank_keys(candidates: impl Iterator<Item = (i64, ChunkKey)>) -> Vec<ChunkKey> {
    let mut ranked: Vec<(i64, ChunkKey)> = candidates.collect();
    ranked.sort_unstable();
    ranked.into_iter().map(|(_, key)| key).collect()
}

pub(super) fn select_by_priority(
    inputs: &SourceInputs,
    wanted: &BTreeSet<ChunkKey>,
) -> Vec<ChunkKey> {
    rank_keys(wanted.iter().filter_map(|key| {
        inputs
            .owners
            .iter()
            .filter_map(|owner| owner_distance(owner, key))
            .min()
            .map(|distance| (distance, *key))
    }))
}

impl SourceInputs {
    pub(crate) fn collect(
        read: &AuthorityReadView<'_>,
        players: &SourcePlayerBook,
        companions: &SourceCompanionBook,
        session_radius: impl Fn(SessionKey) -> Option<u8>,
        observer: Option<(SessionKey, Dimension, ChunkPos, u8)>,
    ) -> Result<Self, ServerError> {
        let mut owners: Vec<SourceOwner> = Vec::with_capacity(MAX_SOURCE_OWNERS);
        let mut player_owners = 0usize;
        for (session, entry) in players.entries.iter() {
            let Some(radius) = session_radius(*session) else {
                continue;
            };
            let actor = read.actor(ActorKey::Player(*session));
            let owner = match actor {
                Some(record) if record.lifecycle == ActorLifecycle::Active => {
                    let center =
                        position_chunk(record.dimension, record.motion.position().get()).pos;
                    SourceOwner {
                        key: OwnerKey::Player(*session),
                        active: true,
                        dimension: record.dimension,
                        center,
                        radius,
                        pending: player_pending_facts(&entry.restore, center),
                    }
                }
                Some(record) if record.lifecycle == ActorLifecycle::Pending => {
                    let anchor = entry.restore.subscription_anchor();
                    SourceOwner {
                        key: OwnerKey::Player(*session),
                        active: false,
                        dimension: record.dimension,
                        center: anchor,
                        radius,
                        pending: player_pending_facts(&entry.restore, anchor),
                    }
                }
                _ => continue,
            };
            player_owners += 1;
            owners.push(owner);
        }
        let mut companion_owners = 0usize;
        for (id, scan) in companions.entries.iter() {
            let actor = ActorKey::Companion(*id);
            let owner = match read.actor(actor) {
                Some(record) if record.lifecycle == ActorLifecycle::Active => {
                    let center =
                        position_chunk(record.dimension, record.motion.position().get()).pos;
                    SourceOwner {
                        key: OwnerKey::Companion(*id),
                        active: true,
                        dimension: record.dimension,
                        center,
                        radius: 1,
                        pending: companion_pending_facts(scan),
                    }
                }
                Some(record) if record.lifecycle == ActorLifecycle::Pending => SourceOwner {
                    key: OwnerKey::Companion(*id),
                    active: false,
                    dimension: record.dimension,
                    center: scan.subscription_anchor(),
                    radius: 1,
                    pending: companion_pending_facts(scan),
                },
                _ => continue,
            };
            companion_owners += 1;
            owners.push(owner);
        }
        if player_owners > MAX_SOURCE_PLAYERS {
            return Err(ServerError::Capacity {
                resource: Resource::Players,
                limit: MAX_SOURCE_PLAYERS,
                observed: player_owners,
            });
        }
        if companion_owners > MAX_SOURCE_COMPANIONS {
            return Err(ServerError::Internal {
                invariant: "source owner bound",
            });
        }
        if let Some((_, dimension, center, radius)) = observer {
            owners.push(SourceOwner {
                key: OwnerKey::Observer,
                active: true,
                dimension,
                center,
                radius,
                pending: BTreeMap::new(),
            });
        }
        owners.sort_unstable_by_key(|owner| owner.key);
        Ok(Self { owners })
    }

    pub(crate) fn player_subscription(
        &self,
        session: SessionKey,
    ) -> Result<Option<(ChunkKey, BTreeSet<ChunkKey>)>, ServerError> {
        let Some(owner) = self
            .owners
            .iter()
            .find(|owner| owner.key == OwnerKey::Player(session))
        else {
            return Ok(None);
        };
        let mut wanted = wanted_square(owner.dimension, owner.center, owner.radius)?;
        wanted.extend(owner.pending.keys().copied());
        if wanted.len() > MAX_SOURCE_KEYS {
            return Err(ServerError::Capacity {
                resource: Resource::ChunkWants,
                limit: MAX_SOURCE_KEYS,
                observed: wanted.len(),
            });
        }
        Ok(Some((
            ChunkKey {
                dimension: owner.dimension,
                pos: owner.center,
            },
            wanted,
        )))
    }

    pub(crate) fn wanted(&self) -> Result<BTreeSet<ChunkKey>, ServerError> {
        let mut union = BTreeSet::new();
        for owner in &self.owners {
            if owner.active || matches!(owner.key, OwnerKey::Player(_)) {
                union.extend(wanted_square(owner.dimension, owner.center, owner.radius)?);
            }
            union.extend(owner.pending.keys().copied());
        }
        let limit = if self
            .owners
            .iter()
            .any(|owner| owner.key == OwnerKey::Observer)
        {
            super::super::acquisition::MAX_WANTS_WITH_OBSERVER
        } else {
            MAX_SOURCE_KEYS
        };
        if union.len() > limit {
            return Err(ServerError::Capacity {
                resource: Resource::ChunkWants,
                limit,
                observed: union.len(),
            });
        }
        Ok(union)
    }

    pub(crate) fn companion_keys(&self) -> Result<Vec<ChunkKey>, ServerError> {
        let mut keys = BTreeSet::new();
        for owner in &self.owners {
            if !matches!(owner.key, OwnerKey::Companion(_)) {
                continue;
            }
            if owner.active {
                keys.extend(wanted_square(owner.dimension, owner.center, owner.radius)?);
            }
            keys.extend(owner.pending.keys().copied());
        }
        Ok(keys.into_iter().collect())
    }
}
