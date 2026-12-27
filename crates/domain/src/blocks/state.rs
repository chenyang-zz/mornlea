//! Invariant-enforcing `BlockState` representation and property accessors.

use super::props::{
    Axis, BedPart, ChestType, DoorHalf, DoorHinge, HorizontalFacing, PropertyKey, PropertyValue,
    TorchMount,
};
use super::types::BlockId;

/// Validated block state pairing a `BlockId` with its exact property payload.
///
/// The internal payload enum is private so mismatched `(BlockId, props)` values
/// and out-of-range integer properties cannot be constructed.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct BlockState {
    block: BlockId,
    props: BlockProps,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum BlockProps {
    None,
    OakLog(Axis),
    Furnace(HorizontalFacing, bool),
    Chest(HorizontalFacing, ChestType),
    Leaves(u8, bool),
    Water(u8),
    Farmland(u8),
    Crop(u8),
    Door(HorizontalFacing, DoorHalf, DoorHinge, bool),
    Torch(TorchMount),
    Bed(BedPart, HorizontalFacing),
    SnowLayer(u8),
}

impl BlockState {
    pub const fn default_of(block: BlockId) -> Self {
        match block {
            BlockId::OakLog => Self::oak_log(Axis::Y),
            BlockId::Furnace => Self::furnace(HorizontalFacing::North, false),
            BlockId::Chest => Self::chest(HorizontalFacing::North, ChestType::Single),
            BlockId::Leaves => Self {
                block: BlockId::Leaves,
                props: BlockProps::Leaves(1, false),
            },
            BlockId::Water => Self {
                block: BlockId::Water,
                props: BlockProps::Water(0),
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
            _ => Self {
                block,
                props: BlockProps::None,
            },
        }
    }

    pub const fn oak_log(axis: Axis) -> Self {
        Self {
            block: BlockId::OakLog,
            props: BlockProps::OakLog(axis),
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
            props: BlockProps::Chest(facing, chest_type),
        }
    }

    pub const fn leaves(distance: u8, persistent: bool) -> Option<Self> {
        if distance < 1 || distance > 7 {
            return None;
        }
        Some(Self {
            block: BlockId::Leaves,
            props: BlockProps::Leaves(distance, persistent),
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
            BlockProps::OakLog(axis) => Some(axis),
            _ => None,
        }
    }

    pub const fn facing(self) -> Option<HorizontalFacing> {
        match self.props {
            BlockProps::Furnace(f, _)
            | BlockProps::Chest(f, _)
            | BlockProps::Door(f, _, _, _)
            | BlockProps::Bed(_, f) => Some(f),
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
            BlockProps::Chest(_, chest_type) => Some(chest_type),
            _ => None,
        }
    }

    pub const fn leaf_distance(self) -> Option<u8> {
        match self.props {
            BlockProps::Leaves(distance, _) => Some(distance),
            _ => None,
        }
    }

    pub const fn persistent(self) -> Option<bool> {
        match self.props {
            BlockProps::Leaves(_, persistent) => Some(persistent),
            _ => None,
        }
    }

    pub const fn door_half(self) -> Option<DoorHalf> {
        match self.props {
            BlockProps::Door(_, half, _, _) => Some(half),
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
            BlockProps::Door(_, _, _, open) => Some(open),
            _ => None,
        }
    }

    pub const fn water_level(self) -> Option<u8> {
        match self.props {
            BlockProps::Water(level) => Some(level),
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
            BlockProps::Crop(age) => Some(age),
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

    pub const fn with_axis(self, axis: Axis) -> Option<Self> {
        match self.props {
            BlockProps::OakLog(_) => Some(Self::oak_log(axis)),
            _ => None,
        }
    }

    pub const fn with_facing(self, facing: HorizontalFacing) -> Option<Self> {
        match self.props {
            BlockProps::Furnace(_, lit) => Some(Self::furnace(facing, lit)),
            BlockProps::Chest(_, chest_type) => Some(Self::chest(facing, chest_type)),
            BlockProps::Door(_, half, hinge, open) => Some(Self::door(facing, half, hinge, open)),
            BlockProps::Bed(part, _) => Some(Self::bed(part, facing)),
            _ => None,
        }
    }

    pub const fn with_lit(self, lit: bool) -> Option<Self> {
        match self.props {
            BlockProps::Furnace(facing, _) => Some(Self::furnace(facing, lit)),
            _ => None,
        }
    }

    pub const fn with_chest_type(self, chest_type: ChestType) -> Option<Self> {
        match self.props {
            BlockProps::Chest(facing, _) => Some(Self::chest(facing, chest_type)),
            _ => None,
        }
    }

    pub const fn with_leaf_distance(self, distance: u8) -> Option<Self> {
        match self.props {
            BlockProps::Leaves(_, persistent) => Self::leaves(distance, persistent),
            _ => None,
        }
    }

    pub const fn with_persistent(self, persistent: bool) -> Option<Self> {
        match self.props {
            BlockProps::Leaves(distance, _) => Self::leaves(distance, persistent),
            _ => None,
        }
    }

    pub const fn with_door_half(self, half: DoorHalf) -> Option<Self> {
        match self.props {
            BlockProps::Door(facing, _, hinge, open) => Some(Self::door(facing, half, hinge, open)),
            _ => None,
        }
    }

    pub const fn with_door_hinge(self, hinge: DoorHinge) -> Option<Self> {
        match self.props {
            BlockProps::Door(facing, half, _, open) => Some(Self::door(facing, half, hinge, open)),
            _ => None,
        }
    }

    pub const fn with_open(self, open: bool) -> Option<Self> {
        match self.props {
            BlockProps::Door(facing, half, hinge, _) => Some(Self::door(facing, half, hinge, open)),
            _ => None,
        }
    }

    pub const fn get(self, key: PropertyKey) -> Option<PropertyValue> {
        match (key, self.props) {
            (PropertyKey::Axis, BlockProps::OakLog(v)) => Some(PropertyValue::Axis(v)),
            (
                PropertyKey::Facing,
                BlockProps::Furnace(v, _)
                | BlockProps::Chest(v, _)
                | BlockProps::Door(v, _, _, _)
                | BlockProps::Bed(_, v),
            ) => Some(PropertyValue::Facing(v)),
            (PropertyKey::Lit, BlockProps::Furnace(_, v)) => Some(PropertyValue::Bool(v)),
            (PropertyKey::ChestType, BlockProps::Chest(_, v)) => Some(PropertyValue::ChestType(v)),
            (PropertyKey::Distance, BlockProps::Leaves(v, _)) => Some(PropertyValue::U8(v)),
            (PropertyKey::Persistent, BlockProps::Leaves(_, v)) => Some(PropertyValue::Bool(v)),
            (PropertyKey::Half, BlockProps::Door(_, v, _, _)) => Some(PropertyValue::DoorHalf(v)),
            (PropertyKey::Hinge, BlockProps::Door(_, _, v, _)) => Some(PropertyValue::DoorHinge(v)),
            (PropertyKey::Open, BlockProps::Door(_, _, _, v)) => Some(PropertyValue::Bool(v)),
            (PropertyKey::Level, BlockProps::Water(v)) => Some(PropertyValue::U8(v)),
            (PropertyKey::Moisture, BlockProps::Farmland(v)) => Some(PropertyValue::U8(v)),
            (PropertyKey::Age, BlockProps::Crop(v)) => Some(PropertyValue::U8(v)),
            (PropertyKey::Mount, BlockProps::Torch(v)) => Some(PropertyValue::TorchMount(v)),
            (PropertyKey::Part, BlockProps::Bed(v, _)) => Some(PropertyValue::BedPart(v)),
            (PropertyKey::Layers, BlockProps::SnowLayer(v)) => Some(PropertyValue::U8(v)),
            _ => None,
        }
    }

    pub const fn with(self, key: PropertyKey, value: PropertyValue) -> Option<Self> {
        match (key, value) {
            (PropertyKey::Axis, PropertyValue::Axis(v)) => self.with_axis(v),
            (PropertyKey::Facing, PropertyValue::Facing(v)) => self.with_facing(v),
            (PropertyKey::Lit, PropertyValue::Bool(v)) => self.with_lit(v),
            (PropertyKey::ChestType, PropertyValue::ChestType(v)) => self.with_chest_type(v),
            (PropertyKey::Distance, PropertyValue::U8(v)) => self.with_leaf_distance(v),
            (PropertyKey::Persistent, PropertyValue::Bool(v)) => self.with_persistent(v),
            (PropertyKey::Half, PropertyValue::DoorHalf(v)) => self.with_door_half(v),
            (PropertyKey::Hinge, PropertyValue::DoorHinge(v)) => self.with_door_hinge(v),
            (PropertyKey::Open, PropertyValue::Bool(v)) => self.with_open(v),
            (PropertyKey::Level, PropertyValue::U8(v)) => match self.props {
                BlockProps::Water(_) => Self::water(v),
                _ => None,
            },
            (PropertyKey::Moisture, PropertyValue::U8(v)) => match self.props {
                BlockProps::Farmland(_) => Self::farmland(v),
                _ => None,
            },
            (PropertyKey::Age, PropertyValue::U8(v)) => match self.block {
                BlockId::Wheat => Self::wheat(v),
                BlockId::Potato => Self::potato(v),
                BlockId::Carrot => Self::carrot(v),
                _ => None,
            },
            (PropertyKey::Mount, PropertyValue::TorchMount(v)) => match self.props {
                BlockProps::Torch(_) => Some(Self::torch(v)),
                _ => None,
            },
            (PropertyKey::Part, PropertyValue::BedPart(v)) => match self.props {
                BlockProps::Bed(_, facing) => Some(Self::bed(v, facing)),
                _ => None,
            },
            (PropertyKey::Layers, PropertyValue::U8(v)) => match self.props {
                BlockProps::SnowLayer(_) => Self::snow_layer(v),
                _ => None,
            },
            _ => None,
        }
    }
}
