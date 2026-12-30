use crate::block::SECTIONS_PER_CHUNK;
use crate::block::{BlockChange, BlockChanges, MAX_BLOCK_CHANGES};
use crate::bone_meal::BoneMeal;
use crate::chat::{ChatCommand, ChatEvent};
use crate::chunk_snapshot::{BiomeSectionData, ChunkSnapshot, SectionData};
use crate::collect_water::CollectWater;
use crate::combat_hit::CombatHit;
use crate::command_rejected::{CommandRejected, reject_reason_from_wire, reject_reason_to_wire};
use crate::companion::{
    CompanionDespawn, CompanionSpawn, CompanionState, CompanionStates, MAX_COMPANION_STATES,
};
use crate::container::{
    CHEST_SLOTS, CONTAINER_KIND_CHEST, CONTAINER_KIND_FURNACE, ChestState, CloseContainer,
    ContainerClosed, ContainerRef, FurnaceState, OpenContainer,
};
use crate::crafting_state::{
    CRAFTING_GRID_SIZE_PERSONAL, CRAFTING_GRID_SIZE_WORKBENCH, CraftingState,
};
use crate::drop_selected_item::DropSelectedItem;
use crate::equip_armor::EquipArmor;
use crate::error::ProtocolError;
use crate::forget_chunks::{ForgetChunks, MAX_FORGET_CHUNKS};
use crate::hostile::{
    HOSTILE_KIND_BONE_THROWER, HOSTILE_KIND_CREEPER, HOSTILE_KIND_NIGHTWALKER, HostileDespawn,
    HostileSpawn, HostileSpawnRecord, HostileState, HostileStateRecord, MAX_HOSTILE_RECORDS,
};
use crate::inventory_state::InventoryState;
use crate::item_cooldown::ItemCooldown;
use crate::item_drop::{ItemDrop, ItemDropRemoves, ItemDropUpserts, MAX_ITEM_DROP_BATCH};
use crate::keep_alive::KeepAliveReply;
use crate::menu_click::MenuClick;
use crate::passive::{
    PASSIVE_DESPAWN_DIED, PASSIVE_DESPAWN_VANISHED, PASSIVE_KIND_CHICKEN, PASSIVE_KIND_COW,
    PassiveDespawn, PassiveDespawnRecord, PassiveSpawn, PassiveState,
};
use crate::place::{PlaceBlock, PlaceBlockSucceeded, PlaceWater};
use crate::player::{BlockPos, PlayerInput, PlayerState};
use crate::projectile::{
    MAX_PROJECTILE_RECORDS, PROJECTILE_KIND_ARROW, PROJECTILE_KIND_SHARD, ProjectileDespawn,
    ProjectileSpawn, ProjectileSpawnRecord, ProjectileState,
};
use crate::registry::{ClientPacket, ServerPacket};
use crate::remote_player::{
    MAX_REMOTE_PLAYER_STATES, RemotePlayerDespawn, RemotePlayerSpawn, RemotePlayerState,
    RemotePlayerStates,
};
use crate::request_chunk_resync::RequestChunkResync;
use crate::select_hotbar::SelectHotbar;
use crate::sleep_bed::SleepBed;
use crate::till_soil::TillSoil;
use crate::toggle_door::ToggleDoor;
use domain::{
    BiomeSection, BlockChange as DomainBlockChange, BlockChanges as DomainBlockChanges,
    BlockChangesParts, BlockPos as DomainBlockPos, ChatEvent as DomainChatEvent, ChatIntent,
    ChestState as DomainChestState, ChestStateParts, ChunkPos,
    ChunkSnapshot as DomainChunkSnapshot, ChunkSnapshotParts, CombatHit as DomainCombatHit,
    CombatTarget, Command, CommandRejection, CommandText,
    CompanionDespawn as DomainCompanionDespawn, CompanionName,
    CompanionSpawn as DomainCompanionSpawn, CompanionSpawnParts,
    CompanionState as DomainCompanionState, CompanionStateParts,
    CompanionStates as DomainCompanionStates, CompanionStatesParts,
    ContainerClosed as DomainContainerClosed, ContainerKind, ContainerRef as DomainContainerRef,
    CraftingSize, CraftingState as DomainCraftingState, CraftingStateParts, DisplayName,
    DomainError, Event, FiniteVec3, ForgetChunks as DomainForgetChunks, ForgetChunksParts,
    FurnaceState as DomainFurnaceState, FurnaceStateParts, HeldActions,
    HostileDespawn as DomainHostileDespawn, HostileDespawnParts, HostileKind,
    HostileSpawn as DomainHostileSpawn, HostileSpawnParts,
    HostileSpawnRecord as DomainHostileSpawnRecord, HostileSpawnRecordParts,
    HostileState as DomainHostileState, HostileStateParts,
    HostileStateRecord as DomainHostileStateRecord, HostileStateRecordParts, HotbarSlot,
    InventoryState as DomainInventoryState, InventoryStateParts,
    ItemCooldown as DomainItemCooldown, ItemDrop as DomainItemDrop, ItemDropParts,
    ItemDropRemoves as DomainItemDropRemoves, ItemDropRemovesParts,
    ItemDropUpserts as DomainItemDropUpserts, ItemDropUpsertsParts, ItemStack, LookAngles,
    MiningState, MiningStateParts, MotionState, MotionStateParts, Movement, PalettedSection,
    PassiveDespawn as DomainPassiveDespawn, PassiveDespawnParts, PassiveDespawnReason, PassiveKind,
    PassiveSpawn as DomainPassiveSpawn, PassiveSpawnParts, PassiveState as DomainPassiveState,
    PassiveStateParts, PlacementIntent, PlacementSuccess, PlayerControl, PlayerControlParts,
    ProjectileDespawn as DomainProjectileDespawn, ProjectileDespawnParts, ProjectileKind,
    ProjectileSpawn as DomainProjectileSpawn, ProjectileSpawnParts,
    ProjectileState as DomainProjectileState, ProjectileStateParts,
    RemotePlayerDespawn as DomainRemotePlayerDespawn, RemotePlayerSpawn as DomainRemotePlayerSpawn,
    RemotePlayerSpawnParts, RemotePlayerStateParts, RemotePlayerStates as DomainRemotePlayerStates,
    RemotePlayerStatesParts, ResyncIntent, Season, SurvivalState, SurvivalStateParts, Weather,
    WorldState, WorldStateParts,
};

