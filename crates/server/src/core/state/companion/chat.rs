use super::*;

impl AuthorityState {
    pub(crate) fn session_active(&self, session: SessionKey) -> bool {
        self.sessions
            .get(&session)
            .is_some_and(|record| record.phase == SessionPhase::Active)
    }

    pub(crate) fn allocate_chat_event_id(&mut self) -> Option<u64> {
        let id = self.companion.next_chat_event_id;
        let next = id.checked_add(1)?;
        self.companion.next_chat_event_id = next;
        Some(id)
    }

    pub(crate) fn configured_chat_names(&self) -> BTreeMap<CompanionId, CompanionName> {
        self.companion.chat.configured.clone()
    }

    pub(crate) fn take_decided_chat_facts(&mut self) -> Vec<DecidedChatFact> {
        self.companion.chat.take_decided()
    }

    pub(crate) fn push_system_chat(&mut self, session: SessionKey, message: &str) {
        let Some(record) = self
            .sessions
            .get(&session)
            .filter(|record| record.phase == SessionPhase::Active)
        else {
            return;
        };
        let Ok(display_name) = DisplayName::try_from_canonical(record.display_name.clone()) else {
            return;
        };
        let Ok(text) = domain::SpeechText::try_from_canonical(message.to_owned()) else {
            return;
        };
        let fact = DecidedChatFact::sender_only(
            record.player_id,
            display_name,
            session,
            ChatBody::Speech {
                companion: crate::rules::slash_commands::system_speaker(),
                text,
            },
        );
        let _ = self.companion.chat.push_decided(fact);
    }

