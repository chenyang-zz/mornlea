use super::*;

impl std::fmt::Debug for ChunkSaveView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChunkSaveView")
            .field("key", &self.key())
            .field("generation", &self.generation())
            .field("revision", &self.revision())
            .finish()
    }
}

impl PartialEq for ChunkSaveView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ChunkSaveView {}

impl ChunkSaveView {
    pub fn key(&self) -> ChunkKey {
        self.0.key
    }
    pub fn generation(&self) -> u64 {
        self.0.generation
    }
    pub fn revision(&self) -> u64 {
        self.0.revision
    }

    /// Extracts owned checked network sections off tick; the byte charge counts
    /// section payloads only, excluding headers, framing and persistence slots.
    /// Callers must keep copying, validation and packing outside the authoritative tick.
    pub fn network_snapshot(&self) -> Result<(domain::ChunkSnapshot, usize), ServerError> {
        use domain::{ChunkSnapshot, ChunkSnapshotParts, PalettedSection};
        let invalid = || ServerError::InvalidInput {
            field: "chunk_network_snapshot",
        };
        if !self.0.estimate_valid || self.generation() == 0 || self.revision() == 0 {
            return Err(invalid());
        }
        let mut sections = Vec::with_capacity(24);
        let mut bytes = 0;
        for index in 0..24 {
            let (section, charge) = if self.0.network_compact_sections & (1 << index) == 0 {
                let source = &self.0.base.sections[index];
                match source.kind {
                    StorageKind::Single => (PalettedSection::single(source.single), 2),
                    StorageKind::Indexed => (
                        PalettedSection::indexed(
                            source.bits,
                            source.palette.clone().into_boxed_slice(),
                            source.packed.clone().into_boxed_slice(),
                        ),
                        source.packed.len() * 8 + source.palette.len() * 2,
                    ),
                    StorageKind::Direct => (
                        PalettedSection::direct(source.packed.clone().into_boxed_slice()),
                        source.packed.len() * 8,
                    ),
                }
            } else {
                let mut lookup = [u8::MAX; BLOCK_STATE_COUNT];
                let mut palette = Vec::with_capacity(BLOCK_STATE_COUNT);
                let mut cells = [0u8; 4096];
                for page_offset in 0..32 {
                    let page = index * 32 + page_offset;
                    let leaf = page_leaf(&self.0.pages, page);
                    for offset in 0..128 {
                        let cell = page_offset * 128 + offset;
                        let block = leaf.map_or_else(
                            || section_block(&self.0.base.sections[index], cell),
                            |values| values[offset],
                        );
                        #[cfg(test)]
                        NETWORK_EXPANSIONS.with(|count| count.set(count.get() + 1));
                        let slot = lookup.get_mut(usize::from(block)).ok_or_else(invalid)?;
                        if *slot == u8::MAX {
                            *slot = palette.len() as u8;
                            palette.push(block);
                        }
                        cells[cell] = *slot;
                    }
                }
                if palette.len() == 1 {
                    (PalettedSection::single(palette[0]), 2)
                } else {
                    let bits = if palette.len() <= 16 { 4 } else { 8 };
                    let per_word = 64 / usize::from(bits);
                    let mut words = vec![0; 4096 / per_word];
                    for (cell, slot) in cells.iter().enumerate() {
                        words[cell / per_word] |=
                            u64::from(*slot) << ((cell % per_word) * usize::from(bits));
                    }
                    let charge = words.len() * 8 + palette.len() * 2;
                    (
                        PalettedSection::indexed(
                            bits,
                            palette.into_boxed_slice(),
                            words.into_boxed_slice(),
                        ),
                        charge,
                    )
                }
            };
            sections.push(section.map_err(|_| invalid())?);
            bytes += charge;
        }
        let sections = sections
            .into_boxed_slice()
            .try_into()
            .map_err(|_| invalid())?;
        if self.0.base.biomes.len() != domain::SECTIONS_PER_CHUNK {
            return Err(invalid());
        }
        let mut biomes = Vec::with_capacity(domain::SECTIONS_PER_CHUNK);
        for source in &self.0.base.biomes {
            let biome = match source {
                storage::BiomeSnapshot::Single(id) => domain::BiomeSection::from_raw_single(*id),
                storage::BiomeSnapshot::Dense(cells) => domain::BiomeSection::from_raw_dense(cells),
            }
            .map_err(|_| invalid())?;
            bytes += if biome.as_single().is_some() {
                2
            } else {
                1 + domain::BIOMES_PER_SECTION
            };
            biomes.push(biome);
        }
        let biomes = biomes
            .into_boxed_slice()
            .try_into()
            .map_err(|_| invalid())?;
        let snapshot = ChunkSnapshot::try_new(ChunkSnapshotParts {
            dimension: self.key().dimension,
            chunk: self.key().pos,
            revision: self.revision(),
            sections,
            biomes,
        })
        .map_err(|_| invalid())?;
        Ok((snapshot, bytes))
    }

    /// Expands the captured target off the tick. The disk owner calls this
    /// before codec validation; authority admission and polls must never do so.
    pub fn materialize(&self) -> ChunkSave {
        #[cfg(test)]
        MATERIALIZATIONS.with(|count| count.set(count.get() + 1));
        let mut chunk = (*self.0.base).clone();
        let mut converted = BTreeSet::new();
        visit_pages(&self.0.pages, 0, &mut |page, cells| {
            for (offset, block) in cells.iter().enumerate() {
                apply_cell(&mut chunk, &mut converted, page * 128 + offset, *block);
            }
        });
        chunk.drops = self.0.drops.to_vec();
        chunk.furnaces = self.0.furnaces.to_vec();
        chunk.chests = self.0.chests.to_vec();
        ChunkSave {
            key: storage::ChunkKey {
                dimension: i32::from(self.key().dimension.get()),
                x: self.key().pos.x(),
                z: self.key().pos.z(),
            },
            revision: self.revision(),
            chunk,
        }
    }
}
