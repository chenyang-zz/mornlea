//! The exhaustive wire-to-semantic adapters.
//!
//! This module is the seam between the typed packet registry in
//! [`crate::registry`] and the checked semantic values `domain` owns.
//! Three `TryFrom` pairs cross it:
//!
//! * [`TryFrom<ClientPacket> for PlayIntent`] turns one decoded client record
//!   into the intent the authority admits: a sequenced command, a chat intent
//!   or a keep alive reply. The two negotiation records have no play intent
//!   and are refused.
//! * [`TryFrom<ServerPacket> for Event`] turns one decoded server record into
//!   the semantic publication it names. The six control families are refused,
//!   because a hello, a rejection, a login answer, a keep alive and a
//!   disconnect are transport facts the domain publication set deliberately
//!   excludes.
//! * [`TryFrom<Event> for ServerPacket`] and [`TryFrom<PlayIntent> for
//!   ClientPacket`] are the outbound halves, so a runtime that holds checked
//!   values can publish them without naming a packet byte.
//!
//! Two invariants govern every arm.
//!
//! **No metadata is invented.** A conversion moves the fields the wire carries
//! and nothing else. It never constructs a session, a tick, an arrival index,
//! a routing recipient or an authoritative result: those belong to the
//! ordering layer (`CommandEnvelope`), the runtime owner (`RoutedEvent`) and
//! the authority itself. The wire sequence is the one piece of intake metadata
//! an adapter touches, and it lives in [`PlayIntent::Sequenced`] — the payload
//! families carry none, so the adapter is the only place it is detached and
//! reattached. `CommandEnvelope` is therefore never constructed here; that is
//! recorded in this module's documentation and pinned by the group suite.
//!
//! **Transport budgets are applied before any copy.** The wire record caps
//! (4 companion records, 7 remote-player records, 32 drops, 64 hostile and
//! passive records, 128 projectile records, 4096 block changes and forget
//! chunks) are checked at the top of each outbound batch arm, before a single
//! record is converted or a buffer is reserved. A domain-valid batch above a
//! cap is refused as one packet rather than truncated into a silently partial
//! publication, because a truncating adapter would publish a delta the
//! authority never sent. The inbound direction relies on each packet's own
//! gate, which every arm runs first, so a record that reached the adapter
//! already satisfies the family's cap and field rules and the checked domain
//! constructors behind it cannot fail.
//!
//! Raw wire exceptions are converted through the gates earlier nodes
//! published rather than by restating their rules: a container reference goes
//! through [`ContainerRef::to_domain_present`], a reject reason through
//! [`reject_reason_from_wire`] / [`reject_reason_to_wire`], and a chat event
//! through the bidirectional pair in [`crate::chat_event`].

