use super::super::KernelError;
use super::{Materials, OverworldUnderground, OverworldVegetation, TreeSpecies};

/// Non-persistent leaf state IDs indexed by `distance - 1` (`0..7` for distances `1..=7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeafDistancePalette {
    pub oak: [u16; 7],
    pub birch: [u16; 7],
    pub spruce: [u16; 7],
    pub jungle: [u16; 7],
    pub acacia: [u16; 7],
}

impl LeafDistancePalette {
    pub const fn for_species(&self, species: TreeSpecies) -> &[u16; 7] {
        match species {
            TreeSpecies::Oak => &self.oak,
            TreeSpecies::Birch => &self.birch,
            TreeSpecies::Spruce => &self.spruce,
            TreeSpecies::Jungle => &self.jungle,
            TreeSpecies::Acacia => &self.acacia,
        }
    }

    pub const fn extra_ids(&self) -> [u16; 30] {
        [
            self.oak[1],
            self.oak[2],
            self.oak[3],
            self.oak[4],
            self.oak[5],
            self.oak[6],
            self.birch[1],
            self.birch[2],
            self.birch[3],
            self.birch[4],
            self.birch[5],
            self.birch[6],
            self.spruce[1],
            self.spruce[2],
            self.spruce[3],
            self.spruce[4],
            self.spruce[5],
            self.spruce[6],
            self.jungle[1],
            self.jungle[2],
            self.jungle[3],
            self.jungle[4],
            self.jungle[5],
            self.jungle[6],
            self.acacia[1],
            self.acacia[2],
            self.acacia[3],
            self.acacia[4],
            self.acacia[5],
            self.acacia[6],
        ]
    }

    pub fn contains_leaf(&self, block: u16) -> bool {
        self.oak.contains(&block)
            || self.birch.contains(&block)
            || self.spruce.contains(&block)
            || self.jungle.contains(&block)
            || self.acacia.contains(&block)
    }

    pub(super) fn validate(
        &self,
        materials: &Materials,
        snow_layer: u16,
        lava: u16,
        underground: &OverworldUnderground,
        vegetation: &OverworldVegetation,
    ) -> Result<(), KernelError> {
        if self.oak[0] != materials.leaves
            || self.birch[0] != vegetation.birch_leaves
            || self.spruce[0] != vegetation.spruce_leaves
            || self.jungle[0] != vegetation.jungle_leaves
            || self.acacia[0] != vegetation.acacia_leaves
        {
            return Err(KernelError::InvalidInput);
        }
        let base_materials = materials.as_slice();
        let underground_ids = underground.as_slice();
        let vegetation_ids = vegetation.as_slice();
        let extra = self.extra_ids();
        for (i, &id) in extra.iter().enumerate() {
            if id == snow_layer
                || id == lava
                || base_materials.contains(&id)
                || underground_ids.contains(&id)
                || vegetation_ids.contains(&id)
                || extra[i + 1..].contains(&id)
            {
                return Err(KernelError::InvalidInput);
            }
        }
        Ok(())
    }
}
