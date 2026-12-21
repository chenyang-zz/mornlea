use super::*;

impl<'a> TickContext<'a> {
    pub(super) fn apply_effect(&mut self, effect: RuleEffect) -> Result<(), RuleReject> {
        checked_effect_parts(&effect)?;
        let RuleEffect::Compound(parts) = effect else {
            return self.apply_part(effect);
        };
        let undo = CompoundUndo::capture(self, &parts);
        for part in parts {
            if let Err(error) = self.apply_part(part) {
                undo.restore(self);
                return Err(error);
            }
        }
        Ok(())
    }

    fn apply_part(&mut self, effect: RuleEffect) -> Result<(), RuleReject> {
        match effect {
            RuleEffect::Compound(_) => unreachable!("checked parts cannot nest"),
            RuleEffect::Actor(record) => {
                self.admit_mob_actor(&record)?;
                let key = record.key;
                let cached_slot = match key {
                    ActorKey::Player(session) => self
                        .player_slots
                        .get(&session)
                        .copied()
                        .filter(|&slot| self.actors.get(slot).is_some_and(|a| a.key == key)),
                    _ => None,
                };
                let slot =
                    match cached_slot.or_else(|| self.actors.iter().position(|a| a.key == key)) {
                        Some(index) => {
                            self.actors[index] = record;
                            index
                        }
                        None => {
                            let index = self.actors.len();
                            self.actors.push(record);
                            index
                        }
                    };
                self.index_player_actor(key, slot);
                Ok(())
            }
            RuleEffect::Runtime(record) => {
                self.runtimes.insert(record.key, record);
                Ok(())
            }
            RuleEffect::Mining { actor, progress } => {
                match progress {
                    Some(record) => {
                        self.mining.insert(actor, record);
                    }
                    None => {
                        self.mining.remove(&actor);
                    }
                }
                Ok(())
            }
            RuleEffect::Inventory(patch) => {
                self.inventories.insert(patch.actor, patch.after);
                Ok(())
            }
            RuleEffect::Container { after, .. } => {
                let key = ChunkKey {
                    dimension: Dimension::OVERWORLD,
                    pos: after.reference.chunk(),
                };
                if !self.container_chunks.contains_key(&key) {
                    self.containers.insert(after.reference, after);
                }
                Ok(())
            }
            RuleEffect::WorldContainer {
                dimension, after, ..
            } => {
                let key = ChunkKey {
                    dimension,
                    pos: after.reference.chunk(),
                };
                if dimension == Dimension::OVERWORLD && !self.container_chunks.contains_key(&key) {
                    self.containers.insert(after.reference, after);
                }
                Ok(())
            }
            RuleEffect::Viewer { session, view } => {
                match view {
                    Some(lease) => {
                        self.viewers.insert(session, lease);
                    }
                    None => {
                        self.viewers.remove(&session);
                    }
                }
                Ok(())
            }
            RuleEffect::World(world) => {
                self.world = Some(world);
                Ok(())
            }
            RuleEffect::Blocks(txn) => {
                for capture in &txn.containers {
                    if capture.key.dimension == Dimension::OVERWORLD
                        && !self.container_chunks.contains_key(&capture.key)
                    {
                        self.containers.remove(&capture.record.reference);
                    }
                }
                self.apply_writes(&txn.writes);
                if let Some(patch) = txn.inventory {
                    self.inventories.insert(patch.actor, patch.after);
                }
                Ok(())
            }
            RuleEffect::Damage(intent) => {
                if self.damage_intents.len() >= EFFECT_BUDGET {
                    return Err(RuleReject::ResourceFull(Resource::RuleEffects));
                }
                self.damage_intents.push(intent);
                Ok(())
            }
            RuleEffect::Projectile { before, after } => {
                apply_projectile(&mut self.projectiles, before.as_ref(), after.as_ref())
            }
            RuleEffect::Environment(environment) => {
                self.environment = Some(environment);
                Ok(())
            }
            RuleEffect::Sleep(record) => {
                self.sleep_record_touched = true;
                self.sleep_record = record;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn apply_writes(&mut self, writes: &[BlockWrite]) {
        for write in writes {
            if write.replacement == write.observed.block {
                continue;
            }
            let mut observed = write.observed;
            observed.block = write.replacement;
            observed.revision = observed.revision.saturating_add(1);
            self.blocks.insert((observed.key, observed.pos), observed);
            self.dirty_chunks.insert(observed.key);
            self.changed.insert(
                (observed.key, domain::chunk_block_index(observed.pos)),
                observed,
            );
            let Some(chunk) = self.ready.get(&observed.key) else {
                continue;
            };
            let pos = observed.pos;
            let current = chunk.height(pos.x(), pos.z());
            let next = if observed.block != 0 && pos.y() > current {
                pos.y()
            } else if observed.block == 0 && pos.y() == current {
                (-64..pos.y())
                    .rev()
                    .find(|y| {
                        self.read()
                            .block(
                                observed.key.dimension,
                                domain::BlockPos::new(pos.x(), *y, pos.z()),
                            )
                            .is_some_and(|block| block != 0)
                    })
                    .unwrap_or(-65)
            } else {
                current
            };
            let chunk = self
                .ready
                .get_mut(&observed.key)
                .expect("Ready ownership cannot change during a write");
            chunk.set_block(pos, observed.block);
            chunk.mark_blocks_dirty();
            chunk.set_height(pos.x(), pos.z(), next);
        }
    }
    fn resolve_active_player_slot(&mut self, session: SessionKey) -> Result<usize, ServerError> {
        let key = ActorKey::Player(session);
        let slot = self
            .player_slots
            .get(&session)
            .copied()
            .filter(|&idx| self.actors.get(idx).is_some_and(|a| a.key == key))
            .or_else(|| self.actors.iter().position(|a| a.key == key))
            .ok_or(ServerError::InvalidInput { field: "actor" })?;
        self.index_player_actor(key, slot);
        let actor = &self.actors[slot];
        if actor.lifecycle != ActorLifecycle::Active || !matches!(actor.body, ActorBody::Player(_))
        {
            return Err(ServerError::InvalidInput { field: "actor" });
        }
        Ok(slot)
    }

    pub(crate) fn update_player_look_and_runtime(
        &mut self,
        session: SessionKey,
        look: LookAngles,
        update_runtime: impl FnOnce(&mut ActorRuntime),
        fallback_runtime: impl FnOnce(&ActorRecord) -> Result<ActorRuntime, ServerError>,
    ) -> Result<(), ServerError> {
        let slot = self.resolve_active_player_slot(session)?;
        let key = ActorKey::Player(session);
        if !self.runtimes.contains_key(&key) {
            let initial = fallback_runtime(&self.actors[slot])?;
            self.runtimes.insert(key, initial);
        }
        self.actors[slot].look = look;
        if let Some(runtime) = self.runtimes.get_mut(&key) {
            update_runtime(runtime);
        }
        Ok(())
    }

    pub(crate) fn update_player_motion_and_runtime(
        &mut self,
        session: SessionKey,
        motion: MotionState,
        look: Option<LookAngles>,
        update_runtime: impl FnOnce(&mut ActorRuntime),
        fallback_runtime: impl FnOnce(&ActorRecord) -> Result<ActorRuntime, ServerError>,
    ) -> Result<(), ServerError> {
        let slot = self.resolve_active_player_slot(session)?;
        let key = ActorKey::Player(session);
        if !self.runtimes.contains_key(&key) {
            let initial = fallback_runtime(&self.actors[slot])?;
            self.runtimes.insert(key, initial);
        }
        let actor = &mut self.actors[slot];
        actor.motion = motion;
        if let Some(look) = look {
            actor.look = look;
        }
        if let Some(runtime) = self.runtimes.get_mut(&key) {
            update_runtime(runtime);
        }
        Ok(())
    }

    pub(crate) fn update_player_runtime_in_place(
        &mut self,
        session: SessionKey,
        update_runtime: impl FnOnce(&mut ActorRuntime),
        fallback_runtime: impl FnOnce(&ActorRecord) -> Result<ActorRuntime, ServerError>,
    ) -> Result<(), ServerError> {
        let slot = self.resolve_active_player_slot(session)?;
        let key = ActorKey::Player(session);
        if !self.runtimes.contains_key(&key) {
            let initial = fallback_runtime(&self.actors[slot])?;
            self.runtimes.insert(key, initial);
        }
        if let Some(runtime) = self.runtimes.get_mut(&key) {
            update_runtime(runtime);
        }
        Ok(())
    }
}

pub fn resolve_place(
    _actor: ActorKey,
    _intent: &domain::PlacementIntent,
    _view: &AuthorityReadView<'_>,
) -> Result<ResolvedPlacement, RuleReject> {
    Err(RuleReject::StaleObservation)
}

pub fn resolve_mine(
    _actor: ActorKey,
    _control: &domain::PlayerControl,
    _view: &AuthorityReadView<'_>,
) -> Result<Option<ResolvedMining>, RuleReject> {
    Err(RuleReject::StaleObservation)
}

pub fn resolve_companion_place(
    _actor: domain::CompanionId,
    _target: domain::BlockPos,
    _block: u16,
    _view: &AuthorityReadView<'_>,
) -> Result<ResolvedPlacement, RuleReject> {
    Err(RuleReject::StaleObservation)
}

pub fn resolve_companion_mine(
    _actor: domain::CompanionId,
    _target: domain::BlockPos,
    _view: &AuthorityReadView<'_>,
) -> Result<ResolvedMining, RuleReject> {
    Err(RuleReject::StaleObservation)
}

/// Applies one checked identity-preserving edit to either a preview or the overlay.
/// Exact preimages reject late hits and repeated removals before any state changes.
pub(super) fn apply_projectile(
    records: &mut Vec<ProjectileRecord>,
    before: Option<&ProjectileRecord>,
    after: Option<&ProjectileRecord>,
) -> Result<(), RuleReject> {
    match (before, after) {
        (None, None) => Err(RuleReject::Wire(RejectReason::InvalidInput)),
        (None, Some(next)) => {
            if records.iter().any(|record| record.id == next.id) {
                return Err(RuleReject::StaleObservation);
            }
            if records.len() >= MAX_PROJECTILE_RECORDS {
                return Err(RuleReject::ResourceFull(Resource::RuleEffects));
            }
            records.push(next.clone());
            Ok(())
        }
        (Some(previous), next) => {
            if next.is_some_and(|record| record.id != previous.id) {
                return Err(RuleReject::Wire(RejectReason::InvalidInput));
            }
            let index = records
                .iter()
                .position(|record| record == previous)
                .ok_or(RuleReject::StaleObservation)?;
            match next {
                Some(record) => records[index] = record.clone(),
                None => {
                    records.remove(index);
                }
            }
            Ok(())
        }
    }
}