use crate::block::{MAX_CHUNK_BLOCK_INDEX, SECTIONS_PER_CHUNK};
use crate::block_changes::{BlockChange, BlockChanges, MAX_BLOCK_CHANGES};
use crate::bone_meal::BoneMeal;
use crate::chat_command::ChatCommand;
use crate::chat_event::ChatEvent;
use crate::chest_state::{CHEST_SLOTS, ChestState};
use crate::chunk_snapshot::{ChunkSnapshot, SectionData};
use crate::close_container::CloseContainer;
use crate::collect_water::CollectWater;
use crate::combat_hit::CombatHit;
use crate::command_rejected::{CommandRejected, reject_reason_from_wire, reject_reason_to_wire};
use crate::companion_despawn::CompanionDespawn;
use crate::companion_spawn::CompanionSpawn;
use crate::companion_states::{CompanionState, CompanionStates, MAX_COMPANION_STATES};
use crate::container_closed::ContainerClosed;
use crate::container_ref::{CONTAINER_KIND_CHEST, CONTAINER_KIND_FURNACE, ContainerRef};
use crate::crafting_state::{
    CRAFTING_GRID_SIZE_PERSONAL, CRAFTING_GRID_SIZE_WORKBENCH, CraftingState,
};
use crate::drop_id::MAX_ITEM_DROP_BATCH;
use crate::drop_selected_item::DropSelectedItem;
use crate::equip_armor::EquipArmor;
use crate::error::ProtocolError;
use crate::forget_chunks::{ForgetChunks, MAX_FORGET_CHUNKS};
use crate::furnace_state::FurnaceState;
use crate::hostile_despawn::{HostileDespawn, MAX_HOSTILE_RECORDS};
use crate::hostile_spawn::{
    HOSTILE_KIND_BONE_THROWER, HOSTILE_KIND_NIGHTWALKER, HostileSpawn, HostileSpawnRecord,
};
use crate::hostile_state::{HostileState, HostileStateRecord};
use crate::inventory_state::InventoryState;
use crate::item_drop_removes::ItemDropRemoves;
use crate::item_drop_upserts::{ItemDrop, ItemDropUpserts};
use crate::keep_alive_reply::KeepAliveReply;
use crate::move_container_stack::MoveContainerStack;
use crate::move_crafting_stack::MoveCraftingStack;
use crate::move_inventory_stack::MoveInventoryStack;
use crate::move_stack_partial::{
    DropStack, MoveStackPartial, QuickMoveStack, STACK_VIEW_CONTAINER, STACK_VIEW_CRAFTING,
    STACK_VIEW_INVENTORY,
};
use crate::open_container::OpenContainer;
use crate::passive_despawn::{
    PASSIVE_DESPAWN_DIED, PASSIVE_DESPAWN_VANISHED, PassiveDespawn, PassiveDespawnRecord,
};
use crate::passive_spawn::PassiveSpawn;
use crate::passive_state::PassiveState;
use crate::place_block::PlaceBlock;
use crate::place_block_succeeded::PlaceBlockSucceeded;
use crate::place_water::PlaceWater;
use crate::player_input::PlayerInput;
use crate::player_state::{BlockPos, PlayerState};
use crate::projectile_despawn::{MAX_PROJECTILE_RECORDS, ProjectileDespawn};
use crate::projectile_spawn::{
    PROJECTILE_KIND_ARROW, PROJECTILE_KIND_SHARD, ProjectileSpawn, ProjectileSpawnRecord,
};
use crate::projectile_state::ProjectileState;
use crate::registry::{ClientPacket, ServerPacket};
use crate::remote_player_despawn::RemotePlayerDespawn;
use crate::remote_player_spawn::RemotePlayerSpawn;
use crate::remote_player_states::{
    MAX_REMOTE_PLAYER_STATES, RemotePlayerState, RemotePlayerStates,
};
use crate::request_chunk_resync::RequestChunkResync;
use crate::select_hotbar::SelectHotbar;
use crate::take_crafting_output::TakeCraftingOutput;
use crate::till_soil::TillSoil;
use domain::{
    BlockChange as DomainBlockChange, BlockChanges as DomainBlockChanges, BlockChangesParts,
    BlockPos as DomainBlockPos, ChatBody, ChatEvent as DomainChatEvent, ChatEventParts, ChatIntent,
    ChestState as DomainChestState, ChestStateParts, ChunkPos,
    ChunkSnapshot as DomainChunkSnapshot, ChunkSnapshotParts, CombatHit as DomainCombatHit,
    CombatTarget, Command, CommandRejection, CommandText,
    CompanionDespawn as DomainCompanionDespawn, CompanionName,
    CompanionSpawn as DomainCompanionSpawn, CompanionSpawnParts,
    CompanionState as DomainCompanionState, CompanionStateParts,
    CompanionStates as DomainCompanionStates, CompanionStatesParts,
    ContainerClosed as DomainContainerClosed, ContainerKind, ContainerRef as DomainContainerRef,
    CraftingMove, CraftingSize, CraftingState as DomainCraftingState, CraftingStateParts,
    Dimension, DisplayName, DomainError, DropId, Event, FiniteVec3,
    ForgetChunks as DomainForgetChunks, ForgetChunksParts, FurnaceState as DomainFurnaceState,
    FurnaceStateParts, HeldActions, HostileDespawn as DomainHostileDespawn, HostileDespawnParts,
    HostileKind, HostileSpawn as DomainHostileSpawn, HostileSpawnParts,
    HostileSpawnRecord as DomainHostileSpawnRecord, HostileSpawnRecordParts,
    HostileState as DomainHostileState, HostileStateParts,
    HostileStateRecord as DomainHostileStateRecord, HostileStateRecordParts, HotbarSlot,
    InventoryMove, InventoryState as DomainInventoryState, InventoryStateParts,
    ItemDrop as DomainItemDrop, ItemDropParts, ItemDropRemoves as DomainItemDropRemoves,
    ItemDropRemovesParts, ItemDropUpserts as DomainItemDropUpserts, ItemDropUpsertsParts,
    ItemStack, LookAngles, MiningState, MiningStateParts, MotionState, MotionStateParts, Movement,
    PalettedSection, PartialMove, PassiveDespawn as DomainPassiveDespawn, PassiveDespawnParts,
    PassiveDespawnReason, PassiveSpawn as DomainPassiveSpawn, PassiveSpawnParts,
    PassiveState as DomainPassiveState, PassiveStateParts, PlacementIntent, PlacementSuccess,
    PlayerControl, PlayerControlParts, ProjectileDespawn as DomainProjectileDespawn,
    ProjectileDespawnParts, ProjectileKind, ProjectileSpawn as DomainProjectileSpawn,
    ProjectileSpawnParts, ProjectileState as DomainProjectileState, ProjectileStateParts,
    RejectReason, RemotePlayerDespawn as DomainRemotePlayerDespawn,
    RemotePlayerSpawn as DomainRemotePlayerSpawn, RemotePlayerSpawnParts,
    RemotePlayerState as DomainRemotePlayerState, RemotePlayerStateParts,
    RemotePlayerStates as DomainRemotePlayerStates, RemotePlayerStatesParts, ResyncIntent, Season,
    StackSource, StackView, SurvivalState, SurvivalStateParts, Weather, WorldState,
    WorldStateParts,
};

