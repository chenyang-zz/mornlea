use super::*;

impl<'a> TickContext<'a> {
    pub fn preload_inventory(&mut self, actor: ActorKey, record: InventoryRecord) {
        self.inventories.insert(actor, record);
    }

    /// Seeds a sparse-only fixture. Complete Ready fixtures use their compact
    /// chunk input so cell setup cannot bypass the derived height cache.
    pub fn preload_block(&mut self, observed: BlockObservation) {
        assert!(
            !self.ready.contains_key(&observed.key),
            "sparse fixture cells cannot override Ready chunks"
        );
        self.drops
            .entry(observed.key)
            .or_insert_with(|| DropState::new(observed.key, [Default::default(); 32]));
        self.blocks.insert((observed.key, observed.pos), observed);
    }

    /// Stages one container record for fixture-driven resolver preflight,
    /// replacing any earlier record with the same reference. Production
    /// container commits stage container deltas through the container
    /// staging arm instead; this entry point stays test setup only.
    pub fn preload_container(&mut self, record: ContainerRecord) {
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: record.reference.chunk(),
        };
        if let Some(chunk) = self.container_chunks.get(&key) {
            assert_eq!(
                chunk.record(key, record.reference).as_ref(),
                Some(&record),
                "fixture record cannot override Ready container slots"
            );
        } else {
            self.containers.insert(record.reference, record);
        }
    }

    /// Stages one occupied drop slot for fixture-driven capacity preflight,
    /// filed under the chunk its drop identity names. A drop identity naming
    /// a dimension outside the supported pair has no chunk key and is
    /// ignored rather than silently re-homed.
    pub fn preload_drop(&mut self, record: DropRecord) {
        if let Some(dimension) = u8::try_from(record.id.dimension())
            .ok()
            .and_then(|raw| Dimension::new(raw).ok())
        {
            let key = ChunkKey {
                dimension,
                pos: record.id.chunk(),
            };
            self.drops
                .entry(key)
                .or_insert_with(|| DropState::new(key, [Default::default(); 32]))
                .seed(key, record)
                .expect("fixture drop must have a unique valid slot");
        }
    }

    /// Stages one mining progress record for fixture-driven progression,
    /// replacing any earlier record for the same actor. Progress is transient
    /// tick state owned by the mining provider; it never reaches a save.
    pub fn preload_mining(&mut self, progress: MiningProgress) {
        self.mining.insert(progress.actor, progress);
    }

    /// Stages one companion action envelope for fixture-driven intent reads,
    /// appended in arrival order. Intake validation and admission stay with
    /// the companion ingress owner; the tick reducer owns queue ordering.
    pub fn preload_companion_action(&mut self, action: CompanionActionEnvelope) {
        self.companions.push(action);
    }

    /// Production companion feed. The serial reducer pushes exactly the
    /// drained intake queue in drain order, so admission and bounds stay with
    /// the ingress owner and this mirrors the fixture preload with no second
    /// bound of its own.
    pub fn push_companion_action(&mut self, action: CompanionActionEnvelope) {
        self.companions.push(action);
    }

    /// Drops only the given companion's queued action envelopes after its
    /// activation; every other identity's order and content stay untouched.
    pub(crate) fn discard_source_companion_actions(&mut self, id: CompanionId) {
        self.companions
            .retain(|envelope| envelope.companion_id != id);
    }
}
