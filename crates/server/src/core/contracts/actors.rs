use super::*;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ActorKey {
    Player(SessionKey),
    Companion(CompanionId),
    Hostile(HostileId),
    Passive(PassiveId),
}

impl ActorKey {
    pub fn inventory_actor(self) -> bool {
        matches!(self, Self::Player(_) | Self::Companion(_))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActorLifecycle {
    Pending,
    Active,
    Respawning,
    Dead,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ActorBody {
    Player(PlayerSave),
    Companion(CompanionBody),
    Hostile(HostileMob),
    Passive(PassiveMob),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActorRecord {
    pub key: ActorKey,
    pub lifecycle: ActorLifecycle,
    pub dimension: Dimension,
    pub motion: domain::MotionState,
    pub look: LookAngles,
    pub survival: SurvivalState,
    pub body: ActorBody,
}

impl ActorRecord {
    pub fn try_new(
        key: ActorKey,
        lifecycle: ActorLifecycle,
        dimension: Dimension,
        motion: domain::MotionState,
        look: LookAngles,
        survival: SurvivalState,
        body: ActorBody,
    ) -> Result<Self, ServerError> {
        let matches = matches!(
            (&key, &body),
            (ActorKey::Player(_), ActorBody::Player(_))
                | (ActorKey::Companion(_), ActorBody::Companion(_))
                | (ActorKey::Hostile(_), ActorBody::Hostile(_))
                | (ActorKey::Passive(_), ActorBody::Passive(_))
        );
        if !matches {
            return Err(ServerError::InvalidInput { field: "actor" });
        }
        Ok(Self {
            key,
            lifecycle,
            dimension,
            motion,
            look,
            survival,
            body,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InventoryRecord {
    pub slots: [ItemStack; 36],
    pub selected: HotbarSlot,
    pub armor: [ItemStack; 4],
    pub crafting: [ItemStack; 9],
    pub crafting_size: CraftingSize,
    pub carried: ItemStack,
}

impl InventoryRecord {
    pub fn empty() -> Self {
        Self {
            slots: [ItemStack::default(); 36],
            selected: HotbarSlot::new(0).expect("slot zero"),
            armor: [ItemStack::default(); 4],
            crafting: [ItemStack::default(); 9],
            crafting_size: CraftingSize::Personal,
            carried: ItemStack::default(),
        }
    }

    pub fn try_new(
        slots: [ItemStack; 36],
        selected: HotbarSlot,
        armor: [ItemStack; 4],
        crafting: [ItemStack; 9],
        crafting_size: CraftingSize,
    ) -> Result<Self, ServerError> {
        if slots
            .iter()
            .chain(crafting.iter())
            .any(|stack| !stack.is_valid())
        {
            return Err(ServerError::InvalidInput { field: "inventory" });
        }
        Ok(Self {
            slots,
            selected,
            armor,
            crafting,
            crafting_size,
            carried: ItemStack::default(),
        })
    }

    pub fn with_selected(mut self, selected: HotbarSlot) -> Self {
        self.selected = selected;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventoryPatch {
    pub actor: ActorKey,
    pub before: InventoryRecord,
    pub after: InventoryRecord,
}

impl InventoryPatch {
    pub fn try_new(
        actor: ActorKey,
        before: InventoryRecord,
        after: InventoryRecord,
    ) -> Result<Self, RuleReject> {
        if !actor.inventory_actor() {
            return Err(RuleReject::Wire(RejectReason::InvalidInput));
        }
        Ok(Self {
            actor,
            before,
            after,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContainerSlots {
    Chest([ItemStack; 27]),
    Furnace {
        slots: [ItemStack; 3],
        fuel: u32,
        burn_total: u32,
        progress: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContainerRecord {
    pub reference: ContainerRef,
    pub revision: u64,
    pub slots: ContainerSlots,
}

/// Internal chunk ownership retains dimension independently of a wire view reference.
#[derive(Clone, Debug, PartialEq)]
pub struct CapturedContainer {
    pub key: ChunkKey,
    pub record: ContainerRecord,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ViewLease {
    session: SessionKey,
    reference: ContainerRef,
}

impl ViewLease {
    pub fn new(session: SessionKey, reference: ContainerRef) -> Self {
        Self { session, reference }
    }

    pub fn session(self) -> SessionKey {
        self.session
    }

    pub fn reference(self) -> ContainerRef {
        self.reference
    }
}
