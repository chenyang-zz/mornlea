use super::*;

/// Retained player pending keys: every key measures dimensionlessly against
/// the owner's captured or current center, so a cross-dimension restore key
/// keeps a real squared distance instead of a manufactured zero.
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

/// Retained companion pending keys with their retained scan distances; keys
/// without a valid retained distance contribute no manufactured value.
fn companion_pending_facts(scan: &PendingRestore) -> BTreeMap<ChunkKey, i64> {
    scan.pending_keys()
        .into_iter()
        .filter_map(|key| scan.pending_distance_squared(key).map(|d| (key, d)))
        .collect()
}

/// The squared distance one owner holds toward one queried key, or `None`
/// when this owner does not want the key. Membership is the owner's own
/// inclusive square (both axis deltas within the radius) or an exact
/// retained pending key; owners never want other dimensions' squares, and
/// pending companions want their retained pending keys only.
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

/// Owner membership and distance core over copied scalar facts: pending
/// keys keep their retained distance, squares include every column with
/// both axis deltas within the radius in the owner's own dimension, and
/// distances widen before subtraction with no clipping.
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
        // Pending companions want their retained pending keys only.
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

/// Sorts candidate rankings by distance, then by chunk key order.
pub(super) fn rank_keys(candidates: impl Iterator<Item = (i64, ChunkKey)>) -> Vec<ChunkKey> {
    let mut ranked: Vec<(i64, ChunkKey)> = candidates.collect();
    ranked.sort_unstable();
    ranked.into_iter().map(|(_, key)| key).collect()
}

/// Sorts one whole-want union by priority: each key ranks by the minimum
/// squared distance any wanting owner holds, then by chunk key order.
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
    /// Collects the bounded owner facts over the borrowed read view and the
    /// reducer's real retained source books: at most eight players and four
    /// registered companions, sorted by actor key. Removed actors, non-Active
    /// sessions and unregistered scans contribute nothing; no fabricated
    /// scan facts are assigned.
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
            // A registered session with an Active-scoped radius admits one
            // owner; non-Active sessions keep no automatic goals.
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
                    // Pending registered player: the exact captured anchor
                    // keeps the full radius square in the actor dimension,
                    // plus the retained pending keys including cross-D.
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
                // Dead, respawning or absent actors keep no automatic goals.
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
                Some(record) if record.lifecycle == ActorLifecycle::Pending => {
                    // Pending registered companions want their retained
                    // pending keys only.
                    SourceOwner {
                        key: OwnerKey::Companion(*id),
                        active: false,
                        dimension: record.dimension,
                        center: scan.subscription_anchor(),
                        radius: 1,
                        pending: companion_pending_facts(scan),
                    }
                }
                // Completed, dead, respawning or absent actors contribute
                // nothing even while the book retains their entry.
                _ => continue,
            };
            companion_owners += 1;
            owners.push(owner);
        }
        // The books bound registration, so an exceeded bound is refused rather
        // than silently truncated. Player overflow is the typed player-plane
        // capacity error; companion overflow remains an invariant failure.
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

    /// One registered player's captured subscription, independent of other owners.
    /// Geometry and count failures remain hard errors; no partial wanted set escapes.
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

    /// The full whole-want union: every player or active owner contributes
    /// its own-dimension checked square, and every owner contributes its
    /// retained pending keys. One aggregate ceiling refuses overflow.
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

    /// The keys companion owners want this tick: an active radius-one square
    /// plus retained pending keys, bounded by the four-owner registration.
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
