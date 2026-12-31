use domain::{
    BiomeId, BlockChanges, BlockChangesParts, BlockPos, ChatBody, ChatEvent, ChatEventParts,
    ChestState, ChestStateParts, ChunkPos, ChunkSnapshot, ChunkSnapshotParts, CombatHit,
    CombatTarget, CommandRejection, CommandText, CompanionDespawn, CompanionId, CompanionName,
    CompanionSpawn, CompanionSpawnParts, CompanionSpeaker, CompanionState, CompanionStateParts,
    CompanionStates, CompanionStatesParts, ContainerClosed, ContainerKind, ContainerRef,
    CraftingSize, CraftingState, CraftingStateParts, Dimension, DisplayName, DropId, Event,
    EventRecipient, FallingBlockDespawn, FallingBlockDespawnParts, FallingBlockId,
    FallingBlockSpawn, FallingBlockSpawnParts, FallingBlockSpawnRecord,
    FallingBlockSpawnRecordParts, FallingBlockState, FallingBlockStateParts,
    FallingBlockStateRecord, FallingBlockStateRecordParts, FiniteVec3, ForgetChunks,
    ForgetChunksParts, FurnaceState, FurnaceStateParts, HostileDespawn, HostileDespawnParts,
    HostileId, HostileKind, HostileSpawn, HostileSpawnParts, HostileSpawnRecord,
    HostileSpawnRecordParts, HostileState, HostileStateParts, HostileStateRecord,
    HostileStateRecordParts, HotbarSlot, InventoryState, InventoryStateParts, ItemCooldown,
    ItemDrop, ItemDropParts, ItemDropRemoves, ItemDropRemovesParts, ItemDropUpserts,
    ItemDropUpsertsParts, ItemStack, LocomotionState, LookAngles, MiningState, MiningStateParts,
    MotionState, MotionStateParts, PalettedSection, PassiveDespawn, PassiveDespawnParts,
    PassiveDespawnReason, PassiveDespawnRecord, PassiveId, PassiveKind, PassiveSpawn,
    PassiveSpawnParts, PassiveSpawnRecord, PassiveSpawnRecordParts, PassiveState,
    PassiveStateParts, PassiveStateRecord, PassiveStateRecordParts, PlacementSuccess, PlayerId,
    PlayerState, PlayerStateParts, PrimedTntDespawn, PrimedTntDespawnParts, PrimedTntId,
    PrimedTntSpawn, PrimedTntSpawnParts, PrimedTntSpawnRecord, PrimedTntSpawnRecordParts,
    PrimedTntState, PrimedTntStateParts, PrimedTntStateRecord, PrimedTntStateRecordParts,
    ProjectileDespawn, ProjectileDespawnParts, ProjectileId, ProjectileKind, ProjectileSpawn,
    ProjectileSpawnParts, ProjectileSpawnRecord, ProjectileSpawnRecordParts, ProjectileState,
    ProjectileStateParts, ProjectileStateRecord, ProjectileStateRecordParts, RejectReason,
    RemotePlayerDespawn, RemotePlayerSpawn, RemotePlayerSpawnParts, RemotePlayerState,
    RemotePlayerStateParts, RemotePlayerStates, RemotePlayerStatesParts, RoutedEvent, Season,
    SurvivalState, SurvivalStateParts, Weather, WorldState, WorldStateParts, uniform_biome_column,
};

const CHUNK_SECTIONS: usize = 24;

