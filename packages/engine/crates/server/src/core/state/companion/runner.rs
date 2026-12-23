use super::*;

impl AuthorityState {
    /// Advances every running companion task by one runner pass at a
    /// tick boundary: delivered path outcomes are applied first, then
    /// expiry, then step movement or interaction, in the Go tick order.
    /// Movement, mining and placement actions and path searches are
    /// returned as effects; the runtime runs the searches and hands their
    /// outcomes back no earlier than the next pass, so a search never
    /// moves a companion in the tick that issued it. Terminal effects finish through the existing
    /// finish path, which clears only the current task slot.
    pub fn advance_companion_runners(
        &mut self,
        delivered: Vec<CompanionPathOutcome>,
    ) -> Result<CompanionRunnerOutput, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        struct RunnerSnapshot {
            id: CompanionId,
            generation: u64,
            dimension: Dimension,
            steps: Vec<PlanStep>,
            position: [f32; 3],
            velocity: [f32; 3],
            on_ground: bool,
            follow: FollowObservation,
            current_revisions: Vec<(domain::ChunkPos, u64)>,
            stored: (usize, u64),
            interaction: InteractionObservation,
        }
        struct PendingGrid {
            companion: CompanionId,
            generation: u64,
            dimension: Dimension,
            start: BlockPos,
            goal: BlockPos,
        }
        let (world_time, snapshots): (u64, Vec<RunnerSnapshot>) = {
            let view = self.settled_read()?;
            let mut ids: Vec<CompanionId> = view
                .actors()
                .iter()
                .filter_map(|actor| match actor.key {
                    ActorKey::Companion(id) if actor.lifecycle == ActorLifecycle::Active => {
                        Some(id)
                    }
                    _ => None,
                })
                .collect();
            ids.sort_by_key(|id| id.bytes());
            ids.dedup();
            let mut snapshots = Vec::new();
            for id in ids {
                let Some(current) = self.companion.chat.current_task(id) else {
                    continue;
                };
                if current.phase != super::super::super::companion_chat::CompanionChatPhase::Running
                {
                    continue;
                }
                let generation = current.generation;
                let Some(actor) = view.actor(ActorKey::Companion(id)) else {
                    continue;
                };
                let dimension = actor.dimension;
                let position = actor.motion.position().get();
                let velocity = actor.motion.velocity().get();
                let on_ground = actor.motion.on_ground();
                let stored_task = self
                    .residents
                    .runtimes
                    .get(&ActorKey::Companion(id))
                    .and_then(|runtime| match &runtime.aux {
                        ActorAux::Companion { task, .. } => Some(task),
                        _ => None,
                    });
                let steps: Vec<PlanStep> = match &current.plan {
                    Some(plan) => plan.steps.clone(),
                    None => stored_task.map(Self::stored_plan_steps).unwrap_or_default(),
                };
                if steps.is_empty() {
                    continue;
                }
                let stored = stored_task
                    .map(|task| {
                        (
                            usize::try_from(task.step_index.max(0)).unwrap_or(0),
                            task.deadline_ticks,
                        )
                    })
                    .unwrap_or((0, 0));
                let step_index = self
                    .companion
                    .runners
                    .get(&id)
                    .map_or(stored.0, TaskRunner::step_index);
                let follow = match steps.get(step_index) {
                    Some(PlanStep::Follow { player_id }) => {
                        let target = view.online_players().find_map(|player| {
                            let ActorKey::Player(session) = player.key else {
                                return None;
                            };
                            let record = self.sessions.get(&session)?;
                            (record.player_id == *player_id)
                                .then(|| (player.motion.position().get(), player.dimension))
                        });
                        match target {
                            Some((target_position, target_dimension))
                                if target_dimension == dimension =>
                            {
                                FollowObservation::Online {
                                    position: target_position,
                                }
                            }
                            Some(_) => FollowObservation::Away { offline: false },
                            None => FollowObservation::Away { offline: true },
                        }
                    }
                    _ => FollowObservation::NotFollow,
                };
                // Current revisions of the 3x3 chunk window around the
                // companion, for carried-path revalidation; a chunk
                // that is not Ready is simply absent and fails closed.
                let center_chunk = domain::ChunkPos::new(
                    (position[0].floor() as i32).div_euclid(16),
                    (position[2].floor() as i32).div_euclid(16),
                );
                let mut current_revisions = Vec::with_capacity(9);
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        let chunk =
                            domain::ChunkPos::new(center_chunk.x() + dx, center_chunk.z() + dz);
                        let key = ChunkKey {
                            dimension,
                            pos: chunk,
                        };
                        if let Some(revision) = view.ready_chunk_revision(key) {
                            current_revisions.push((chunk, revision));
                        }
                    }
                }
                let interaction = match steps.get(step_index) {
                    Some(step @ (PlanStep::Mine { .. } | PlanStep::Place { .. })) => {
                        Self::interaction_observation(&view, id, dimension, center_chunk, step)
                    }
                    _ => InteractionObservation::default(),
                };
                snapshots.push(RunnerSnapshot {
                    id,
                    generation,
                    dimension,
                    steps,
                    position,
                    velocity,
                    on_ground,
                    follow,
                    current_revisions,
                    stored,
                    interaction,
                });
            }
            (view.world_time(), snapshots)
        };
        let tick = self.next_tick;
        let mut output = CompanionRunnerOutput::default();
        let mut pending_grids: Vec<PendingGrid> = Vec::new();
        for snapshot in snapshots {
            let id = snapshot.id;
            let generation = snapshot.generation;
            self.companion.runners.entry(id).or_insert_with(|| {
                TaskRunner::restored(generation, snapshot.stored.0, snapshot.stored.1)
            });
            let mut finished = false;
            for outcome in delivered.iter().filter(|outcome| outcome.companion == id) {
                let effects = self
                    .companion
                    .runners
                    .get_mut(&id)
                    .expect("runner present")
                    .on_path_outcome(tick, outcome.generation, outcome.outcome.clone());
                for effect in effects {
                    if let RunnerEffect::Finish(state) = effect {
                        self.finish_companion_chat_task(id, generation, state)?;
                        finished = true;
                    }
                }
                if finished {
                    break;
                }
            }
            if finished {
                continue;
            }
            let effects = self
                .companion
                .runners
                .get_mut(&id)
                .expect("runner present")
                .on_tick(
                    &snapshot.steps,
                    &RunnerTick {
                        tick,
                        world_time,
                        position: snapshot.position,
                        velocity: snapshot.velocity,
                        on_ground: snapshot.on_ground,
                        follow: snapshot.follow,
                        current_revisions: snapshot.current_revisions,
                        interaction: snapshot.interaction,
                    },
                );
            for effect in effects {
                match effect {
                    RunnerEffect::RequestPath { goal, .. } => {
                        pending_grids.push(PendingGrid {
                            companion: id,
                            generation,
                            dimension: snapshot.dimension,
                            start: super::super::super::companion_runner::standing_cell(
                                snapshot.position,
                            ),
                            goal,
                        });
                    }
                    RunnerEffect::Move(action) | RunnerEffect::Interact(action) => {
                        output.actions.push((id, action));
                    }
                    RunnerEffect::StepProgress { step_index } => {
                        if let Some(runtime) =
                            self.residents.runtimes.get_mut(&ActorKey::Companion(id))
                            && let ActorAux::Companion { task, .. } = &mut runtime.aux
                        {
                            task.step_index = i32::try_from(step_index).unwrap_or(i32::MAX);
                        }
                        let companion = self
                            .companion
                            .chat
                            .speaker(id)
                            .expect("configured companion has a speaker");
                        let (player_id, player_name, command) = {
                            let current = self
                                .companion
                                .chat
                                .current_task(id)
                                .expect("running task present on step progress");
                            (
                                current.issuer.player_id,
                                current.issuer.player_name.clone(),
                                current.command.clone(),
                            )
                        };
                        self.companion
                            .chat
                            .push_decided(DecidedChatFact::broadcast(
                                player_id,
                                player_name,
                                ChatBody::Task {
                                    companion,
                                    command,
                                    state: TaskState::Progress,
                                },
                            ))?;
                    }
                    RunnerEffect::Finish(state) => {
                        self.finish_companion_chat_task(id, generation, state)?;
                        break;
                    }
                }
            }
        }
        if !pending_grids.is_empty() {
            let mut deferred = Vec::new();
            {
                let view = self.settled_read()?;
                for req in pending_grids {
                    match super::super::super::companion_runner::build_path_grid(
                        &view,
                        req.dimension,
                        req.start,
                    ) {
                        Some(grid) => output.path_requests.push(CompanionPathRequest {
                            companion: req.companion,
                            generation: req.generation,
                            start: req.start,
                            goal: req.goal,
                            grid,
                        }),
                        None => deferred.push(req.companion),
                    }
                }
            }
            for companion in deferred {
                if let Some(runner) = self.companion.runners.get_mut(&companion) {
                    runner.defer_outstanding();
                }
            }
        }
        Ok(output)
    }

    /// Settled observations for a companion's current mine or place step.
    ///
    /// Every read is bounded: the approach goal inspects at most 36 cells
    /// of the companion's 3x3 chunk window, and the remaining fields read
    /// the target cell, the mining progress and the inventory once. Cells
    /// above or below the world read as air, as the Go chunk view does;
    /// cells in a chunk outside the window or not Ready are unreadable.
    pub(in super::super) fn interaction_observation(
        view: &AuthorityReadView<'_>,
        id: CompanionId,
        dimension: Dimension,
        center_chunk: domain::ChunkPos,
        step: &PlanStep,
    ) -> InteractionObservation {
        let (target, place_block) = match *step {
            PlanStep::Mine { x, y, z } => (BlockPos::new(x, y, z), None),
            PlanStep::Place { x, y, z, block } => (
                BlockPos::new(x, y, z),
                Some(super::super::super::companion_runner::plan_block_id(block)),
            ),
            PlanStep::GoTo { .. } | PlanStep::Follow { .. } => {
                return InteractionObservation::default();
            }
        };
        let key = ActorKey::Companion(id);
        let window_block = |cell: BlockPos| -> Option<u16> {
            if !(-64..320).contains(&cell.y()) {
                return Some(0);
            }
            let chunk = domain::ChunkPos::new(cell.x().div_euclid(16), cell.z().div_euclid(16));
            if (chunk.x() - center_chunk.x()).abs() > 1 || (chunk.z() - center_chunk.z()).abs() > 1
            {
                return None;
            }
            view.ready_chunk_revision(ChunkKey {
                dimension,
                pos: chunk,
            })?;
            view.observation(dimension, cell)
                .map(|observed| observed.block)
        };
        let approach_goal =
            super::super::super::companion_runner::interaction_goal(target, window_block);
        let target_block = view
            .observation(dimension, target)
            .map(|observed| observed.block);
        let mining = view
            .mining(key)
            .filter(|progress| progress.dimension == dimension)
            .and_then(|progress| match progress.state {
                super::super::super::contracts::MiningEntry::Active {
                    target,
                    observed_block,
                    progress,
                    ..
                } => Some(MiningObservation {
                    target,
                    observed_block,
                    progress,
                }),
                super::super::super::contracts::MiningEntry::Cooldown { .. } => None,
            });
        let mining_completed = view.runtime(key).is_some_and(|runtime| {
            matches!(
                &runtime.aux,
                super::super::super::contracts::ActorAux::Companion {
                    completed_mine: Some(completed),
                    ..
                } if completed.dimension == dimension
                    && completed.target == target
                    && completed.tick.checked_add(1) == Some(view.tick())
            )
        });
        let capacity_exceeded = mining.is_some_and(|progress| {
            progress.target == target
                && progress.progress >= 1.0
                && matches!(
                    super::super::super::mutation::resolve_companion_mine(id, target, view),
                    Err(RuleReject::Wire(RejectReason::HotbarFull))
                )
        });
        let holds_item = place_block
            .and_then(super::super::super::mutation::companion_placeable_block)
            .zip(view.inventory(key))
            .is_some_and(|(item, inventory)| {
                inventory
                    .slots
                    .iter()
                    .any(|slot| slot.item == item && slot.count > 0)
            });
        let tunables = view.environment().map(|environment| environment.tunables);
        InteractionObservation {
            approach_goal,
            target_block,
            mining,
            mining_completed,
            capacity_exceeded,
            holds_item,
            eye_height: tunables.map_or(0.0, |tunables| tunables.eye_height()),
            reach: tunables.map_or(0.0, |tunables| tunables.interaction_reach()),
        }
    }
}
