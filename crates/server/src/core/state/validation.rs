use super::*;

#[derive(Default)]
pub(super) struct EffectRehearsal {
    projectiles: Option<Vec<ProjectileRecord>>,
    falling_blocks: Option<Vec<FallingBlockRecord>>,
    primed_tnts: Option<Vec<PrimedTntRecord>>,
    damage: usize,
    inventories: BTreeMap<ActorKey, InventoryRecord>,
    pub(super) drops: BTreeMap<ChunkKey, DropState>,
    pub(super) containers: BTreeMap<ChunkKey, ContainerState>,
}

impl<'a> TickContext<'a> {
    pub(super) fn rehearse(&self, effect: &RuleEffect) -> Result<EffectRehearsal, RuleReject> {
        let mut pending = EffectRehearsal::default();
        for part in checked_effect_parts(effect)? {
            self.validate_part(part, &mut pending)?;
        }
        Ok(pending)
    }

    fn validate_part(
        &self,
        effect: &RuleEffect,
        pending: &mut EffectRehearsal,
    ) -> Result<(), RuleReject> {
        match effect {
            RuleEffect::Compound(_) => unreachable!("checked parts cannot nest"),
            RuleEffect::Actor(record) => {
                let paired = matches!(
                    (&record.key, &record.body),
                    (ActorKey::Player(_), ActorBody::Player(_))
                        | (ActorKey::Companion(_), ActorBody::Companion(_))
                        | (ActorKey::Hostile(_), ActorBody::Hostile(_))
                        | (ActorKey::Passive(_), ActorBody::Passive(_))
                );
                if paired {
                    Ok(())
                } else {
                    Err(RuleReject::Wire(RejectReason::InvalidInput))
                }
            }
            RuleEffect::Inventory(patch) => {
                self.validate_inventory_patch(patch, &mut pending.inventories)
            }
            RuleEffect::Container { before, after } => self.validate_container_patch(
                Dimension::OVERWORLD,
                before,
                after,
                &mut pending.containers,
            ),
            RuleEffect::WorldContainer {
                dimension,
                before,
                after,
            } => self.validate_container_patch(*dimension, before, after, &mut pending.containers),
            RuleEffect::Viewer { session, view } => match view {
                Some(lease) if lease.session() == *session => Ok(()),
                None => Ok(()),
                _ => Err(RuleReject::Wire(RejectReason::InvalidInput)),
            },
            RuleEffect::Blocks(txn) => {
                self.validate_mutation_basis(txn)?;
                self.validate_writes(&txn.writes)?;
                if let Some(patch) = &txn.inventory {
                    self.validate_inventory_patch(patch, &mut pending.inventories)?;
                }
                for capture in &txn.containers {
                    if !self.read().available(capture.key) {
                        return Err(RuleReject::StaleObservation);
                    }
                    let current = if let Some(owner) = pending.containers.get(&capture.key) {
                        owner.record(capture.key, capture.record.reference)
                    } else {
                        self.read()
                            .world_container(capture.key.dimension, capture.record.reference)
                    };
                    if current.as_ref() != Some(&capture.record) {
                        return Err(RuleReject::StaleObservation);
                    }
                }
                for write in &txn.writes {
                    if write.observed.block == write.replacement
                        || super::super::container_store::kind(write.observed.block)
                            == super::super::container_store::kind(write.replacement)
                    {
                        continue;
                    }
                    let key = write.observed.key;
                    if let Some(current) = self.container_chunks.get(&key) {
                        let next = pending
                            .containers
                            .entry(key)
                            .or_insert_with(|| current.clone());
                        next.transition(key, write, &txn.containers)?;
                        self.check_container_revision(key, next)?;
                    }
                }
                if let Some(batch) = &txn.drops {
                    self.validate_drop_batch(batch, &mut pending.drops)?;
                }
                Ok(())
            }
            RuleEffect::Drops(batch) => self.validate_drop_batch(batch, &mut pending.drops),
            RuleEffect::DropPatch { before, after } => {
                let key = drop_store::drop_key(before)?;
                if !self.read().available(key) {
                    return Err(RuleReject::StaleObservation);
                }
                let next = pending_drop_state(&mut pending.drops, self.drops.get(&key), key)?;
                next.patch(key, before, after.as_ref())?;
                self.check_drop_revision(key, next)
            }
            RuleEffect::Damage(_) => {
                if self.damage_intents.len().saturating_add(pending.damage) >= EFFECT_BUDGET {
                    return Err(RuleReject::ResourceFull(Resource::RuleEffects));
                }
                pending.damage += 1;
                Ok(())
            }
            RuleEffect::Projectile { before, after } => {
                let records = pending
                    .projectiles
                    .get_or_insert_with(|| self.projectiles.clone());
                apply_projectile(records, before.as_ref(), after.as_ref())
            }
            RuleEffect::FallingBlock { before, after } => {
                let records = pending
                    .falling_blocks
                    .get_or_insert_with(|| self.falling_blocks.clone());
                apply_falling_block(records, before.as_ref(), after.as_ref())
            }
            RuleEffect::PrimedTnt { before, after } => {
                let records = pending
                    .primed_tnts
                    .get_or_insert_with(|| self.primed_tnts.clone());
                apply_primed_tnt(records, before.as_ref(), after.as_ref())
            }
            _ => Ok(()),
        }
    }