mod commands;
mod incoming;
mod outgoing;

/// One client-to-server intent the authority can admit.
///
/// The three shapes are the complete client surface: the nineteen sequenced
/// play commands, the chat channel that carries no sequence, and the keep
/// alive reply that carries a token and no command. A sequence lives here and
/// nowhere else on the semantic side, because the domain payload families
/// deliberately carry none — the ordering layer owns that metadata, and this
/// type is the one place the wire value is detached from a packet and handed
/// on.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayIntent {
    /// One sequenced play command: the wire sequence beside the checked domain
    /// payload it arrived with.
    Sequenced {
        /// The command sequence the packet carried, verbatim.
        sequence: u64,
        /// The checked domain command the packet named.
        command: Command,
    },
    /// One chat instruction, retained verbatim and carrying no sequence,
    /// because chat travels its own bounded channel.
    Chat(ChatIntent),
    /// The reply to a server keep alive, which is liveness rather than play.
    KeepAliveReply {
        /// The token the server probed with.
        token: u64,
    },
}

/// Applies one wire record cap before any record is converted or copied.
///
/// The cap is a transport budget rather than a semantic rule: the domain
/// admits a larger batch and an authority may publish it in several frames,
/// but one packet can never carry more than its own ceiling. Refusing here
/// instead of after the copy is what keeps an over-cap batch from becoming a
/// silently truncated publication. The error is
/// [`ProtocolError::InvalidRange`], the same variant each family's own gate
/// answers a count above its bound with.
fn check_record_cap(count: usize, cap: impl Into<u64>) -> Result<(), ProtocolError> {
    if count as u64 > cap.into() {
        return Err(ProtocolError::InvalidRange);
    }
    Ok(())
}

/// Maps one domain rejection onto the protocol error the same boundary
/// publishes.
///
/// The identity, enum, text and float boundaries keep their own variants so a
/// consumer can classify a refusal the same way it classifies a wire refusal;
/// every range-like domain rule collapses onto [`ProtocolError::InvalidRange`],
/// which is the variant the packet validators use for those conditions.
fn wire_error(error: DomainError) -> ProtocolError {
    match error {
        DomainError::InvalidIdentity
        | DomainError::InvalidDropSlot
        | DomainError::InvalidDropGeneration
        | DomainError::InvalidContainerGeneration => ProtocolError::InvalidIdentity,
        DomainError::InvalidItem
        | DomainError::InvalidDimension
        | DomainError::InvalidWeather
        | DomainError::InvalidSeason
        | DomainError::InvalidCombatTarget => ProtocolError::InvalidEnum,
        DomainError::InvalidText => ProtocolError::InvalidString,
        DomainError::NonFiniteValue | DomainError::NonFiniteRotation => ProtocolError::InvalidFloat,
        _ => ProtocolError::InvalidRange,
    }
}

