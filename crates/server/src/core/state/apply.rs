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

    pub(crate) fn set_mining_in_place(
        &mut self,
        actor: ActorKey,
        progress: Option<MiningProgress>,
    ) {
        match progress {
            Some(record) => {
                self.mining.insert(actor, record);
            }
            None => {
                self.mining.remove(&actor);
            }
        }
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

    pub(crate) fn advance_furnaces_in_place(
        &mut self,
        active_keys: &[ChunkKey],
        step: impl Fn(&mut storage::FurnaceSlot, u16, u8) -> bool,
    ) -> Result<PhaseReport, ServerError> {
        let mut examined = 0usize;
        let mut applied = 0usize;
        let mut tunables = self.environment.as_ref().map(|env| env.tunables);
        let mut lit_checks: Vec<(ChunkKey, u32, bool)> = Vec::new();
        for &key in active_keys {
            if key.dimension != Dimension::OVERWORLD || !self.ready.contains_key(&key) {
                continue;
            }
            if let Some(chunk_containers) = self.container_chunks.get_mut(&key) {
                let rev_overflow = self
                    .ready
                    .get(&key)
                    .is_some_and(|chunk| chunk.revision == u64::MAX);
                let mut chunk_changed = false;
                for slot in &mut chunk_containers.furnaces {
                    if !slot.active {
                        continue;
                    }
                    let env_tunables = match tunables {
                        Some(t) => t,
                        None => {
                            let t = self
                                .environment
                                .as_ref()
                                .ok_or(ServerError::Internal {
                                    invariant: "furnace snapshot",
                                })?
                                .tunables;
                            tunables = Some(t);
                            t
                        }
                    };
                    examined += 1;
                    let mut candidate = *slot;
                    if step(
                        &mut candidate,
                        env_tunables.furnace_burn_ticks().max(1),
                        env_tunables.furnace_smelt_ticks().max(1),
                    ) {
                        if rev_overflow {
                            return Err(ServerError::InvalidInput { field: "furnace" });
                        }
                        *slot = candidate;
                        chunk_changed = true;
                        applied += 1;
                    }
                    lit_checks.push((key, slot.block_index, slot.burn_ticks > 0));
                }
                if chunk_changed {
                    chunk_containers.dirty = true;
                    self.dirty_chunks.insert(key);
                }
                for (lit_key, block_index, should_be_lit) in lit_checks.drain(..) {
                    self.sync_furnace_lit_block(lit_key, block_index, should_be_lit)?;
                }
            } else if !self.containers.is_empty() {
                for record in self.containers.values_mut() {
                    if record.reference.chunk() != key.pos
                        || record.reference.kind() != domain::ContainerKind::Furnace
                    {
                        continue;
                    }
                    let ContainerSlots::Furnace {
                        slots,
                        fuel,
                        burn_total,
                        progress,
                    } = &mut record.slots
                    else {
                        continue;
                    };
                    let env_tunables = match tunables {
                        Some(t) => t,
                        None => {
                            let t = self
                                .environment
                                .as_ref()
                                .ok_or(ServerError::Internal {
                                    invariant: "furnace snapshot",
                                })?
                                .tunables;
                            tunables = Some(t);
                            t
                        }
                    };
                    examined += 1;
                    let mut slot = storage::FurnaceSlot {
                        generation: record.reference.generation(),
                        active: true,
                        block_index: 0,
                        input: slots[0],
                        fuel: slots[1],
                        output: slots[2],
                        burn_ticks: u16::try_from(*fuel)
                            .map_err(|_| ServerError::InvalidInput { field: "fuel" })?,
                        burn_total: u16::try_from(*burn_total).map_err(|_| {
                            ServerError::InvalidInput {
                                field: "burn_total",
                            }
                        })?,
                        progress_ticks: u8::try_from(*progress)
                            .map_err(|_| ServerError::InvalidInput { field: "progress" })?,
                    };
                    if step(
                        &mut slot,
                        env_tunables.furnace_burn_ticks().max(1),
                        env_tunables.furnace_smelt_ticks().max(1),
                    ) {
                        *slots = [slot.input, slot.fuel, slot.output];
                        *fuel = u32::from(slot.burn_ticks);
                        *burn_total = u32::from(slot.burn_total);
                        *progress = u32::from(slot.progress_ticks);
                        applied += 1;
                    }
                }
            }
        }
        Ok(PhaseReport {
            examined,
            applied,
            carried: 0,
            rejected: 0,
        })
    }

    fn sync_furnace_lit_block(
        &mut self,
        key: ChunkKey,
        block_index: u32,
        should_be_lit: bool,
    ) -> Result<(), ServerError> {
        let Some(pos) = super::super::container_store::decode_block_index(key, block_index) else {
            return Ok(());
        };
        let Some(obs) = self.read().observation(key.dimension, pos) else {
            return Ok(());
        };
        let Some(state) = domain::blocks::state_of(obs.block) else {
            return Ok(());
        };
        if state.block() != domain::blocks::BlockId::Furnace || state.lit() == Some(should_be_lit) {
            return Ok(());
        }
        if self
            .ready
            .get(&key)
            .is_some_and(|chunk| chunk.revision == u64::MAX)
        {
            return Err(ServerError::InvalidInput { field: "furnace" });
        }
        let next_block = state.with_lit(should_be_lit).expect("furnace state").id();
        self.apply_writes(&[BlockWrite::try_new(obs, next_block).expect("registered furnace")]);
        Ok(())
    }
}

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
