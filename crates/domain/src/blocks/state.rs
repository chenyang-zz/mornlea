use super::arch::{Connect4, SlabType, StairShape, VerticalHalf, WallSide};
use super::props::{
    Axis, BedPart, ChestType, DoorHalf, DoorHinge, HorizontalFacing, PlantHalf, TorchMount,
};
use super::types::BlockId;
use super::wood::WoodSpecies;

/// Validated block state pairing a `BlockId` with its exact property payload.
///
/// The internal payload enum stays crate-module private so mismatched
/// `(BlockId, props)` values and out-of-range integer properties cannot be constructed.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct BlockState {
    pub(super) block: BlockId,
    pub(super) props: BlockProps,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) enum BlockProps {
    None,
    Axis(Axis),
    Furnace(HorizontalFacing, bool),
    Chest(HorizontalFacing, ChestType, bool),
    Leaves(u8, bool, bool),
    Water(u8),
    Lava(u8),
    Farmland(u8),
    Crop(u8),
    Door(HorizontalFacing, DoorHalf, DoorHinge, bool),
    Torch(TorchMount),
    Bed(BedPart, HorizontalFacing),
    SnowLayer(u8),
    DoublePlant(PlantHalf),
    Aged16(u8),
    Stairs(HorizontalFacing, VerticalHalf, StairShape, bool),
    Slab(SlabType, bool),
    Connect4(Connect4, bool),
    FenceGate(HorizontalFacing, bool, bool),
    Trapdoor(HorizontalFacing, VerticalHalf, bool, bool),
    Ladder(HorizontalFacing, bool),
    Wall(bool, WallSide, WallSide, WallSide, WallSide, bool),
}

impl BlockState {
    pub const fn default_of(block: BlockId) -> Self {
        match block {
            BlockId::OakLog
            | BlockId::BirchLog
            | BlockId::SpruceLog
            | BlockId::JungleLog
            | BlockId::AcaciaLog
            | BlockId::Basalt => Self {
                block,
                props: BlockProps::Axis(Axis::Y),
            },
            BlockId::Furnace => Self::furnace(HorizontalFacing::North, false),
            BlockId::Chest => Self::chest(HorizontalFacing::North, ChestType::Single),
            BlockId::Leaves
            | BlockId::BirchLeaves
            | BlockId::SpruceLeaves
            | BlockId::JungleLeaves
            | BlockId::AcaciaLeaves => Self {
                block,
                props: BlockProps::Leaves(1, false, false),
            },
            BlockId::Water => Self {
                block: BlockId::Water,
                props: BlockProps::Water(0),
            },
            BlockId::Lava => Self {
                block: BlockId::Lava,
                props: BlockProps::Lava(0),
            },
            BlockId::Farmland => Self {
                block: BlockId::Farmland,
                props: BlockProps::Farmland(0),
            },
            BlockId::Wheat | BlockId::Potato | BlockId::Carrot => Self {
                block,
                props: BlockProps::Crop(0),
            },
            BlockId::Door => Self::door(
                HorizontalFacing::South,
                DoorHalf::Lower,
                DoorHinge::Left,
                false,
            ),
            BlockId::Torch => Self::torch(TorchMount::Standing),
            BlockId::Bed => Self::bed(BedPart::Foot, HorizontalFacing::South),
            BlockId::SnowLayer => Self {
                block: BlockId::SnowLayer,
                props: BlockProps::SnowLayer(1),
            },
            BlockId::TallGrass | BlockId::LargeFern => Self {
                block,
                props: BlockProps::DoublePlant(PlantHalf::Lower),
            },
            BlockId::SugarCane | BlockId::Cactus => Self {
                block,
                props: BlockProps::Aged16(0),
            },
            BlockId::OakStairs | BlockId::CobblestoneStairs => Self {
                block,
                props: BlockProps::Stairs(
                    HorizontalFacing::North,
                    VerticalHalf::Bottom,
                    StairShape::Straight,
                    false,
                ),
            },
            BlockId::OakSlab | BlockId::CobblestoneSlab => Self {
                block,
                props: BlockProps::Slab(SlabType::Bottom, false),
            },
            BlockId::OakFence | BlockId::GlassPane | BlockId::IronBars => Self {
                block,
                props: BlockProps::Connect4(Connect4::NONE, false),
            },
            BlockId::OakFenceGate => Self::fence_gate(HorizontalFacing::North, false, false),
            BlockId::OakTrapdoor => {
                Self::trapdoor(HorizontalFacing::North, VerticalHalf::Bottom, false)
            }
            BlockId::Ladder => Self::ladder(HorizontalFacing::North),
            BlockId::CobblestoneWall => Self::wall(
                true,
                WallSide::None,
                WallSide::None,
                WallSide::None,
                WallSide::None,
            ),
            _ => Self {
                block,
                props: BlockProps::None,
            },
        }
    }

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

