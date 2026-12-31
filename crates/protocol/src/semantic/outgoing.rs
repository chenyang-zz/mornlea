use super::*;

impl TryFrom<Event> for ServerPacket {
    type Error = ProtocolError;

    /// Converts a domain [`Event`] into a server packet; rejects over-cap batches with [`ProtocolError::InvalidRange`] instead of truncating.
    fn try_from(event: Event) -> Result<Self, Self::Error> {
        match event {
            Event::ChunkSnapshot(snapshot) => {
                let snapshot = snapshot.into_parts();
                let mut sections: Vec<SectionData> = Vec::with_capacity(SECTIONS_PER_CHUNK);
                for (index, section) in snapshot.sections.into_iter().enumerate() {
                    sections.push(SectionData::try_from((section, index as i32))?);
                }
                let biomes: Vec<BiomeSectionData> = snapshot
                    .biomes
                    .into_iter()
                    .map(BiomeSectionData::from)
                    .collect();
                Ok(ServerPacket::ChunkSnapshot(ChunkSnapshot::new(
                    snapshot.dimension,
                    snapshot.chunk.x(),
                    snapshot.chunk.z(),
                    snapshot.revision,
                    sections,
                    biomes,
                )?))
            }
            Event::BlockChanges(batch) => {
                check_record_cap(batch.changes().len(), MAX_BLOCK_CHANGES)?;
                let changes: Vec<BlockChange> = batch
                    .changes()
                    .iter()
                    .map(|change| BlockChange {
                        x: change.position().x(),
                        y: change.position().y(),
                        z: change.position().z(),
                        block: change.block(),
                    })
                    .collect();
                Ok(ServerPacket::BlockChanges(BlockChanges::new(
                    batch.dimension(),
                    batch.chunk().x(),
                    batch.chunk().z(),
                    batch.base_revision(),
                    batch.new_revision(),
                    changes,
                )?))
            }
            Event::ForgetChunks(batch) => {
                check_record_cap(batch.chunks().len(), MAX_FORGET_CHUNKS)?;
                let chunks: Vec<(i32, i32)> = batch
                    .chunks()
                    .iter()
                    .map(|chunk| (chunk.x(), chunk.z()))
                    .collect();
                Ok(ServerPacket::ForgetChunks(ForgetChunks::new(
                    batch.dimension(),
                    chunks,
                )?))
            }
            Event::PlayerState(state) => {
                let (mining_active, mining_target, progress, harvestable, destroy_delay) =
                    wire_mining_state(state.mining());
                let record = PlayerState {
                    server_tick: state.server_tick(),
                    last_input_sequence: state.last_input_sequence(),
                    dimension: state.dimension(),
                    position: state.motion().position().get(),
                    velocity: state.motion().velocity().get(),
                    yaw: state.look().yaw(),
                    pitch: state.look().pitch(),
                    on_ground: state.motion().on_ground(),
                    ready: state.ready(),
                    reset: state.reset(),
                    mining_active,
                    mining_target,
                    mining_progress: progress,
                    mining_harvestable: harvestable,
                    health: state.survival().health(),
                    oxygen: state.survival().oxygen(),
                    hunger: state.survival().hunger(),
                    saturation_zero: state.survival().saturation_zero(),
                    day_phase_offset: state.world().day_phase_offset(),
                    world_time_ticks: state.world().world_time_ticks(),
                    weather_kind: state.world().weather().wire_id(),
                    season: state.world().season().wire_id(),
                    season_progress: state.world().season_progress(),
                    temperature: state.world().temperature(),
                    armor_points: state.survival().armor_points(),
                    pose: state.locomotion().pose.wire_id(),
                    locomotion_flags: state.locomotion().flags_byte(),
                    no_jump_delay: state.locomotion().no_jump_delay,
                    sprint_trigger: state.locomotion().sprint_trigger,
                    mining_destroy_delay: destroy_delay,
                    attack_ticker: state.survival().attack_ticker(),
                    freeze_ticks: state.survival().freeze_ticks(),
                };
                record.validate()?;
                Ok(ServerPacket::PlayerState(record))
            }
            Event::CommandRejected(rejection) => {
                Ok(ServerPacket::CommandRejected(CommandRejected::new(
                    rejection.sequence(),
                    reject_reason_to_wire(rejection.reason())?,
                )?))
            }
            Event::RemotePlayerSpawn(spawn) => {
                Ok(ServerPacket::RemotePlayerSpawn(RemotePlayerSpawn::new(
                    spawn.player_id(),
                    spawn.display_name().as_str().to_owned(),
                    spawn.server_tick(),
                    spawn.dimension(),
                    spawn.position().get(),
                    spawn.look().yaw(),
                    spawn.look().pitch(),
                )?))
            }
            Event::RemotePlayerDespawn(despawn) => Ok(ServerPacket::RemotePlayerDespawn(
                RemotePlayerDespawn::new(despawn.player_id()),
            )),
            Event::RemotePlayerStates(batch) => {
                check_record_cap(batch.states().len(), MAX_REMOTE_PLAYER_STATES)?;
                let states: Vec<RemotePlayerState> = batch
                    .states()
                    .iter()
                    .map(|state| RemotePlayerState {
                        player_id: state.player_id(),
                        dimension: state.dimension(),
                        position: state.position().get(),
                        yaw: state.look().yaw(),
                        pitch: state.look().pitch(),
                        reset: state.reset(),
                    })
                    .collect();
                Ok(ServerPacket::RemotePlayerStates(RemotePlayerStates::new(
                    batch.server_tick(),
                    states,
                )?))
            }
            Event::InventoryState(state) => {
                let mut hotbar = [ItemStack::EMPTY; crate::inventory_state::HOTBAR_SLOTS];
                hotbar.clone_from_slice(state.hotbar());
                let mut backpack = [ItemStack::EMPTY; crate::inventory_state::BACKPACK_SLOTS];
                backpack.clone_from_slice(state.backpack());
                let mut armor = [ItemStack::EMPTY; crate::inventory_state::ARMOR_SLOTS];
                armor.clone_from_slice(state.armor());
                Ok(ServerPacket::InventoryState(InventoryState::new(
                    state.selected().get(),
                    hotbar,
                    backpack,
                    armor,
                    state.carried(),
                )?))
            }
            Event::ItemDropUpserts(batch) => {
                check_record_cap(batch.drops().len(), MAX_ITEM_DROP_BATCH)?;
                let drops: Vec<ItemDrop> = batch
                    .drops()
                    .iter()
                    .map(|drop| ItemDrop {
                        id: drop.id(),
                        block_index: drop.block_index(),
                        item: drop.stack().item(),
                        count: drop.stack().count(),
                        durability: drop.stack().durability(),
                        components: drop.stack().components_arc().cloned(),
                    })
                    .collect();
                Ok(ServerPacket::ItemDropUpserts(ItemDropUpserts::new(
                    batch.server_tick(),
                    drops,
                )?))
            }
            Event::ItemDropRemoves(batch) => {
                check_record_cap(batch.ids().len(), MAX_ITEM_DROP_BATCH)?;
                Ok(ServerPacket::ItemDropRemoves(ItemDropRemoves::new(
                    batch.server_tick(),
                    batch.ids().to_vec(),
                )?))
            }
            Event::FurnaceState(state) => Ok(ServerPacket::FurnaceState(FurnaceState::new(
                wire_container(&state.container()),
                state.input(),
                state.fuel(),
                state.output(),
                state.progress_ticks(),
                state.burn_ticks(),
                state.burn_total(),
            )?)),
            Event::ContainerClosed(closed) => Ok(ServerPacket::ContainerClosed(
                ContainerClosed::new(wire_container(&closed.container()))?,
            )),
            Event::ChestState(state) => {
                let mut items = [ItemStack::EMPTY; CHEST_SLOTS];
                items.clone_from_slice(state.items());
                Ok(ServerPacket::ChestState(ChestState::new(
                    wire_container(&state.container()),
                    items,
                )?))
            }
            Event::Chat(event) => Ok(ServerPacket::ChatEvent(ChatEvent::try_from(event)?)),
            Event::CompanionSpawn(spawn) => Ok(ServerPacket::CompanionSpawn(CompanionSpawn::new(
                spawn.id(),
                spawn.name().as_str().to_owned(),
                spawn.server_tick(),
                spawn.dimension(),
                spawn.position().get(),
                spawn.look().yaw(),
                spawn.look().pitch(),
            )?)),
            Event::CompanionStates(batch) => {
                check_record_cap(batch.states().len(), MAX_COMPANION_STATES)?;
                let states: Vec<CompanionState> = batch
                    .states()
                    .iter()
                    .map(|state| CompanionState {
                        companion_id: state.id(),
                        dimension: state.dimension(),
                        position: state.position().get(),
                        yaw: state.look().yaw(),
                        pitch: state.look().pitch(),
                        reset: state.reset(),
                    })
                    .collect();
                Ok(ServerPacket::CompanionStates(CompanionStates::new(
                    batch.server_tick(),
                    states,
                )?))
            }
            Event::CompanionDespawn(despawn) => Ok(ServerPacket::CompanionDespawn(
                CompanionDespawn::new(despawn.id()),
            )),
            Event::PlaceBlockSucceeded(success) => Ok(ServerPacket::PlaceBlockSucceeded(
                PlaceBlockSucceeded::new(success.sequence()),
            )),
            Event::CraftingState(state) => {
                let slots: [ItemStack; 9] = state
                    .slots()
                    .to_vec()
                    .try_into()
                    .expect("the fixed nine crafting grid slots");
                Ok(ServerPacket::CraftingState(CraftingState::new(
                    wire_crafting_size(state.size()),
                    slots,
                    state.output(),
                )?))
            }
            Event::HostileSpawn(batch) => {
                check_record_cap(
                    batch.spawns().len(),
                    crate::hostile::HOSTILE_SPAWN_MAX_RECORDS,
                )?;
                let spawns: Vec<HostileSpawnRecord> = batch
                    .spawns()
                    .iter()
                    .map(|record| HostileSpawnRecord {
                        id: record.id(),
                        dimension: record.dimension(),
                        position: record.position().get(),
                        yaw: record.yaw(),
                        health: record.health(),
                        kind: wire_hostile_kind(record.kind()),
                    })
                    .collect();
                Ok(ServerPacket::HostileSpawn(HostileSpawn::new(
                    batch.server_tick(),
                    spawns,
                )?))
            }
            Event::HostileState(batch) => {
                check_record_cap(
                    batch.states().len(),
                    crate::hostile::HOSTILE_STATE_MAX_RECORDS,
                )?;
                let states: Vec<HostileStateRecord> = batch
                    .states()
                    .iter()
                    .map(|record| HostileStateRecord {
                        id: record.id(),
                        position: record.position().get(),
                        velocity: record.velocity().get(),
                        yaw: record.yaw(),
                        health: record.health(),
                        kind: wire_hostile_kind(record.kind()),
                    })
                    .collect();
                Ok(ServerPacket::HostileState(HostileState::new(
                    batch.server_tick(),
                    states,
                )?))
            }
            Event::HostileDespawn(batch) => {
                check_record_cap(batch.ids().len(), MAX_HOSTILE_RECORDS)?;
                Ok(ServerPacket::HostileDespawn(HostileDespawn::new(
                    batch.server_tick(),
                    batch.ids().to_vec(),
                )?))
            }
            Event::CombatHit(hit) => Ok(ServerPacket::CombatHit(CombatHit::new(
                hit.server_tick(),
                hit.damage(),
                hit.target().wire_id(),
            )?)),
            Event::PassiveSpawn(batch) => {
                check_record_cap(
                    batch.spawns().len(),
                    crate::passive::MAX_PASSIVE_SPAWN_RECORDS,
                )?;
                let spawns: Vec<crate::passive::PassiveSpawnRecord> = batch
                    .spawns()
                    .iter()
                    .map(|record| crate::passive::PassiveSpawnRecord {
                        id: record.id(),
                        dimension: record.dimension(),
                        position: record.position().get(),
                        yaw: record.yaw(),
                        health: record.health(),
                        kind: wire_passive_kind(record.kind()),
                    })
                    .collect();
                Ok(ServerPacket::PassiveSpawn(PassiveSpawn::new(
                    batch.server_tick(),
                    spawns,
                )?))
            }
            Event::PassiveState(batch) => {
                check_record_cap(
                    batch.states().len(),
                    crate::passive::MAX_PASSIVE_STATE_RECORDS,
                )?;
                let states: Vec<crate::passive::PassiveStateRecord> = batch
                    .states()
                    .iter()
                    .map(|record| crate::passive::PassiveStateRecord {
                        id: record.id(),
                        position: record.position().get(),
                        velocity: record.velocity().get(),
                        yaw: record.yaw(),
                        health: record.health(),
                    })
                    .collect();
                Ok(ServerPacket::PassiveState(PassiveState::new(
                    batch.server_tick(),
                    states,
                )?))
            }
            Event::PassiveDespawn(batch) => {
                check_record_cap(batch.despawns().len(), crate::passive::MAX_PASSIVE_RECORDS)?;
                let despawns: Vec<PassiveDespawnRecord> = batch
                    .despawns()
                    .iter()
                    .map(|record| PassiveDespawnRecord {
                        id: record.id(),
                        reason: wire_passive_despawn_reason(record.reason()),
                    })
                    .collect();
                Ok(ServerPacket::PassiveDespawn(PassiveDespawn::new(
                    batch.server_tick(),
                    despawns,
                )?))
            }
            Event::ProjectileSpawn(batch) => {
                check_record_cap(batch.spawns().len(), MAX_PROJECTILE_RECORDS)?;
                let spawns: Vec<ProjectileSpawnRecord> = batch
                    .spawns()
                    .iter()
                    .map(|record| ProjectileSpawnRecord {
                        id: record.id(),
                        kind: wire_projectile_kind(record.kind()),
                        dimension: record.dimension(),
                        position: record.position().get(),
                        velocity: record.velocity().get(),
                    })
                    .collect();
                Ok(ServerPacket::ProjectileSpawn(ProjectileSpawn::new(
                    batch.server_tick(),
                    spawns,
                )?))
            }
            Event::ProjectileState(batch) => {
                check_record_cap(batch.states().len(), MAX_PROJECTILE_RECORDS)?;
                let states: Vec<crate::projectile::ProjectileStateRecord> = batch
                    .states()
                    .iter()
                    .map(|record| crate::projectile::ProjectileStateRecord {
                        id: record.id(),
                        position: record.position().get(),
                    })
                    .collect();
                Ok(ServerPacket::ProjectileState(ProjectileState::new(
                    batch.server_tick(),
                    states,
                )?))
            }
            Event::ProjectileDespawn(batch) => {
                check_record_cap(batch.ids().len(), MAX_PROJECTILE_RECORDS)?;
                Ok(ServerPacket::ProjectileDespawn(ProjectileDespawn::new(
                    batch.server_tick(),
                    batch.ids().to_vec(),
                )?))
            }
            Event::FallingBlockSpawn(batch) => falling_blocks::falling_block_spawn_packet(batch),
            Event::FallingBlockState(batch) => falling_blocks::falling_block_state_packet(batch),
            Event::FallingBlockDespawn(batch) => {
                falling_blocks::falling_block_despawn_packet(batch)
            }
            Event::PrimedTntSpawn(batch) => primed_tnt::primed_tnt_spawn_packet(batch),
            Event::PrimedTntState(batch) => primed_tnt::primed_tnt_state_packet(batch),
            Event::PrimedTntDespawn(batch) => primed_tnt::primed_tnt_despawn_packet(batch),
            Event::ItemCooldown(cooldown) => item_cooldown_packet(cooldown),
        }
    }
}
