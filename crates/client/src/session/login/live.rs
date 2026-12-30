use super::*;

impl LiveSession {
    pub(super) fn select_terrain(
        &mut self,
        dimension: Dimension,
        far_terrain: bool,
    ) -> Result<(), ClientError> {
        if self.far.as_ref().is_some_and(|(selection, _)| {
            selection.dimension() == dimension && selection.config().enabled() == far_terrain
        }) {
            return Ok(());
        }
        let generation = self
            .terrain_generation
            .checked_add(1)
            .ok_or(ClientError::Capacity)?;
        let config = LodConfig::try_new(
            far_terrain,
            self.identity.login().view_distance,
            LodConfig::DEFAULT_FAR_MULTIPLIER,
            LodStep::try_new(2)?,
            4 << 20,
        )?;
        let params = crate::runtime_data::worldgen_params(
            self.world_seed.ok_or(ClientError::InvalidState)? as i64,
            self.world_preset,
            dimension,
            true,
        )?;
        let selection = LodSelection::new(self.epoch, dimension, config, generation);
        if !far_terrain {
            self.preparation.discard_far_work();
        }
        self.far = Some((selection, params));
        self.terrain_generation = generation;
        Ok(())
    }

    pub(super) fn player_projection(&self) -> Result<PlayerProjectionState, ClientError> {
        if self.player_source.is_some() {
            return self.prediction.projection();
        }
        PlayerProjectionState::try_new(PlayerProjectionParts {
            epoch: self.epoch,
            revision: self.mirror.mirror().revision(),
            confirmed_pose: Pose::try_new([0.0; 3], 0.0, 0.0)?,
            predicted_pose: None,
            journal: Vec::new(),
            correction: None,
            look_ray: None,
            movement: MovementIntent::try_new(None, false)?,
        })
    }

    pub(super) fn check_input_capacity(&self, count: usize) -> Result<(), ClientError> {
        let metadata = self.admission.projection();
        let held = metadata.admitted().len() + metadata.rejected().len() + self.confirmations.len();
        if count > self.limits.family_records().saturating_sub(held) {
            return Err(ClientError::Capacity);
        }
        Ok(())
    }

    fn reserve_confirmations(&mut self, count: usize) -> Result<(), ClientError> {
        self.check_input_capacity(count)?;
        self.confirmations
            .try_reserve(count)
            .map_err(|_| ClientError::Capacity)
    }

    pub(super) fn advance_sources(&mut self) -> Result<(), ClientError> {
        self.prediction.begin_frame();
        while self.effects_cursor < self.mirror.observations().len() {
            let observation = &self.mirror.observations()[self.effects_cursor];
            let observation_key = *observation.key();
            let Some(event) = observation.event_if(|packet| {
                matches!(
                    packet,
                    protocol::ServerPacket::PlayerState(_)
                        | protocol::ServerPacket::InventoryState(_)
                        | protocol::ServerPacket::CommandRejected(_)
                        | protocol::ServerPacket::PlaceBlockSucceeded(_)
                )
            })?
            else {
                self.effects_cursor += 1;
                continue;
            };
            match &event {
                Event::PlayerState(state)
                    if state.server_tick() > self.player_source.map_or(0, |source| source.0) =>
                {
                    if state.last_input_sequence() >= self.admission.next_sequence() {
                        return Err(ClientError::InvalidInput);
                    }
                    let confirmed: Vec<_> = self
                        .admission
                        .pending_acknowledgments(state.last_input_sequence())
                        .collect();
                    self.reserve_confirmations(confirmed.len())?;
                    self.prediction.apply_world(
                        &observation_key,
                        state,
                        self.mirror.mirror().world(),
                    )?;
                    self.admission.acknowledge(state.last_input_sequence())?;
                    self.confirmations.extend(
                        confirmed
                            .into_iter()
                            .map(|(sequence, kind)| (sequence, kind, Some(state.server_tick()))),
                    );
                    self.player_source =
                        Some((state.server_tick(), state.dimension(), state.ready()));
                }
                Event::InventoryState(inventory) => {
                    self.prediction.observe_inventory(inventory);
                }
                Event::CommandRejected(rejection)
                    if self.admission.holds_sequence(rejection.sequence()) =>
                {
                    self.check_input_capacity(1)?;
                    let dimension = self
                        .player_source
                        .map_or(Dimension::OVERWORLD, |source| source.1);
                    self.prediction.reject_world(
                        rejection.sequence(),
                        self.mirror.mirror().world(),
                        dimension,
                    )?;
                    self.admission
                        .reject(rejection.sequence(), ClientError::InvalidInput)?;
                }
                Event::PlaceBlockSucceeded(success) => {
                    let sequence = success.sequence();
                    if self
                        .admission
                        .pending_acknowledgments(sequence)
                        .any(|(held, kind)| {
                            held == sequence && kind == ClientIntentKind::PlaceBlock
                        })
                    {
                        self.reserve_confirmations(1)?;
                        if let Some(kind) = self.admission.confirm_placement(sequence) {
                            self.confirmations.push((sequence, kind, None));
                        }
                    }
                }
                _ => {}
            }
            self.effects_cursor += 1;
        }
        if let Some((_, dimension, true)) = self.player_source {
            let inventory = self.mirror.mirror().inventory();
            self.prediction.set_container_open(
                inventory.container_count() > 0
                    || inventory
                        .crafting_revision(domain::CraftingSize::Workbench)
                        .is_some(),
            );
            let mut last = None;
            for _ in 0..5 {
                let Some((sequence, control)) = self.admission.pending_control() else {
                    break;
                };
                let witness = self.prediction.predict_world(
                    sequence,
                    control,
                    self.mirror.mirror().world(),
                    dimension,
                )?;
                self.admission.mark_predicted(sequence)?;
                last = Some(witness);
            }
            if let Some(witness) = last {
                let position = witness.pose().position();
                let foot = BlockPos::new(
                    position[0].floor() as i32,
                    position[1].floor() as i32,
                    position[2].floor() as i32,
                );
                self.prediction
                    .observe_snow_step(self.mirror.mirror().world().block_at(dimension, foot))?;
            }
            self.prediction.refresh_world_targets(
                self.mirror.mirror().world(),
                dimension,
                self.mirror.mirror().revision(),
            )?;
        }
        Ok(())
    }
}