mod commands;
mod falling_blocks;
mod incoming;
mod outgoing;
mod primed_tnt;

#[derive(Clone, Debug, PartialEq)]
pub enum PlayIntent {
    Sequenced { sequence: u64, command: Command },
    Chat(ChatIntent),
    KeepAliveReply { token: u64 },
}

fn check_record_cap(count: usize, cap: impl Into<u64>) -> Result<(), ProtocolError> {
    if count as u64 > cap.into() {
        return Err(ProtocolError::InvalidRange);
    }
    Ok(())
}

fn wire_error(error: DomainError) -> ProtocolError {
    match error {
        DomainError::InvalidIdentity
        | DomainError::InvalidDropSlot
        | DomainError::InvalidDropGeneration
        | DomainError::InvalidContainerGeneration => ProtocolError::InvalidIdentity,
        DomainError::InvalidBlock
        | DomainError::InvalidItem
        | DomainError::InvalidDimension
        | DomainError::InvalidBiome
        | DomainError::InvalidWeather
        | DomainError::InvalidSeason
        | DomainError::InvalidCombatTarget => ProtocolError::InvalidEnum,
        DomainError::InvalidBiomeSection => ProtocolError::InvalidRange,
        DomainError::InvalidText => ProtocolError::InvalidString,
        DomainError::NonFiniteValue | DomainError::NonFiniteRotation => ProtocolError::InvalidFloat,
        _ => ProtocolError::InvalidRange,
    }
}

