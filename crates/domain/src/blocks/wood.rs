use crate::items::{
    ITEM_ACACIA_LEAVES, ITEM_ACACIA_LOG, ITEM_ACACIA_PLANKS, ITEM_ACACIA_SAPLING,
    ITEM_BIRCH_LEAVES, ITEM_BIRCH_LOG, ITEM_BIRCH_PLANKS, ITEM_BIRCH_SAPLING, ITEM_JUNGLE_LEAVES,
    ITEM_JUNGLE_LOG, ITEM_JUNGLE_PLANKS, ITEM_JUNGLE_SAPLING, ITEM_LEAVES, ITEM_OAK_LOG,
    ITEM_OAK_PLANKS, ITEM_SAPLING, ITEM_SPRUCE_LEAVES, ITEM_SPRUCE_LOG, ITEM_SPRUCE_PLANKS,
    ITEM_SPRUCE_SAPLING,
};

use super::props::Axis;
use super::state::{BlockProps, BlockState};
use super::types::BlockId;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[repr(u8)]
pub enum WoodSpecies {
    Oak = 0,
    Birch = 1,
    Spruce = 2,
    Jungle = 3,
    Acacia = 4,
}

impl WoodSpecies {
    pub const ALL: [Self; 5] = [
        Self::Oak,
        Self::Birch,
        Self::Spruce,
        Self::Jungle,
        Self::Acacia,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Oak => "oak",
            Self::Birch => "birch",
            Self::Spruce => "spruce",
            Self::Jungle => "jungle",
            Self::Acacia => "acacia",
        }
    }

    pub const fn log_block(self) -> BlockId {
        match self {
            Self::Oak => BlockId::OakLog,
            Self::Birch => BlockId::BirchLog,
            Self::Spruce => BlockId::SpruceLog,
            Self::Jungle => BlockId::JungleLog,
            Self::Acacia => BlockId::AcaciaLog,
        }
    }

    pub const fn planks_block(self) -> BlockId {
        match self {
            Self::Oak => BlockId::OakPlanks,
            Self::Birch => BlockId::BirchPlanks,
            Self::Spruce => BlockId::SprucePlanks,
            Self::Jungle => BlockId::JunglePlanks,
            Self::Acacia => BlockId::AcaciaPlanks,
        }
    }

    pub const fn leaves_block(self) -> BlockId {
        match self {
            Self::Oak => BlockId::Leaves,
            Self::Birch => BlockId::BirchLeaves,
            Self::Spruce => BlockId::SpruceLeaves,
            Self::Jungle => BlockId::JungleLeaves,
            Self::Acacia => BlockId::AcaciaLeaves,
        }
    }

    pub const fn sapling_block(self) -> BlockId {
        match self {
            Self::Oak => BlockId::Sapling,
            Self::Birch => BlockId::BirchSapling,
            Self::Spruce => BlockId::SpruceSapling,
            Self::Jungle => BlockId::JungleSapling,
            Self::Acacia => BlockId::AcaciaSapling,
        }
    }

    pub const fn log_item(self) -> u16 {
        match self {
            Self::Oak => ITEM_OAK_LOG,
            Self::Birch => ITEM_BIRCH_LOG,
            Self::Spruce => ITEM_SPRUCE_LOG,
            Self::Jungle => ITEM_JUNGLE_LOG,
            Self::Acacia => ITEM_ACACIA_LOG,
        }
    }

    pub const fn planks_item(self) -> u16 {
        match self {
            Self::Oak => ITEM_OAK_PLANKS,
            Self::Birch => ITEM_BIRCH_PLANKS,
            Self::Spruce => ITEM_SPRUCE_PLANKS,
            Self::Jungle => ITEM_JUNGLE_PLANKS,
            Self::Acacia => ITEM_ACACIA_PLANKS,
        }
    }

    pub const fn leaves_item(self) -> u16 {
        match self {
            Self::Oak => ITEM_LEAVES,
            Self::Birch => ITEM_BIRCH_LEAVES,
            Self::Spruce => ITEM_SPRUCE_LEAVES,
            Self::Jungle => ITEM_JUNGLE_LEAVES,
            Self::Acacia => ITEM_ACACIA_LEAVES,
        }
    }

    pub const fn sapling_item(self) -> u16 {
        match self {
            Self::Oak => ITEM_SAPLING,
            Self::Birch => ITEM_BIRCH_SAPLING,
            Self::Spruce => ITEM_SPRUCE_SAPLING,
            Self::Jungle => ITEM_JUNGLE_SAPLING,
            Self::Acacia => ITEM_ACACIA_SAPLING,
        }
    }

    pub const fn from_log_block(block: BlockId) -> Option<Self> {
        match block {
            BlockId::OakLog => Some(Self::Oak),
            BlockId::BirchLog => Some(Self::Birch),
            BlockId::SpruceLog => Some(Self::Spruce),
            BlockId::JungleLog => Some(Self::Jungle),
            BlockId::AcaciaLog => Some(Self::Acacia),
            _ => None,
        }
    }

    pub const fn from_leaves_block(block: BlockId) -> Option<Self> {
        match block {
            BlockId::Leaves => Some(Self::Oak),
            BlockId::BirchLeaves => Some(Self::Birch),
            BlockId::SpruceLeaves => Some(Self::Spruce),
            BlockId::JungleLeaves => Some(Self::Jungle),
            BlockId::AcaciaLeaves => Some(Self::Acacia),
            _ => None,
        }
    }

    pub const fn from_sapling_block(block: BlockId) -> Option<Self> {
        match block {
            BlockId::Sapling => Some(Self::Oak),
            BlockId::BirchSapling => Some(Self::Birch),
            BlockId::SpruceSapling => Some(Self::Spruce),
            BlockId::JungleSapling => Some(Self::Jungle),
            BlockId::AcaciaSapling => Some(Self::Acacia),
            _ => None,
        }
    }

    pub const fn from_planks_block(block: BlockId) -> Option<Self> {
        match block {
            BlockId::OakPlanks => Some(Self::Oak),
            BlockId::BirchPlanks => Some(Self::Birch),
            BlockId::SprucePlanks => Some(Self::Spruce),
            BlockId::JunglePlanks => Some(Self::Jungle),
            BlockId::AcaciaPlanks => Some(Self::Acacia),
            _ => None,
        }
    }

    pub const fn from_block(block: BlockId) -> Option<Self> {
        if let Some(species) = Self::from_log_block(block) {
            return Some(species);
        }
        if let Some(species) = Self::from_planks_block(block) {
            return Some(species);
        }
        if let Some(species) = Self::from_leaves_block(block) {
            return Some(species);
        }
        Self::from_sapling_block(block)
    }
}

