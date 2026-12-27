use super::super::*;

const OVERFLOW_FAILURE: ServerError = ServerError::Internal {
    invariant: "source player exit overflow",
};

impl AuthorityState {
    pub(super) fn prepare_retire_overflow_drops(
        &self,
        session: SessionKey,
        overflow: &[storage::ItemStack],
    ) -> Result<(ChunkKey, DropState), ServerError> {
        self.prepare_player_overflow_drops(session, overflow)
            .ok_or(OVERFLOW_FAILURE)
    }

    pub(in crate::core::state) fn prepare_player_overflow_drops(
        &self,
        session: SessionKey,
        overflow: &[storage::ItemStack],
    ) -> Option<(ChunkKey, DropState)> {
        let slot = self.residents.player_slots.get(&session)?;
        let actor = self
            .residents
            .actors
            .get(*slot)
            .filter(|a| a.key == ActorKey::Player(session))?;
        let (chunk_key, _) = drop_store::location(actor.dimension, actor.motion.position()).ok()?;
        if !self.acquisition.available(chunk_key)
            || !self
                .residents
                .ready
                .get(&chunk_key)
                .is_some_and(|chunk| chunk.revision < u64::MAX)
        {
            return None;
        }
        let mut next_drops = self.residents.drops.get(&chunk_key)?.clone();
        let pickup_delay = self.residents.environment.as_ref().map_or(
            RuleTunables::source_defaults().player_drop_pickup_delay_ticks(),
            |env| env.tunables.player_drop_pickup_delay_ticks(),
        );
        for (index, chunk) in overflow.chunks(36).enumerate() {
            let batch = DropBatch::try_new(
                DropSource::Panel {
                    session,
                    sequence: self.next_tick.wrapping_add(index as u64),
                },
                actor.dimension,
                actor.motion.position(),
                chunk.to_vec(),
                pickup_delay,
            )
            .ok()?;
            next_drops.insert(chunk_key, &batch).ok()?;
        }
        Some((chunk_key, next_drops))
    }

    pub(super) fn commit_retire_overflow_drops(
        &mut self,
        chunk_key: ChunkKey,
        next_drops: DropState,
    ) {
        self.commit_player_overflow_drops(chunk_key, next_drops);
    }

    pub(in crate::core::state) fn commit_player_overflow_drops(
        &mut self,
        chunk_key: ChunkKey,
        mut next_drops: DropState,
    ) {
        let dirty = next_drops.dirty;
        next_drops.dirty = false;
        self.residents.drops.insert(chunk_key, next_drops);
        let chunk = self
            .residents
            .ready
            .get_mut(&chunk_key)
            .expect("validated ready chunk");
        chunk.finish_tick(dirty);
        self.acquisition.committed(
            chunk_key,
            chunk.generation,
            chunk.revision,
            chunk.payload_estimate(),
        );
    }
}