const EXPECTED_VARIANT_NAMES: [&str; 37] = [
    "ChunkSnapshot",
    "BlockChanges",
    "ForgetChunks",
    "PlayerState",
    "CommandRejected",
    "RemotePlayerSpawn",
    "RemotePlayerDespawn",
    "RemotePlayerStates",
    "InventoryState",
    "ItemDropUpserts",
    "ItemDropRemoves",
    "FurnaceState",
    "ContainerClosed",
    "ChestState",
    "Chat",
    "CompanionSpawn",
    "CompanionStates",
    "CompanionDespawn",
    "PlaceBlockSucceeded",
    "CraftingState",
    "HostileSpawn",
    "HostileState",
    "HostileDespawn",
    "CombatHit",
    "PassiveSpawn",
    "PassiveState",
    "PassiveDespawn",
    "ProjectileSpawn",
    "ProjectileState",
    "ProjectileDespawn",
    "FallingBlockSpawn",
    "FallingBlockState",
    "FallingBlockDespawn",
    "PrimedTntSpawn",
    "PrimedTntState",
    "PrimedTntDespawn",
    "ItemCooldown",
];

fn player_id() -> PlayerId {
    PlayerId::try_from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ])
    .expect("the identity is a valid UUIDv4")
}

fn companion_id() -> CompanionId {
    CompanionId::try_from_bytes([
        0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x48, 0x89, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00,
        0xff,
    ])
    .expect("the identity is a valid UUIDv4")
}

fn display_name() -> DisplayName {
    DisplayName::try_from_canonical("Alice".into()).expect("the name is canonical")
}

fn companion_name() -> CompanionName {
    CompanionName::try_from_canonical("Buddy".into()).expect("the name is canonical")
}

fn command_text() -> CommandText {
    CommandText::try_from_canonical("Buddy fetch the sword".into()).expect("the command is bounded")
}

fn air_section() -> PalettedSection {
    PalettedSection::single(0).expect("air is the registered zero block")
}

fn air_column() -> Box<[PalettedSection; CHUNK_SECTIONS]> {
    vec![air_section(); CHUNK_SECTIONS]
        .try_into()
        .expect("exactly one section per chunk column index")
}

fn chunk_snapshot() -> ChunkSnapshot {
    ChunkSnapshot::try_new(ChunkSnapshotParts {
        dimension: Dimension::OVERWORLD,
        chunk: ChunkPos::new(0, 0),
        revision: 1,
        sections: air_column(),
        biomes: uniform_biome_column(BiomeId::PLAINS),
    })
    .expect("a nonzero revision with a full column is admitted")
}

fn block_changes() -> BlockChanges {
    BlockChanges::try_new(BlockChangesParts {
        dimension: Dimension::OVERWORLD,
        chunk: ChunkPos::new(0, 0),
        base_revision: 1,
        new_revision: 2,
        changes: Vec::new().into_boxed_slice(),
    })
    .expect("an empty batch is a legal revision barrier")
}

fn forget_chunks() -> ForgetChunks {
    ForgetChunks::try_new(ForgetChunksParts {
        dimension: Dimension::OVERWORLD,
        chunks: vec![ChunkPos::new(0, 0)].into_boxed_slice(),
    })
    .expect("one distinct chunk is a legal batch")
}

fn player_state() -> PlayerState {
    PlayerState::new(PlayerStateParts {
        server_tick: 9,
        last_input_sequence: 0,
        dimension: Dimension::OVERWORLD,
        motion: MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([0.5, 64.0, 0.5]).expect("the pose is finite"),
            velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("the velocity is finite"),
            on_ground: true,
        }),
        look: LookAngles::try_new(0.0, 0.0).expect("the angles are finite"),
        locomotion: LocomotionState::default(),
        ready: true,
        reset: false,
        mining: MiningState::try_new(MiningStateParts {
            active: false,
            target: BlockPos::ORIGIN,
            progress: 0.0,
            harvestable: false,
            destroy_delay: 0,
        })
        .expect("the idle block is exactly empty"),
        survival: SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .expect("the scalars are inside their maxima"),
        world: WorldState::try_new(WorldStateParts {
            day_phase_offset: 0,
            world_time_ticks: 9,
            weather: Weather::Clear,
            season: Season::Spring,
            season_progress: 0,
            temperature: 0,
        })
        .expect("the offset is inside one display day"),
    })
}

