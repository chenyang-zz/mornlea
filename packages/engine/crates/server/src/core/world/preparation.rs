use super::*;

impl PreparedChunk {
    pub fn try_new(
        key: ChunkKey,
        generation: u64,
        loaded: RecoveredChunk,
    ) -> Result<Self, ServerError> {
        if generation == 0 {
            return Err(ServerError::InvalidInput {
                field: "chunk_generation",
            });
        }
        if loaded.revision == 0 || loaded.persisted_revision > loaded.revision {
            return Err(ServerError::InvalidInput {
                field: "chunk_revision",
            });
        }
        let ready = ReadyChunk::try_new(key, generation, loaded.revision, loaded.chunk)?;
        let drops = DropState::new(
            key,
            ready
                .drop_slots()
                .try_into()
                .expect("validated fixed drops"),
        );
        let containers = ready.container_state();
        Ok(Self {
            ready,
            drops,
            containers,
            persisted_revision: loaded.persisted_revision,
            needs_rewrite: loaded.needs_rewrite,
            recovered: loaded.recovered,
        })
    }

    pub fn key(&self) -> ChunkKey {
        self.ready.key
    }
    pub fn generation(&self) -> u64 {
        self.ready.generation
    }
    pub fn revision(&self) -> u64 {
        self.ready.revision
    }
    pub fn persisted_revision(&self) -> u64 {
        self.persisted_revision
    }
    pub fn needs_rewrite(&self) -> bool {
        self.needs_rewrite
    }
    pub fn recovered(&self) -> bool {
        self.recovered
    }

    /// Moves fixed slot owners prepared off tick alongside the immutable base.
    pub(crate) fn into_live_parts(
        self,
    ) -> (ReadyChunk, DropState, ContainerState, u64, bool, bool) {
        (
            self.ready,
            self.drops,
            self.containers,
            self.persisted_revision,
            self.needs_rewrite,
            self.recovered,
        )
    }

    /// Move the prepared base and facts into their authority owner without
    /// expanding, decoding or copying a chunk body on the tick.
    pub fn into_parts(self) -> (ReadyChunk, u64, bool, bool) {
        (
            self.ready,
            self.persisted_revision,
            self.needs_rewrite,
            self.recovered,
        )
    }
}
