//! Complete source mob startup and settled rosters share the existing actor ledger.
use super::*;
use crate::core::actor_projection::{project_hostile, project_passive};
use domain::{HostileId, SurvivalState, SurvivalStateParts};
use storage::{HostileMobs, PassiveMobs, hostile_mobs_encoded_len, passive_mobs_encoded_len};
const INVALID: ServerError = ServerError::InvalidInput {
    field: "mob_startup",
};
const MAX_ACTORS: usize = 110;
const OWNERSHIP: ServerError = ServerError::Internal {
    invariant: "complete mob roster ownership",
};

impl AuthorityState {
    /// Restores both complete families before ticks or sessions; this is not a reload operation.
    pub fn enable_mob_persistence(
        &mut self,
        mut hostiles: HostileMobs,
        mut passives: PassiveMobs,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(true)?;
        if self.actor_saves.is_none()
            || !self.player_persistence_enabled()
            || self.mob_persistence
            || self.next_tick != 0
            || !self.sessions.is_empty()
        {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if self.residents.actors.len() > 4 {
            return Err(ServerError::Capacity {
                resource: Resource::Actors,
                limit: 4,
                observed: self.residents.actors.len(),
            });
        }
        for actor in &self.residents.actors {
            let ActorKey::Companion(id) = actor.key else {
                return Err(INVALID);
            };
            if !self.source_companions.entries.contains_key(&id) {
                return Err(INVALID);
            }
        }
        if self
            .residents
            .runtimes
            .keys()
            .any(|k| matches!(k, ActorKey::Hostile(_) | ActorKey::Passive(_)))
            || self
                .actor_saves
                .as_ref()
                .unwrap()
                .current(&SaveKey::Hostiles)
                .is_some()
            || self
                .actor_saves
                .as_ref()
                .unwrap()
                .current(&SaveKey::Passives)
                .is_some()
        {
            return Err(INVALID);
        }
        if (hostiles.revision == 0 && !hostiles.records.is_empty())
            || (passives.revision == 0 && !passives.records.is_empty())
        {
            return Err(INVALID);
        }
        hostiles.records.sort_by_key(|m| m.id);
        passives.records.sort_by_key(|m| m.id);
        let hostile_persisted = hostiles.revision;
        let passive_persisted = passives.revision;
        hostiles.revision = hostile_persisted.max(1);
        passives.revision = passive_persisted.max(1);
        hostile_mobs_encoded_len(&hostiles).map_err(|_| INVALID)?;
        passive_mobs_encoded_len(&passives).map_err(|_| INVALID)?;
        let mut actors = Vec::with_capacity(hostiles.records.len() + passives.records.len());
        let mut runtimes = BTreeMap::new();
        for body in &hostiles.records {
            let key = ActorKey::Hostile(HostileId::try_new(body.id).map_err(|_| INVALID)?);
            actors.push(restored_actor(
                key,
                body.position,
                body.velocity,
                body.on_ground,
                body.yaw,
                domain::survival::health_to_wire(body.health),
                ActorBody::Hostile(body.clone()),
            )?);
            let mut runtime = neutral_runtime(
                key,
                ActorAux::Hostile {
                    distant_ticks: body.distant_ticks,
                    shoot_cooldown: 0,
                    fresh: false,
                },
            );
            runtime.burn_cooldown = u32::from(body.burn_cooldown);
            runtimes.insert(key, runtime);
        }
        for body in &passives.records {
            let key = ActorKey::Passive(PassiveId::try_new(body.id).map_err(|_| INVALID)?);
            actors.push(restored_actor(
                key,
                body.position,
                body.velocity,
                body.on_ground,
                body.yaw,
                domain::survival::health_to_wire(body.health),
                ActorBody::Passive(body.clone()),
            )?);
            // Keep the existing provider's saturating conversion for codec-valid finite extremes.
            let home = BlockPos::new(
                body.position[0].floor() as i32,
                body.position[1].floor() as i32,
                body.position[2].floor() as i32,
            );
            runtimes.insert(
                key,
                neutral_runtime(
                    key,
                    ActorAux::Passive {
                        home,
                        flee_ticks: 0,
                        flee_from: None,
                        graze_ticks: 0,
                        graze_at: None,
                        fresh: false,
                    },
                ),
            );
        }
        // All fallible construction and both ledger admissions precede resident transfer.
        self.actor_saves.as_mut().unwrap().retain_mob_pair(
            hostiles,
            hostile_persisted,
            passives,
            passive_persisted,
        )?;
        self.residents.actors.extend(actors);
        self.residents.runtimes.append(&mut runtimes);
        self.mob_persistence = true;
        Ok(())
    }
    /// Identifies the opt-in complete roster owner used by tick admission and capture.
    pub fn mob_persistence_enabled(&self) -> bool {
        self.mob_persistence
    }

    /// Refuses unbounded trusted fixtures before moving any tick-owned state.
    pub(crate) fn preflight_mob_persistence(&self) -> Result<(), ServerError> {
        if !self.mob_persistence {
            return Ok(());
        }
        self.require_live_chunks(false)?;
        if self.residents.actors.len() > MAX_ACTORS {
            return Err(ServerError::Capacity {
                resource: Resource::Actors,
                limit: MAX_ACTORS,
                observed: self.residents.actors.len(),
            });
        }
        let mut keys = BTreeSet::new();
        let (mut players, mut companions, mut hostiles, mut passives) = (0, 0, 0, 0);
        for (slot, actor) in self.residents.actors.iter().enumerate() {
            if !keys.insert(actor.key) {
                return Err(OWNERSHIP);
            }
            match actor.key {
                ActorKey::Player(session) => {
                    players += 1;
                    if self.residents.player_slots.get(&session) != Some(&slot)
                        || !self.source_players.entries.contains_key(&session)
                        || !self.sessions.contains_key(&session)
                    {
                        return Err(OWNERSHIP);
                    }
                }
                ActorKey::Companion(id) => {
                    companions += 1;
                    if !self.source_companions.entries.contains_key(&id) {
                        return Err(OWNERSHIP);
                    }
                }
                ActorKey::Hostile(_) | ActorKey::Passive(_) => {
                    if !matches!(
                        actor.lifecycle,
                        ActorLifecycle::Active | ActorLifecycle::Dead
                    ) {
                        return Err(OWNERSHIP);
                    }
                    if actor.lifecycle == ActorLifecycle::Active {
                        match actor.key {
                            ActorKey::Hostile(_) => hostiles += 1,
                            ActorKey::Passive(_) => passives += 1,
                            _ => unreachable!(),
                        }
                    }
                }
            }
        }
        if players > usize::from(MAX_PLAYERS) || companions > 4 || hostiles > 64 || passives > 32 {
            return Err(OWNERSHIP);
        }
        Ok(())
    }

    /// Prepares both complete bodies before observation or physical terminal erasure.
    pub(crate) fn capture_mob_saves(&mut self) -> Result<(), ServerError> {
        if !self.mob_persistence {
            return Ok(());
        }
        self.preflight_mob_persistence()?;
        let mut hostiles = HostileMobs {
            revision: 1,
            records: Vec::new(),
        };
        let mut passives = PassiveMobs {
            revision: 1,
            records: Vec::new(),
        };
        for actor in &self.residents.actors {
            if !matches!(actor.key, ActorKey::Hostile(_) | ActorKey::Passive(_)) {
                continue;
            }
            let runtime = self.residents.runtimes.get(&actor.key).ok_or(OWNERSHIP)?;
            if runtime.key != actor.key {
                return Err(OWNERSHIP);
            }
            match (actor.key, &actor.body, &runtime.aux) {
                (ActorKey::Hostile(id), ActorBody::Hostile(body), ActorAux::Hostile { .. })
                    if id.get() == body.id =>
                {
                    if actor.lifecycle == ActorLifecycle::Active {
                        hostiles
                            .records
                            .push(project_hostile(actor, Some(runtime))?);
                    }
                }
                (ActorKey::Passive(id), ActorBody::Passive(body), ActorAux::Passive { .. })
                    if id.get() == body.id =>
                {
                    if actor.lifecycle == ActorLifecycle::Active {
                        passives.records.push(project_passive(actor)?);
                    }
                }
                _ => return Err(OWNERSHIP),
            }
        }
        hostiles.records.sort_by_key(|body| body.id);
        passives.records.sort_by_key(|body| body.id);
        hostile_mobs_encoded_len(&hostiles).map_err(|_| OWNERSHIP)?;
        passive_mobs_encoded_len(&passives).map_err(|_| OWNERSHIP)?;
        let ledger = self.actor_saves.as_mut().ok_or(OWNERSHIP)?;
        let hostile_persisted = ledger.current(&SaveKey::Hostiles).ok_or(OWNERSHIP)?.0;
        let passive_persisted = ledger.current(&SaveKey::Passives).ok_or(OWNERSHIP)?.0;
        let hostile_eligible = !hostiles.records.is_empty() || hostile_persisted > 0;
        let passive_eligible = !passives.records.is_empty() || passive_persisted > 0;
        // Both keys and codec-valid canonical values are prepared before either mutation.
        ledger.observe(SaveValue::Hostiles(hostiles), hostile_eligible, false)?;
        ledger.observe(SaveValue::Passives(passives), passive_eligible, false)?;
        let mut slot = 0;
        while slot < self.residents.actors.len() {
            let actor = &self.residents.actors[slot];
            if actor.lifecycle != ActorLifecycle::Dead
                || !matches!(actor.key, ActorKey::Hostile(_) | ActorKey::Passive(_))
            {
                slot += 1;
                continue;
            }
            let key = actor.key;
            self.residents.actors.swap_remove(slot);
            if let Some(moved) = self.residents.actors.get(slot)
                && let ActorKey::Player(session) = moved.key
            {
                self.residents.player_slots.insert(session, slot);
            }
            self.residents.runtimes.remove(&key);
            self.residents.inventories.remove(&key);
            self.residents.mining.remove(&key);
        }
        Ok(())
    }
}

impl TickContext<'_> {
    /// Ordered compound siblings share the same active-family and retained-record ceiling.
    pub(super) fn admit_mob_actor(&self, record: &ActorRecord) -> Result<(), RuleReject> {
        if !self.authority.mob_persistence {
            return Ok(());
        }
        if self.actors.len() > MAX_ACTORS {
            return Err(RuleReject::ResourceFull(Resource::Actors));
        }
        let previous = self.actors.iter().find(|actor| actor.key == record.key);
        if previous.is_none() && self.actors.len() == MAX_ACTORS {
            return Err(RuleReject::ResourceFull(Resource::Actors));
        }
        let limit = match record.key {
            ActorKey::Hostile(_) => 64,
            ActorKey::Passive(_) => 32,
            _ => return Ok(()),
        };
        if !matches!(
            record.lifecycle,
            ActorLifecycle::Active | ActorLifecycle::Dead
        ) {
            return Err(RuleReject::StaleObservation);
        }
        if record.lifecycle == ActorLifecycle::Active
            && !previous.is_some_and(|actor| actor.lifecycle == ActorLifecycle::Active)
        {
            let occupied = self
                .actors
                .iter()
                .filter(|actor| {
                    actor.lifecycle == ActorLifecycle::Active
                        && matches!(
                            (record.key, actor.key),
                            (ActorKey::Hostile(_), ActorKey::Hostile(_))
                                | (ActorKey::Passive(_), ActorKey::Passive(_))
                        )
                })
                .count();
            if occupied >= limit {
                return Err(RuleReject::ResourceFull(Resource::Actors));
            }
        }
        Ok(())
    }
}
#[allow(clippy::too_many_arguments)]
fn restored_actor(
    key: ActorKey,
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
    yaw: f32,
    health: u8,
    body: ActorBody,
) -> Result<ActorRecord, ServerError> {
    ActorRecord::try_new(
        key,
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(domain::MotionStateParts {
            position: FiniteVec3::try_new(position).map_err(|_| INVALID)?,
            velocity: FiniteVec3::try_new(velocity).map_err(|_| INVALID)?,
            on_ground,
        }),
        LookAngles::try_new(yaw, 0.0).map_err(|_| INVALID)?,
        SurvivalState::try_new(SurvivalStateParts {
            health,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .map_err(|_| INVALID)?,
        body,
    )
}
fn neutral_runtime(key: ActorKey, aux: ActorAux) -> ActorRuntime {
    ActorRuntime {
        key,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 0,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 0.0,
        food_timer: 0,
        peaceful_tick: 0,
        eating: None,
        bow: None,
        path: None,
        drag: None,
        aux,
    }
}

#[cfg(test)]
mod tests;