fn look_angles(yaw: f32, pitch: f32) -> Result<LookAngles, ProtocolError> {
    LookAngles::try_new(yaw, pitch).map_err(wire_error)
}

fn finite_vec3(components: [f32; 3]) -> Result<FiniteVec3, ProtocolError> {
    FiniteVec3::try_new(components).map_err(wire_error)
}

fn checked_stack_with_components(
    item: u16,
    count: u8,
    durability: u16,
    components: Option<std::sync::Arc<domain::ItemComponents>>,
) -> Result<ItemStack, ProtocolError> {
    ItemStack::try_new_with_components(item, count, durability, components).map_err(wire_error)
}

fn item_cooldown_event(packet: ItemCooldown) -> Result<Event, ProtocolError> {
    packet.validate()?;
    Ok(Event::ItemCooldown(
        DomainItemCooldown::try_new(packet.group, packet.duration_ticks).map_err(wire_error)?,
    ))
}

fn item_cooldown_packet(event: DomainItemCooldown) -> Result<ServerPacket, ProtocolError> {
    Ok(ServerPacket::ItemCooldown(ItemCooldown::new(
        event.group().clone(),
        event.duration_ticks(),
    )?))
}

fn wire_container(reference: &DomainContainerRef) -> ContainerRef {
    ContainerRef {
        dimension: 0,
        chunk_x: reference.chunk().x(),
        chunk_z: reference.chunk().z(),
        kind: match reference.kind() {
            ContainerKind::Furnace => CONTAINER_KIND_FURNACE,
            ContainerKind::Chest => CONTAINER_KIND_CHEST,
        },
        slot: reference.slot(),
        generation: reference.generation(),
    }
}

