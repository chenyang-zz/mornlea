use crate::dimension::Dimension;
use crate::identity::DomainError;
use crate::input::inventory::MenuClick;
use crate::locations::ChunkPos;
use crate::values::{HotbarSlot, LookAngles};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Movement {
    pub move_x: i8,
    pub move_z: i8,
    pub jump: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeldActions {
    pub primary: bool,
    pub eating: bool,
    pub sprinting: bool,
    pub sneaking: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerControlParts {
    pub movement: Movement,
    pub look: LookAngles,
    pub actions: HeldActions,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerControl {
    movement: Movement,
    look: LookAngles,
    actions: HeldActions,
}

impl PlayerControl {
    pub fn new(parts: PlayerControlParts) -> Self {
        Self {
            movement: parts.movement,
            look: parts.look,
            actions: parts.actions,
        }
    }

    pub fn movement(self) -> Movement {
        self.movement
    }

    pub fn look(self) -> LookAngles {
        self.look
    }

    pub fn actions(self) -> HeldActions {
        self.actions
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacementIntent {
    look: LookAngles,
    slot: HotbarSlot,
}

impl PlacementIntent {
    pub fn try_new(look: LookAngles, slot: u8) -> Result<Self, DomainError> {
        Ok(Self {
            look,
            slot: HotbarSlot::new(slot)?,
        })
    }

    pub fn look(self) -> LookAngles {
        self.look
    }

    pub fn slot(self) -> HotbarSlot {
        self.slot
    }
}

/// Chunk-resync intent; revision `0` means the client holds no snapshot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResyncIntent {
    dimension: Dimension,
    chunk: ChunkPos,
    have_revision: u64,
}

impl ResyncIntent {
    pub fn try_new(
        dimension: u8,
        chunk: ChunkPos,
        have_revision: u64,
    ) -> Result<Self, DomainError> {
        Ok(Self {
            dimension: Dimension::new(dimension)?,
            chunk,
            have_revision,
        })
    }

    pub fn dimension(self) -> Dimension {
        self.dimension
    }

    pub fn chunk(self) -> ChunkPos {
        self.chunk
    }

    pub fn have_revision(self) -> u64 {
        self.have_revision
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    PlayerInput(PlayerControl),
    PlaceBlock(PlacementIntent),
    Resync(ResyncIntent),
    SelectHotbar(HotbarSlot),
    OpenContainer(LookAngles),
    TillSoil(LookAngles),
    BoneMeal(LookAngles),
    CollectWater(LookAngles),
    PlaceWater(LookAngles),
    ToggleDoor(LookAngles),
    SleepBed(LookAngles),
    MenuClick(MenuClick),
    CloseContainer,
    DropSelectedItem,
    EquipArmor,
}
