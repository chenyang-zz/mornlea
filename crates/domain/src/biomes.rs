use crate::identity::DomainError;
use crate::locations::BlockPos;
use crate::sections::{MAX_Y, MIN_Y, SECTIONS_PER_CHUNK};

/// Number of registered biome IDs (`0..BIOME_ID_MAX`).
pub const BIOME_ID_MAX: u8 = 13;

/// Edge length of one biome quart cell in blocks.
pub const BIOME_QUART_SIZE: i32 = 4;

/// Number of biome quart cells along one 16-block section axis.
pub const BIOMES_PER_AXIS: usize = 4;

/// Number of biome quart cells stored per 16x16x16 section (`4 * 4 * 4`).
pub const BIOMES_PER_SECTION: usize = BIOMES_PER_AXIS * BIOMES_PER_AXIS * BIOMES_PER_AXIS;

/// Total biome quart cells per full-height chunk (`24 * 64 = 1536`).
pub const BIOMES_PER_CHUNK: usize = SECTIONS_PER_CHUNK * BIOMES_PER_SECTION;

/// Authoritative biome identifier in `0..BIOME_ID_MAX`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BiomeId(u8);

impl BiomeId {
    pub const PLAINS: Self = Self(0);
    pub const FOREST: Self = Self(1);
    pub const BIRCH_FOREST: Self = Self(2);
    pub const TAIGA: Self = Self(3);
    pub const DESERT: Self = Self(4);
    pub const SNOWY_PLAINS: Self = Self(5);
    pub const SWAMP: Self = Self(6);
    pub const OCEAN: Self = Self(7);
    pub const BEACH: Self = Self(8);
    pub const MOUNTAINS: Self = Self(9);
    pub const DEPTHS: Self = Self(10);
    pub const JUNGLE: Self = Self(11);
    pub const SAVANNA: Self = Self(12);

    pub fn new(id: u8) -> Result<Self, DomainError> {
        if !registered_biome(id) {
            return Err(DomainError::InvalidBiome);
        }
        Ok(Self(id))
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    pub const fn name(self) -> &'static str {
        BIOME_NAMES[self.0 as usize]
    }

    pub const fn display_name(self) -> &'static str {
        BIOME_DISPLAY_NAMES[self.0 as usize]
    }
}

pub const ALL_BIOMES: [BiomeId; BIOME_ID_MAX as usize] = [
    BiomeId::PLAINS,
    BiomeId::FOREST,
    BiomeId::BIRCH_FOREST,
    BiomeId::TAIGA,
    BiomeId::DESERT,
    BiomeId::SNOWY_PLAINS,
    BiomeId::SWAMP,
    BiomeId::OCEAN,
    BiomeId::BEACH,
    BiomeId::MOUNTAINS,
    BiomeId::DEPTHS,
    BiomeId::JUNGLE,
    BiomeId::SAVANNA,
];

const BIOME_NAMES: [&str; BIOME_ID_MAX as usize] = [
    "plains",
    "forest",
    "birch_forest",
    "taiga",
    "desert",
    "snowy_plains",
    "swamp",
    "ocean",
    "beach",
    "mountains",
    "depths",
    "jungle",
    "savanna",
];

const BIOME_DISPLAY_NAMES: [&str; BIOME_ID_MAX as usize] = [
    "Plains",
    "Forest",
    "Birch Forest",
    "Taiga",
    "Desert",
    "Snowy Plains",
    "Swamp",
    "Ocean",
    "Beach",
    "Mountains",
    "Depths",
    "Jungle",
    "Savanna",
];

pub const fn registered_biome(id: u8) -> bool {
    id < BIOME_ID_MAX
}

/// Section-local quart cell index in Y-Z-X order: `(qy << 4) | (qz << 2) | qx`.
pub const fn quart_cell_index(local_qx: usize, local_qy: usize, local_qz: usize) -> usize {
    (local_qy << 4) | (local_qz << 2) | local_qx
}