impl BlockId {
    pub const fn wood_species(self) -> Option<WoodSpecies> {
        WoodSpecies::from_block(self)
    }

    pub const fn is_log(self) -> bool {
        WoodSpecies::from_log_block(self).is_some()
    }

    pub const fn is_planks(self) -> bool {
        WoodSpecies::from_planks_block(self).is_some()
    }

    pub const fn is_leaves(self) -> bool {
        WoodSpecies::from_leaves_block(self).is_some()
    }

    pub const fn is_sapling(self) -> bool {
        WoodSpecies::from_sapling_block(self).is_some()
    }
}

impl BlockState {
    pub const fn oak_log(axis: Axis) -> Self {
        Self::wood_log(WoodSpecies::Oak, axis)
    }

    pub const fn wood_log(species: WoodSpecies, axis: Axis) -> Self {
        Self {
            block: species.log_block(),
            props: BlockProps::Axis(axis),
        }
    }

    pub const fn log(block: BlockId, axis: Axis) -> Option<Self> {
        if !block.is_log() {
            return None;
        }
        Some(Self {
            block,
            props: BlockProps::Axis(axis),
        })
    }

    pub const fn leaves(distance: u8, persistent: bool) -> Option<Self> {
        Self::wood_leaves(WoodSpecies::Oak, distance, persistent)
    }

    pub const fn wood_leaves(species: WoodSpecies, distance: u8, persistent: bool) -> Option<Self> {
        if distance < 1 || distance > 7 {
            return None;
        }
        Some(Self {
            block: species.leaves_block(),
            props: BlockProps::Leaves(distance, persistent, false),
        })
    }

    pub const fn leaves_of(block: BlockId, distance: u8, persistent: bool) -> Option<Self> {
        if !block.is_leaves() || distance < 1 || distance > 7 {
            return None;
        }
        Some(Self {
            block,
            props: BlockProps::Leaves(distance, persistent, false),
        })
    }
}
