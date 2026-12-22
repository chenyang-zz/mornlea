use crate::bytes::{ByteDecoder, SliceWriter, publish_packet};
use crate::container::reference::ContainerRef;
use crate::error::ProtocolError;
use domain::{
    CHEST_MENU_SLOTS, DragMode, FURNACE_MENU_SLOTS, HotbarSlot, INVENTORY_MENU_SLOTS, MenuAction,
    MenuClick as DomainMenuClick, MenuTarget, WORKBENCH_MENU_SLOTS,
};

pub const MENU_TARGET_INVENTORY: u8 = 0;
pub const MENU_TARGET_WORKBENCH: u8 = 1;
pub const MENU_TARGET_CONTAINER: u8 = 2;

pub const MENU_ACTION_PICKUP: u8 = 0;
pub const MENU_ACTION_THROW_CARRIED: u8 = 1;
pub const MENU_ACTION_QUICK_MOVE: u8 = 2;
pub const MENU_ACTION_SWAP: u8 = 3;
pub const MENU_ACTION_THROW_SLOT: u8 = 4;
pub const MENU_ACTION_QUICK_CRAFT_START: u8 = 5;
pub const MENU_ACTION_QUICK_CRAFT_ADD: u8 = 6;
pub const MENU_ACTION_QUICK_CRAFT_END: u8 = 7;
pub const MENU_ACTION_PICKUP_ALL: u8 = 8;

pub const DRAG_MODE_EVEN_SPLIT: u8 = 0;
pub const DRAG_MODE_SINGLE_EACH: u8 = 1;

pub const MENU_CLICK_WIRE_BYTES: usize = 8 + 1 + 18 + 1 + 1 + 1;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MenuClick {
    pub sequence: u64,
    pub target_kind: u8,
    pub container: ContainerRef,
    pub action: u8,
    pub slot: u8,
    pub param: u8,
}

impl MenuClick {
    pub const PACKET_ID: u32 = 6;

    pub fn new(
        sequence: u64,
        target_kind: u8,
        container: ContainerRef,
        action: u8,
        slot: u8,
        param: u8,
    ) -> Result<Self, ProtocolError> {
        let packet = Self {
            sequence,
            target_kind,
            container,
            action,
            slot,
            param,
        };
        packet.validate()?;
        Ok(packet)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        let bound = match self.target_kind {
            MENU_TARGET_INVENTORY => {
                if self.container != ContainerRef::NONE {
                    return Err(ProtocolError::InvalidRange);
                }
                INVENTORY_MENU_SLOTS
            }
            MENU_TARGET_WORKBENCH => {
                if self.container != ContainerRef::NONE {
                    return Err(ProtocolError::InvalidRange);
                }
                WORKBENCH_MENU_SLOTS
            }
            MENU_TARGET_CONTAINER => {
                let reference = self.container.to_domain_present()?;
                match reference.kind() {
                    domain::ContainerKind::Chest => CHEST_MENU_SLOTS,
                    domain::ContainerKind::Furnace => FURNACE_MENU_SLOTS,
                }
            }
            _ => return Err(ProtocolError::InvalidEnum),
        };
        match self.action {
            MENU_ACTION_PICKUP => {
                if self.slot >= bound || self.param > 1 {
                    return Err(ProtocolError::InvalidRange);
                }
            }
            MENU_ACTION_THROW_CARRIED => {
                if self.slot != 0 || self.param > 1 {
                    return Err(ProtocolError::InvalidRange);
                }
            }
            MENU_ACTION_QUICK_MOVE | MENU_ACTION_QUICK_CRAFT_ADD | MENU_ACTION_PICKUP_ALL => {
                if self.slot >= bound || self.param != 0 {
                    return Err(ProtocolError::InvalidRange);
                }
            }
            MENU_ACTION_SWAP => {
                if self.slot >= bound || self.param >= HotbarSlot::COUNT {
                    return Err(ProtocolError::InvalidRange);
                }
            }
            MENU_ACTION_THROW_SLOT => {
                if self.slot >= bound || self.param > 1 {
                    return Err(ProtocolError::InvalidRange);
                }
            }
            MENU_ACTION_QUICK_CRAFT_START => {
                if self.slot != 0 || self.param > DRAG_MODE_SINGLE_EACH {
                    return Err(ProtocolError::InvalidRange);
                }
            }
            MENU_ACTION_QUICK_CRAFT_END => {
                if self.slot != 0 || self.param != 0 {
                    return Err(ProtocolError::InvalidRange);
                }
            }
            _ => return Err(ProtocolError::InvalidEnum),
        }
        Ok(())
    }

