use super::*;

impl<'a> TickContext<'a> {
    /// Production tick context. The serial reducer owns the only call; the
    /// frozen tick inputs (mailbox batch, companion feed, environment
    /// snapshot) arrive through the narrow ports below, never through this
    /// constructor.
    pub(crate) fn for_tick(authority: &'a mut AuthorityState, budget: TickBudget) -> Self {
        let mut context = Self::from_parts(authority, budget);
        // The exclusive authority borrow prevents observers from reading an
        // incomplete resident set while providers own and mutate these maps.
        let residents = std::mem::take(&mut context.authority.residents);
        context.authority.tick_running = true;
        // Promote pending trusted-observer centers at the tick boundary (Go Step).
        context.authority.apply_trusted_observer_centers();
        #[cfg(test)]
        crate::core::source_player_restore::SETTLED_FOOTPRINTS
            .with(|seen| seen.borrow_mut().clear());
        context.resident_loan = Some(residents.sleep_record.is_some());
        context.actors = residents.actors;
        context.player_slots = residents.player_slots;
        context.runtimes = residents.runtimes;
        context.inventories = residents.inventories;
        context.mining = residents.mining;
        context.projectiles = residents.projectiles;
        context.environment = residents.environment;
        context.sleeping = residents.sleeping;
        context.blocks = residents.blocks;
        context.ready = residents.ready;
        context.drops = residents.drops;
        context.containers = residents.containers;
        context.container_chunks = residents.container_chunks;
        context.dirty_chunks = residents.dirty_chunks;
        if let Some(record) = residents.sleep_record {
            context.sleep_record = record;
        }
        for actor in &context.actors {
            context.pre_step.insert(actor.key, actor.motion);
        }
        context
    }

    /// Freezes the tick-start climate snapshot every provider consumes.
    /// Metadata seeds the first snapshot; later ticks retain committed climate
    /// progression and sleep display offsets. Only the executing tick
    /// refreshes at this boundary, before any provider runs; committed
    /// checked tunables survive the freeze and the metadata fallback alone
    /// seeds source defaults. The providers share that frozen record without
    /// durability reads.
    pub(crate) fn freeze_environment(&mut self, tick: u64) {
        let mut frozen = self.environment.clone().unwrap_or_else(|| {
            self.authority
                .initial_environment(RuleTunables::source_defaults())
        });
        frozen.next_tick = tick;
        self.environment = Some(frozen);
    }

    pub fn from_fixture(
        authority: &'a mut AuthorityState,
        initial: &FixtureState,
        budget: TickBudget,
    ) -> Self {
        let mut context = Self::from_parts(authority, budget);
        context.world = Some(initial.world);
        for (key, generation, revision, chunk) in &initial.chunks {
            context.preload_ready_chunk(
                ReadyChunk::try_new(*key, *generation, *revision, chunk.clone())
                    .expect("fixture chunks must satisfy the storage contract"),
            );
        }
        for record in &initial.containers {
            context.preload_container(record.clone());
        }
        for record in &initial.drops {
            context.preload_drop(record.clone());
        }
        context.actors = initial.actors.clone();
        context.projectiles = initial.projectiles.clone();
        context.runtimes.extend(
            initial
                .runtime
                .iter()
                .cloned()
                .map(|record| (record.key, record)),
        );
        // The fixture's initial actors are the pre-motion poses, so the
        // snapshot taken here is pre-step by the same construction rule.
        for actor in &context.actors {
            context.pre_step.insert(actor.key, actor.motion);
        }
        context
            .inventories
            .extend(initial.inventories.iter().cloned());
        context
    }

    pub(super) fn from_parts(authority: &'a mut AuthorityState, budget: TickBudget) -> Self {
        let viewers = authority.views.clone();
        Self {
            authority,
            resident_loan: None,
            sleep_record_touched: false,
            dirty_chunks: BTreeSet::new(),
            inventories: BTreeMap::new(),
            blocks: ChunkBlockObservations::new(),
            changed: BTreeMap::new(),
            ready: BTreeMap::new(),
            containers: BTreeMap::new(),
            container_chunks: BTreeMap::new(),
            viewers,
            drops: BTreeMap::new(),
            world: None,
            commands: Vec::new(),
            companions: Vec::new(),
            interactions: Vec::new(),
            actors: Vec::new(),
            player_slots: BTreeMap::new(),
            runtimes: BTreeMap::new(),
            mining: BTreeMap::new(),
            environment: None,
            sleep_record: SleepState::try_new(Vec::new(), 0, None)
                .expect("an empty sleep record satisfies the bed ceiling"),
            sleeping: BTreeSet::new(),
            budget,
            spent_commands: 0,
            spent_fluid: [0, 0],
            spent_rescan: [0, 0],
            spent_farmland_checks: 0,
            spent_farmland_reads: 0,
            spent_effects: 0,
            spent_snapshot_chunks: 0,
            spent_snapshot_bytes: 0,
            events: Vec::new(),
            command_rejections: None,
            projectiles: Vec::new(),
            damage_intents: Vec::new(),
            deferred: DeferredCommands::default(),
            resync_lane: Vec::new(),
            source_publication_inputs: None,
            quiet_passive_removals: BTreeSet::new(),
            passive_snow_owned: [None; PASSIVE_SNOW_OWNED_SLOTS],
            charges: Vec::new(),
            suppressed_mining: BTreeSet::new(),
            pre_step: BTreeMap::new(),
            inventory_publication_dirty: BTreeSet::new(),
            crafting_publication_dirty: BTreeSet::new(),
            source_completion_wants: None,
            source_generation_keys: Vec::new(),
        }
    }
}
