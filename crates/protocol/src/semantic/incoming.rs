use super::*;

impl TryFrom<ServerPacket> for Event {
    type Error = ProtocolError;

    /// Converts a server packet into a domain [`Event`]; rejects control packets with [`ProtocolError::UnknownPacket`].
    fn try_from(packet: ServerPacket) -> Result<Self, Self::Error> {
        match packet {
            ServerPacket::LoginSuccess(_)
            | ServerPacket::LoginReject(_)
            | ServerPacket::KeepAlive(_)
            | ServerPacket::Disconnect(_) => Err(ProtocolError::UnknownPacket),
            ServerPacket::ChunkSnapshot(snapshot) => snapshot_event(snapshot),
            ServerPacket::BlockChanges(batch) => {
                batch.validate()?;
                let mut changes: Vec<DomainBlockChange> = Vec::with_capacity(batch.changes.len());
                for change in batch.changes {
                    changes.push(
                        DomainBlockChange::try_new(
                            DomainBlockPos::new(change.x, change.y, change.z),
                            change.block,
                        )
                        .map_err(wire_error)?,
                    );
                }
                Ok(Event::BlockChanges(
                    DomainBlockChanges::try_new(BlockChangesParts {
                        dimension: batch.dimension,
                        chunk: ChunkPos::new(batch.chunk_x, batch.chunk_z),
                        base_revision: batch.base_revision,
                        new_revision: batch.new_revision,
                        changes: changes.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::ForgetChunks(batch) => {
                batch.validate()?;
                let mut chunks: Vec<ChunkPos> = Vec::with_capacity(batch.chunks.len());
                for (chunk_x, chunk_z) in batch.chunks {
                    chunks.push(ChunkPos::new(chunk_x, chunk_z));
                }
                Ok(Event::ForgetChunks(
                    DomainForgetChunks::try_new(ForgetChunksParts {
                        dimension: batch.dimension,
                        chunks: chunks.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::PlayerState(state) => {
                state.validate()?;
                Ok(Event::PlayerState(domain::PlayerState::new(
                    domain::PlayerStateParts {
                        server_tick: state.server_tick,
                        last_input_sequence: state.last_input_sequence,
                        dimension: state.dimension,
                        motion: MotionState::new(MotionStateParts {
                            position: finite_vec3(state.position)?,
                            velocity: finite_vec3(state.velocity)?,
                            on_ground: state.on_ground,
                        }),
                        look: look_angles(state.yaw, state.pitch)?,
                        ready: state.ready,
                        reset: state.reset,
                        mining: mining_state(
                            state.mining_active,
                            state.mining_target,
                            state.mining_progress,
                            state.mining_harvestable,
                            state.mining_destroy_delay,
                        )?,
                        survival: SurvivalState::try_new(SurvivalStateParts {
                            health: state.health,
                            oxygen: state.oxygen,
                            hunger: state.hunger,
                            saturation_zero: state.saturation_zero,
                            armor_points: state.armor_points,
                            attack_ticker: state.attack_ticker,
                            freeze_ticks: state.freeze_ticks,
                        })
                        .map_err(wire_error)?,
                        world: WorldState::try_new(WorldStateParts {
                            day_phase_offset: state.day_phase_offset,
                            world_time_ticks: state.world_time_ticks,
                            weather: weather(state.weather_kind)?,
                            season: season(state.season)?,
                            season_progress: state.season_progress,
                            temperature: state.temperature,
                        })
                        .map_err(wire_error)?,
                        locomotion: domain::LocomotionState::from_wire(
                            state.pose,
                            state.locomotion_flags,
                            state.no_jump_delay,
                            state.sprint_trigger,
                        )
                        .map_err(wire_error)?,
                    },
                )))
            }
            ServerPacket::CommandRejected(rejection) => {
                rejection.validate()?;
                Ok(Event::CommandRejected(CommandRejection::new(
                    rejection.sequence,
                    reject_reason_from_wire(rejection.reason)?,
                )))
            }
            ServerPacket::RemotePlayerSpawn(spawn) => {
                spawn.validate()?;
                Ok(Event::RemotePlayerSpawn(DomainRemotePlayerSpawn::new(
                    RemotePlayerSpawnParts {
                        player_id: spawn.player_id,
                        display_name: DisplayName::try_from_canonical(spawn.display_name)
                            .map_err(|_| ProtocolError::InvalidString)?,
                        server_tick: spawn.server_tick,
                        dimension: spawn.dimension,
                        position: finite_vec3(spawn.position)?,
                        look: look_angles(spawn.yaw, spawn.pitch)?,
                    },
                )))
            }
            ServerPacket::RemotePlayerDespawn(despawn) => {
                despawn.validate()?;
                Ok(Event::RemotePlayerDespawn(DomainRemotePlayerDespawn::new(
                    despawn.player,
                )))
            }
            ServerPacket::RemotePlayerStates(batch) => {
                batch.validate()?;
                let mut states: Vec<domain::RemotePlayerState> =
                    Vec::with_capacity(batch.players.len());
                for player in batch.players {
                    states.push(domain::RemotePlayerState::new(RemotePlayerStateParts {
                        player_id: player.player_id,
                        dimension: player.dimension,
                        position: finite_vec3(player.position)?,
                        look: look_angles(player.yaw, player.pitch)?,
                        reset: player.reset,
                    }));
                }
                Ok(Event::RemotePlayerStates(
                    DomainRemotePlayerStates::try_new(RemotePlayerStatesParts {
                        server_tick: batch.server_tick,
                        states: states.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::InventoryState(state) => {
                state.validate()?;
                Ok(Event::InventoryState(
                    DomainInventoryState::try_new(InventoryStateParts {
                        selected: HotbarSlot::new(state.selected).map_err(wire_error)?,
                        hotbar: state.hotbar,
                        backpack: state.backpack,
                        armor: state.armor,
                        carried: state.carried,
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::ItemDropUpserts(batch) => {
                batch.validate()?;
                let mut drops: Vec<DomainItemDrop> = Vec::with_capacity(batch.drops.len());
                for drop in batch.drops {
                    drops.push(
                        DomainItemDrop::try_new(ItemDropParts {
                            id: drop.id,
                            block_index: drop.block_index,
                            stack: checked_stack_with_components(
                                drop.item,
                                drop.count,
                                drop.durability,
                                drop.components,
                            )?,
                        })
                        .map_err(wire_error)?,
                    );
                }
                Ok(Event::ItemDropUpserts(
                    DomainItemDropUpserts::try_new(ItemDropUpsertsParts {
                        server_tick: batch.server_tick,
                        drops: drops.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::ItemDropRemoves(batch) => {
                batch.validate()?;
                Ok(Event::ItemDropRemoves(
                    DomainItemDropRemoves::try_new(ItemDropRemovesParts {
                        server_tick: batch.server_tick,
                        ids: batch.ids.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::FurnaceState(state) => {
                state.validate()?;
                Ok(Event::FurnaceState(
                    DomainFurnaceState::try_new(FurnaceStateParts {
                        container: state.furnace.to_domain_present()?,
                        input: state.input,
                        fuel: state.fuel,
                        output: state.output,
                        progress_ticks: state.progress_ticks,
                        burn_ticks: state.burn_ticks,
                        burn_total: state.burn_total,
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::ContainerClosed(closed) => {
                closed.validate()?;
                Ok(Event::ContainerClosed(DomainContainerClosed::new(
                    closed.container.to_domain_present()?,
                )))
            }
            ServerPacket::ChestState(state) => {
                state.validate()?;
                Ok(Event::ChestState(
                    DomainChestState::try_new(ChestStateParts {
                        container: state.chest.to_domain_present()?,
                        items: state.items,
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::ChatEvent(event) => Ok(Event::Chat(chat_event(event)?)),
            ServerPacket::CompanionSpawn(spawn) => {
                spawn.validate()?;
                Ok(Event::CompanionSpawn(
                    DomainCompanionSpawn::try_new(CompanionSpawnParts {
                        id: spawn.companion_id,
                        name: CompanionName::try_from_canonical(spawn.name)
                            .map_err(|_| ProtocolError::InvalidString)?,
                        server_tick: spawn.tick,
                        dimension: spawn.dimension,
                        position: finite_vec3(spawn.position)?,
                        look: look_angles(spawn.yaw, spawn.pitch)?,
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::CompanionStates(batch) => {
                batch.validate()?;
                let mut states: Vec<DomainCompanionState> = Vec::with_capacity(batch.states.len());
                for record in batch.states {
                    states.push(
                        DomainCompanionState::try_new(CompanionStateParts {
                            id: record.companion_id,
                            dimension: record.dimension,
                            position: finite_vec3(record.position)?,
                            look: look_angles(record.yaw, record.pitch)?,
                            reset: record.reset,
                        })
                        .map_err(wire_error)?,
                    );
                }
                Ok(Event::CompanionStates(
                    DomainCompanionStates::try_new(CompanionStatesParts {
                        server_tick: batch.tick,
                        states: states.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::CompanionDespawn(despawn) => {
                despawn.validate()?;
                Ok(Event::CompanionDespawn(DomainCompanionDespawn::new(
                    despawn.companion,
                )))
            }
            ServerPacket::PlaceBlockSucceeded(success) => {
                success.validate()?;
                Ok(Event::PlaceBlockSucceeded(PlacementSuccess::new(
                    success.sequence,
                )))
            }
            ServerPacket::CraftingState(state) => {
                state.validate()?;
                Ok(Event::CraftingState(
                    DomainCraftingState::try_new(CraftingStateParts {
                        size: crafting_size(state.size)?,
                        slots: state.slots,
                        output: state.output,
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::HostileSpawn(batch) => {
                batch.validate()?;
                let mut spawns: Vec<DomainHostileSpawnRecord> =
                    Vec::with_capacity(batch.spawns.len());
                for record in batch.spawns {
                    spawns.push(
                        DomainHostileSpawnRecord::try_new(HostileSpawnRecordParts {
                            id: record.id,
                            dimension: record.dimension,
                            position: finite_vec3(record.position)?,
                            yaw: record.yaw,
                            health: record.health,
                            kind: hostile_kind(record.kind)?,
                        })
                        .map_err(wire_error)?,
                    );
                }
                Ok(Event::HostileSpawn(
                    DomainHostileSpawn::try_new(HostileSpawnParts {
                        server_tick: batch.server_tick,
                        spawns: spawns.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::HostileState(batch) => {
                batch.validate()?;
                let mut states: Vec<DomainHostileStateRecord> =
                    Vec::with_capacity(batch.states.len());
                for record in batch.states {
                    states.push(
                        DomainHostileStateRecord::try_new(HostileStateRecordParts {
                            id: record.id,
                            position: finite_vec3(record.position)?,
                            velocity: finite_vec3(record.velocity)?,
                            yaw: record.yaw,
                            health: record.health,
                            kind: hostile_kind(record.kind)?,
                        })
                        .map_err(wire_error)?,
                    );
                }
                Ok(Event::HostileState(
                    DomainHostileState::try_new(HostileStateParts {
                        server_tick: batch.server_tick,
                        states: states.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::HostileDespawn(batch) => {
                batch.validate()?;
                Ok(Event::HostileDespawn(
                    DomainHostileDespawn::try_new(HostileDespawnParts {
                        server_tick: batch.server_tick,
                        ids: batch.ids.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::CombatHit(hit) => {
                hit.validate()?;
                Ok(Event::CombatHit(
                    DomainCombatHit::try_new(
                        hit.server_tick,
                        hit.damage,
                        combat_target(hit.target_kind)?,
                    )
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::PassiveSpawn(batch) => {
                batch.validate()?;
                let mut spawns: Vec<domain::PassiveSpawnRecord> =
                    Vec::with_capacity(batch.spawns.len());
                for record in batch.spawns {
                    spawns.push(
                        domain::PassiveSpawnRecord::try_new(domain::PassiveSpawnRecordParts {
                            id: record.id,
                            dimension: record.dimension,
                            position: finite_vec3(record.position)?,
                            yaw: record.yaw,
                            health: record.health,
                            kind: passive_kind(record.kind)?,
                        })
                        .map_err(wire_error)?,
                    );
                }
                Ok(Event::PassiveSpawn(
                    DomainPassiveSpawn::try_new(PassiveSpawnParts {
                        server_tick: batch.server_tick,
                        spawns: spawns.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::PassiveState(batch) => {
                batch.validate()?;
                let mut states: Vec<domain::PassiveStateRecord> =
                    Vec::with_capacity(batch.states.len());
                for record in batch.states {
                    states.push(
                        domain::PassiveStateRecord::try_new(domain::PassiveStateRecordParts {
                            id: record.id,
                            position: finite_vec3(record.position)?,
                            velocity: finite_vec3(record.velocity)?,
                            yaw: record.yaw,
                            health: record.health,
                        })
                        .map_err(wire_error)?,
                    );
                }
                Ok(Event::PassiveState(
                    DomainPassiveState::try_new(PassiveStateParts {
                        server_tick: batch.server_tick,
                        states: states.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::PassiveDespawn(batch) => {
                batch.validate()?;
                let mut despawns: Vec<domain::PassiveDespawnRecord> =
                    Vec::with_capacity(batch.despawns.len());
                for record in batch.despawns {
                    despawns.push(domain::PassiveDespawnRecord::new(
                        record.id,
                        passive_despawn_reason(record.reason)?,
                    ));
                }
                Ok(Event::PassiveDespawn(
                    DomainPassiveDespawn::try_new(PassiveDespawnParts {
                        server_tick: batch.server_tick,
                        despawns: despawns.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::ProjectileSpawn(batch) => {
                batch.validate()?;
                let mut spawns: Vec<domain::ProjectileSpawnRecord> =
                    Vec::with_capacity(batch.spawns.len());
                for record in batch.spawns {
                    spawns.push(domain::ProjectileSpawnRecord::new(
                        domain::ProjectileSpawnRecordParts {
                            id: record.id,
                            kind: projectile_kind(record.kind)?,
                            dimension: record.dimension,
                            position: finite_vec3(record.position)?,
                            velocity: finite_vec3(record.velocity)?,
                        },
                    ));
                }
                Ok(Event::ProjectileSpawn(
                    DomainProjectileSpawn::try_new(ProjectileSpawnParts {
                        server_tick: batch.server_tick,
                        spawns: spawns.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::ProjectileState(batch) => {
                batch.validate()?;
                let mut states: Vec<domain::ProjectileStateRecord> =
                    Vec::with_capacity(batch.states.len());
                for record in batch.states {
                    states.push(domain::ProjectileStateRecord::new(
                        domain::ProjectileStateRecordParts {
                            id: record.id,
                            position: finite_vec3(record.position)?,
                        },
                    ));
                }
                Ok(Event::ProjectileState(
                    DomainProjectileState::try_new(ProjectileStateParts {
                        server_tick: batch.server_tick,
                        states: states.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::ProjectileDespawn(batch) => {
                batch.validate()?;
                Ok(Event::ProjectileDespawn(
                    DomainProjectileDespawn::try_new(ProjectileDespawnParts {
                        server_tick: batch.server_tick,
                        ids: batch.ids.into_boxed_slice(),
                    })
                    .map_err(wire_error)?,
                ))
            }
            ServerPacket::FallingBlockSpawn(batch) => {
                falling_blocks::falling_block_spawn_event(batch)
            }
            ServerPacket::FallingBlockState(batch) => {
                falling_blocks::falling_block_state_event(batch)
            }
            ServerPacket::FallingBlockDespawn(batch) => {
                falling_blocks::falling_block_despawn_event(batch)
            }
            ServerPacket::PrimedTntSpawn(batch) => primed_tnt::primed_tnt_spawn_event(batch),
            ServerPacket::PrimedTntState(batch) => primed_tnt::primed_tnt_state_event(batch),
            ServerPacket::PrimedTntDespawn(batch) => primed_tnt::primed_tnt_despawn_event(batch),
            ServerPacket::ItemCooldown(cooldown) => item_cooldown_event(cooldown),
        }
    }
}
