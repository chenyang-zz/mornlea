use super::*;
use crate::core::actor_placement::{
    RestoreCandidate, SpawnColumn, body_space, fits_world_height, scan_spawn_column,
};
use crate::rules::slash_commands::{SlashOutcome, dimension_label};

type OriginTransientInventory = (
    InventoryRecord,
    InventoryRecord,
    Option<(ChunkKey, DropState)>,
);

enum TravelRequest {
    SwitchDimension(Dimension),
    Teleport {
        explicit_dimension: Option<Dimension>,
        position: FiniteVec3,
    },
}

enum TravelPlan {
    Immediate {
        dimension: Dimension,
        position: FiniteVec3,
        on_ground: bool,
        reply: String,
    },
    PendingRestore {
        dimension: Dimension,
        candidate: Option<RestoreCandidate>,
        reply: String,
    },
    Refused(&'static str),
}

fn difficulty_label(difficulty: crate::rules::player_survival::SurvivalDifficulty) -> &'static str {
    use crate::rules::player_survival::SurvivalDifficulty;
    match difficulty {
        SurvivalDifficulty::Peaceful => "peaceful",
        SurvivalDifficulty::Easy => "easy",
        SurvivalDifficulty::Normal => "normal",
        SurvivalDifficulty::Hard => "hard",
    }
}

impl AuthorityState {
    pub(super) fn execute_slash_command(
        &mut self,
        session: SessionKey,
        player_id: PlayerId,
        raw: &str,
    ) -> crate::rules::slash_commands::SlashOutcome {
        use crate::rules::slash_commands::{
            HELP_TEXT, SlashCommand, WEATHER_COMMAND_DURATION_TICKS, day_phase_offset_for,
            display_time, item_label, parse_slash_command,
        };
        let command = match parse_slash_command(raw) {
            Ok(command) => command,
            Err(message) => return SlashOutcome::reply(message),
        };
        if command.clone().requires_operator() && !self.is_operator(player_id) {
            return SlashOutcome::reply("Permission denied: operator privileges required.");
        }
        if command.clone().requires_alive_actor()
            && self
                .residents
                .actors
                .iter()
                .find(|a| a.key == ActorKey::Player(session))
                .is_some_and(|a| a.lifecycle == ActorLifecycle::Dead || a.survival.health() == 0)
        {
            return SlashOutcome::reply("Cannot use this command while dead.");
        }
        match command {
            SlashCommand::Help => SlashOutcome::reply(HELP_TEXT),
            SlashCommand::TimeSet(ticks) => {
                let initial = self.initial_environment(RuleTunables::source_defaults());
                let env = self.residents.environment.get_or_insert(initial);
                env.day_phase_offset =
                    day_phase_offset_for(env.world_time, env.season_offset, ticks);
                SlashOutcome::broadcast(format!("Time set to {ticks}."))
            }
            SlashCommand::TimeQuery => {
                let env =
                    self.residents.environment.clone().unwrap_or_else(|| {
                        self.initial_environment(RuleTunables::source_defaults())
                    });
                let phase = display_time(env.world_time, env.day_phase_offset, env.season_offset);
                SlashOutcome::reply(format!("Time is {phase} (world_time={}).", env.world_time))
            }
            SlashCommand::Weather(weather) => {
                let initial = self.initial_environment(RuleTunables::source_defaults());
                let env = self.residents.environment.get_or_insert(initial);
                env.weather = weather;
                env.weather_remaining = WEATHER_COMMAND_DURATION_TICKS;
                let label = match weather {
                    Weather::Clear => "clear",
                    Weather::Rain => "rain",
                    Weather::Thunder => "thunder",
                };
                SlashOutcome::broadcast(format!("Weather set to {label}."))
            }
            SlashCommand::DifficultyQuery => {
                let wire = self
                    .residents
                    .environment
                    .as_ref()
                    .map(|env| env.difficulty)
                    .unwrap_or_else(|| {
                        self.initial_environment(RuleTunables::source_defaults())
                            .difficulty
                    });
                let difficulty = crate::rules::player_survival::SurvivalDifficulty::from_wire(wire)
                    .unwrap_or(crate::rules::player_survival::SurvivalDifficulty::Normal);
                SlashOutcome::reply(format!("Difficulty is {}.", difficulty_label(difficulty)))
            }
            SlashCommand::Difficulty(difficulty) => {
                let initial = self.initial_environment(RuleTunables::source_defaults());
                let env = self.residents.environment.get_or_insert(initial);
                env.difficulty = difficulty.to_wire();
                self.metadata.difficulty = difficulty.to_wire();
                SlashOutcome::broadcast(format!(
                    "Difficulty set to {}.",
                    difficulty_label(difficulty)
                ))
            }
            SlashCommand::DimensionQuery => {
                let actor_key = ActorKey::Player(session);
                let Some(actor) = self.residents.actors.iter().find(|a| a.key == actor_key) else {
                    return SlashOutcome::reply("Player actor unavailable.");
                };
                SlashOutcome::reply(format!(
                    "Dimension is {}.",
                    dimension_label(actor.dimension)
                ))
            }
            SlashCommand::DimensionSwitch(target_dim) => {
                self.travel_player(session, TravelRequest::SwitchDimension(target_dim))
            }
            SlashCommand::Give(stack) => {
                let actor = ActorKey::Player(session);
                let Some(inv) = self.residents.inventories.get_mut(&actor) else {
                    return SlashOutcome::reply("Player inventory unavailable.");
                };
                let count = stack.count;
                let item = stack.item;
                let (slots, leftover) =
                    crate::rules::menu::transfer::insert_into_inventory(inv.slots.clone(), stack);
                let granted = count.saturating_sub(leftover.count);
                if granted == 0 {
                    return SlashOutcome::reply("Inventory full.");
                }
                inv.slots = slots;
                SlashOutcome::reply(format!("Gave {granted}x {}.", item_label(item)))
            }
            SlashCommand::Teleport {
                dimension,
                position,
            } => self.travel_player(
                session,
                TravelRequest::Teleport {
                    explicit_dimension: dimension,
                    position,
                },
            ),
        }
    }