fn command_rejection() -> CommandRejection {
    CommandRejection::new(0, RejectReason::InvalidRay)
}

fn placement_success() -> PlacementSuccess {
    PlacementSuccess::new(0)
}

fn remote_player_spawn() -> RemotePlayerSpawn {
    RemotePlayerSpawn::new(RemotePlayerSpawnParts {
        player_id: player_id(),
        display_name: display_name(),
        server_tick: 9,
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([1.5, 64.0, -3.25]).expect("the pose is finite"),
        look: LookAngles::try_new(0.5, -0.25).expect("the angles are finite"),
    })
}

fn remote_player_states() -> RemotePlayerStates {
    RemotePlayerStates::try_new(RemotePlayerStatesParts {
        server_tick: 9,
        states: vec![RemotePlayerState::new(RemotePlayerStateParts {
            player_id: player_id(),
            dimension: Dimension::OVERWORLD,
            position: FiniteVec3::try_new([2.5, 65.0, -4.25]).expect("the pose is finite"),
            look: LookAngles::try_new(-1.0, 0.75).expect("the angles are finite"),
            reset: false,
        })]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn inventory_state() -> InventoryState {
    InventoryState::try_new(InventoryStateParts {
        selected: HotbarSlot::new(0).expect("slot zero is inside the range"),
        hotbar: [ItemStack::EMPTY; 9],
        backpack: [ItemStack::EMPTY; 27],
        armor: [ItemStack::EMPTY; 4],
        carried: ItemStack::EMPTY,
    })
    .expect("empty inventory state is valid")
}

fn furnace_ref() -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Furnace, 0, 1)
        .expect("the slot and generation are inside the bounds")
}

fn chest_ref() -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1)
        .expect("the slot and generation are inside the bounds")
}

fn furnace_state() -> FurnaceState {
    FurnaceState::try_new(FurnaceStateParts {
        container: furnace_ref(),
        input: ItemStack::EMPTY,
        fuel: ItemStack::EMPTY,
        output: ItemStack::EMPTY,
        progress_ticks: 0,
        burn_ticks: 0,
        burn_total: 0,
    })
    .expect("idle timers and empty slots are admitted")
}

fn chest_state() -> ChestState {
    ChestState::try_new(ChestStateParts {
        container: chest_ref(),
        items: [ItemStack::EMPTY; 27],
    })
    .expect("a chest reference with empty slots is admitted")
}

fn crafting_state() -> CraftingState {
    CraftingState::try_new(CraftingStateParts {
        size: CraftingSize::Workbench,
        slots: [ItemStack::EMPTY; 9],
        output: ItemStack::EMPTY,
    })
    .expect("an empty workbench grid is admitted")
}

fn chat_event() -> ChatEvent {
    ChatEvent::try_new(ChatEventParts {
        event_id: 7,
        player_id: player_id(),
        player_name: display_name(),
        body: ChatBody::Accepted {
            companion: CompanionSpeaker::new(companion_id(), companion_name()),
            command: command_text(),
        },
    })
    .expect("a nonzero event with checked parts is admitted")
}

fn companion_spawn() -> CompanionSpawn {
    CompanionSpawn::try_new(CompanionSpawnParts {
        id: companion_id(),
        name: companion_name(),
        server_tick: 9,
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([-8.5, 70.0, 12.25]).expect("the pose is finite"),
        look: LookAngles::try_new(3.0, -0.5).expect("the angles are finite and inside the range"),
    })
    .expect("the overworld pose is admitted")
}

