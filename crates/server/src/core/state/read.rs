use super::*;

#[derive(Default)]
pub(crate) struct ObservationTrace {
    pub(super) cells: BTreeMap<(Dimension, domain::BlockPos), Option<BlockObservation>>,
    pub(super) overflow: bool,
}

impl ObservationTrace {
    pub(super) fn record(
        &mut self,
        dimension: Dimension,
        pos: domain::BlockPos,
        value: Option<BlockObservation>,
    ) -> bool {
        if self.overflow {
            return false;
        }
        if !self.cells.contains_key(&(dimension, pos)) && self.cells.len() >= 512 {
            self.overflow = true;
            return false;
        }
        self.cells.entry((dimension, pos)).or_insert(value);
        true
    }

    pub(crate) fn check_capacity(&self) -> Result<(), RuleReject> {
        if self.overflow {
            Err(RuleReject::ResourceFull(Resource::RuleEffects))
        } else {
            Ok(())
        }
    }
}

pub(crate) struct DropRehearsal<'a> {
    pub(super) acquisition: Option<&'a AcquisitionState>,
    pub(super) drops: &'a BTreeMap<ChunkKey, DropState>,
    pub(super) ready: &'a BTreeMap<ChunkKey, ReadyChunk>,
    pub(super) pending: BTreeMap<ChunkKey, DropState>,
}

impl DropRehearsal<'_> {
    pub(crate) fn try_insert(&mut self, batch: &DropBatch) -> Result<(), RuleReject> {
        drop_store::validate_batch(batch)?;
        let (key, _) = drop_store::batch_location(batch)?;
        if self.acquisition.is_some_and(|book| !book.available(key)) {
            return Err(RuleReject::StaleObservation);
        }
        let mut next = self
            .pending
            .get(&key)
            .or_else(|| self.drops.get(&key))
            .ok_or(RuleReject::StaleObservation)?
            .clone();
        next.insert(key, batch)?;
        if next.dirty
            && self
                .ready
                .get(&key)
                .is_some_and(|chunk| chunk.revision == u64::MAX)
        {
            return Err(RuleReject::StaleObservation);
        }
        self.pending.insert(key, next);
        Ok(())
    }
}