/// Maps a world block position to `(section_index, quart_cell_index)`, or `None` outside `MIN_Y..MAX_Y`.
pub fn chunk_biome_cell(position: BlockPos) -> Option<(usize, usize)> {
    if !(MIN_Y..MAX_Y).contains(&position.y()) {
        return None;
    }
    let y_offset = (position.y() - MIN_Y) as usize;
    let section = y_offset >> 4;
    let local_qx = ((position.x() & 15) >> 2) as usize;
    let local_qy = (y_offset & 15) >> 2;
    let local_qz = ((position.z() & 15) >> 2) as usize;
    Some((section, quart_cell_index(local_qx, local_qy, local_qz)))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BiomeSectionParts {
    Single(BiomeId),
    Dense(Box<[BiomeId; BIOMES_PER_SECTION]>),
}

/// Compact 4x4x4 biome storage for one 16x16x16 chunk section.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BiomeSection {
    storage: BiomeSectionParts,
}

impl BiomeSection {
    pub fn single(biome: BiomeId) -> Self {
        Self {
            storage: BiomeSectionParts::Single(biome),
        }
    }

    /// Compacts uniform dense grids into `Single` so callers observe canonical storage.
    pub fn from_dense(cells: [BiomeId; BIOMES_PER_SECTION]) -> Self {
        let first = cells[0];
        if cells[1..].iter().all(|&cell| cell == first) {
            return Self::single(first);
        }
        Self {
            storage: BiomeSectionParts::Dense(Box::new(cells)),
        }
    }

    pub fn from_raw_single(raw: u8) -> Result<Self, DomainError> {
        Ok(Self::single(BiomeId::new(raw)?))
    }

    pub fn from_raw_dense(cells: &[u8; BIOMES_PER_SECTION]) -> Result<Self, DomainError> {
        let mut checked = [BiomeId::PLAINS; BIOMES_PER_SECTION];
        for (dst, &raw) in checked.iter_mut().zip(cells.iter()) {
            *dst = BiomeId::new(raw)?;
        }
        Ok(Self::from_dense(checked))
    }

    pub fn biome_at(&self, index: usize) -> Option<BiomeId> {
        if index >= BIOMES_PER_SECTION {
            return None;
        }
        Some(match &self.storage {
            BiomeSectionParts::Single(biome) => *biome,
            BiomeSectionParts::Dense(cells) => cells[index],
        })
    }

    pub fn as_single(&self) -> Option<BiomeId> {
        match &self.storage {
            BiomeSectionParts::Single(biome) => Some(*biome),
            BiomeSectionParts::Dense(_) => None,
        }
    }

    pub fn as_dense(&self) -> Option<&[BiomeId; BIOMES_PER_SECTION]> {
        match &self.storage {
            BiomeSectionParts::Single(_) => None,
            BiomeSectionParts::Dense(cells) => Some(cells),
        }
    }

    pub fn into_parts(self) -> BiomeSectionParts {
        self.storage
    }
}

