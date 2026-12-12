use super::*;

impl AuthorityState {
    pub fn close_session(
        &mut self,
        session: SessionKey,
        reason: CloseReason,
    ) -> Result<(), ServerError> {
        self.retire(session, reason)
    }

    /// Enables explicit source registration before any player owner exists.
    pub fn enable_source_player_restoration(&mut self, radius: u8) -> Result<(), ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if let Some(enabled) = self.source_player_radius {
            return if enabled == radius {
                Ok(())
            } else {
                Err(ServerError::InvalidInput {
                    field: "source_player_radius",
                })
            };
        }
        if !self.sessions.is_empty()
            || !self.residents.actors.is_empty()
            || !self.residents.inventories.is_empty()
            || !self.residents.runtimes.is_empty()
            || !self.residents.mining.is_empty()
        {
            return Err(ServerError::InvalidInput {
                field: "source_player_restoration",
            });
        }
        Dimension::new(u8::try_from(self.metadata.spawn_dimension).map_err(|_| {
            ServerError::Internal {
                invariant: "source player spawn metadata",
            }
        })?)
        .map_err(|_| ServerError::Internal {
            invariant: "source player spawn metadata",
        })?;
        super::super::actor_placement::spawn_columns(
            domain::ChunkPos::new(self.metadata.spawn_anchor.x, self.metadata.spawn_anchor.z),
            radius,
        )?;
        self.source_player_radius = Some(radius);
        Ok(())
    }

    pub(crate) fn source_players_mut(&mut self) -> &mut SourcePlayerBook {
        &mut self.source_players
    }

    pub(crate) fn source_companions_mut(&mut self) -> &mut SourceCompanionBook {
        &mut self.source_companions
    }

    pub(crate) fn passive_snow_mut(&mut self) -> &mut PassiveSnowBook {
        &mut self.passive_snow
    }

    /// Source-only effective session radius: a declared zero selects the
    /// full server view bound; any other declaration keeps the publication
    /// clamp. Non-Active sessions keep no automatic goals.
    pub(super) fn source_session_radius(&self, session: SessionKey) -> Option<u8> {
        let record = self.sessions.get(&session)?;
        if record.phase != SessionPhase::Active {
            return None;
        }
        let bound = u8::try_from(self.limits.view_radius()).ok()?;
        Some(effective_radius(record.view_distance, bound))
    }

    /// Collects the bounded automatic source owner facts over the settled
    /// read view and the real retained source books.
    pub(crate) fn source_inputs_settled(&self) -> Result<SourceInputs, ServerError> {
        let view = self.settled_read()?;
        SourceInputs::collect(
            &view,
            &self.source_players,
            &self.source_companions,
            |session| self.source_session_radius(session),
            self.trusted_observer_view_facts(),
        )
    }

    pub(crate) fn prune_source_players(&mut self) {
        self.source_players.entries.retain(|key, _| {
            self.sessions
                .get(key)
                .is_some_and(|record| record.phase == SessionPhase::Active)
        });
    }

    /// Registers one bounded source companion restore identity at the startup
    /// seam. Every check precedes the first insertion, so a refusal leaves the
    /// resident lanes, the book and the wanted sets unchanged.
    pub fn register_source_companion(
        &mut self,
        id: CompanionId,
        anchor: ChunkPos,
        body: Option<CompanionBody>,
    ) -> Result<(), ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if self.next_tick != 0 || self.companion_persistence.is_some() {
            return Err(ServerError::InvalidInput {
                field: "source_companion_registration",
            });
        }
        let key = ActorKey::Companion(id);
        if self.source_companions.entries.contains_key(&id)
            || self.residents.actors.iter().any(|actor| actor.key == key)
            || self.residents.inventories.contains_key(&key)
            || self.residents.runtimes.contains_key(&key)
        {
            return Err(ServerError::InvalidInput {
                field: "source_companion_duplicate",
            });
        }
        if self
            .residents
            .actors
            .iter()
            .filter(|actor| matches!(actor.key, ActorKey::Companion(_)))
            .count()
            >= 4
        {
            return Err(ServerError::InvalidInput {
                field: "source_companion_capacity",
            });
        }
        // All checked construction precedes the resident handoff.
        let prepared = super::super::source_companion_restore::prepare(id, anchor, body)?;
        self.residents.actors.push(prepared.actor);
        self.residents.inventories.insert(key, prepared.inventory);
        self.residents.runtimes.insert(key, prepared.runtime);
        self.source_companions.entries.insert(id, prepared.restore);
        Ok(())
    }

    /// Sorted union of every retained pending companion scan's wanted keys.
    pub fn source_companion_pending_keys(&self) -> Vec<ChunkKey> {
        let mut keys = BTreeSet::new();
        for entry in self.source_companions.entries.values() {
            keys.extend(entry.pending_keys());
        }
        keys.into_iter().collect()
    }

    /// Clears the publication reset marker for registered Active companions
    /// through the module owner, with disjoint book and resident borrows and
    /// no observer requirement.
    pub(crate) fn finish_source_companion_resets(&mut self) {
        super::super::source_companion_restore::finish_publication(
            &self.source_companions,
            &mut self.residents,
        );
    }
}