/// Wraps one look-angle pair through the domain's finite-rotation rule.
fn look_angles(yaw: f32, pitch: f32) -> Result<LookAngles, ProtocolError> {
    LookAngles::try_new(yaw, pitch).map_err(wire_error)
}

/// Wraps one position or velocity through the domain's finiteness rule.
fn finite_vec3(components: [f32; 3]) -> Result<FiniteVec3, ProtocolError> {
    FiniteVec3::try_new(components).map_err(wire_error)
}

/// Wraps one wire stack through the domain item rule.
///
/// The mapping is the one the packet families already publish: an unregistered
/// item number is the enum boundary and every count, durability and
/// canonical-empty refusal is the range boundary.
fn checked_stack(item: u16, count: u8, durability: u16) -> Result<ItemStack, ProtocolError> {
    ItemStack::try_new(item, count, durability).map_err(wire_error)
}

/// Maps one wire container kind onto the closed domain kind.
fn container_kind(kind: u8) -> Result<ContainerKind, ProtocolError> {
    match kind {
        CONTAINER_KIND_FURNACE => Ok(ContainerKind::Furnace),
        CONTAINER_KIND_CHEST => Ok(ContainerKind::Chest),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

/// Maps one wire view number, with its container reference, onto the domain
/// view.
///
/// The container view needs a checked real reference, so it goes through the
/// 1.3 neutral gate and a foreign dimension, an unknown kind, a zero
/// generation or an out-of-range slot is refused here rather than narrowed
/// into a value the authority would reject. The two absent views carry no
/// container at all; that they must also carry the exact zero reference is a
/// rule the packet's own gate already applied before this function runs.
fn stack_view(container: &ContainerRef, view: u8) -> Result<StackView, ProtocolError> {
    match view {
        STACK_VIEW_INVENTORY => Ok(StackView::Inventory),
        STACK_VIEW_CRAFTING => Ok(StackView::Crafting),
        STACK_VIEW_CONTAINER => Ok(StackView::Container(container.to_domain_present()?)),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

/// Maps one domain view back onto its wire view number and reference.
///
/// The absent views publish the exact all-zero record, which is the one wire
/// form that names "no container"; a real reference publishes the overworld
/// dimension, because the domain value is inherently an overworld one and
/// carries no dimension that could disagree.
fn wire_stack_view(view: StackView) -> (u8, ContainerRef) {
    match view {
        StackView::Inventory => (STACK_VIEW_INVENTORY, ContainerRef::NONE),
        StackView::Crafting => (STACK_VIEW_CRAFTING, ContainerRef::NONE),
        StackView::Container(reference) => (STACK_VIEW_CONTAINER, wire_container(&reference)),
    }
}

/// Publishes one checked domain container reference as its 18-byte wire form.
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

/// Maps one wire hostile kind onto the closed domain kind.
fn hostile_kind(kind: u8) -> Result<HostileKind, ProtocolError> {
    match kind {
        HOSTILE_KIND_NIGHTWALKER => Ok(HostileKind::Nightwalker),
        HOSTILE_KIND_BONE_THROWER => Ok(HostileKind::BoneThrower),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

/// Returns the wire value one closed domain hostile kind publishes.
fn wire_hostile_kind(kind: HostileKind) -> u8 {
    match kind {
        HostileKind::Nightwalker => HOSTILE_KIND_NIGHTWALKER,
        HostileKind::BoneThrower => HOSTILE_KIND_BONE_THROWER,
    }
}

/// Maps one wire projectile kind onto the closed domain kind.
fn projectile_kind(kind: u8) -> Result<ProjectileKind, ProtocolError> {
    match kind {
        PROJECTILE_KIND_SHARD => Ok(ProjectileKind::Shard),
        PROJECTILE_KIND_ARROW => Ok(ProjectileKind::Arrow),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

/// Returns the wire value one closed domain projectile kind publishes.
fn wire_projectile_kind(kind: ProjectileKind) -> u8 {
    match kind {
        ProjectileKind::Shard => PROJECTILE_KIND_SHARD,
        ProjectileKind::Arrow => PROJECTILE_KIND_ARROW,
    }
}

/// Maps one wire passive despawn reason onto the closed domain reason.
fn passive_despawn_reason(reason: u8) -> Result<PassiveDespawnReason, ProtocolError> {
    match reason {
        PASSIVE_DESPAWN_VANISHED => Ok(PassiveDespawnReason::Vanished),
        PASSIVE_DESPAWN_DIED => Ok(PassiveDespawnReason::Died),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

/// Returns the wire value one closed domain despawn reason publishes.
fn wire_passive_despawn_reason(reason: PassiveDespawnReason) -> u8 {
    match reason {
        PassiveDespawnReason::Vanished => PASSIVE_DESPAWN_VANISHED,
        PassiveDespawnReason::Died => PASSIVE_DESPAWN_DIED,
    }
}

/// Maps one wire crafting grid side onto the closed domain size.
fn crafting_size(size: u8) -> Result<CraftingSize, ProtocolError> {
    match size {
        CRAFTING_GRID_SIZE_PERSONAL => Ok(CraftingSize::Personal),
        CRAFTING_GRID_SIZE_WORKBENCH => Ok(CraftingSize::Workbench),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

/// Returns the wire value one closed domain crafting size publishes.
fn wire_crafting_size(size: CraftingSize) -> u8 {
    match size {
        CraftingSize::Personal => CRAFTING_GRID_SIZE_PERSONAL,
        CraftingSize::Workbench => CRAFTING_GRID_SIZE_WORKBENCH,
    }
}

/// Maps one wire weather kind onto the closed domain weather.
fn weather(kind: u8) -> Result<Weather, ProtocolError> {
    Weather::try_new(kind).map_err(wire_error)
}

/// Maps one wire season onto the closed domain season.
fn season(value: u8) -> Result<Season, ProtocolError> {
    Season::try_new(value).map_err(wire_error)
}

/// Maps one wire combat target kind onto the closed domain target.
fn combat_target(kind: u8) -> Result<CombatTarget, ProtocolError> {
    CombatTarget::try_new(kind).map_err(wire_error)
}

/// Converts the wire mining block into the checked domain union.
fn mining_state(
    active: bool,
    target: BlockPos,
    progress: u16,
    required: u16,
    harvestable: bool,
) -> Result<MiningState, ProtocolError> {
    MiningState::try_new(MiningStateParts {
        active,
        target: DomainBlockPos::new(target.x, target.y, target.z),
        progress,
        required,
        harvestable,
    })
    .map_err(wire_error)
}

/// Publishes one checked domain mining union back into its wire block.
fn wire_mining_state(state: MiningState) -> (bool, BlockPos, u16, u16, bool) {
    match state {
        MiningState::Idle => (false, BlockPos { x: 0, y: 0, z: 0 }, 0, 0, false),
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
                active.required(),
                active.harvestable(),
            )
        }
    }
}

/// Moves one wire chat event into the checked domain chat event.
///
/// The conversion is the 3.11 pair, which owns the branch shapes and the raw
/// absent companion identity. This adapter only routes the packet variant to
/// it, so the chat rules stay in one place.
fn chat_event(event: ChatEvent) -> Result<DomainChatEvent, ProtocolError> {
    DomainChatEvent::try_from(event)
}

fn snapshot_event(snapshot: ChunkSnapshot) -> Result<Event, ProtocolError> {
    snapshot.validate()?;
    // The gate already pinned the list to the full column in
    // order, so the conversion moves each section through the
    // compact 1.3 conversion and places it by position rather than
    // expanding 98,304 cells per section.
    let mut sections: Vec<PalettedSection> = Vec::with_capacity(SECTIONS_PER_CHUNK);
    for section in snapshot.sections {
        sections.push(PalettedSection::try_from(section)?);
    }
    let sections: Box<[PalettedSection; SECTIONS_PER_CHUNK]> = sections
        .into_boxed_slice()
        .try_into()
        .map_err(|_| ProtocolError::InvalidRange)?;
    Ok(Event::ChunkSnapshot(
        DomainChunkSnapshot::try_new(ChunkSnapshotParts {
            dimension: snapshot.dimension,
            chunk: ChunkPos::new(snapshot.chunk_x, snapshot.chunk_z),
            revision: snapshot.revision,
            sections,
        })
        .map_err(wire_error)?,
    ))
}