    pub const fn basalt(axis: Axis) -> Self {
        Self {
            block: BlockId::Basalt,
            props: BlockProps::Axis(axis),
        }
    }

    pub const fn furnace(facing: HorizontalFacing, lit: bool) -> Self {
        Self {
            block: BlockId::Furnace,
            props: BlockProps::Furnace(facing, lit),
        }
    }

    pub const fn chest(facing: HorizontalFacing, chest_type: ChestType) -> Self {
        Self {
            block: BlockId::Chest,
            props: BlockProps::Chest(facing, chest_type, false),
        }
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

    pub const fn water(level: u8) -> Option<Self> {
        if level > 7 {
            return None;
        }
        Some(Self {
            block: BlockId::Water,
            props: BlockProps::Water(level),
        })
    }

    pub const fn lava(level: u8) -> Option<Self> {
        if level > 7 {
            return None;
        }
        Some(Self {
            block: BlockId::Lava,
            props: BlockProps::Lava(level),
        })
    }

    pub const fn farmland(moisture: u8) -> Option<Self> {
        if moisture > 1 {
            return None;
        }
        Some(Self {
            block: BlockId::Farmland,
            props: BlockProps::Farmland(moisture),
        })
    }

    pub const fn wheat(age: u8) -> Option<Self> {
        if age > 7 {
            return None;
        }
        Some(Self {
            block: BlockId::Wheat,
            props: BlockProps::Crop(age),
        })
    }

    pub const fn potato(age: u8) -> Option<Self> {
        if age > 7 {
            return None;
        }
        Some(Self {
            block: BlockId::Potato,
            props: BlockProps::Crop(age),
        })
    }

    pub const fn carrot(age: u8) -> Option<Self> {
        if age > 7 {
            return None;
        }
        Some(Self {
            block: BlockId::Carrot,
            props: BlockProps::Crop(age),
        })
    }

    pub const fn door(
        facing: HorizontalFacing,
        half: DoorHalf,
        hinge: DoorHinge,
        open: bool,
    ) -> Self {
        Self {
            block: BlockId::Door,
            props: BlockProps::Door(facing, half, hinge, open),
        }
    }

    pub const fn torch(mount: TorchMount) -> Self {
        Self {
            block: BlockId::Torch,
            props: BlockProps::Torch(mount),
        }
    }

    pub const fn bed(part: BedPart, facing: HorizontalFacing) -> Self {
        Self {
            block: BlockId::Bed,
            props: BlockProps::Bed(part, facing),
        }
    }

    pub const fn snow_layer(layers: u8) -> Option<Self> {
        if layers < 1 || layers > 4 {
            return None;
        }
        Some(Self {
            block: BlockId::SnowLayer,
            props: BlockProps::SnowLayer(layers),
        })
    }

    pub const fn tall_grass(half: PlantHalf) -> Self {
        Self {
            block: BlockId::TallGrass,
            props: BlockProps::DoublePlant(half),
        }
    }

    pub const fn large_fern(half: PlantHalf) -> Self {
        Self {
            block: BlockId::LargeFern,
            props: BlockProps::DoublePlant(half),
        }
    }

    pub const fn double_plant(block: BlockId, half: PlantHalf) -> Option<Self> {
        if !block.is_double_plant() {
            return None;
        }
        Some(Self {
            block,
            props: BlockProps::DoublePlant(half),
        })
    }

    pub const fn sugar_cane(age: u8) -> Option<Self> {
        if age > 15 {
            return None;
        }
        Some(Self {
            block: BlockId::SugarCane,
            props: BlockProps::Aged16(age),
        })
    }

    pub const fn cactus(age: u8) -> Option<Self> {
        if age > 15 {
            return None;
        }
        Some(Self {
            block: BlockId::Cactus,
            props: BlockProps::Aged16(age),
        })
    }

    pub const fn from_id(id: u16) -> Option<Self> {
        super::table::state_of(id)
    }

    pub const fn id(self) -> u16 {
        super::table::state_id(self)
    }

    pub const fn block(self) -> BlockId {
        self.block
    }

    pub const fn axis(self) -> Option<Axis> {
        match self.props {
            BlockProps::Axis(axis) => Some(axis),
            _ => None,
        }
    }

    pub const fn facing(self) -> Option<HorizontalFacing> {
        match self.props {
            BlockProps::Furnace(f, _)
            | BlockProps::Chest(f, _, _)
            | BlockProps::Door(f, _, _, _)
            | BlockProps::Bed(_, f)
            | BlockProps::Stairs(f, _, _, _)
            | BlockProps::FenceGate(f, _, _)
            | BlockProps::Trapdoor(f, _, _, _)
            | BlockProps::Ladder(f, _) => Some(f),
            _ => None,
        }
    }

    pub const fn lit(self) -> Option<bool> {
        match self.props {
            BlockProps::Furnace(_, lit) => Some(lit),
            _ => None,
        }
    }

    pub const fn chest_type(self) -> Option<ChestType> {
        match self.props {
            BlockProps::Chest(_, chest_type, _) => Some(chest_type),
            _ => None,
        }
    }

    pub const fn leaf_distance(self) -> Option<u8> {
        match self.props {
            BlockProps::Leaves(distance, _, _) => Some(distance),
            _ => None,
        }
    }

    pub const fn persistent(self) -> Option<bool> {
        match self.props {
            BlockProps::Leaves(_, persistent, _) => Some(persistent),
            _ => None,
        }
    }

    pub const fn door_half(self) -> Option<DoorHalf> {
        match self.props {
            BlockProps::Door(_, half, _, _) => Some(half),
            _ => None,
        }
    }

    pub const fn plant_half(self) -> Option<PlantHalf> {
        match self.props {
            BlockProps::DoublePlant(half) => Some(half),
            _ => None,
        }
    }

    pub const fn door_hinge(self) -> Option<DoorHinge> {
        match self.props {
            BlockProps::Door(_, _, hinge, _) => Some(hinge),
            _ => None,
        }
    }

    pub const fn open(self) -> Option<bool> {
        match self.props {
            BlockProps::Door(_, _, _, open)
            | BlockProps::FenceGate(_, open, _)
            | BlockProps::Trapdoor(_, _, open, _) => Some(open),
            _ => None,
        }
    }

    pub const fn water_level(self) -> Option<u8> {
        match self.props {
            BlockProps::Water(level) => Some(level),
            _ => None,
        }
    }

    pub const fn lava_level(self) -> Option<u8> {
        match self.props {
            BlockProps::Lava(level) => Some(level),
            _ => None,
        }
    }

    pub const fn fluid_level(self) -> Option<u8> {
        match self.props {
            BlockProps::Water(level) | BlockProps::Lava(level) => Some(level),
            _ => None,
        }
    }

    pub const fn moisture(self) -> Option<u8> {
        match self.props {
            BlockProps::Farmland(moisture) => Some(moisture),
            _ => None,
        }
    }

    pub const fn age(self) -> Option<u8> {
        match self.props {
            BlockProps::Crop(age) | BlockProps::Aged16(age) => Some(age),
            _ => None,
        }
    }

    pub const fn torch_mount(self) -> Option<TorchMount> {
        match self.props {
            BlockProps::Torch(mount) => Some(mount),
            _ => None,
        }
    }

    pub const fn bed_part(self) -> Option<BedPart> {
        match self.props {
            BlockProps::Bed(part, _) => Some(part),
            _ => None,
        }
    }

    pub const fn snow_layers(self) -> Option<u8> {
        match self.props {
            BlockProps::SnowLayer(layers) => Some(layers),
            _ => None,
        }
    }
}