    fn travel_player(&mut self, session: SessionKey, request: TravelRequest) -> SlashOutcome {
        let actor_key = ActorKey::Player(session);
        let Some(index) = self
            .residents
            .actors
            .iter()
            .position(|a| a.key == actor_key && a.lifecycle == ActorLifecycle::Active)
        else {
            return SlashOutcome::reply("Player actor unavailable.");
        };
        let current_dim = self.residents.actors[index].dimension;
        if let TravelRequest::SwitchDimension(target_dim) = request
            && current_dim == target_dim
        {
            return SlashOutcome::reply(format!("Already in {}.", dimension_label(target_dim)));
        }

        let current_pos = self.residents.actors[index].motion.position().get();
        let is_source_player = self.source_players.entries.contains_key(&session);
        let missing_runtime = !self.residents.runtimes.contains_key(&actor_key);

        let (plan, new_runtime) = {
            let Ok(view) = self.settled_read() else {
                let message = match request {
                    TravelRequest::SwitchDimension(_) => "Dimension travel unavailable right now.",
                    TravelRequest::Teleport { .. } => "Teleport failed.",
                };
                return SlashOutcome::reply(message);
            };
            let plan = plan_travel(&view, current_dim, current_pos, is_source_player, request);
            let new_runtime = match (&plan, missing_runtime) {
                (TravelPlan::Immediate { .. } | TravelPlan::PendingRestore { .. }, true) => {
                    let Ok(runtime) = crate::rules::player_survival::merged_runtime(
                        &view,
                        &self.residents.actors[index],
                    ) else {
                        let message = match plan {
                            TravelPlan::PendingRestore { .. } => {
                                "Dimension travel unavailable right now."
                            }
                            _ => "Teleport failed.",
                        };
                        return SlashOutcome::reply(message);
                    };
                    Some(runtime)
                }
                _ => None,
            };
            (plan, new_runtime)
        };

        match plan {
            TravelPlan::Refused(message) => SlashOutcome::reply(message),
            TravelPlan::Immediate {
                dimension,
                position,
                on_ground,
                reply,
            } => {
                self.commit_immediate_travel(
                    session,
                    index,
                    new_runtime,
                    dimension,
                    position,
                    on_ground,
                );
                SlashOutcome::reply(reply)
            }
            TravelPlan::PendingRestore {
                dimension,
                candidate,
                reply,
            } => match self.commit_pending_dimension_restore(
                session,
                index,
                new_runtime,
                dimension,
                candidate,
            ) {
                Ok(()) => SlashOutcome::reply(reply),
                Err(message) => SlashOutcome::reply(message),
            },
        }
    }

