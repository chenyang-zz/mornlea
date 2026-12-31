use super::*;

impl<'a> TickContext<'a> {
    pub(crate) fn for_tick(authority: &'a mut AuthorityState, budget: TickBudget) -> Self {
        let mut context = Self::from_parts(authority, budget);
        let residents = std::mem::take(&mut context.authority.residents);
        context.authority.tick_running = true;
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
        context.falling_blocks = residents.falling_blocks;
        context.primed_tnts = residents.primed_tnts;
        context.environment = residents.environment;
        context.sleeping = residents.sleeping;
        context.mining_modes = residents.mining_modes;
        context.blocks = residents.blocks;
        context.ready = residents.ready;
        context.light = residents.light;
        context.drops = residents.drops;
        context.containers = residents.containers;
        context.container_chunks = residents.container_chunks;
        context.dirty_chunks = residents.dirty_chunks;
        context.support_queue = residents.support_queue;
        context.composter_ready = residents.composter_ready;
        if let Some(record) = residents.sleep_record {
            context.sleep_record = record;
        }
        for actor in &context.actors {
            context.pre_step.insert(actor.key, actor.motion);
        }
        context
    }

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
        let mut installed = Vec::with_capacity(initial.chunks.len());
        for (key, generation, revision, chunk) in &initial.chunks {
            let loaded = context.preload_ready_chunk_unlit(
                ReadyChunk::try_new(*key, *generation, *revision, chunk.clone())
                    .expect("fixture chunks must satisfy the storage contract"),
            );
            installed.push(loaded);
        }
        context.light.on_chunks_installed(
            &context.ready,
            &installed,
            &mut context.authority.light_scratch,
        );
        for record in &initial.containers {
            context.preload_container(record.clone());
        }
        for record in &initial.drops {
            context.preload_drop(record.clone());
        }
        context.actors = initial.actors.clone();
        for index in 0..context.actors.len() {
            let key = context.actors[index].key;
            context.index_player_actor(key, index);
        }
        context.projectiles = initial.projectiles.clone();
        context.runtimes.extend(
            initial
                .runtime
                .iter()
                .cloned()
                .map(|record| (record.key, record)),
        );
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
            support_queue: SupportQueue::default(),
            composter_ready: BTreeMap::new(),
            ready: BTreeMap::new(),
            light: ServerLightField::default(),
            pending_light_edits: Vec::new(),
            containers: BTreeMap::new(),
            container_chunks: BTreeMap::new(),
            viewers,
            drops: BTreeMap::new(),
            world: None,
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
            mining_modes: BTreeMap::new(),
            budget,
            spent: TickUsage::default(),
            outcome: TickOutcome::default(),
            events: Vec::new(),
            command_rejections: None,
            projectiles: Vec::new(),
            falling_blocks: Vec::new(),
            primed_tnts: Vec::new(),
            damage_intents: Vec::new(),
            deferred: DeferredCommands::default(),
            passive_snow_owned: [None; PASSIVE_SNOW_OWNED_SLOTS],
            charges: Vec::new(),
            landings: BTreeMap::new(),
            damaged_players: BTreeSet::new(),
            suppressed_mining: BTreeSet::new(),
            pre_step: BTreeMap::new(),
            source_completion_wants: None,
            source_generation_keys: Vec::new(),
        }
    }
}
