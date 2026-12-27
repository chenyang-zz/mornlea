//! Property mutation and generic key/value accessors for `BlockState`.

use super::props::{
    Axis, ChestType, DoorHalf, DoorHinge, HorizontalFacing, PlantHalf, PropertyKey, PropertyValue,
};
use super::state::{BlockProps, BlockState};

impl BlockState {
    pub const fn with_axis(self, axis: Axis) -> Option<Self> {
        match self.props {
            BlockProps::Log(_) => Some(Self {
                block: self.block,
                props: BlockProps::Log(axis),
            }),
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
            BlockProps::Leaves(_, persistent) => Self::leaves_of(self.block, distance, persistent),
            _ => None,
        }
    }

    pub const fn with_persistent(self, persistent: bool) -> Option<Self> {
        match self.props {
            BlockProps::Leaves(distance, _) => Self::leaves_of(self.block, distance, persistent),
            _ => None,
        }
    }

    pub const fn with_door_half(self, half: DoorHalf) -> Option<Self> {
        match self.props {
            BlockProps::Door(facing, _, hinge, open) => Some(Self::door(facing, half, hinge, open)),
            _ => None,
        }
    }

    pub const fn with_plant_half(self, half: PlantHalf) -> Option<Self> {
        match self.props {
            BlockProps::DoublePlant(_) => Some(Self {
                block: self.block,
                props: BlockProps::DoublePlant(half),
            }),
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

    pub const fn with_age(self, age: u8) -> Option<Self> {
        match self.props {
            BlockProps::Crop(_) if age <= 7 => Some(Self {
                block: self.block,
                props: BlockProps::Crop(age),
            }),
            BlockProps::Aged16(_) if age <= 15 => Some(Self {
                block: self.block,
                props: BlockProps::Aged16(age),
            }),
            _ => None,
        }
    }

    pub const fn get(self, key: PropertyKey) -> Option<PropertyValue> {
        match (key, self.props) {
            (PropertyKey::Axis, BlockProps::Log(v)) => Some(PropertyValue::Axis(v)),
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
            (PropertyKey::Half, BlockProps::DoublePlant(v)) => Some(PropertyValue::PlantHalf(v)),
            (PropertyKey::Hinge, BlockProps::Door(_, _, v, _)) => Some(PropertyValue::DoorHinge(v)),
            (PropertyKey::Open, BlockProps::Door(_, _, _, v)) => Some(PropertyValue::Bool(v)),
            (PropertyKey::Level, BlockProps::Water(v)) => Some(PropertyValue::U8(v)),
            (PropertyKey::Moisture, BlockProps::Farmland(v)) => Some(PropertyValue::U8(v)),
            (PropertyKey::Age, BlockProps::Crop(v) | BlockProps::Aged16(v)) => {
                Some(PropertyValue::U8(v))
            }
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
            (PropertyKey::Half, PropertyValue::PlantHalf(v)) => self.with_plant_half(v),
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
            (PropertyKey::Age, PropertyValue::U8(v)) => self.with_age(v),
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