    fn commit_immediate_travel(
        &mut self,
        session: SessionKey,
        actor_index: usize,
        new_runtime: Option<ActorRuntime>,
        dimension: Dimension,
        position: FiniteVec3,
        on_ground: bool,
    ) {
        let actor_key = ActorKey::Player(session);
        if let Some(runtime) = new_runtime {
            self.residents.runtimes.insert(actor_key, runtime);
        }
        let zero = FiniteVec3::try_new([0.0; 3]).expect("zero velocity is finite");
        let actor = &mut self.residents.actors[actor_index];
        let changed_dimension = actor.dimension != dimension;
        actor.dimension = dimension;
        actor.motion = MotionState::new(domain::MotionStateParts {
            position,
            velocity: zero,
            on_ground,
        });
        if let ActorBody::Player(save) = &mut actor.body {
            save.current.dimension = i32::from(dimension.get());
            save.current.position = position.get();
        }
        if let Some(runtime) = self.residents.runtimes.get_mut(&actor_key) {
            runtime.reset = true;
            runtime.fall_distance = 0.0;
            if changed_dimension {
                runtime.drag = None;
            }
        }
        if changed_dimension {
            self.residents.mining.remove(&actor_key);
            self.views.remove(&session);
        }
        self.residents.sleeping.remove(&session);
    }

    fn stage_origin_transient_inventory(
        &self,
        session: SessionKey,
    ) -> Result<Option<OriginTransientInventory>, &'static str> {
        const UNSETTLED: &str = "Inventory has unsettled items; clear space before traveling.";
        let Some(inventory) = self
            .residents
            .inventories
            .get(&ActorKey::Player(session))
            .cloned()
        else {
            return Ok(None);
        };
        let (repacked, overflow) =
            crate::rules::menu::clear_inventory_with_crafting(inventory.clone());
        let overflow_drops = if overflow.is_empty() {
            None
        } else {
            Some(
                self.prepare_player_overflow_drops(session, &overflow)
                    .ok_or(UNSETTLED)?,
            )
        };
        Ok(Some((inventory, repacked, overflow_drops)))
    }

    fn commit_pending_dimension_restore(
        &mut self,
        session: SessionKey,
        actor_index: usize,
        new_runtime: Option<ActorRuntime>,
        dimension: Dimension,
        candidate: Option<RestoreCandidate>,
    ) -> Result<(), &'static str> {
        const UNAVAILABLE: &str = "Dimension travel unavailable right now.";

        let actor_key = ActorKey::Player(session);
        let staged_inventory = self.stage_origin_transient_inventory(session)?;
        let mut staged_actor = self.residents.actors[actor_index].clone();
        let mut staged_runtime = match new_runtime {
            Some(runtime) => runtime,
            None => self
                .residents
                .runtimes
                .get(&actor_key)
                .cloned()
                .ok_or(UNAVAILABLE)?,
        };
        let entry = self
            .source_players
            .entries
            .get_mut(&session)
            .ok_or(UNAVAILABLE)?;
        crate::core::source_player_reset::begin_reset(
            &mut staged_actor,
            &mut staged_runtime,
            &entry.restore,
        )
        .map_err(|_| UNAVAILABLE)?;
        entry
            .restore
            .restart_player(dimension, candidate.into_iter().collect())
            .map_err(|_| UNAVAILABLE)?;

        staged_actor.dimension = dimension;
        if let ActorBody::Player(save) = &mut staged_actor.body {
            save.current.dimension = i32::from(dimension.get());
        }
        staged_runtime.drag = None;
        if let ActorAux::Player { workbench, .. } = &mut staged_runtime.aux {
            *workbench = None;
        }
        if let Some((inventory, repacked, overflow_drops)) = staged_inventory {
            if let Some((chunk_key, next_drops)) = overflow_drops {
                self.commit_player_overflow_drops(chunk_key, next_drops);
            }
            if repacked != inventory {
                self.residents.inventories.insert(actor_key, repacked);
            }
        }
        self.residents.actors[actor_index] = staged_actor;
        self.residents.runtimes.insert(actor_key, staged_runtime);
        self.residents.mining.remove(&actor_key);
        self.residents.sleeping.remove(&session);
        self.views.remove(&session);
        Ok(())
    }
}

