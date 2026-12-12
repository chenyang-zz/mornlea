use super::*;

impl SnapshotRegistry {
    pub fn try_new(
        clock: Arc<dyn Clock + Send + Sync>,
        entropy: Arc<dyn SnapshotEntropy>,
        mcp_endpoint: String,
    ) -> Result<Self, ServerError> {
        if mcp_endpoint.len() > 256
            || mcp_endpoint.is_empty()
            || mcp_endpoint.chars().any(|ch| ch.is_control())
        {
            return Err(invalid("mcp_endpoint"));
        }
        Ok(Self {
            shared: Arc::new(Shared {
                core: Mutex::new(Core {
                    closed: false,
                    by_id: HashMap::with_capacity(REGISTRY_CAPACITY),
                    by_bearer: HashMap::with_capacity(REGISTRY_CAPACITY),
                }),
                clock,
                entropy,
                endpoint: mcp_endpoint,
            }),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.shared.endpoint
    }

    fn reap_expired(&self, now: Instant) -> Vec<Arc<AtomicBool>> {
        let mut core = self.shared.core.lock().unwrap();
        let mut expired = Vec::new();
        core.by_id.retain(|_, record| {
            if now >= record.expires_at {
                expired.push(record.cancelled.clone());
                false
            } else {
                true
            }
        });
        if !expired.is_empty() {
            let live: Vec<[u8; 16]> = core.by_id.keys().copied().collect();
            core.by_bearer.retain(|_, id| live.contains(id));
        }
        drop(core);
        for flag in &expired {
            flag.store(true, Ordering::SeqCst);
        }
        expired
    }

    pub(super) fn register_shared(
        &self,
        namespace: NamespaceId,
        companion: domain::CompanionId,
        generation: u64,
        snapshot: PlanningSnapshot,
        deadline: Deadline,
    ) -> Result<SnapshotRegistration, ServerError> {
        if generation == 0 || snapshot.companion.companion_id != companion {
            return Err(invalid("snapshot_scope"));
        }
        let now = self.shared.clock.monotonic();
        if deadline.expired(now) {
            return Err(invalid("snapshot_deadline"));
        }
        let expires_at = deadline
            .instant()
            .checked_add(SNAPSHOT_EXPIRY_GRACE)
            .ok_or(invalid("snapshot_deadline"))?;
        self.reap_expired(now);
        {
            let core = self.shared.core.lock().unwrap();
            if core.closed {
                return Err(ServerError::InvalidState {
                    phase: crate::contracts::ServerPhase::Closed,
                });
            }
            if core.by_id.len() >= REGISTRY_CAPACITY {
                return Err(ServerError::Capacity {
                    resource: Resource::Snapshots,
                    limit: REGISTRY_CAPACITY,
                    observed: core.by_id.len(),
                });
            }
        }
        // Digest and identity work stays outside the owner lock; deadline and
        // capacity are rechecked before the record becomes visible.
        let (_, digest) = canonical_snapshot_digest(&snapshot)?;
        let frozen = snapshot;
        let mut uuid_raw = [0u8; 32];
        self.shared.entropy.fill(&mut uuid_raw)?;
        let mut uuid_bytes: [u8; 16] =
            uuid_raw[0..16].try_into().map_err(|_| invalid("entropy"))?;
        uuid_bytes[6] = uuid_bytes[6] & 0x0f | 0x40;
        uuid_bytes[8] = uuid_bytes[8] & 0x3f | 0x80;
        let id = SnapshotId::try_from_bytes(uuid_bytes).map_err(|_| invalid("entropy"))?;
        let mut capability_raw = [0u8; 32];
        self.shared.entropy.fill(&mut capability_raw)?;
        let bearer = base64_encode(&capability_raw, URL_ALPHABET, false);

        let now = self.shared.clock.monotonic();
        if deadline.expired(now) {
            return Err(invalid("snapshot_deadline"));
        }
        self.reap_expired(now);
        let mut core = self.shared.core.lock().unwrap();
        if core.closed {
            return Err(ServerError::InvalidState {
                phase: crate::contracts::ServerPhase::Closed,
            });
        }
        if core.by_id.len() >= REGISTRY_CAPACITY {
            return Err(ServerError::Capacity {
                resource: Resource::Snapshots,
                limit: REGISTRY_CAPACITY,
                observed: core.by_id.len(),
            });
        }
        if core.by_id.contains_key(&uuid_bytes) || core.by_bearer.contains_key(&bearer) {
            return Err(invalid("snapshot_identity"));
        }
        core.by_bearer.insert(bearer.clone(), uuid_bytes);
        core.by_id.insert(
            uuid_bytes,
            Record {
                capability: capability_raw,
                bearer,
                namespace,
                companion,
                generation,
                digest,
                snapshot: frozen,
                deadline,
                expires_at,
                cancelled: Arc::new(AtomicBool::new(false)),
            },
        );
        drop(core);
        SnapshotRegistration::try_new(
            id,
            digest,
            capability_raw.to_vec(),
            self.shared.endpoint.clone(),
        )
    }

    pub(super) fn finish_shared(&self, id: SnapshotId) -> Result<(), ServerError> {
        let mut core = self.shared.core.lock().unwrap();
        let record = core
            .by_id
            .remove(&id.bytes())
            .ok_or(invalid("snapshot_id"))?;
        core.by_bearer.remove(&record.bearer);
        drop(core);
        record.cancelled.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Idempotent blocking compatibility close. Deadline-aware owners use
    /// `close_until_shared` so contention cannot extend their cleanup budget.
    pub fn close_shared(&self) {
        let records = {
            let mut core = self.shared.core.lock().unwrap();
            Self::settle_close(&mut core)
        };
        drop(records);
    }

    /// Closes shared capabilities within one real monotonic deadline. Core
    /// contention times out without discarding records, allowing same-owner
    /// retry. Closed observation always follows complete lease cancellation.
    pub fn close_until_shared(&self, deadline: Deadline) -> Result<(), ServerError> {
        loop {
            match self.shared.core.try_lock() {
                Ok(mut core) => {
                    let records = Self::settle_close(&mut core);
                    drop(core);
                    // Snapshot payload destruction belongs outside ownership
                    // locking, after all retained lease flags are settled.
                    drop(records);
                    return Ok(());
                }
                Err(std::sync::TryLockError::Poisoned(_)) => {
                    return Err(ServerError::Internal {
                        invariant: "snapshot close",
                    });
                }
                Err(std::sync::TryLockError::WouldBlock) => {
                    let now = Instant::now();
                    if deadline.expired(now) {
                        return Err(ServerError::Timeout {
                            operation: Operation::Close,
                        });
                    }
                    std::thread::sleep(Duration::from_millis(1).min(deadline.instant() - now));
                }
            }
        }
    }

    fn settle_close(core: &mut Core) -> Vec<Record> {
        if core.closed {
            return Vec::new();
        }
        // At most REGISTRY_CAPACITY flags settle under the same mutex as the
        // closed bit; direct and cross-service callers share this completion.
        for record in core.by_id.values() {
            record.cancelled.store(true, Ordering::SeqCst);
        }
        core.closed = true;
        let records = core.by_id.drain().map(|(_, record)| record).collect();
        core.by_bearer.clear();
        records
    }

    /// Authorizes a bearer without copying the frozen snapshot. Every failure
    /// is the same unavailable error.
    pub fn authorize(&self, capability: &str) -> Result<SnapshotAuth, ServerError> {
        let presented = base64_url_decode(capability).ok_or_else(unavailable)?;
        if presented.len() != 32 {
            return Err(unavailable());
        }
        let now = self.shared.clock.monotonic();
        let mut core = self.shared.core.lock().unwrap();
        if core.closed {
            return Err(unavailable());
        }
        let id = core
            .by_bearer
            .get(capability)
            .copied()
            .ok_or_else(unavailable)?;
        let expired = match core.by_id.get(&id) {
            Some(record)
                if constant_time_eq(&record.capability, &presented) && now < record.expires_at =>
            {
                false
            }
            Some(_) => true,
            None => true,
        };
        if expired {
            let record = core.by_id.remove(&id);
            core.by_bearer.remove(capability);
            drop(core);
            if let Some(record) = record {
                record.cancelled.store(true, Ordering::SeqCst);
            }
            return Err(unavailable());
        }
        drop(core);
        Ok(SnapshotAuth {
            registry: Arc::downgrade(&self.shared),
            id,
        })
    }

    /// Materializes an authorization into an independent deep-copy lease.
    pub fn materialize(&self, auth: &SnapshotAuth) -> Result<SnapshotLease, ServerError> {
        let shared = auth.registry.upgrade().ok_or_else(unavailable)?;
        if !Arc::ptr_eq(&shared, &self.shared) {
            return Err(unavailable());
        }
        let now = self.shared.clock.monotonic();
        let fields = {
            let mut core = self.shared.core.lock().unwrap();
            if core.closed {
                return Err(unavailable());
            }
            let record = core.by_id.get(&auth.id).ok_or_else(unavailable)?;
            if now >= record.expires_at {
                let record = core.by_id.remove(&auth.id).ok_or_else(unavailable)?;
                core.by_bearer.remove(&record.bearer);
                let cancelled = record.cancelled.clone();
                drop(core);
                cancelled.store(true, Ordering::SeqCst);
                return Err(unavailable());
            }
            SnapshotLeaseFields {
                namespace: record.namespace,
                companion: record.companion,
                generation: record.generation,
                digest: record.digest,
                deadline: record.deadline,
                expires_at: record.expires_at,
                cancelled: record.cancelled.clone(),
            }
        };
        if fields.cancelled.load(Ordering::SeqCst) {
            return Err(unavailable());
        }
        // The stored snapshot is never mutated after insert, but presence and
        // expiry are revalidated under the lock so a concurrent finish or
        // expiry between the two passes cannot hand out a dead lease.
        let snapshot = {
            let mut core = self.shared.core.lock().unwrap();
            let record = core.by_id.get(&auth.id).ok_or_else(unavailable)?;
            if now >= record.expires_at {
                let record = core.by_id.remove(&auth.id).ok_or_else(unavailable)?;
                core.by_bearer.remove(&record.bearer);
                let cancelled = record.cancelled.clone();
                drop(core);
                cancelled.store(true, Ordering::SeqCst);
                return Err(unavailable());
            }
            record.snapshot.clone()
        };
        if fields.cancelled.load(Ordering::SeqCst) {
            return Err(unavailable());
        }
        Ok(SnapshotLease {
            id: SnapshotId::try_from_bytes(auth.id).map_err(|_| unavailable())?,
            namespace: fields.namespace,
            companion: fields.companion,
            generation: fields.generation,
            digest: fields.digest,
            snapshot,
            deadline: fields.deadline,
            expires_at: fields.expires_at,
            cancelled: fields.cancelled,
        })
    }

    /// Authorize-then-materialize for direct callers.
    pub fn lookup(&self, capability: &str) -> Result<SnapshotLease, ServerError> {
        let auth = self.authorize(capability)?;
        self.materialize(&auth)
    }
}
