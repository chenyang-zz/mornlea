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
        self.drops.entry(observed.key).or_insert_with(|| {
            DropState::new(observed.key, std::array::from_fn(|_| Default::default()))
        });
        self.blocks.insert((observed.key, observed.pos), observed);
    }

    /// Stages a container record for test setup, replacing any earlier record with the same reference.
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

    /// Stages an occupied drop slot for test setup; unsupported dimensions are ignored.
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
                .or_insert_with(|| DropState::new(key, std::array::from_fn(|_| Default::default())))
                .seed(key, record)
                .expect("fixture drop must have a unique valid slot");
        }
    }

    pub fn preload_mining(&mut self, progress: MiningProgress) {
        self.mining.insert(progress.actor, progress);
    }

    pub fn set_mining_mode(&mut self, session: SessionKey, mode: domain::mining::MiningMode) {
        if mode.is_creative() {
            self.mining_modes.insert(session, mode);
        } else {
            self.mining_modes.remove(&session);
        }
    }

    pub fn preload_companion_action(&mut self, action: CompanionActionEnvelope) {
        self.companions.push(action);
    }

    pub fn push_companion_action(&mut self, action: CompanionActionEnvelope) {
        self.companions.push(action);
    }

    pub(crate) fn discard_source_companion_actions(&mut self, id: CompanionId) {
        self.companions
            .retain(|envelope| envelope.companion_id != id);
    }
}