fn plan_travel(
    view: &AuthorityReadView<'_>,
    current_dim: Dimension,
    current_pos: [f32; 3],
    is_source_player: bool,
    request: TravelRequest,
) -> TravelPlan {
    match request {
        TravelRequest::SwitchDimension(target_dim) => {
            let label = dimension_label(target_dim);
            let [curr_x, _, curr_z] = current_pos;
            let col_x = curr_x.floor() as i32;
            let col_z = curr_z.floor() as i32;
            let target_chunk = ChunkKey {
                dimension: target_dim,
                pos: ChunkPos::new(col_x >> 4, col_z >> 4),
            };
            if view.ready_chunk(target_chunk) {
                let eye_height = view.environment().map_or_else(
                    || RuleTunables::source_defaults().eye_height(),
                    |env| env.tunables.eye_height(),
                );
                match scan_spawn_column(
                    view,
                    target_dim,
                    SpawnColumn { x: col_x, z: col_z },
                    eye_height,
                ) {
                    Ok(column) if column.ready => {
                        if let Some(site) = column.site
                            && let Ok(position) = FiniteVec3::try_new(site.position)
                        {
                            let [x, y, z] = site.position;
                            return TravelPlan::Immediate {
                                dimension: target_dim,
                                position,
                                on_ground: true,
                                reply: format!(
                                    "Switched dimension to {label} at {x:.1} {y:.1} {z:.1}."
                                ),
                            };
                        }
                    }
                    Ok(_) => {}
                    Err(_) => {
                        return TravelPlan::Refused("Dimension travel unavailable right now.");
                    }
                }
            }
            if is_source_player {
                TravelPlan::PendingRestore {
                    dimension: target_dim,
                    candidate: None,
                    reply: format!("Traveling to {label}..."),
                }
            } else {
                TravelPlan::Refused("Target chunk is not loaded.")
            }
        }
        TravelRequest::Teleport {
            explicit_dimension,
            position,
        } => {
            let target_dim = explicit_dimension.unwrap_or(current_dim);
            let [x, y, z] = position.get();
            if !fits_world_height(target_dim, [x, y, z]) {
                return TravelPlan::Refused("Target position is out of bounds.");
            }
            let target_chunk = ChunkKey {
                dimension: target_dim,
                pos: ChunkPos::new((x.floor() as i32) >> 4, (z.floor() as i32) >> 4),
            };
            let cross_dim_pending = || TravelPlan::PendingRestore {
                dimension: target_dim,
                candidate: Some(RestoreCandidate {
                    dimension: target_dim,
                    position: [x, y, z],
                    require_support: false,
                }),
                reply: format!("Traveling to {}...", dimension_label(target_dim)),
            };
            if !view.ready_chunk(target_chunk) {
                return if target_dim != current_dim && is_source_player {
                    cross_dim_pending()
                } else {
                    TravelPlan::Refused("Target chunk is not loaded.")
                };
            }
            let Ok(space) = body_space(view, target_dim, [x, y, z]) else {
                return TravelPlan::Refused("Teleport failed.");
            };
            if !space.ready {
                return if target_dim != current_dim && is_source_player {
                    cross_dim_pending()
                } else {
                    TravelPlan::Refused("Target chunk is not loaded.")
                };
            }
            if !space.free {
                return TravelPlan::Refused("Target position is obstructed.");
            }
            let reply = match explicit_dimension {
                None => format!("Teleported to {x:.1} {y:.1} {z:.1}."),
                Some(dim) => format!(
                    "Teleported to {} {x:.1} {y:.1} {z:.1}.",
                    dimension_label(dim)
                ),
            };
            TravelPlan::Immediate {
                dimension: target_dim,
                position,
                on_ground: false,
                reply,
            }
        }
    }
}