    fn validate_drop_batch(
        &self,
        batch: &DropBatch,
        pending: &mut BTreeMap<ChunkKey, DropState>,
    ) -> Result<(), RuleReject> {
        drop_store::validate_batch(batch)?;
        let (key, _) = drop_store::batch_location(batch)?;
        if !self.read().available(key) {
            return Err(RuleReject::StaleObservation);
        }
        let next = pending_drop_state(pending, self.drops.get(&key), key)?;
        next.insert(key, batch)?;
        self.check_drop_revision(key, next)
    }

    fn validate_inventory_patch(
        &self,
        patch: &InventoryPatch,
        pending: &mut BTreeMap<ActorKey, InventoryRecord>,
    ) -> Result<(), RuleReject> {
        let current = pending
            .get(&patch.actor)
            .or_else(|| self.inventories.get(&patch.actor));
        if current != Some(&patch.before) {
            return Err(RuleReject::StaleObservation);
        }
        pending.insert(patch.actor, patch.after.clone());
        Ok(())
    }

    fn validate_mutation_basis(&self, txn: &BlockTxn) -> Result<(), RuleReject> {
        if txn.tick != self.authority.next_tick {
            return Err(RuleReject::StaleObservation);
        }
        match (&txn.producer, &txn.read_basis) {
            (MutationProducer::System(_), None) => Ok(()),
            (MutationProducer::Actor(actor), Some(basis)) if *actor == basis.actor => {
                let view = self.read();
                let record = view.actor(*actor).ok_or(RuleReject::StaleObservation)?;
                let environment = view.environment().ok_or(RuleReject::StaleObservation)?;
                if record.lifecycle != ActorLifecycle::Active
                    || record.dimension != basis.dimension
                    || record.motion != basis.motion
                    || record.look != basis.look
                    || environment.seed != basis.seed
                    || environment.tunables != basis.tunables
                    || basis.cells.iter().any(|(dimension, pos, observed)| {
                        view.observation(*dimension, *pos) != *observed
                    })
                {
                    return Err(RuleReject::StaleObservation);
                }
                Ok(())
            }
            _ => Err(RuleReject::StaleObservation),
        }
    }

    fn check_container_revision(
        &self,
        key: ChunkKey,
        next: &ContainerState,
    ) -> Result<(), RuleReject> {
        if next.dirty
            && self
                .ready
                .get(&key)
                .is_some_and(|chunk| chunk.revision == u64::MAX)
        {
            Err(RuleReject::StaleObservation)
        } else {
            Ok(())
        }
    }

    fn validate_container_patch(
        &self,
        dimension: Dimension,
        before: &ContainerRecord,
        after: &ContainerRecord,
        pending: &mut BTreeMap<ChunkKey, ContainerState>,
    ) -> Result<(), RuleReject> {
        let key = ChunkKey {
            dimension,
            pos: before.reference.chunk(),
        };
        if !self.read().available(key) {
            return Err(RuleReject::StaleObservation);
        }
        if let Some(current) = self.container_chunks.get(&key) {
            let next = pending.entry(key).or_insert_with(|| current.clone());
            next.patch(key, before, after)?;
            self.check_container_revision(key, next)
        } else if dimension == Dimension::OVERWORLD
            && self.containers.get(&before.reference) == Some(before)
            && before.reference == after.reference
            && before.revision == after.revision
        {
            super::super::container_store::validate_slots(after)
        } else {
            Err(RuleReject::StaleObservation)
        }
    }

    fn check_drop_revision(&self, key: ChunkKey, next: &DropState) -> Result<(), RuleReject> {
        if next.dirty
            && self
                .ready
                .get(&key)
                .is_some_and(|chunk| chunk.revision == u64::MAX)
        {
            Err(RuleReject::StaleObservation)
        } else {
            Ok(())
        }
    }

    fn validate_writes(&self, writes: &[BlockWrite]) -> Result<(), RuleReject> {
        for write in writes {
            if write.observed.key != block_key(write.observed.key.dimension, write.observed.pos)
                || (write.replacement != write.observed.block
                    && (write.observed.revision == u64::MAX
                        || self
                            .ready
                            .get(&write.observed.key)
                            .is_some_and(|chunk| chunk.revision == u64::MAX)))
            {
                return Err(RuleReject::StaleObservation);
            }
            match self
                .read()
                .observation(write.observed.key.dimension, write.observed.pos)
            {
                Some(current)
                    if current.generation == write.observed.generation
                        && current.revision == write.observed.revision
                        && current.block == write.observed.block => {}
                _ => return Err(RuleReject::StaleObservation),
            }
        }
        Ok(())
    }
}
