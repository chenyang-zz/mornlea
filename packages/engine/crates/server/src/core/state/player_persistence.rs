//! Source player lifecycle owns cache leases; the actor ledger exclusively owns bodies and flights.
use super::super::actor_projection::project_player;
use super::player_values::{canonical_player, checked_player_save};
use super::*;

const CACHE_PLAYERS: usize = 16;
const CACHE_IDENTITY: ServerError = ServerError::Internal {
    invariant: "source player cache identity",
};
#[derive(Default)]
pub(super) struct PlayerPersistence {
    entries: BTreeMap<PlayerId, CachedPlayer>,
}
struct CachedPlayer {
    pending_session: Option<SessionKey>,
    loading: bool,
    active: bool,
    missing: bool,
    confirmed: bool,
    observed: bool,
}

impl AuthorityState {
    /// Enables the source cache before any login; current bodies remain in the actor ledger.
    pub fn enable_player_persistence(&mut self) -> Result<(), ServerError> {
        self.require_live_chunks(true)?;
        if self.source_player_radius.is_none() || self.actor_saves.is_none() {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if self.player_persistence.is_some() {
            return Ok(());
        }
        if self.next_tick != 0
            || !self.sessions.is_empty()
            || self.actor_saves.as_ref().unwrap().retained_player_count() != 0
        {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        self.player_persistence = Some(PlayerPersistence::default());
        Ok(())
    }
    /// Signals whether the concrete login driver must use cache-before-load admission.
    pub fn player_persistence_enabled(&self) -> bool {
        self.player_persistence.is_some()
    }

    /// Reserves one cache lease. True installs retained facts; false owns a new load placeholder.
    /// A loading lease cannot be started twice, and the cache bound is checked before disk admission.
    pub fn prepare_player_cache(&mut self, session: SessionKey) -> Result<bool, ServerError> {
        self.require_live_chunks(true)?;
        let record = self
            .sessions
            .get(&session)
            .filter(|r| r.phase == SessionPhase::Prepared)
            .ok_or(ServerError::StaleSession { session })?;
        let player = record.player_id;
        let cache = self
            .player_persistence
            .as_ref()
            .ok_or(ServerError::InvalidState { phase: self.phase })?;
        if let Some(entry) = cache.entries.get(&player) {
            if entry.loading || entry.active || entry.pending_session.is_some() {
                return Err(CACHE_IDENTITY);
            }
            let (persisted, value) = self
                .actor_saves
                .as_ref()
                .unwrap()
                .current(&SaveKey::Player(player))
                .ok_or(CACHE_IDENTITY)?;
            let SaveValue::Player(value) = value else {
                return Err(CACHE_IDENTITY);
            };
            let mut body = value.clone();
            body.revision = persisted.max(1);
            let loaded_current = !(entry.missing && persisted == 0) || entry.observed;
            self.actor_saves
                .as_mut()
                .unwrap()
                .set_pinned(&SaveKey::Player(player), true)?;
            let entry = self
                .player_persistence
                .as_mut()
                .unwrap()
                .entries
                .get_mut(&player)
                .unwrap();
            // A positive ledger receipt proves the formerly missing identity is now stored.
            entry.missing &= persisted == 0;
            entry.confirmed &= entry.missing;
            entry.pending_session = Some(session);
            let record = self.sessions.get_mut(&session).unwrap();
            record.body = Some(body);
            record.loaded_current = loaded_current;
            return Ok(true);
        }
        self.evict_clean_player_cache()?;
        let cache = self.player_persistence.as_mut().unwrap();
        if cache.entries.len() == CACHE_PLAYERS {
            return Err(ServerError::Capacity {
                resource: Resource::Players,
                limit: CACHE_PLAYERS,
                observed: CACHE_PLAYERS + 1,
            });
        }
        cache.entries.insert(
            player,
            CachedPlayer {
                pending_session: Some(session),
                loading: true,
                active: false,
                missing: false,
                confirmed: false,
                observed: false,
            },
        );
        Ok(false)
    }
    fn evict_clean_player_cache(&mut self) -> Result<(), ServerError> {
        let candidates: Vec<_> = self
            .player_persistence
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .filter_map(|(id, e)| {
                (!e.active && !e.loading && e.pending_session.is_none()).then_some(*id)
            })
            .collect();
        for player in candidates {
            if self.actor_saves.as_mut().unwrap().release_player(player)? {
                self.player_persistence
                    .as_mut()
                    .unwrap()
                    .entries
                    .remove(&player);
            }
        }
        Ok(())
    }
    pub(super) fn install_player_cache(
        &mut self,
        session: SessionKey,
        loaded: Option<PlayerSave>,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(true)?;
        let record = self
            .sessions
            .get(&session)
            .filter(|r| r.phase == SessionPhase::Prepared)
            .ok_or(ServerError::StaleSession { session })?;
        let player = record.player_id;
        let name = record.display_name.clone();
        if !self
            .player_persistence
            .as_ref()
            .unwrap()
            .entries
            .get(&player)
            .is_some_and(|e| e.loading && e.pending_session == Some(session))
        {
            return Err(CACHE_IDENTITY);
        }
        let missing = loaded.is_none();
        let (body, persisted) = match loaded {
            Some(stored) => {
                if stored.player_id.to_bytes() != player.bytes() {
                    return Err(ServerError::InvalidInput { field: "player_id" });
                }
                let persisted = stored.revision;
                (checked_player_save(stored)?, persisted)
            }
            None => {
                let mut body = canonical_player(player, &name)?;
                body.current = PlayerLocation {
                    dimension: self.metadata.spawn_dimension,
                    position: [
                        self.metadata.spawn_anchor.x as f32 * 16.0 + 0.5,
                        321.0,
                        self.metadata.spawn_anchor.z as f32 * 16.0 + 0.5,
                    ],
                };
                body.health = 0.0;
                (body, 0)
            }
        };
        self.actor_saves.as_mut().unwrap().retain(
            SaveValue::Player(body.clone()),
            persisted,
            false,
            !missing,
            true,
        )?;
        let entry = self
            .player_persistence
            .as_mut()
            .unwrap()
            .entries
            .get_mut(&player)
            .unwrap();
        entry.loading = false;
        entry.missing = missing;
        entry.observed = !missing;
        let record = self.sessions.get_mut(&session).unwrap();
        record.body = Some(body);
        record.loaded_current = !missing;
        Ok(())
    }
    pub(super) fn confirm_player_cache(&mut self, session: SessionKey) -> Result<(), ServerError> {
        if self.player_persistence.is_none() {
            return Ok(());
        }
        let record = self
            .sessions
            .get(&session)
            .ok_or(ServerError::StaleSession { session })?;
        let player = record.player_id;
        if !self
            .player_persistence
            .as_ref()
            .unwrap()
            .entries
            .get(&player)
            .is_some_and(|e| !e.loading && !e.active && e.pending_session == Some(session))
        {
            return Err(CACHE_IDENTITY);
        }
        let (_, value) = self
            .actor_saves
            .as_ref()
            .unwrap()
            .current(&SaveKey::Player(player))
            .ok_or(CACHE_IDENTITY)?;
        let SaveValue::Player(value) = value else {
            return Err(CACHE_IDENTITY);
        };
        let mut confirmed = value.clone();
        confirmed.display_name = record.display_name.clone();
        self.actor_saves
            .as_mut()
            .unwrap()
            .observe(SaveValue::Player(confirmed), true, false)?;
        let entry = self
            .player_persistence
            .as_mut()
            .unwrap()
            .entries
            .get_mut(&player)
            .unwrap();
        entry.confirmed |= entry.missing;
        entry.active = true;
        entry.pending_session = None;
        Ok(())
    }
    fn player_observation(
        &self,
        session: SessionKey,
        inventory: Option<&InventoryRecord>,
    ) -> Result<Option<PlayerSave>, ServerError> {
        let record = self
            .sessions
            .get(&session)
            .filter(|r| r.phase == SessionPhase::Active)
            .ok_or(CACHE_IDENTITY)?;
        let slot = self
            .residents
            .player_slots
            .get(&session)
            .ok_or(CACHE_IDENTITY)?;
        let actor = self
            .residents
            .actors
            .get(*slot)
            .filter(|a| a.key == ActorKey::Player(session))
            .ok_or(CACHE_IDENTITY)?;
        let source = self
            .source_players
            .entries
            .get(&session)
            .ok_or(CACHE_IDENTITY)?;
        if actor.lifecycle != ActorLifecycle::Active && !source.ever_spawned {
            return Ok(None);
        }
        let key = actor.key;
        let mut body = project_player(
            actor,
            inventory.or_else(|| self.residents.inventories.get(&key)),
            self.residents.runtimes.get(&key),
            1,
        )?;
        if body.player_id.to_bytes() != record.player_id.bytes() {
            return Err(CACHE_IDENTITY);
        }
        body.display_name = record.display_name.clone();
        Ok(Some(body))
    }
    /// Captures only the current indexed players after settled ordinary or final execution.
    ///
    /// Once the shutdown has flushed players, the saved bodies are final:
    /// Go detaches every session and flushes players before its final step,
    /// so that step never reaches a player file. A later capture would leave
    /// a dirty player no flush is left to write.
    pub(crate) fn capture_player_saves(&mut self) -> Result<(), ServerError> {
        if self.player_persistence.is_none() || self.players_flushed_for_shutdown() {
            return Ok(());
        }
        self.require_live_chunks(false)?;
        let mut observations = Vec::new();
        for &session in self.residents.player_slots.keys() {
            if let Some(body) = self.player_observation(session, None)? {
                observations.push(body);
            }
        }
        for body in observations {
            let player =
                PlayerId::try_from_bytes(body.player_id.to_bytes()).map_err(|_| CACHE_IDENTITY)?;
            self.actor_saves
                .as_mut()
                .unwrap()
                .observe(SaveValue::Player(body), true, false)?;
            self.player_persistence
                .as_mut()
                .unwrap()
                .entries
                .get_mut(&player)
                .ok_or(CACHE_IDENTITY)?
                .observed = true;
        }
        Ok(())
    }
    /// Whether the shutdown already made the player bodies durable.
    fn players_flushed_for_shutdown(&self) -> bool {
        self.shutdown
            .completed
            .contains(&ShutdownPhase::FlushPlayers)
    }
    pub(super) fn retire_player_cache(&mut self, session: SessionKey) -> Result<(), ServerError> {
        if self.player_persistence.is_none() {
            return Ok(());
        }
        self.require_live_chunks(false)?;
        let record = self
            .sessions
            .get(&session)
            .filter(|r| r.phase != SessionPhase::Retired)
            .ok_or(ServerError::StaleSession { session })?;
        let player = record.player_id;
        let active = record.phase == SessionPhase::Active;
        let Some(entry) = self
            .player_persistence
            .as_ref()
            .unwrap()
            .entries
            .get(&player)
        else {
            return Ok(());
        };
        if (!active && entry.pending_session != Some(session)) || (active && !entry.active) {
            return Err(CACHE_IDENTITY);
        }
        if entry.loading {
            self.player_persistence
                .as_mut()
                .unwrap()
                .entries
                .remove(&player);
            return Ok(());
        }
        // An active cached player must still own its indexed slot. This cache
        // work only snapshots the body; the core lifecycle removes the
        // resident lanes once the session is marked retired.
        if active && !self.residents.player_slots.contains_key(&session) {
            return Err(CACHE_IDENTITY);
        }
        let key = ActorKey::Player(session);
        let (repacked, overflow_drops) = if active {
            let inventory = self
                .residents
                .inventories
                .get(&key)
                .copied()
                .ok_or(CACHE_IDENTITY)?;
            let (repacked, overflow) = crate::rules::menu::clear_inventory_with_crafting(inventory);
            let overflow_drops = if overflow.is_empty() {
                None
            } else {
                Some(self.prepare_retire_overflow_drops(session, &overflow)?)
            };
            (Some(repacked), overflow_drops)
        } else {
            (None, None)
        };
        let observation = if active {
            self.player_observation(session, repacked.as_ref())?
        } else {
            None
        };
        if let Some(body) = observation {
            self.actor_saves
                .as_mut()
                .unwrap()
                .observe(SaveValue::Player(body), true, true)?;
            self.player_persistence
                .as_mut()
                .unwrap()
                .entries
                .get_mut(&player)
                .unwrap()
                .observed = true;
            if let Some((chunk_key, next_drops)) = overflow_drops {
                self.commit_retire_overflow_drops(chunk_key, next_drops);
            }
        }
        self.actor_saves
            .as_mut()
            .unwrap()
            .set_pinned(&SaveKey::Player(player), false)?;
        let entry = self
            .player_persistence
            .as_mut()
            .unwrap()
            .entries
            .get_mut(&player)
            .unwrap();
        entry.active = false;
        entry.pending_session = None;
        if self.actor_saves.as_mut().unwrap().release_player(player)? {
            self.player_persistence
                .as_mut()
                .unwrap()
                .entries
                .remove(&player);
        }
        Ok(())
    }
}

mod overflow;

#[cfg(test)]
mod tests;