fn companion_states() -> CompanionStates {
    CompanionStates::try_new(CompanionStatesParts {
        server_tick: 9,
        states: vec![
            CompanionState::try_new(CompanionStateParts {
                id: companion_id(),
                dimension: Dimension::OVERWORLD,
                position: FiniteVec3::try_new([-7.5, 70.0, 11.25]).expect("the pose is finite"),
                look: LookAngles::try_new(-3.0, 0.5).expect("the angles are finite"),
                reset: false,
            })
            .expect("the overworld pose is admitted"),
        ]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn item_drop() -> ItemDrop {
    ItemDrop::try_new(ItemDropParts {
        id: DropId::try_new(0, ChunkPos::new(0, 0), 0, 1)
            .expect("the slot and generation are inside the bounds"),
        block_index: 0,
        stack: ItemStack::EMPTY,
    })
    .expect("the index names the first cell of the chunk")
}

fn item_drop_upserts() -> ItemDropUpserts {
    ItemDropUpserts::try_new(ItemDropUpsertsParts {
        server_tick: 9,
        drops: vec![item_drop()].into_boxed_slice(),
    })
    .expect("one checked drop is a legal batch")
}

fn item_drop_removes() -> ItemDropRemoves {
    ItemDropRemoves::try_new(ItemDropRemovesParts {
        server_tick: 9,
        ids: vec![item_drop().id()].into_boxed_slice(),
    })
    .expect("one checked identity is a legal batch")
}

fn hostile_spawn() -> HostileSpawn {
    HostileSpawn::try_new(HostileSpawnParts {
        server_tick: 9,
        spawns: vec![
            HostileSpawnRecord::try_new(HostileSpawnRecordParts {
                id: HostileId::try_new(1).expect("the identity is nonzero"),
                dimension: Dimension::OVERWORLD,
                position: FiniteVec3::try_new([3.5, 64.0, 3.5]).expect("the pose is finite"),
                yaw: 0.0,
                health: 20,
                kind: HostileKind::Nightwalker,
            })
            .expect("the overworld pose is admitted"),
        ]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn hostile_state() -> HostileState {
    HostileState::try_new(HostileStateParts {
        server_tick: 9,
        states: vec![
            HostileStateRecord::try_new(HostileStateRecordParts {
                id: HostileId::try_new(1).expect("the identity is nonzero"),
                position: FiniteVec3::try_new([3.5, 64.0, 3.5]).expect("the pose is finite"),
                velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("the velocity is finite"),
                yaw: 0.0,
                health: 20,
                kind: HostileKind::Nightwalker,
            })
            .expect("the body is admitted"),
        ]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn hostile_despawn() -> HostileDespawn {
    HostileDespawn::try_new(HostileDespawnParts {
        server_tick: 9,
        ids: vec![HostileId::try_new(1).expect("the identity is nonzero")].into_boxed_slice(),
    })
    .expect("one checked identity is a legal batch")
}

fn combat_hit() -> CombatHit {
    CombatHit::try_new(9, 1, CombatTarget::Player).expect("the tick and damage are inside range")
}

fn passive_spawn() -> PassiveSpawn {
    PassiveSpawn::try_new(PassiveSpawnParts {
        server_tick: 9,
        spawns: vec![
            PassiveSpawnRecord::try_new(PassiveSpawnRecordParts {
                id: PassiveId::try_new(1).expect("the identity is nonzero"),
                dimension: Dimension::OVERWORLD,
                position: FiniteVec3::try_new([4.5, 64.0, 4.5]).expect("the pose is finite"),
                yaw: 0.0,
                health: 20,
                kind: PassiveKind::Cow,
            })
            .expect("the overworld pose is admitted"),
        ]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn passive_state() -> PassiveState {
    PassiveState::try_new(PassiveStateParts {
        server_tick: 9,
        states: vec![
            PassiveStateRecord::try_new(PassiveStateRecordParts {
                id: PassiveId::try_new(1).expect("the identity is nonzero"),
                position: FiniteVec3::try_new([4.5, 64.0, 4.5]).expect("the pose is finite"),
                velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("the velocity is finite"),
                yaw: 0.0,
                health: 20,
            })
            .expect("the body is admitted"),
        ]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn passive_despawn() -> PassiveDespawn {
    PassiveDespawn::try_new(PassiveDespawnParts {
        server_tick: 9,
        despawns: vec![PassiveDespawnRecord::new(
            PassiveId::try_new(1).expect("the identity is nonzero"),
            PassiveDespawnReason::Vanished,
        )]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn projectile_spawn() -> ProjectileSpawn {
    ProjectileSpawn::try_new(ProjectileSpawnParts {
        server_tick: 9,
        spawns: vec![ProjectileSpawnRecord::new(ProjectileSpawnRecordParts {
            id: ProjectileId::try_new(1).expect("the identity is nonzero"),
            kind: ProjectileKind::Shard,
            dimension: Dimension::OVERWORLD,
            position: FiniteVec3::try_new([5.5, 66.0, 5.5]).expect("the pose is finite"),
            velocity: FiniteVec3::try_new([1.0, 0.0, 0.0]).expect("the velocity is finite"),
        })]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn projectile_state() -> ProjectileState {
    ProjectileState::try_new(ProjectileStateParts {
        server_tick: 9,
        states: vec![ProjectileStateRecord::new(ProjectileStateRecordParts {
            id: ProjectileId::try_new(1).expect("the identity is nonzero"),
            position: FiniteVec3::try_new([6.5, 66.0, 5.5]).expect("the pose is finite"),
        })]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn projectile_despawn() -> ProjectileDespawn {
    ProjectileDespawn::try_new(ProjectileDespawnParts {
        server_tick: 9,
        ids: vec![ProjectileId::try_new(1).expect("the identity is nonzero")].into_boxed_slice(),
    })
    .expect("one checked identity is a legal batch")
}

fn falling_block_spawn() -> FallingBlockSpawn {
    FallingBlockSpawn::try_new(FallingBlockSpawnParts {
        server_tick: 9,
        spawns: vec![
            FallingBlockSpawnRecord::try_new(FallingBlockSpawnRecordParts {
                id: FallingBlockId::try_new(1).expect("the identity is nonzero"),
                block_state: domain::blocks::SAND,
                dimension: Dimension::OVERWORLD,
                position: FiniteVec3::try_new([6.5, 66.0, 5.5]).expect("the pose is finite"),
                velocity: FiniteVec3::try_new([0.0, -0.04, 0.0]).expect("the velocity is finite"),
            })
            .expect("sand is a registered block state"),
        ]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn falling_block_state() -> FallingBlockState {
    FallingBlockState::try_new(FallingBlockStateParts {
        server_tick: 9,
        states: vec![FallingBlockStateRecord::new(FallingBlockStateRecordParts {
            id: FallingBlockId::try_new(1).expect("the identity is nonzero"),
            position: FiniteVec3::try_new([6.5, 65.5, 5.5]).expect("the pose is finite"),
            velocity: FiniteVec3::try_new([0.0, -0.08, 0.0]).expect("the velocity is finite"),
        })]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn falling_block_despawn() -> FallingBlockDespawn {
    FallingBlockDespawn::try_new(FallingBlockDespawnParts {
        server_tick: 9,
        ids: vec![FallingBlockId::try_new(1).expect("the identity is nonzero")].into_boxed_slice(),
    })
    .expect("one checked identity is a legal batch")
}

fn primed_tnt_spawn() -> PrimedTntSpawn {
    PrimedTntSpawn::try_new(PrimedTntSpawnParts {
        server_tick: 9,
        spawns: vec![PrimedTntSpawnRecord::new(PrimedTntSpawnRecordParts {
            id: PrimedTntId::try_new(1).expect("the identity is nonzero"),
            dimension: Dimension::OVERWORLD,
            position: FiniteVec3::try_new([7.5, 65.0, 5.5]).expect("the pose is finite"),
            velocity: FiniteVec3::try_new([0.02, 0.2, -0.02]).expect("the velocity is finite"),
            fuse: 80,
        })]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn primed_tnt_state() -> PrimedTntState {
    PrimedTntState::try_new(PrimedTntStateParts {
        server_tick: 9,
        states: vec![PrimedTntStateRecord::new(PrimedTntStateRecordParts {
            id: PrimedTntId::try_new(1).expect("the identity is nonzero"),
            position: FiniteVec3::try_new([7.5, 64.8, 5.5]).expect("the pose is finite"),
            velocity: FiniteVec3::try_new([0.01, 0.16, -0.01]).expect("the velocity is finite"),
            fuse: 79,
        })]
        .into_boxed_slice(),
    })
    .expect("one checked record is a legal batch")
}

fn primed_tnt_despawn() -> PrimedTntDespawn {
    PrimedTntDespawn::try_new(PrimedTntDespawnParts {
        server_tick: 9,
        ids: vec![PrimedTntId::try_new(1).expect("the identity is nonzero")].into_boxed_slice(),
    })
    .expect("one checked identity is a legal batch")
}

fn all_variants() -> Vec<Event> {
    vec![
        Event::ChunkSnapshot(chunk_snapshot()),
        Event::BlockChanges(block_changes()),
        Event::ForgetChunks(forget_chunks()),
        Event::PlayerState(player_state()),
        Event::CommandRejected(command_rejection()),
        Event::RemotePlayerSpawn(remote_player_spawn()),
        Event::RemotePlayerDespawn(RemotePlayerDespawn::new(player_id())),
        Event::RemotePlayerStates(remote_player_states()),
        Event::InventoryState(inventory_state()),
        Event::ItemDropUpserts(item_drop_upserts()),
        Event::ItemDropRemoves(item_drop_removes()),
        Event::FurnaceState(furnace_state()),
        Event::ContainerClosed(ContainerClosed::new(furnace_ref())),
        Event::ChestState(chest_state()),
        Event::Chat(chat_event()),
        Event::CompanionSpawn(companion_spawn()),
        Event::CompanionStates(companion_states()),
        Event::CompanionDespawn(CompanionDespawn::new(companion_id())),
        Event::PlaceBlockSucceeded(placement_success()),
        Event::CraftingState(crafting_state()),
        Event::HostileSpawn(hostile_spawn()),
        Event::HostileState(hostile_state()),
        Event::HostileDespawn(hostile_despawn()),
        Event::CombatHit(combat_hit()),
        Event::PassiveSpawn(passive_spawn()),
        Event::PassiveState(passive_state()),
        Event::PassiveDespawn(passive_despawn()),
        Event::ProjectileSpawn(projectile_spawn()),
        Event::ProjectileState(projectile_state()),
        Event::ProjectileDespawn(projectile_despawn()),
        Event::FallingBlockSpawn(falling_block_spawn()),
        Event::FallingBlockState(falling_block_state()),
        Event::FallingBlockDespawn(falling_block_despawn()),
        Event::PrimedTntSpawn(primed_tnt_spawn()),
        Event::PrimedTntState(primed_tnt_state()),
        Event::PrimedTntDespawn(primed_tnt_despawn()),
        Event::ItemCooldown(ItemCooldown::clear(
            domain::CooldownGroup::try_item(1).expect("stone is registered"),
        )),
    ]
}

fn variant_name(event: &Event) -> &'static str {
    match event {
        Event::ChunkSnapshot(_) => "ChunkSnapshot",
        Event::BlockChanges(_) => "BlockChanges",
        Event::ForgetChunks(_) => "ForgetChunks",
        Event::PlayerState(_) => "PlayerState",
        Event::CommandRejected(_) => "CommandRejected",
        Event::RemotePlayerSpawn(_) => "RemotePlayerSpawn",
        Event::RemotePlayerDespawn(_) => "RemotePlayerDespawn",
        Event::RemotePlayerStates(_) => "RemotePlayerStates",
        Event::InventoryState(_) => "InventoryState",
        Event::ItemDropUpserts(_) => "ItemDropUpserts",
        Event::ItemDropRemoves(_) => "ItemDropRemoves",
        Event::FurnaceState(_) => "FurnaceState",
        Event::ContainerClosed(_) => "ContainerClosed",
        Event::ChestState(_) => "ChestState",
        Event::Chat(_) => "Chat",
        Event::CompanionSpawn(_) => "CompanionSpawn",
        Event::CompanionStates(_) => "CompanionStates",
        Event::CompanionDespawn(_) => "CompanionDespawn",
        Event::PlaceBlockSucceeded(_) => "PlaceBlockSucceeded",
        Event::CraftingState(_) => "CraftingState",
        Event::HostileSpawn(_) => "HostileSpawn",
        Event::HostileState(_) => "HostileState",
        Event::HostileDespawn(_) => "HostileDespawn",
        Event::CombatHit(_) => "CombatHit",
        Event::PassiveSpawn(_) => "PassiveSpawn",
        Event::PassiveState(_) => "PassiveState",
        Event::PassiveDespawn(_) => "PassiveDespawn",
        Event::ProjectileSpawn(_) => "ProjectileSpawn",
        Event::ProjectileState(_) => "ProjectileState",
        Event::ProjectileDespawn(_) => "ProjectileDespawn",
        Event::FallingBlockSpawn(_) => "FallingBlockSpawn",
        Event::FallingBlockState(_) => "FallingBlockState",
        Event::FallingBlockDespawn(_) => "FallingBlockDespawn",
        Event::PrimedTntSpawn(_) => "PrimedTntSpawn",
        Event::PrimedTntState(_) => "PrimedTntState",
        Event::PrimedTntDespawn(_) => "PrimedTntDespawn",
        Event::ItemCooldown(_) => "ItemCooldown",
    }
}

#[test]
fn domain_public_api_has_no_digest_observation_exports() {
    let event_source = include_str!("../src/event.rs");
    let lib_source = include_str!("../src/lib.rs");
    for removed in [
        "Observation",
        "order_observations",
        "FAMILY_EVENT",
        "FAMILY_INPUT",
    ] {
        assert!(
            !event_source.contains(removed),
            "`src/event.rs` must no longer name `{removed}`"
        );
        assert!(
            !lib_source.contains(removed),
            "`src/lib.rs` must no longer name `{removed}`"
        );
    }
}

#[test]
fn event_surface_constructs_exactly_37_semantic_variants() {
    let events = all_variants();
    assert_eq!(
        events.len(),
        EXPECTED_VARIANT_NAMES.len(),
        "the surface is exactly the thirty-seven declared variants"
    );
    let names: Vec<&'static str> = events.iter().map(variant_name).collect();
    assert_eq!(
        names, EXPECTED_VARIANT_NAMES,
        "every variant constructs and names itself in the declared order"
    );
    let unique: std::collections::BTreeSet<&'static str> = names.iter().copied().collect();
    assert_eq!(unique.len(), 37, "every variant name is unique");
}

#[test]
fn routed_event_preserves_session_zero_and_event() {
    let event = Event::Chat(chat_event());
    let routed = RoutedEvent::new(EventRecipient::Session(0), event.clone());
    assert_eq!(
        routed.recipient(),
        EventRecipient::Session(0),
        "session zero is a legal recipient and is stored unchanged"
    );
    assert_eq!(routed.event(), &event);
}

#[test]
fn routed_event_preserves_broadcast_and_event() {
    let event = Event::PlayerState(player_state());
    let routed = RoutedEvent::new(EventRecipient::Broadcast, event.clone());
    assert_eq!(
        routed.recipient(),
        EventRecipient::Broadcast,
        "a broadcast is its own shape and is stored unchanged"
    );
    assert_eq!(routed.event(), &event);
}