impl<'a> AuthorityReadView<'a> {
    pub(super) fn available(&self, key: ChunkKey) -> bool {
        self.acquisition.is_none_or(|book| book.available(key))
    }
    pub(crate) fn with_observation_trace<'b>(
        &'b self,
        trace: &'b RefCell<ObservationTrace>,
    ) -> AuthorityReadView<'b> {
        let mut view = *self;
        view.observation_trace = Some(trace);
        view
    }

    pub(crate) fn mutation_basis(
        &self,
        actor: ActorKey,
        trace: &ObservationTrace,
    ) -> Result<MutationReadBasis, RuleReject> {
        trace.check_capacity()?;
        let record = self.actor(actor).ok_or(RuleReject::StaleObservation)?;
        if record.lifecycle != ActorLifecycle::Active {
            return Err(RuleReject::StaleObservation);
        }
        let environment = self.environment().ok_or(RuleReject::StaleObservation)?;
        Ok(MutationReadBasis {
            actor,
            dimension: record.dimension,
            motion: record.motion,
            look: record.look,
            seed: environment.seed,
            tunables: environment.tunables,
            cells: trace
                .cells
                .iter()
                .map(|((dimension, pos), observed)| (*dimension, *pos, *observed))
                .collect(),
        })
    }
    /// Sparse fixture cells alone do not establish a Ready chunk.
    pub fn ready_chunk(&self, key: ChunkKey) -> bool {
        self.available(key) && self.ready.contains_key(&key)
    }

    pub(crate) fn random_tick_section_mask(
        &self,
        key: ChunkKey,
        snow_precip_active: bool,
        section_can_freeze: impl Fn(usize, i8) -> bool,
    ) -> Option<u32> {
        if !self.available(key) {
            return None;
        }
        self.ready
            .get(&key)
            .map(|chunk| chunk.random_tick_section_mask(snow_precip_active, section_can_freeze))
    }

    pub(crate) fn fire_section_mask(&self, key: ChunkKey) -> Option<u32> {
        if !self.available(key) {
            return None;
        }
        let mut mask = self.ready.get(&key)?.fire_section_mask();
        if let Some(staged) = self.blocks.chunk(key) {
            for ((_, pos), obs) in staged {
                if domain::blocks::block_id(obs.block) == Some(domain::blocks::BlockId::Fire) {
                    let y = pos.y();
                    if (-64..320).contains(&y) {
                        mask |= 1u32 << (((y + 64) >> 4) as u32);
                    }
                }
            }
        }
        Some(mask)
    }

    /// Exact Ready identity including accepted work in this tick. Sparse
    /// observations cannot supply a revision for an unavailable chunk.
    pub fn ready_chunk_revision(&self, key: ChunkKey) -> Option<u64> {
        if !self.available(key) {
            return None;
        }
        let chunk = self.ready.get(&key)?;
        Some(
            chunk.pending_revision(
                self.drops.get(&key).is_some_and(|state| state.dirty)
                    || self
                        .container_chunks
                        .get(&key)
                        .is_some_and(|state| state.dirty),
            ),
        )
    }
    /// Ready-chunk keys in deterministic key order for ring-ordered scans
    /// such as death drops. The set is bounded by chunk-result caps, so
    /// collecting it never scans the world.
    pub fn ready_chunk_keys(&self) -> Vec<ChunkKey> {
        self.ready
            .keys()
            .copied()
            .filter(|key| self.available(*key))
            .collect()
    }
    /// World spawn anchor for death reset teleport when the actor carries no
    /// bed respawn. `None` only on corrupt metadata, which providers refuse.
    pub fn spawn_anchor(&self) -> Option<(Dimension, domain::ChunkPos)> {
        let dimension = Dimension::new(u8::try_from(self.metadata.spawn_dimension).ok()?).ok()?;
        Some((
            dimension,
            domain::ChunkPos::new(self.metadata.spawn_anchor.x, self.metadata.spawn_anchor.z),
        ))
    }
    /// The source height map counts every non-air cell, including transparent blocks.
    pub fn highest_non_air(&self, dimension: Dimension, x: i32, z: i32) -> Option<i32> {
        let key = block_key(dimension, domain::BlockPos::new(x, 0, z));
        if !self.available(key) {
            return None;
        }
        self.ready.get(&key).map(|chunk| chunk.height(x, z))
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn world_time(&self) -> u64 {
        self.world
            .map(|world| world.world_time_ticks())
            .or_else(|| self.environment.map(|environment| environment.world_time))
            .unwrap_or(self.metadata.world_time_ticks)
    }
    pub fn world(&self) -> Option<WorldState> {
        self.world
    }
    pub fn commands(&self) -> &'a [CommandEnvelope] {
        self.commands
    }
    pub fn companion_actions(&self) -> &'a [CompanionActionEnvelope] {
        self.companions
    }
    pub fn interactions(&self) -> &'a [AuthorityInteraction] {
        self.interactions
    }
    pub fn inventory(&self, key: ActorKey) -> Option<&'a InventoryRecord> {
        self.inventories.get(&key)
    }
    pub fn block(&self, dimension: Dimension, pos: domain::BlockPos) -> Option<u16> {
        self.observation(dimension, pos)
            .map(|observed| observed.block)
    }
    pub fn biome(&self, dimension: Dimension, pos: domain::BlockPos) -> Option<domain::BiomeId> {
        if !(-64..320).contains(&pos.y()) {
            return None;
        }
        let key = block_key(dimension, pos);
        if !self.available(key) {
            return None;
        }
        self.ready.get(&key)?.biome(pos)
    }
    #[cfg(test)]
    pub(crate) fn live_collision_block(
        &self,
        dimension: Dimension,
        pos: domain::BlockPos,
    ) -> Option<u16> {
        if self.acquisition.is_some() && !(-64..320).contains(&pos.y()) {
            return Some(0);
        }
        self.observation(dimension, pos)
            .map(|observed| observed.block)
    }
    /// Exact chunk/cell indexing observes this tick's writes before the compact
    /// immutable base. Missing data remains unavailable rather than inferred air.
    pub fn observation(
        &self,
        dimension: Dimension,
        pos: domain::BlockPos,
    ) -> Option<BlockObservation> {
        let observed = self.untracked_observation(dimension, pos);
        if let Some(trace) = self.observation_trace
            && !trace.borrow_mut().record(dimension, pos, observed)
        {
            return None;
        }
        observed
    }

    fn untracked_observation(
        &self,
        dimension: Dimension,
        pos: domain::BlockPos,
    ) -> Option<BlockObservation> {
        if !(-64..320).contains(&pos.y()) {
            return None;
        }
        let key = block_key(dimension, pos);
        if !self.available(key) {
            return None;
        }
        if let Some(observed) = self.blocks.get(&(key, pos)) {
            return Some(*observed);
        }
        let chunk = self.ready.get(&key)?;
        Some(BlockObservation {
            key,
            generation: chunk.generation,
            revision: chunk.revision,
            pos,
            block: chunk.block(pos)?,
        })
    }
    /// Fixture-backed container lookup by exact reference. Real container
    /// records, generation validation and viewer leases belong to the
    /// container provider; this surface only lets a resolver capture the
    /// staged slots of a mined container.
    pub fn container(&self, reference: ContainerRef) -> Option<ContainerRecord> {
        self.world_container(Dimension::OVERWORLD, reference)
    }
    /// Internal simulation keeps the chunk dimension even when wire views cannot.
    pub fn world_container(
        &self,
        dimension: Dimension,
        reference: ContainerRef,
    ) -> Option<ContainerRecord> {
        let key = ChunkKey {
            dimension,
            pos: reference.chunk(),
        };
        if !self.available(key) {
            return None;
        }
        if let Some(chunk) = self.container_chunks.get(&key) {
            return chunk.record(key, reference);
        }
        if dimension == Dimension::OVERWORLD {
            self.containers.get(&reference).cloned()
        } else {
            None
        }
    }

    /// Ready records resolve the actual stored position, slot and generation.
    pub fn container_at(
        &self,
        dimension: Dimension,
        pos: domain::BlockPos,
        kind: domain::ContainerKind,
    ) -> Option<ContainerRecord> {
        let key = block_key(dimension, pos);
        if !self.available(key) {
            return None;
        }
        if let Some(chunk) = self.container_chunks.get(&key) {
            return chunk.at(key, pos, kind);
        }
        let reference = ContainerRef::try_new(key.pos, kind, 0, 1).ok()?;
        self.world_container(dimension, reference)
    }

    /// Fixed array enumeration is bounded independently of total loaded chunks.
    pub fn container_refs(&self, key: ChunkKey) -> Vec<ContainerRef> {
        if !self.available(key) {
            return Vec::new();
        }
        self.container_chunks
            .get(&key)
            .map(|chunk| chunk.references(key))
            .unwrap_or_default()
    }

    /// World block position of a ready container record in the overworld.
    pub fn container_position(&self, reference: ContainerRef) -> Option<domain::BlockPos> {
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: reference.chunk(),
        };
        if !self.available(key) {
            return None;
        }
        self.container_chunks
            .get(&key)
            .and_then(|chunk| chunk.position(key, reference))
    }

    pub(crate) fn overworld_storage_container_positions(&self) -> Vec<domain::BlockPos> {
        let mut positions = Vec::new();
        for (&key, chunk) in self.container_chunks {
            if key.dimension != Dimension::OVERWORLD || !self.available(key) {
                continue;
            }
            for slot in &chunk.chests {
                if slot.active
                    && let Some(pos) =
                        super::super::container_store::decode_block_index(key, slot.block_index)
                {
                    positions.push(pos);
                }
            }
        }
        positions
    }

    /// The context's complete net set is the sole viewer authority this tick.
    pub fn viewer(&self, session: SessionKey) -> Option<ViewLease> {
        self.viewers.get(&session).copied()
    }
    /// Immutable active slots in physical slot order. Fixed inactive generations
    /// stay private to the owner and survive empty active observations.
    pub fn drops(&self, key: ChunkKey) -> &[DropRecord] {
        if !self.available(key) {
            return &[];
        }
        self.drops.get(&key).map(DropState::records).unwrap_or(&[])
    }
    pub(crate) fn drop_publication_values(
        &self,
        key: ChunkKey,
    ) -> impl Iterator<Item = domain::ItemDrop> + '_ {
        self.drops
            .get(&key)
            .filter(|_| self.available(key))
            .into_iter()
            .flat_map(|owner| owner.slots.iter().enumerate())
            .filter_map(move |(index, slot)| {
                if !slot.active {
                    return None;
                }
                let id = domain::DropId::try_new(
                    i32::from(key.dimension.get()),
                    key.pos,
                    index as u8,
                    slot.generation,
                )
                .ok()?;
                let stack = domain::ItemStack::try_new_with_components(
                    slot.stack.item,
                    slot.stack.count,
                    slot.stack.durability,
                    slot.stack.components.clone(),
                )
                .unwrap_or(domain::ItemStack::EMPTY);
                domain::ItemDrop::try_new(domain::ItemDropParts {
                    id,
                    block_index: slot.block_index,
                    stack,
                })
                .ok()
            })
    }
    pub(crate) fn drop_rehearsal(&self) -> DropRehearsal<'a> {
        DropRehearsal {
            acquisition: self.acquisition,
            drops: self.drops,
            ready: self.ready,
            pending: BTreeMap::new(),
        }
    }
    /// Rehearse the entire output on one fixed slot copy; commit must recheck it.
    pub fn check_drop_batch(&self, batch: &DropBatch) -> Result<(), RuleReject> {
        self.drop_rehearsal().try_insert(batch)
    }
    /// Immutable staged projectile records; providers cannot bypass compare-and-replace.
    pub fn projectiles(&self) -> &'a [ProjectileRecord] {
        self.projectiles
    }
    /// Immutable staged falling-block records; providers cannot bypass compare-and-replace.
    pub fn falling_blocks(&self) -> &'a [FallingBlockRecord] {
        self.falling_blocks
    }
    /// Immutable staged primed-TNT records; providers cannot bypass compare-and-replace.
    pub fn primed_tnts(&self) -> &'a [PrimedTntRecord] {
        self.primed_tnts
    }
    /// Ordered hit intents retained until the damage settlement phase.
    pub fn damage_intents(&self) -> &'a [DamageIntent] {
        self.damage_intents
    }
    pub fn actors(&self) -> &'a [ActorRecord] {
        self.actors
    }
    /// The single online-player roster every per-tick consumer counts: Active
    /// player actors in the live resident set, in physical slot order.
    /// Retirement removes the player's resident actor in the same call, so a
    /// retired session never appears here and the roster never exceeds the
    /// live session count.
    pub fn online_players(&self) -> impl Iterator<Item = &'a ActorRecord> + 'a {
        self.actors.iter().filter(|actor| {
            matches!(actor.key, ActorKey::Player(_)) && actor.lifecycle == ActorLifecycle::Active
        })
    }
    pub fn actor(&self, key: ActorKey) -> Option<&'a ActorRecord> {
        self.actors.iter().find(|actor| actor.key == key)
    }
    /// Provider-staged per-actor runtime record, if any. The motion provider
    /// is the single writer of the held-controls lane; every other lane
    /// belongs to its own provider and the serial reducer merges per field.
    pub fn runtime(&self, key: ActorKey) -> Option<&'a ActorRuntime> {
        self.runtimes.get(&key)
    }
    /// Provider-staged mining progress of one actor, if any. The mining
    /// provider is the single writer through the `Mining` effect; progress is
    /// transient tick state and never a save record.
    pub fn mining(&self, key: ActorKey) -> Option<&'a MiningProgress> {
        self.mining.get(&key)
    }
    pub fn mining_mode(&self, actor: ActorKey) -> domain::mining::MiningMode {
        match actor {
            ActorKey::Player(session) => {
                self.mining_modes.get(&session).copied().unwrap_or_default()
            }
            _ => domain::mining::MiningMode::Survival,
        }
    }
    /// Pre-motion pose snapshotted at construction, if this actor was loaded
    /// then. Motion providers overwrite the live record in place, so only
    /// this snapshot names the step-start pose a post-step pass may compare
    /// against.
    pub fn pre_step_motion(&self, key: ActorKey) -> Option<MotionState> {
        self.pre_step.get(&key).copied()
    }
    pub fn environment(&self) -> Option<&'a EnvironmentState> {
        self.environment
    }
}