    pub fn to_domain(&self) -> Result<DomainMenuClick, ProtocolError> {
        self.validate()?;
        let target = match self.target_kind {
            MENU_TARGET_INVENTORY => MenuTarget::Inventory,
            MENU_TARGET_WORKBENCH => MenuTarget::Workbench,
            MENU_TARGET_CONTAINER => MenuTarget::Container(self.container.to_domain_present()?),
            _ => return Err(ProtocolError::InvalidEnum),
        };
        let action = match self.action {
            MENU_ACTION_PICKUP => MenuAction::Pickup {
                slot: self.slot,
                primary: self.param != 0,
            },
            MENU_ACTION_THROW_CARRIED => MenuAction::ThrowCarried {
                primary: self.param != 0,
            },
            MENU_ACTION_QUICK_MOVE => MenuAction::QuickMove { slot: self.slot },
            MENU_ACTION_SWAP => MenuAction::Swap {
                slot: self.slot,
                hotbar: HotbarSlot::new(self.param).map_err(|_| ProtocolError::InvalidRange)?,
            },
            MENU_ACTION_THROW_SLOT => MenuAction::ThrowSlot {
                slot: self.slot,
                whole: self.param != 0,
            },
            MENU_ACTION_QUICK_CRAFT_START => MenuAction::QuickCraftStart {
                mode: if self.param == DRAG_MODE_EVEN_SPLIT {
                    DragMode::EvenSplit
                } else {
                    DragMode::SingleEach
                },
            },
            MENU_ACTION_QUICK_CRAFT_ADD => MenuAction::QuickCraftAdd { slot: self.slot },
            MENU_ACTION_QUICK_CRAFT_END => MenuAction::QuickCraftEnd,
            MENU_ACTION_PICKUP_ALL => MenuAction::PickupAll { slot: self.slot },
            _ => return Err(ProtocolError::InvalidEnum),
        };
        DomainMenuClick::try_new(target, action).map_err(|_| ProtocolError::InvalidRange)
    }

    pub fn from_domain(
        sequence: u64,
        click: DomainMenuClick,
        wire_container: impl FnOnce(&domain::ContainerRef) -> ContainerRef,
    ) -> Result<Self, ProtocolError> {
        let (target_kind, container) = match click.target() {
            MenuTarget::Inventory => (MENU_TARGET_INVENTORY, ContainerRef::NONE),
            MenuTarget::Workbench => (MENU_TARGET_WORKBENCH, ContainerRef::NONE),
            MenuTarget::Container(reference) => (MENU_TARGET_CONTAINER, wire_container(&reference)),
        };
        let (action, slot, param) = match click.action() {
            MenuAction::Pickup { slot, primary } => (MENU_ACTION_PICKUP, slot, u8::from(primary)),
            MenuAction::ThrowCarried { primary } => {
                (MENU_ACTION_THROW_CARRIED, 0, u8::from(primary))
            }
            MenuAction::QuickMove { slot } => (MENU_ACTION_QUICK_MOVE, slot, 0),
            MenuAction::Swap { slot, hotbar } => (MENU_ACTION_SWAP, slot, hotbar.get()),
            MenuAction::ThrowSlot { slot, whole } => {
                (MENU_ACTION_THROW_SLOT, slot, u8::from(whole))
            }
            MenuAction::QuickCraftStart { mode } => (
                MENU_ACTION_QUICK_CRAFT_START,
                0,
                match mode {
                    DragMode::EvenSplit => DRAG_MODE_EVEN_SPLIT,
                    DragMode::SingleEach => DRAG_MODE_SINGLE_EACH,
                },
            ),
            MenuAction::QuickCraftAdd { slot } => (MENU_ACTION_QUICK_CRAFT_ADD, slot, 0),
            MenuAction::QuickCraftEnd => (MENU_ACTION_QUICK_CRAFT_END, 0, 0),
            MenuAction::PickupAll { slot } => (MENU_ACTION_PICKUP_ALL, slot, 0),
        };
        Self::new(sequence, target_kind, container, action, slot, param)
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.validate()?;
        Ok(MENU_CLICK_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer: &mut SliceWriter<'_>| {
            writer.u64(self.sequence);
            writer.u8(self.target_kind);
            self.container.write_into(writer);
            writer.u8(self.action);
            writer.u8(self.slot);
            writer.u8(self.param);
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        let length = self.encoded_len()?;
        let mut wire = vec![0u8; length];
        let written = self.encode_into(&mut wire)?;
        wire.truncate(written);
        Ok(wire)
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ProtocolError> {
        let mut decoder = ByteDecoder::new(payload);
        let sequence = decoder.u64()?;
        let target_kind = decoder.u8()?;
        let container = ContainerRef::read(&mut decoder)?;
        let action = decoder.u8()?;
        let slot = decoder.u8()?;
        let param = decoder.u8()?;
        decoder.done()?;
        Self::new(sequence, target_kind, container, action, slot, param)
    }
}
