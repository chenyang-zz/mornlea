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

pub(super) fn collect_pending_composters(
    key: ChunkKey,
    sections: &[ContainerSnapshot],
    frequencies: &[Arc<SectionFrequencies>; 24],
) -> Option<Arc<[BlockPos]>> {
    let target = domain::blocks::BlockState::composter(7)
        .expect("composter level 7")
        .id();
    let target_idx = usize::from(target);
    let base_x = key.pos.x().checked_mul(16)?;
    let base_z = key.pos.z().checked_mul(16)?;
    let mut positions = Vec::new();
    for (section_idx, section) in sections.iter().enumerate() {
        let count = frequencies[section_idx].counts[target_idx];
        if count == 0 {
            continue;
        }
        let base_y = (section_idx as i32) * 16 - 64;
        if section.kind == StorageKind::Single {
            positions.reserve(4096);
            for cell in 0..4096 {
                positions.push(BlockPos::new(
                    base_x + (cell & 15) as i32,
                    base_y + (cell >> 8) as i32,
                    base_z + ((cell >> 4) & 15) as i32,
                ));
            }
        } else {
            positions.reserve(usize::from(count));
            for cell in 0..4096 {
                if section_block(section, cell) == target {
                    positions.push(BlockPos::new(
                        base_x + (cell & 15) as i32,
                        base_y + (cell >> 8) as i32,
                        base_z + ((cell >> 4) & 15) as i32,
                    ));
                }
            }
        }
    }
    (!positions.is_empty()).then(|| Arc::from(positions))
}
