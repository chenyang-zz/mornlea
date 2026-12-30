use super::arch::{SlabType, StairShape, VerticalHalf, WallSide};
use super::props::{
    Axis, ChestType, DoorHalf, DoorHinge, HorizontalFacing, PlantHalf, PropertyKey, PropertyValue,
};
use super::state::{BlockProps, BlockState};

impl BlockState {
    pub const fn with_axis(self, axis: Axis) -> Option<Self> {
        match self.props {
            BlockProps::Axis(_) => Some(Self {
                block: self.block,
                props: BlockProps::Axis(axis),
            }),
            _ => None,
        }
    }

    pub const fn with_facing(self, facing: HorizontalFacing) -> Option<Self> {
        match self.props {
            BlockProps::Furnace(_, lit) => Some(Self::furnace(facing, lit)),
            BlockProps::Chest(_, chest_type, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Chest(facing, chest_type, waterlogged),
            }),
            BlockProps::Door(_, half, hinge, open) => Some(Self::door(facing, half, hinge, open)),
            BlockProps::Bed(part, _) => Some(Self {
                block: self.block,
                props: BlockProps::Bed(part, facing),
            }),
            BlockProps::Stairs(_, half, shape, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Stairs(facing, half, shape, waterlogged),
            }),
            BlockProps::FenceGate(_, open, in_wall) => {
                Some(Self::fence_gate(facing, open, in_wall))
            }
            BlockProps::Trapdoor(_, half, open, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Trapdoor(facing, half, open, waterlogged),
            }),
            BlockProps::Ladder(_, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Ladder(facing, waterlogged),
            }),
            BlockProps::Campfire(_, lit, signal_fire, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Campfire(facing, lit, signal_fire, waterlogged),
            }),
            BlockProps::Anvil(_) => Some(Self {
                block: self.block,
                props: BlockProps::Anvil(facing),
            }),
            BlockProps::OakWallSign(_, waterlogged) => {
                Some(Self::oak_wall_sign(facing, waterlogged))
            }
            BlockProps::JackOLantern(_) => Some(Self::jack_o_lantern(facing)),
            _ => None,
        }
    }

    pub const fn with_lit(self, lit: bool) -> Option<Self> {
        match self.props {
            BlockProps::Furnace(facing, _) => Some(Self::furnace(facing, lit)),
            BlockProps::Campfire(facing, _, signal_fire, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Campfire(facing, lit, signal_fire, waterlogged),
            }),
            BlockProps::RedstoneTorch(mount, _) => Some(Self::redstone_torch(mount, lit)),
            BlockProps::RedstoneLamp(_) => Some(Self::redstone_lamp(lit)),
            _ => None,
        }
    }

    pub const fn with_chest_type(self, chest_type: ChestType) -> Option<Self> {
        match self.props {
            BlockProps::Chest(facing, _, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Chest(facing, chest_type, waterlogged),
            }),
            _ => None,
        }
    }

    pub const fn with_leaf_distance(self, distance: u8) -> Option<Self> {
        match self.props {
            BlockProps::Leaves(_, persistent, waterlogged) if distance >= 1 && distance <= 7 => {
                Some(Self {
                    block: self.block,
                    props: BlockProps::Leaves(distance, persistent, waterlogged),
                })
            }
            _ => None,
        }
    }

    pub const fn with_persistent(self, persistent: bool) -> Option<Self> {
        match self.props {
            BlockProps::Leaves(distance, _, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Leaves(distance, persistent, waterlogged),
            }),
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
            BlockProps::FenceGate(facing, _, in_wall) => {
                Some(Self::fence_gate(facing, open, in_wall))
            }
            BlockProps::Trapdoor(facing, half, _, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Trapdoor(facing, half, open, waterlogged),
            }),
            BlockProps::Barrel(facing, _) => Some(Self::barrel(facing, open)),
            _ => None,
        }
    }

    pub const fn with_vertical_half(self, half: VerticalHalf) -> Option<Self> {
        match self.props {
            BlockProps::Stairs(facing, _, shape, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Stairs(facing, half, shape, waterlogged),
            }),
            BlockProps::Trapdoor(facing, _, open, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Trapdoor(facing, half, open, waterlogged),
            }),
            _ => None,
        }
    }

    pub const fn with_stair_shape(self, shape: StairShape) -> Option<Self> {
        match self.props {
            BlockProps::Stairs(facing, half, _, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Stairs(facing, half, shape, waterlogged),
            }),
            _ => None,
        }
    }

    pub const fn with_slab_type(self, slab: SlabType) -> Option<Self> {
        match self.props {
            BlockProps::Slab(_, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Slab(slab, !matches!(slab, SlabType::Double) && waterlogged),
            }),
            _ => None,
        }
    }

    pub const fn with_in_wall(self, in_wall: bool) -> Option<Self> {
        match self.props {
            BlockProps::FenceGate(facing, open, _) => Some(Self::fence_gate(facing, open, in_wall)),
            _ => None,
        }
    }

    pub const fn with_wall_up(self, up: bool) -> Option<Self> {
        match self.props {
            BlockProps::Wall(_, n, e, s, w, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Wall(up, n, e, s, w, waterlogged),
            }),
            _ => None,
        }
    }

    pub const fn with_direction_connected(
        self,
        dir: HorizontalFacing,
        connected: bool,
    ) -> Option<Self> {
        match self.props {
            BlockProps::Connect4(mask, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Connect4(mask.with(dir, connected), waterlogged),
            }),
            _ => None,
        }
    }

    pub const fn with_wall_side(self, dir: HorizontalFacing, side: WallSide) -> Option<Self> {
        match self.props {
            BlockProps::Wall(up, n, e, s, w, waterlogged) => Some(Self {
                block: self.block,
                props: match dir {
                    HorizontalFacing::North => BlockProps::Wall(up, side, e, s, w, waterlogged),
                    HorizontalFacing::East => BlockProps::Wall(up, n, side, s, w, waterlogged),
                    HorizontalFacing::South => BlockProps::Wall(up, n, e, side, w, waterlogged),
                    HorizontalFacing::West => BlockProps::Wall(up, n, e, s, side, waterlogged),
                },
            }),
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
            (PropertyKey::Axis, BlockProps::Axis(v)) => Some(PropertyValue::Axis(v)),
            (
                PropertyKey::Facing,
                BlockProps::Furnace(v, _)
                | BlockProps::Chest(v, _, _)
                | BlockProps::Door(v, _, _, _)
                | BlockProps::Bed(_, v)
                | BlockProps::Stairs(v, _, _, _)
                | BlockProps::FenceGate(v, _, _)
                | BlockProps::Trapdoor(v, _, _, _)
                | BlockProps::Ladder(v, _)
                | BlockProps::Campfire(v, _, _, _)
                | BlockProps::Anvil(v)
                | BlockProps::OakWallSign(v, _)
                | BlockProps::JackOLantern(v),
            ) => Some(PropertyValue::Facing(v)),
            (PropertyKey::Facing, BlockProps::Barrel(v, _)) => Some(PropertyValue::Facing6(v)),
            (
                PropertyKey::Lit,
                BlockProps::Furnace(_, v)
                | BlockProps::Campfire(_, v, _, _)
                | BlockProps::RedstoneTorch(_, v)
                | BlockProps::RedstoneLamp(v),
            ) => Some(PropertyValue::Bool(v)),
            (PropertyKey::ChestType, BlockProps::Chest(_, v, _)) => {
                Some(PropertyValue::ChestType(v))
            }
            (PropertyKey::Distance, BlockProps::Leaves(v, _, _)) => Some(PropertyValue::U8(v)),
            (PropertyKey::Persistent, BlockProps::Leaves(_, v, _)) => Some(PropertyValue::Bool(v)),
            (PropertyKey::Half, BlockProps::Door(_, v, _, _)) => Some(PropertyValue::DoorHalf(v)),
            (PropertyKey::Half, BlockProps::DoublePlant(v)) => Some(PropertyValue::PlantHalf(v)),
            (PropertyKey::Hinge, BlockProps::Door(_, _, v, _)) => Some(PropertyValue::DoorHinge(v)),
            (
                PropertyKey::Open,
                BlockProps::Door(_, _, _, v)
                | BlockProps::FenceGate(_, v, _)
                | BlockProps::Trapdoor(_, _, v, _)
                | BlockProps::Barrel(_, v),
            ) => Some(PropertyValue::Bool(v)),
            (
                PropertyKey::Level,
                BlockProps::Water(v) | BlockProps::Lava(v) | BlockProps::Composter(v),
            ) => Some(PropertyValue::U8(v)),
            (PropertyKey::Moisture, BlockProps::Farmland(v)) => Some(PropertyValue::U8(v)),
            (PropertyKey::Age, BlockProps::Crop(v) | BlockProps::Aged16(v)) => {
                Some(PropertyValue::U8(v))
            }
            (PropertyKey::Mount, BlockProps::Torch(v) | BlockProps::RedstoneTorch(v, _)) => {
                Some(PropertyValue::TorchMount(v))
            }
            (PropertyKey::Part, BlockProps::Bed(v, _)) => Some(PropertyValue::BedPart(v)),
            (PropertyKey::Layers, BlockProps::SnowLayer(v)) => Some(PropertyValue::U8(v)),
            (
                PropertyKey::VerticalHalf,
                BlockProps::Stairs(_, v, _, _) | BlockProps::Trapdoor(_, v, _, _),
            ) => Some(PropertyValue::VerticalHalf(v)),
            (PropertyKey::StairShape, BlockProps::Stairs(_, _, v, _)) => {
                Some(PropertyValue::StairShape(v))
            }
            (PropertyKey::SlabType, BlockProps::Slab(v, _)) => Some(PropertyValue::SlabType(v)),
            (PropertyKey::InWall, BlockProps::FenceGate(_, _, v)) => Some(PropertyValue::Bool(v)),
            (PropertyKey::Up, BlockProps::Wall(v, _, _, _, _, _)) => Some(PropertyValue::Bool(v)),
            (PropertyKey::North, BlockProps::Connect4(m, _)) => {
                Some(PropertyValue::Bool(m.has(HorizontalFacing::North)))
            }
            (PropertyKey::East, BlockProps::Connect4(m, _)) => {
                Some(PropertyValue::Bool(m.has(HorizontalFacing::East)))
            }
            (PropertyKey::South, BlockProps::Connect4(m, _)) => {
                Some(PropertyValue::Bool(m.has(HorizontalFacing::South)))
            }
            (PropertyKey::West, BlockProps::Connect4(m, _)) => {
                Some(PropertyValue::Bool(m.has(HorizontalFacing::West)))
            }
            (PropertyKey::North, BlockProps::Wall(_, v, _, _, _, _)) => {
                Some(PropertyValue::WallSide(v))
            }
            (PropertyKey::East, BlockProps::Wall(_, _, v, _, _, _)) => {
                Some(PropertyValue::WallSide(v))
            }
            (PropertyKey::South, BlockProps::Wall(_, _, _, v, _, _)) => {
                Some(PropertyValue::WallSide(v))
            }
            (PropertyKey::West, BlockProps::Wall(_, _, _, _, v, _)) => {
                Some(PropertyValue::WallSide(v))
            }
            (
                PropertyKey::Waterlogged,
                BlockProps::Chest(_, _, v)
                | BlockProps::Leaves(_, _, v)
                | BlockProps::Stairs(_, _, _, v)
                | BlockProps::Slab(_, v)
                | BlockProps::Connect4(_, v)
                | BlockProps::Trapdoor(_, _, _, v)
                | BlockProps::Ladder(_, v)
                | BlockProps::Wall(_, _, _, _, _, v)
                | BlockProps::Lantern(_, v)
                | BlockProps::Campfire(_, _, _, v)
                | BlockProps::OakSign(_, v)
                | BlockProps::OakWallSign(_, v)
                | BlockProps::PointedDripstone(_, _, v),
            ) => Some(PropertyValue::Bool(v)),
            (PropertyKey::Hanging, BlockProps::Lantern(v, _)) => Some(PropertyValue::Bool(v)),
            (PropertyKey::SignalFire, BlockProps::Campfire(_, _, v, _)) => {
                Some(PropertyValue::Bool(v))
            }
            (PropertyKey::Rotation, BlockProps::OakSign(v, _)) => Some(PropertyValue::U8(v)),
            (PropertyKey::VerticalDirection, BlockProps::PointedDripstone(v, _, _)) => {
                Some(PropertyValue::VerticalDirection(v))
            }
            (PropertyKey::Thickness, BlockProps::PointedDripstone(_, v, _)) => {
                Some(PropertyValue::DripstoneThickness(v))
            }
            _ => None,
        }
    }

    pub const fn with(self, key: PropertyKey, value: PropertyValue) -> Option<Self> {
        match (key, value) {
            (PropertyKey::Axis, PropertyValue::Axis(v)) => self.with_axis(v),
            (PropertyKey::Facing, PropertyValue::Facing(v)) => self.with_facing(v),
            (PropertyKey::Facing, PropertyValue::Facing6(v)) => self.with_facing6(v),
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
                BlockProps::Lava(_) => Self::lava(v),
                BlockProps::Composter(_) => Self::composter(v),
                _ => None,
            },
            (PropertyKey::Moisture, PropertyValue::U8(v)) => match self.props {
                BlockProps::Farmland(_) => Self::farmland(v),
                _ => None,
            },
            (PropertyKey::Age, PropertyValue::U8(v)) => self.with_age(v),
            (PropertyKey::Mount, PropertyValue::TorchMount(v)) => match self.props {
                BlockProps::Torch(_) => Some(Self {
                    block: self.block,
                    props: BlockProps::Torch(v),
                }),
                BlockProps::RedstoneTorch(_, lit) => Some(Self::redstone_torch(v, lit)),
                _ => None,
            },
            (PropertyKey::Part, PropertyValue::BedPart(v)) => match self.props {
                BlockProps::Bed(_, facing) => Some(Self {
                    block: self.block,
                    props: BlockProps::Bed(v, facing),
                }),
                _ => None,
            },
            (PropertyKey::Layers, PropertyValue::U8(v)) => match self.props {
                BlockProps::SnowLayer(_) => Self::snow_layer(v),
                _ => None,
            },
            (PropertyKey::VerticalHalf, PropertyValue::VerticalHalf(v)) => {
                self.with_vertical_half(v)
            }
            (PropertyKey::StairShape, PropertyValue::StairShape(v)) => self.with_stair_shape(v),
            (PropertyKey::SlabType, PropertyValue::SlabType(v)) => self.with_slab_type(v),
            (PropertyKey::InWall, PropertyValue::Bool(v)) => self.with_in_wall(v),
            (PropertyKey::Up, PropertyValue::Bool(v)) => self.with_wall_up(v),
            (PropertyKey::North, PropertyValue::Bool(v)) => {
                self.with_direction_connected(HorizontalFacing::North, v)
            }
            (PropertyKey::East, PropertyValue::Bool(v)) => {
                self.with_direction_connected(HorizontalFacing::East, v)
            }
            (PropertyKey::South, PropertyValue::Bool(v)) => {
                self.with_direction_connected(HorizontalFacing::South, v)
            }
            (PropertyKey::West, PropertyValue::Bool(v)) => {
                self.with_direction_connected(HorizontalFacing::West, v)
            }
            (PropertyKey::North, PropertyValue::WallSide(v)) => {
                self.with_wall_side(HorizontalFacing::North, v)
            }
            (PropertyKey::East, PropertyValue::WallSide(v)) => {
                self.with_wall_side(HorizontalFacing::East, v)
            }
            (PropertyKey::South, PropertyValue::WallSide(v)) => {
                self.with_wall_side(HorizontalFacing::South, v)
            }
            (PropertyKey::West, PropertyValue::WallSide(v)) => {
                self.with_wall_side(HorizontalFacing::West, v)
            }
            (PropertyKey::Waterlogged, PropertyValue::Bool(v)) => self.with_waterlogged(v),
            (PropertyKey::Hanging, PropertyValue::Bool(v)) => self.with_hanging(v),
            (PropertyKey::SignalFire, PropertyValue::Bool(v)) => self.with_signal_fire(v),
            (PropertyKey::Rotation, PropertyValue::U8(v)) => self.with_sign_rotation(v),
            (PropertyKey::VerticalDirection, PropertyValue::VerticalDirection(v)) => {
                self.with_vertical_direction(v)
            }
            (PropertyKey::Thickness, PropertyValue::DripstoneThickness(v)) => {
                self.with_dripstone_thickness(v)
            }
            _ => None,
        }
    }
}
