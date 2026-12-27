use super::*;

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
            HELP_TEXT, SlashCommand, SlashOutcome, WEATHER_COMMAND_DURATION_TICKS,
            day_phase_offset_for, display_time, item_label, parse_slash_command,
        };
        let command = match parse_slash_command(raw) {
            Ok(command) => command,
            Err(message) => return SlashOutcome::reply(message),
        };
        if command.requires_operator() && !self.is_operator(player_id) {
            return SlashOutcome::reply("Permission denied: operator privileges required.");
        }
        if command.requires_alive_actor()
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
            SlashCommand::Give(stack) => {
                let actor = ActorKey::Player(session);
                let Some(inv) = self.residents.inventories.get_mut(&actor) else {
                    return SlashOutcome::reply("Player inventory unavailable.");
                };
                let (slots, leftover) =
                    crate::rules::menu::transfer::insert_into_inventory(inv.slots, stack);
                let granted = stack.count.saturating_sub(leftover.count);
                if granted == 0 {
                    return SlashOutcome::reply("Inventory full.");
                }
                inv.slots = slots;
                SlashOutcome::reply(format!("Gave {granted}x {}.", item_label(stack.item)))
            }
            SlashCommand::Teleport(target) => {
                let actor_key = ActorKey::Player(session);
                let Some(index) = self
                    .residents
                    .actors
                    .iter()
                    .position(|a| a.key == actor_key && a.lifecycle == ActorLifecycle::Active)
                else {
                    return SlashOutcome::reply("Player actor unavailable.");
                };
                let dimension = self.residents.actors[index].dimension;
                let [x, y, z] = target.get();
                let target_chunk = ChunkKey {
                    dimension,
                    pos: ChunkPos::new((x.floor() as i32) >> 4, (z.floor() as i32) >> 4),
                };
                let missing_runtime = !self.residents.runtimes.contains_key(&actor_key);
                let new_runtime = {
                    let Ok(view) = self.settled_read() else {
                        return SlashOutcome::reply("Teleport failed.");
                    };
                    if !view.ready_chunk(target_chunk) {
                        return SlashOutcome::reply("Target chunk is not loaded.");
                    }
                    let Ok(space) =
                        crate::core::actor_placement::body_space(&view, dimension, [x, y, z])
                    else {
                        return SlashOutcome::reply("Teleport failed.");
                    };
                    if !space.ready {
                        return SlashOutcome::reply("Target chunk is not loaded.");
                    }
                    if !space.free {
                        return SlashOutcome::reply("Target position is obstructed.");
                    }
                    if missing_runtime {
                        let Ok(runtime) = crate::rules::player_survival::merged_runtime(
                            &view,
                            &self.residents.actors[index],
                        ) else {
                            return SlashOutcome::reply("Teleport failed.");
                        };
                        Some(runtime)
                    } else {
                        None
                    }
                };
                if let Some(runtime) = new_runtime {
                    self.residents.runtimes.insert(actor_key, runtime);
                }
                let zero = FiniteVec3::try_new([0.0; 3]).expect("zero velocity is finite");
                let actor = &mut self.residents.actors[index];
                actor.motion = MotionState::new(domain::MotionStateParts {
                    position: target,
                    velocity: zero,
                    on_ground: false,
                });
                if let ActorBody::Player(save) = &mut actor.body {
                    save.current.position = [x, y, z];
                }
                if let Some(runtime) = self.residents.runtimes.get_mut(&actor_key) {
                    runtime.reset = true;
                    runtime.fall_distance = 0.0;
                }
                self.residents.sleeping.remove(&session);
                SlashOutcome::reply(format!("Teleported to {x:.1} {y:.1} {z:.1}."))
            }
        }
    }
}
