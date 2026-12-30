use super::*;

#[derive(Default)]
pub(super) struct CompoundUndo {
    inventories: BTreeMap<ActorKey, Option<InventoryRecord>>,
    blocks: BTreeMap<(ChunkKey, domain::BlockPos), Option<BlockObservation>>,
    changed: BTreeMap<(ChunkKey, u32), Option<BlockObservation>>,
    ready: BTreeMap<ChunkKey, Option<ReadyChunk>>,
    containers: BTreeMap<ContainerRef, Option<ContainerRecord>>,
    viewers: BTreeMap<SessionKey, Option<ViewLease>>,
    runtimes: BTreeMap<ActorKey, Option<ActorRuntime>>,
    mining: BTreeMap<ActorKey, Option<MiningProgress>>,
    player_slots: BTreeMap<SessionKey, Option<usize>>,
    dirty_chunks: BTreeMap<ChunkKey, bool>,
    actors_len: usize,
    actors: BTreeMap<ActorKey, Option<(usize, ActorRecord)>>,
    world: Option<Option<WorldState>>,
    environment: Option<Option<EnvironmentState>>,
    sleep: Option<(SleepState, bool)>,
    projectiles: Option<Vec<ProjectileRecord>>,
    falling_blocks: Option<Vec<FallingBlockRecord>>,
    primed_tnts: Option<Vec<PrimedTntRecord>>,
    damage_len: Option<usize>,
    pending_light_edits_len: usize,
}

impl CompoundUndo {
    pub(super) fn capture(context: &TickContext<'_>, parts: &[RuleEffect]) -> Self {
        let mut undo = Self {
            actors_len: context.actors.len(),
            pending_light_edits_len: context.pending_light_edits.len(),
            ..Self::default()
        };
        for part in parts {
            match part {
                RuleEffect::Actor(record) => {
                    undo.actors.entry(record.key).or_insert_with(|| {
                        context
                            .actors
                            .iter()
                            .enumerate()
                            .find(|(_, actor)| actor.key == record.key)
                            .map(|(index, actor)| (index, actor.clone()))
                    });
                    if let ActorKey::Player(session) = record.key {
                        undo.player_slots
                            .entry(session)
                            .or_insert_with(|| context.player_slots.get(&session).copied());
                    }
                }
                RuleEffect::Runtime(record) => {
                    undo.runtimes
                        .entry(record.key)
                        .or_insert_with(|| context.runtimes.get(&record.key).cloned());
                }
                RuleEffect::Mining { actor, .. } => {
                    undo.mining
                        .entry(*actor)
                        .or_insert_with(|| context.mining.get(actor).cloned());
                }
                RuleEffect::Inventory(patch) => undo.capture_inventory(context, patch.actor),
                RuleEffect::Container { after, .. } => {
                    undo.capture_container(context, Dimension::OVERWORLD, after.reference)
                }
                RuleEffect::WorldContainer {
                    dimension, after, ..
                } => undo.capture_container(context, *dimension, after.reference),
                RuleEffect::Viewer { session, .. } => {
                    undo.viewers
                        .entry(*session)
                        .or_insert_with(|| context.viewers.get(session).copied());
                }
                RuleEffect::World(_) => {
                    undo.world.get_or_insert(context.world);
                }
                RuleEffect::Blocks(txn) => {
                    if let Some(patch) = &txn.inventory {
                        undo.capture_inventory(context, patch.actor);
                    }
                    for capture in &txn.containers {
                        if capture.key.dimension == Dimension::OVERWORLD
                            && !context.container_chunks.contains_key(&capture.key)
                        {
                            undo.containers
                                .entry(capture.record.reference)
                                .or_insert_with(|| {
                                    context.containers.get(&capture.record.reference).cloned()
                                });
                        }
                    }
                    for write in &txn.writes {
                        if write.replacement == write.observed.block {
                            continue;
                        }
                        let key = write.observed.key;
                        let cell = (key, write.observed.pos);
                        let changed = (key, domain::chunk_block_index(write.observed.pos));
                        undo.blocks
                            .entry(cell)
                            .or_insert_with(|| context.blocks.get(&cell).copied());
                        undo.changed
                            .entry(changed)
                            .or_insert_with(|| context.changed.get(&changed).copied());
                        undo.ready
                            .entry(key)
                            .or_insert_with(|| context.ready.get(&key).cloned());
                        undo.dirty_chunks
                            .entry(key)
                            .or_insert_with(|| context.dirty_chunks.contains(&key));
                    }
                }
                RuleEffect::Damage(_) => {
                    undo.damage_len.get_or_insert(context.damage_intents.len());
                }
                RuleEffect::Projectile { .. } => {
                    undo.projectiles
                        .get_or_insert_with(|| context.projectiles.clone());
                }
                RuleEffect::FallingBlock { .. } => {
                    undo.falling_blocks
                        .get_or_insert_with(|| context.falling_blocks.clone());
                }
                RuleEffect::PrimedTnt { .. } => {
                    undo.primed_tnts
                        .get_or_insert_with(|| context.primed_tnts.clone());
                }
                RuleEffect::Environment(_) => {
                    undo.environment
                        .get_or_insert_with(|| context.environment.clone());
                }
                RuleEffect::Sleep(_) => {
                    undo.sleep.get_or_insert_with(|| {
                        (context.sleep_record.clone(), context.sleep_record_touched)
                    });
                }
                RuleEffect::Drops(_) | RuleEffect::DropPatch { .. } | RuleEffect::Work(_) => {}
                RuleEffect::Compound(_) => unreachable!("compound shape checked before capture"),
            }
        }
        undo
    }