/// Returns uniform single-biome storage for all sections in one chunk.
pub fn uniform_biome_column(biome: BiomeId) -> Box<[BiomeSection; SECTIONS_PER_CHUNK]> {
    Box::new(std::array::from_fn(|_| BiomeSection::single(biome)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn biome_ids_validate_and_expose_names() {
        assert_eq!(ALL_BIOMES.len(), usize::from(BIOME_ID_MAX));
        assert_eq!(BIOMES_PER_SECTION, 64);
        assert_eq!(BIOMES_PER_CHUNK, 1536);

        let expected = [
            (BiomeId::PLAINS, 0, "plains", "Plains"),
            (BiomeId::FOREST, 1, "forest", "Forest"),
            (BiomeId::BIRCH_FOREST, 2, "birch_forest", "Birch Forest"),
            (BiomeId::TAIGA, 3, "taiga", "Taiga"),
            (BiomeId::DESERT, 4, "desert", "Desert"),
            (BiomeId::SNOWY_PLAINS, 5, "snowy_plains", "Snowy Plains"),
            (BiomeId::SWAMP, 6, "swamp", "Swamp"),
            (BiomeId::OCEAN, 7, "ocean", "Ocean"),
            (BiomeId::BEACH, 8, "beach", "Beach"),
            (BiomeId::MOUNTAINS, 9, "mountains", "Mountains"),
            (BiomeId::DEPTHS, 10, "depths", "Depths"),
            (BiomeId::JUNGLE, 11, "jungle", "Jungle"),
            (BiomeId::SAVANNA, 12, "savanna", "Savanna"),
        ];
        for (index, (biome, raw, name, display)) in expected.into_iter().enumerate() {
            assert_eq!(ALL_BIOMES[index], biome);
            assert!(registered_biome(raw));
            assert_eq!(BiomeId::new(raw), Ok(biome));
            assert_eq!(biome.get(), raw);
            assert_eq!(biome.name(), name);
            assert_eq!(biome.display_name(), display);
        }
        assert!(!registered_biome(BIOME_ID_MAX));
        assert_eq!(BiomeId::new(BIOME_ID_MAX), Err(DomainError::InvalidBiome));
        assert_eq!(BiomeId::new(u8::MAX), Err(DomainError::InvalidBiome));
    }

    #[test]
    fn chunk_biome_cell_maps_bounds_and_negative_coordinates() {
        assert_eq!(chunk_biome_cell(BlockPos::new(0, MIN_Y - 1, 0)), None);
        assert_eq!(chunk_biome_cell(BlockPos::new(0, MAX_Y, 0)), None);

        assert_eq!(
            chunk_biome_cell(BlockPos::new(0, MIN_Y, 0)),
            Some((0, quart_cell_index(0, 0, 0)))
        );
        assert_eq!(
            chunk_biome_cell(BlockPos::new(3, MIN_Y + 3, 3)),
            Some((0, quart_cell_index(0, 0, 0)))
        );
        assert_eq!(
            chunk_biome_cell(BlockPos::new(4, MIN_Y + 8, 12)),
            Some((0, quart_cell_index(1, 2, 3)))
        );
        assert_eq!(
            chunk_biome_cell(BlockPos::new(-1, -1, -1)),
            Some((3, quart_cell_index(3, 3, 3)))
        );
        assert_eq!(
            chunk_biome_cell(BlockPos::new(-16, 0, -16)),
            Some((4, quart_cell_index(0, 0, 0)))
        );
        assert_eq!(
            chunk_biome_cell(BlockPos::new(-5, MAX_Y - 1, -13)),
            Some((SECTIONS_PER_CHUNK - 1, quart_cell_index(2, 3, 0)))
        );
    }

    #[test]
    fn biome_section_compacts_uniform_inputs_and_rejects_unregistered_ids() {
        let single = BiomeSection::single(BiomeId::TAIGA);
        assert_eq!(single.as_single(), Some(BiomeId::TAIGA));
        assert_eq!(single.as_dense(), None);
        assert_eq!(single.biome_at(0), Some(BiomeId::TAIGA));
        assert_eq!(
            single.biome_at(BIOMES_PER_SECTION - 1),
            Some(BiomeId::TAIGA)
        );
        assert_eq!(single.biome_at(BIOMES_PER_SECTION), None);

        let collapsed = BiomeSection::from_dense([BiomeId::DESERT; BIOMES_PER_SECTION]);
        assert_eq!(collapsed.as_single(), Some(BiomeId::DESERT));
        assert_eq!(collapsed.as_dense(), None);

        let raw_uniform = [BiomeId::SWAMP.get(); BIOMES_PER_SECTION];
        let collapsed_raw = BiomeSection::from_raw_dense(&raw_uniform).unwrap();
        assert_eq!(collapsed_raw.as_single(), Some(BiomeId::SWAMP));

        let mut mixed_raw = [BiomeId::PLAINS.get(); BIOMES_PER_SECTION];
        mixed_raw[quart_cell_index(1, 2, 3)] = BiomeId::MOUNTAINS.get();
        let dense = BiomeSection::from_raw_dense(&mixed_raw).unwrap();
        assert_eq!(dense.as_single(), None);
        assert!(dense.as_dense().is_some());
        assert_eq!(dense.biome_at(0), Some(BiomeId::PLAINS));
        assert_eq!(
            dense.biome_at(quart_cell_index(1, 2, 3)),
            Some(BiomeId::MOUNTAINS)
        );
        assert_eq!(dense.biome_at(BIOMES_PER_SECTION), None);
        assert!(matches!(dense.into_parts(), BiomeSectionParts::Dense(_)));

        assert_eq!(
            BiomeSection::from_raw_single(BIOME_ID_MAX),
            Err(DomainError::InvalidBiome)
        );
        let mut invalid_raw = [BiomeId::PLAINS.get(); BIOMES_PER_SECTION];
        invalid_raw[BIOMES_PER_SECTION - 1] = BIOME_ID_MAX;
        assert_eq!(
            BiomeSection::from_raw_dense(&invalid_raw),
            Err(DomainError::InvalidBiome)
        );
    }
}