fn hostile_kind(kind: u8) -> Result<HostileKind, ProtocolError> {
    match kind {
        HOSTILE_KIND_NIGHTWALKER => Ok(HostileKind::Nightwalker),
        HOSTILE_KIND_BONE_THROWER => Ok(HostileKind::BoneThrower),
        HOSTILE_KIND_CREEPER => Ok(HostileKind::Creeper),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

fn wire_hostile_kind(kind: HostileKind) -> u8 {
    match kind {
        HostileKind::Nightwalker => HOSTILE_KIND_NIGHTWALKER,
        HostileKind::BoneThrower => HOSTILE_KIND_BONE_THROWER,
        HostileKind::Creeper => HOSTILE_KIND_CREEPER,
    }
}

fn passive_kind(kind: u8) -> Result<PassiveKind, ProtocolError> {
    match kind {
        PASSIVE_KIND_COW => Ok(PassiveKind::Cow),
        PASSIVE_KIND_CHICKEN => Ok(PassiveKind::Chicken),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

fn wire_passive_kind(kind: PassiveKind) -> u8 {
    match kind {
        PassiveKind::Cow => PASSIVE_KIND_COW,
        PassiveKind::Chicken => PASSIVE_KIND_CHICKEN,
    }
}

fn projectile_kind(kind: u8) -> Result<ProjectileKind, ProtocolError> {
    match kind {
        PROJECTILE_KIND_SHARD => Ok(ProjectileKind::Shard),
        PROJECTILE_KIND_ARROW => Ok(ProjectileKind::Arrow),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

fn wire_projectile_kind(kind: ProjectileKind) -> u8 {
    match kind {
        ProjectileKind::Shard => PROJECTILE_KIND_SHARD,
        ProjectileKind::Arrow => PROJECTILE_KIND_ARROW,
    }
}

fn passive_despawn_reason(reason: u8) -> Result<PassiveDespawnReason, ProtocolError> {
    match reason {
        PASSIVE_DESPAWN_VANISHED => Ok(PassiveDespawnReason::Vanished),
        PASSIVE_DESPAWN_DIED => Ok(PassiveDespawnReason::Died),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

fn wire_passive_despawn_reason(reason: PassiveDespawnReason) -> u8 {
    match reason {
        PassiveDespawnReason::Vanished => PASSIVE_DESPAWN_VANISHED,
        PassiveDespawnReason::Died => PASSIVE_DESPAWN_DIED,
    }
}

fn crafting_size(size: u8) -> Result<CraftingSize, ProtocolError> {
    match size {
        CRAFTING_GRID_SIZE_PERSONAL => Ok(CraftingSize::Personal),
        CRAFTING_GRID_SIZE_WORKBENCH => Ok(CraftingSize::Workbench),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

fn wire_crafting_size(size: CraftingSize) -> u8 {
    match size {
        CraftingSize::Personal => CRAFTING_GRID_SIZE_PERSONAL,
        CraftingSize::Workbench => CRAFTING_GRID_SIZE_WORKBENCH,
    }
}

fn weather(kind: u8) -> Result<Weather, ProtocolError> {
    Weather::try_new(kind).map_err(wire_error)
}

fn season(value: u8) -> Result<Season, ProtocolError> {
    Season::try_new(value).map_err(wire_error)
}

fn combat_target(kind: u8) -> Result<CombatTarget, ProtocolError> {
    CombatTarget::try_new(kind).map_err(wire_error)
}

fn mining_state(
    active: bool,
    target: BlockPos,
    progress: f32,
    harvestable: bool,
    destroy_delay: u8,
) -> Result<MiningState, ProtocolError> {
    MiningState::try_new(MiningStateParts {
        active,
        target: DomainBlockPos::new(target.x, target.y, target.z),
        progress,
        harvestable,
        destroy_delay,
    })
    .map_err(wire_error)
}

fn wire_mining_state(state: MiningState) -> (bool, BlockPos, f32, bool, u8) {
    match state {
        MiningState::Idle => (false, BlockPos { x: 0, y: 0, z: 0 }, 0.0, false, 0),
        MiningState::Cooldown(ticks) => (false, BlockPos { x: 0, y: 0, z: 0 }, 0.0, false, ticks),
        MiningState::Active(active) => {
            let target = active.target();
            (
                true,
                BlockPos {
                    x: target.x(),
                    y: target.y(),
                    z: target.z(),
                },
                active.progress(),
                active.harvestable(),
                0,
            )
        }
    }
}

fn chat_event(event: ChatEvent) -> Result<DomainChatEvent, ProtocolError> {
    DomainChatEvent::try_from(event)
}

fn snapshot_event(snapshot: ChunkSnapshot) -> Result<Event, ProtocolError> {
    snapshot.validate()?;
    let mut sections: Vec<PalettedSection> = Vec::with_capacity(SECTIONS_PER_CHUNK);
    for section in snapshot.sections {
        sections.push(PalettedSection::try_from(section)?);
    }
    let sections: Box<[PalettedSection; SECTIONS_PER_CHUNK]> = sections
        .into_boxed_slice()
        .try_into()
        .map_err(|_| ProtocolError::InvalidRange)?;
    let mut biomes: Vec<BiomeSection> = Vec::with_capacity(SECTIONS_PER_CHUNK);
    for biome in snapshot.biomes {
        biomes.push(BiomeSection::try_from(biome)?);
    }
    let biomes: Box<[BiomeSection; SECTIONS_PER_CHUNK]> = biomes
        .into_boxed_slice()
        .try_into()
        .map_err(|_| ProtocolError::InvalidRange)?;
    Ok(Event::ChunkSnapshot(
        DomainChunkSnapshot::try_new(ChunkSnapshotParts {
            dimension: snapshot.dimension,
            chunk: ChunkPos::new(snapshot.chunk_x, snapshot.chunk_z),
            revision: snapshot.revision,
            sections,
            biomes,
        })
        .map_err(wire_error)?,
    ))
}