    pub(crate) fn prepare_companion_chat(&mut self) -> Result<(), ServerError> {
        let staged = self.companion.chat_queue.len();
        let decided = self.companion.chat.decided.len();
        let total = decided.checked_add(staged).ok_or(ServerError::Capacity {
            resource: Resource::Commands,
            limit: MAX_DECIDED_FACTS,
            observed: usize::MAX,
        })?;
        if total > MAX_DECIDED_FACTS {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: MAX_DECIDED_FACTS,
                observed: total,
            });
        }
        let usable = u64::MAX.saturating_sub(self.companion.next_chat_event_id);
        if (total as u64) > usable {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: usize::MAX,
                observed: usize::MAX,
            });
        }
        if self.companion.chat_queue.is_empty() {
            return self.companion.chat.promote_heads();
        }
        let tick = self.next_tick;
        let names = self.companion.chat.by_name.clone();
        for entry in std::mem::take(&mut self.companion.chat_queue) {
            if !self.session_active(entry.session) {
                continue;
            }
            if entry.text.as_str().starts_with('/') {
                let outcome =
                    self.execute_slash_command(entry.session, entry.player_id, entry.text.as_str());
                let body = ChatBody::Speech {
                    companion: crate::rules::slash_commands::system_speaker(),
                    text: outcome.text,
                };
                let fact = if outcome.broadcast {
                    DecidedChatFact::broadcast(entry.player_id, entry.display_name, body)
                } else {
                    DecidedChatFact::sender_only(
                        entry.player_id,
                        entry.display_name,
                        entry.session,
                        body,
                    )
                };
                self.companion.chat.push_decided(fact)?;
                continue;
            }
            match parse_chat_address(entry.text.as_str(), &names) {
                Addressed::Invalid => {
                    self.companion
                        .chat
                        .push_decided(DecidedChatFact::sender_only(
                            entry.player_id,
                            entry.display_name,
                            entry.session,
                            ChatBody::InvalidFormat,
                        ))?;
                }
                Addressed::Unknown { name } => {
                    self.companion
                        .chat
                        .push_decided(DecidedChatFact::sender_only(
                            entry.player_id,
                            entry.display_name,
                            entry.session,
                            ChatBody::UnknownCompanion { name },
                        ))?;
                }
                Addressed::Matched { id, name, command } => {
                    if is_stop_command(command.as_str()) {
                        self.apply_chat_stop(id, name, command, &entry)?;
                    } else if !self.companion.chat.pending_has_capacity(id) {
                        let companion = CompanionSpeaker::new(id, name);
                        self.companion
                            .chat
                            .push_decided(DecidedChatFact::sender_only(
                                entry.player_id,
                                entry.display_name,
                                entry.session,
                                ChatBody::QueueFull { companion, command },
                            ))?;
                    } else {
                        let issuer = self.capture_chat_issuer(&entry)?;
                        let admitted =
                            self.companion
                                .chat
                                .try_admit(id, command.clone(), issuer, tick)?;
                        let companion = CompanionSpeaker::new(id, name);
                        if admitted {
                            self.companion
                                .chat
                                .push_decided(DecidedChatFact::broadcast(
                                    entry.player_id,
                                    entry.display_name,
                                    ChatBody::Accepted { companion, command },
                                ))?;
                        } else {
                            self.companion
                                .chat
                                .push_decided(DecidedChatFact::sender_only(
                                    entry.player_id,
                                    entry.display_name,
                                    entry.session,
                                    ChatBody::QueueFull { companion, command },
                                ))?;
                        }
                    }
                }
            }
        }
        self.companion.chat.promote_heads()
    }

    fn execute_slash_command(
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
            SlashCommand::Difficulty(difficulty) => {
                let initial = self.initial_environment(RuleTunables::source_defaults());
                let env = self.residents.environment.get_or_insert(initial);
                env.difficulty = difficulty.to_wire();
                self.metadata.difficulty = difficulty.to_wire();
                let label = match difficulty {
                    crate::rules::player_survival::SurvivalDifficulty::Peaceful => "peaceful",
                    crate::rules::player_survival::SurvivalDifficulty::Easy => "easy",
                    crate::rules::player_survival::SurvivalDifficulty::Normal => "normal",
                    crate::rules::player_survival::SurvivalDifficulty::Hard => "hard",
                };
                SlashOutcome::broadcast(format!("Difficulty set to {label}."))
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

    pub(in super::super) fn apply_chat_stop(
        &mut self,
        id: CompanionId,
        name: CompanionName,
        command: CommandText,
        entry: &StagedChat,
    ) -> Result<(), ServerError> {
        if let Some(task) = self.companion.chat.stop_current(id) {
            let companion = CompanionSpeaker::new(id, name);
            self.clear_stopped_companion_runtime(id);
            self.companion
                .chat
                .push_decided(DecidedChatFact::broadcast(
                    task.issuer.player_id,
                    task.issuer.player_name,
                    ChatBody::Task {
                        companion,
                        command: task.command,
                        state: TaskState::Stopped,
                    },
                ))?;
        } else {
            let companion = CompanionSpeaker::new(id, name);
            self.companion
                .chat
                .push_decided(DecidedChatFact::sender_only(
                    entry.player_id,
                    entry.display_name.clone(),
                    entry.session,
                    ChatBody::NotFollowing { companion, command },
                ))?;
        }
        Ok(())
    }

    pub(in super::super) fn clear_stopped_companion_runtime(&mut self, id: CompanionId) {
        self.companion.runners.remove(&id);
        let key = ActorKey::Companion(id);
        if let Some(runtime) = self.residents.runtimes.get_mut(&key) {
            runtime.controls = None;
            runtime.path = None;
            if let ActorAux::Companion {
                mining_target,
                completed_mine,
                task,
                ..
            } = &mut runtime.aux
            {
                *mining_target = None;
                *completed_mine = None;
                task.state = COMPANION_TASK_STOPPED;
            }
        }
        self.residents.mining.remove(&key);
        self.companion
            .action_inbox
            .retain(|queued| queued.envelope.companion_id != id);
    }

    pub(in super::super) fn capture_chat_issuer(
        &self,
        entry: &StagedChat,
    ) -> Result<CompanionChatIssuer, ServerError> {
        let view = self.settled_read()?;
        let (position, look, dimension) = view
            .actor(ActorKey::Player(entry.session))
            .filter(|actor| actor.lifecycle == ActorLifecycle::Active)
            .map(|actor| (actor.motion.position(), actor.look, actor.dimension))
            .unwrap_or_else(|| {
                (
                    FiniteVec3::try_new([0.0, 1.0, 0.0]).expect("fallback pose is finite"),
                    LookAngles::try_new(0.0, 0.0).expect("fallback look is finite"),
                    Dimension::OVERWORLD,
                )
            });
        let look_hit = Self::capture_look_hit(&view, position, look, dimension);
        Ok(CompanionChatIssuer {
            session: Some(entry.session),
            player_id: entry.player_id,
            player_name: entry.display_name.clone(),
            position,
            look,
            look_hit,
        })
    }

    pub(in super::super) fn capture_look_hit(
        view: &AuthorityReadView<'_>,
        position: FiniteVec3,
        look: LookAngles,
        dimension: Dimension,
    ) -> Option<BlockPos> {
        use engine::native::contracts::raycast::{RayBlockMode, RayFluidMode, RayShape, RayWorld};
        struct ChatRayWorld<'a, 'b> {
            reader: &'b mut AuthorityRayReader<'a>,
            foot_cx: i32,
            foot_cz: i32,
        }
        impl RayWorld for ChatRayWorld<'_, '_> {
            type Error = ();
            type Block = Option<u16>;
            fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
                let pos = BlockPos::new(cell[0], cell[1], cell[2]);
                if !(-64..320).contains(&pos.y())
                    || ((pos.x() >> 4) - self.foot_cx).abs() > 1
                    || ((pos.z() >> 4) - self.foot_cz).abs() > 1
                {
                    return Ok(None);
                }
                Ok(self.reader.ready_block(pos))
            }
            fn block_shape(
                &mut self,
                block: Self::Block,
                cell: [i32; 3],
                mode: RayBlockMode,
            ) -> Result<RayShape, Self::Error> {
                let Some(id) = block else {
                    return Ok(RayShape::Empty);
                };
                Ok(self
                    .reader
                    .block_shape(BlockPos::new(cell[0], cell[1], cell[2]), id, mode))
            }
            fn fluid_shape(
                &mut self,
                _block: Self::Block,
                _cell: [i32; 3],
                _mode: RayFluidMode,
            ) -> Result<RayShape, Self::Error> {
                Ok(RayShape::Empty)
            }
        }
        let environment = view.environment()?;
        let eye_height = environment.tunables.eye_height();
        let reach = environment.tunables.interaction_reach();
        if !eye_height.is_finite() || !reach.is_finite() || reach <= 0.0 {
            return None;
        }
        let base = position.get();
        let foot_cx = (base[0] / 16.0).floor() as i32;
        let foot_cz = (base[2] / 16.0).floor() as i32;
        let origin = [base[0], base[1] + eye_height, base[2]];
        let (start, end) = engine::native::raycast::ray_segment(
            origin,
            look_direction(look.yaw(), look.pitch()),
            reach,
        )?;
        let mut reader = AuthorityRayReader::new(view, dimension);
        let mut ray_world = ChatRayWorld {
            reader: &mut reader,
            foot_cx,
            foot_cz,
        };
        engine::native::raycast::clip_world(
            &mut ray_world,
            start,
            end,
            RayBlockMode::Outline,
            RayFluidMode::None,
            crate::core::interaction::DEFAULT_MAX_RAY_VISITS,
        )
        .ok()
        .flatten()
        .map(|found| BlockPos::new(found.hit.cell[0], found.hit.cell[1], found.hit.cell[2]))
    }
}
