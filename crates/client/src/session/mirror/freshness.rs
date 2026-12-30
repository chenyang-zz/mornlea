use super::*;

#[derive(Clone, Default)]
pub(super) struct SourceFreshness {
    pub(super) player_tick: Option<u64>,
    actors: Vec<(ActorId, u64)>,
}

impl SourceFreshness {
    pub(super) fn stage(
        &mut self,
        event: &Event,
        actors: &ActorConfirmed,
        resolved: &mut Vec<ResolvedActor>,
    ) -> Result<Vec<usize>, ClientError> {
        let mut suppressed = Vec::new();
        match event {
            Event::PlayerState(state) => self.player_tick = Some(state.server_tick()),
            Event::RemotePlayerSpawn(spawn) => self.actors.push((
                ActorId::RemotePlayer(spawn.player_id()),
                spawn.server_tick(),
            )),
            Event::CompanionSpawn(spawn) => self
                .actors
                .push((ActorId::Companion(spawn.id()), spawn.server_tick())),
            Event::HostileSpawn(spawn) => self.actors.extend(
                spawn
                    .spawns()
                    .iter()
                    .map(|row| (ActorId::Hostile(row.id()), spawn.server_tick())),
            ),
            Event::PassiveSpawn(spawn) => self.actors.extend(
                spawn
                    .spawns()
                    .iter()
                    .map(|row| (ActorId::Passive(row.id()), spawn.server_tick())),
            ),
            Event::ProjectileSpawn(spawn) => self.actors.extend(
                spawn
                    .spawns()
                    .iter()
                    .map(|row| (ActorId::Projectile(row.id()), spawn.server_tick())),
            ),
            Event::FallingBlockSpawn(spawn) => self.actors.extend(
                spawn
                    .spawns()
                    .iter()
                    .map(|row| (ActorId::FallingBlock(row.id()), spawn.server_tick())),
            ),
            Event::PrimedTntSpawn(spawn) => self.actors.extend(
                spawn
                    .spawns()
                    .iter()
                    .map(|row| (ActorId::PrimedTnt(row.id()), spawn.server_tick())),
            ),
            Event::RemotePlayerStates(states) => {
                for row in states.states() {
                    self.update(
                        ActorId::RemotePlayer(row.player_id()),
                        states.server_tick(),
                        true,
                        0,
                        &mut suppressed,
                    )?;
                }
            }
            Event::CompanionStates(states) => {
                for row in states.states() {
                    self.update(
                        ActorId::Companion(row.id()),
                        states.server_tick(),
                        true,
                        0,
                        &mut suppressed,
                    )?;
                }
            }
            Event::HostileState(states) => {
                for (index, row) in states.states().iter().enumerate() {
                    self.update(
                        ActorId::Hostile(row.id()),
                        states.server_tick(),
                        false,
                        index,
                        &mut suppressed,
                    )?;
                }
            }
            Event::PassiveState(states) => {
                for (index, row) in states.states().iter().enumerate() {
                    self.update(
                        ActorId::Passive(row.id()),
                        states.server_tick(),
                        false,
                        index,
                        &mut suppressed,
                    )?;
                }
            }
            Event::ProjectileState(states) => {
                for (index, row) in states.states().iter().enumerate() {
                    self.update(
                        ActorId::Projectile(row.id()),
                        states.server_tick(),
                        false,
                        index,
                        &mut suppressed,
                    )?;
                }
            }
            Event::FallingBlockState(states) => {
                for (index, row) in states.states().iter().enumerate() {
                    self.update(
                        ActorId::FallingBlock(row.id()),
                        states.server_tick(),
                        false,
                        index,
                        &mut suppressed,
                    )?;
                }
            }
            Event::PrimedTntState(states) => {
                for (index, row) in states.states().iter().enumerate() {
                    self.update(
                        ActorId::PrimedTnt(row.id()),
                        states.server_tick(),
                        false,
                        index,
                        &mut suppressed,
                    )?;
                }
            }
            _ => {}
        }
        if !suppressed.is_empty() {
            let mut index = 0;
            resolved.retain(|_| {
                let current = suppressed.binary_search(&index).is_err();
                index += 1;
                current
            });
        }
        if matches!(
            event,
            Event::RemotePlayerDespawn(_)
                | Event::CompanionDespawn(_)
                | Event::HostileDespawn(_)
                | Event::PassiveDespawn(_)
                | Event::ProjectileDespawn(_)
                | Event::FallingBlockDespawn(_)
                | Event::PrimedTntDespawn(_)
        ) {
            self.actors.retain(|(id, _)| match id {
                ActorId::RemotePlayer(id) => {
                    actors.remote_players().iter().any(|(live, _)| live == id)
                }
                ActorId::Companion(id) => actors.companions().iter().any(|(live, _)| live == id),
                ActorId::Hostile(id) => actors.hostiles().iter().any(|(live, _)| live == id),
                ActorId::Passive(id) => actors.passives().iter().any(|(live, _)| live == id),
                ActorId::Projectile(id) => actors.projectiles().iter().any(|(live, _)| live == id),
                ActorId::FallingBlock(id) => {
                    actors.falling_blocks().iter().any(|(live, _)| live == id)
                }
                ActorId::PrimedTnt(id) => actors.primed_tnts().iter().any(|(live, _)| live == id),
                ActorId::Drop(_) => false,
            });
        }
        self.actors = std::mem::take(&mut self.actors)
            .into_boxed_slice()
            .into_vec();
        Ok(suppressed)
    }

    fn update(
        &mut self,
        id: ActorId,
        tick: u64,
        strict: bool,
        index: usize,
        suppressed: &mut Vec<usize>,
    ) -> Result<(), ClientError> {
        if let Some((_, held)) = self.actors.iter_mut().find(|(live, _)| *live == id) {
            if tick <= *held {
                if strict {
                    return Err(ClientError::InvalidInput);
                }
                suppressed.push(index);
            } else {
                *held = tick;
            }
        } else {
            self.actors.push((id, tick));
        }
        Ok(())
    }
}