    fn capture_inventory(&mut self, context: &TickContext<'_>, actor: ActorKey) {
        self.inventories
            .entry(actor)
            .or_insert_with(|| context.inventories.get(&actor).cloned());
    }

    fn capture_container(
        &mut self,
        context: &TickContext<'_>,
        dimension: Dimension,
        reference: ContainerRef,
    ) {
        let key = ChunkKey {
            dimension,
            pos: reference.chunk(),
        };
        if dimension == Dimension::OVERWORLD && !context.container_chunks.contains_key(&key) {
            self.containers
                .entry(reference)
                .or_insert_with(|| context.containers.get(&reference).cloned());
        }
    }

    pub(super) fn restore(self, context: &mut TickContext<'_>) {
        restore_preimages(&mut context.inventories, self.inventories);
        for (cell, original) in self.blocks {
            if let Some(original) = original {
                context.blocks.insert(cell, original);
            } else {
                context.blocks.remove(&cell);
            }
        }
        restore_preimages(&mut context.changed, self.changed);
        restore_preimages(&mut context.ready, self.ready);
        restore_preimages(&mut context.containers, self.containers);
        restore_preimages(&mut context.viewers, self.viewers);
        restore_preimages(&mut context.runtimes, self.runtimes);
        restore_preimages(&mut context.mining, self.mining);
        context.actors.truncate(self.actors_len);
        for (index, record) in self.actors.into_values().flatten() {
            context.actors[index] = record;
        }
        restore_preimages(&mut context.player_slots, self.player_slots);
        for (key, dirty) in self.dirty_chunks {
            if dirty {
                context.dirty_chunks.insert(key);
            } else {
                context.dirty_chunks.remove(&key);
            }
        }
        if let Some(world) = self.world {
            context.world = world;
        }
        if let Some(environment) = self.environment {
            context.environment = environment;
        }
        if let Some((record, touched)) = self.sleep {
            context.sleep_record = record;
            context.sleep_record_touched = touched;
        }
        if let Some(projectiles) = self.projectiles {
            context.projectiles = projectiles;
        }
        if let Some(falling_blocks) = self.falling_blocks {
            context.falling_blocks = falling_blocks;
        }
        if let Some(primed_tnts) = self.primed_tnts {
            context.primed_tnts = primed_tnts;
        }
        if let Some(length) = self.damage_len {
            context.damage_intents.truncate(length);
        }
        context
            .pending_light_edits
            .truncate(self.pending_light_edits_len);
    }
}

fn restore_preimages<K: Ord, V>(target: &mut BTreeMap<K, V>, preimages: BTreeMap<K, Option<V>>) {
    for (key, value) in preimages {
        if let Some(value) = value {
            target.insert(key, value);
        } else {
            target.remove(&key);
        }
    }
}
