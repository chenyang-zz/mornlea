//! Whole companion startup is an atomic handoff into the existing authority and save owners.
use super::super::companion_chat::CompanionChatBook;
use super::*;
use crate::core::actor_projection::project_companion;
use crate::core::companion_chat::CompanionTaskObservation;
use storage::{COMPANION_MAX_SUMMARY_BYTES, CompanionSave, StoredCompanionLifecycle};

pub(super) struct CompanionPersistence {
    last_tasks: Vec<CompanionTaskObservation>,
}

const INVALID: ServerError = ServerError::InvalidInput {
    field: "companion_startup",
};
const OWNERSHIP: ServerError = ServerError::Internal {
    invariant: "complete companion ownership",
};

impl AuthorityState {
    /// Installs a complete aggregate already merged and durably saved by the startup caller.
    /// Preparation cannot publish tasks or mutate any resident before ledger admission succeeds.
    pub fn enable_companion_persistence(
        &mut self,
        definitions: &[(CompanionId, CompanionName)],
        loaded: CompanionSave,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(true)?;
        if self.actor_saves.is_none()
            || !self.player_persistence_enabled()
            || self.companion_persistence.is_some()
            || self.next_tick != 0
            || !self.sessions.is_empty()
            || !self.source_companions.entries.is_empty()
            || self.companion.chat.ever_configured
            || definitions.is_empty()
            || definitions.len() > 4
            || loaded.revision == 0
        {
            return Err(INVALID);
        }
        // Size checks precede scans, including overlays that a malformed trusted caller could add.
        if self.residents.actors.len() > 110 - definitions.len()
            || self.residents.runtimes.len() > 110 - definitions.len()
            || self.residents.inventories.len() > 12 - definitions.len()
            || self
                .residents
                .actors
                .iter()
                .any(|actor| matches!(actor.key, ActorKey::Player(_) | ActorKey::Companion(_)))
            || self
                .residents
                .actors
                .iter()
                .any(|actor| matches!(actor.body, ActorBody::Player(_) | ActorBody::Companion(_)))
            || self
                .residents
                .runtimes
                .keys()
                .any(|key| matches!(key, ActorKey::Player(_) | ActorKey::Companion(_)))
            || self.residents.runtimes.values().any(|runtime| {
                matches!(runtime.key, ActorKey::Player(_) | ActorKey::Companion(_))
                    || matches!(
                        runtime.aux,
                        ActorAux::Player { .. } | ActorAux::Companion { .. }
                    )
            })
            || self
                .residents
                .inventories
                .keys()
                .any(|key| matches!(key, ActorKey::Player(_) | ActorKey::Companion(_)))
        {
            return Err(INVALID);
        }
        let (book, mut restored_tasks) =
            CompanionChatBook::from_persisted(definitions, &loaded).map_err(|_| INVALID)?;
        let anchor = ChunkPos::new(self.metadata.spawn_anchor.x, self.metadata.spawn_anchor.z);
        let mut prepared = Vec::with_capacity(definitions.len());
        for &id in book.configured.keys() {
            let body = loaded
                .records
                .iter()
                .find(|body| body.id.to_bytes() == id.bytes())
                .ok_or(INVALID)?;
            let mut owner =
                super::super::source_companion_restore::prepare(id, anchor, Some(body.clone()))
                    .map_err(|_| INVALID)?;
            if let Some((restored_generation, restored_task)) = restored_tasks.remove(&id) {
                let ActorAux::Companion {
                    generation, task, ..
                } = &mut owner.runtime.aux
                else {
                    return Err(INVALID);
                };
                *generation = restored_generation;
                *task = restored_task;
            }
            prepared.push((id, owner));
        }
        let persisted_revision = loaded.revision;
        // This is the final fallible operation; all prepared resident transfers below are owned.
        self.actor_saves
            .as_mut()
            .unwrap()
            .retain(
                SaveValue::Companions(loaded),
                persisted_revision,
                false,
                true,
                true,
            )
            .map_err(|_| INVALID)?;
        for (id, owner) in prepared {
            let key = ActorKey::Companion(id);
            self.residents.actors.push(owner.actor);
            self.residents.runtimes.insert(key, owner.runtime);
            self.residents.inventories.insert(key, owner.inventory);
            self.source_companions.entries.insert(id, owner.restore);
        }
        self.companion.chat = book;
        self.companion_persistence = Some(CompanionPersistence {
            last_tasks: Vec::new(),
        });
        Ok(())
    }

    pub fn companion_persistence_enabled(&self) -> bool {
        self.companion_persistence.is_some()
    }

    /// Borrows complete latest lifecycle metadata; no remote readiness or disk receipt is implied.
    pub fn companion_memory_lifecycles(&self) -> Option<&[StoredCompanionLifecycle]> {
        self.companion_persistence.as_ref()?;
        let (_, SaveValue::Companions(save)) =
            self.actor_saves.as_ref()?.current(&SaveKey::Companions)?
        else {
            return None;
        };
        Some(&save.lifecycles)
    }

    /// Reads one latest active mirror or inactive tombstone without copying authority ownership.
    pub fn companion_memory_lifecycle(&self, id: CompanionId) -> Option<&StoredCompanionLifecycle> {
        self.companion_memory_lifecycles()?
            .iter()
            .find(|lifecycle| lifecycle.id.to_bytes() == id.bytes())
    }

    /// Applies source epoch/revision CAS without replacing bodies, queues or an immutable target.
    /// Reconcile may advance several memory revisions; healthy Closing remains writable until flush.
    pub fn replace_companion_memory(
        &mut self,
        id: CompanionId,
        epoch: u64,
        expected_revision: u64,
        next_revision: u64,
        operation: OperationId,
        summary: String,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(false)?;
        if self.companion_persistence.is_none() {
            return Err(ServerError::InvalidInput {
                field: "companion_memory",
            });
        }
        self.actor_saves
            .as_ref()
            .ok_or(OWNERSHIP)?
            .check_replacement_revision(&SaveKey::Companions)?;
        if epoch == 0
            || next_revision == 0
            || next_revision <= expected_revision
            || summary.len() > COMPANION_MAX_SUMMARY_BYTES
            || summary.contains('\0')
        {
            return Err(ServerError::InvalidInput {
                field: "companion_memory",
            });
        }
        let lifecycle = self
            .companion_memory_lifecycle(id)
            .ok_or(ServerError::InvalidInput {
                field: "companion_memory_lifecycle",
            })?;
        if lifecycle.active
            && lifecycle.memory_epoch == epoch
            && lifecycle.memory_revision == next_revision
            && lifecycle.memory_operation_id.to_bytes() == operation.bytes()
            && lifecycle.summary == summary
        {
            return Ok(());
        }
        if !lifecycle.active
            || lifecycle.memory_epoch != epoch
            || lifecycle.memory_revision != expected_revision
        {
            return Err(ServerError::InvalidInput {
                field: "companion_memory_cas",
            });
        }
        let mut aggregate = self.current_companion_aggregate()?.clone();
        let lifecycle = aggregate
            .lifecycles
            .iter_mut()
            .find(|lifecycle| lifecycle.id.to_bytes() == id.bytes())
            .ok_or(OWNERSHIP)?;
        lifecycle.memory_revision = next_revision;
        lifecycle.memory_operation_id = StoredPlayerId::from_bytes(operation.bytes());
        lifecycle.summary = summary;
        lifecycle.tombstone_operation_id = StoredPlayerId::default();
        self.actor_saves.as_mut().ok_or(OWNERSHIP)?.observe(
            SaveValue::Companions(aggregate),
            true,
            false,
        )?;
        Ok(())
    }

    /// Refuses incoherent trusted owners before a tick moves any book or resident collection.
    pub(crate) fn preflight_companion_persistence(&self) -> Result<(), ServerError> {
        if self.companion_persistence.is_none() {
            return Ok(());
        }
        let aggregate = self.validate_companion_ownership()?;
        self.companion
            .chat
            .validate_persisted(aggregate, &self.residents.runtimes)
            .map_err(|_| OWNERSHIP)?;
        Ok(())
    }

    fn validate_companion_ownership(&self) -> Result<&CompanionSave, ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        let count = self.companion.chat.configured.len();
        if count == 0
            || count > 4
            || self.source_companions.entries.len() != count
            || self.residents.actors.len() > 110
            || self.residents.runtimes.len() > 110
            || self.residents.inventories.len() > 12
        {
            return Err(OWNERSHIP);
        }
        let mut physical: [Option<CompanionId>; 4] = [None; 4];
        let mut physical_len = 0usize;
        for actor in &self.residents.actors {
            let ActorKey::Companion(id) = actor.key else {
                if matches!(actor.body, ActorBody::Companion(_)) {
                    return Err(OWNERSHIP);
                }
                continue;
            };
            let ActorBody::Companion(body) = &actor.body else {
                return Err(OWNERSHIP);
            };
            if !self.companion.chat.configured.contains_key(&id)
                || !self.source_companions.entries.contains_key(&id)
                || physical[..physical_len].contains(&Some(id))
                || physical_len >= count
                || !matches!(
                    actor.lifecycle,
                    ActorLifecycle::Pending | ActorLifecycle::Active
                )
                || actor.dimension != Dimension::OVERWORLD
                || body.dimension != 0
                || body.id.to_bytes() != id.bytes()
            {
                return Err(OWNERSHIP);
            }
            physical[physical_len] = Some(id);
            physical_len += 1;
            let runtime = self.residents.runtimes.get(&actor.key).ok_or(OWNERSHIP)?;
            if runtime.key != actor.key
                || !matches!(runtime.aux, ActorAux::Companion { .. })
                || !self.residents.inventories.contains_key(&actor.key)
            {
                return Err(OWNERSHIP);
            }
        }
        let present = &physical[..physical_len];
        if physical_len != count
            || self
                .residents
                .inventories
                .keys()
                .any(|key| matches!(key, ActorKey::Companion(id) if !present.contains(&Some(*id))))
        {
            return Err(OWNERSHIP);
        }
        for (key, runtime) in &self.residents.runtimes {
            if matches!(key, ActorKey::Companion(_))
                || matches!(runtime.key, ActorKey::Companion(_))
                || matches!(runtime.aux, ActorAux::Companion { .. })
            {
                let ActorKey::Companion(id) = key else {
                    return Err(OWNERSHIP);
                };
                if !present.contains(&Some(*id))
                    || runtime.key != *key
                    || !matches!(runtime.aux, ActorAux::Companion { .. })
                {
                    return Err(OWNERSHIP);
                }
            }
        }
        self.current_companion_aggregate()
    }

    /// Observes complete settled bodies and raw task facts, including the unpublished final tick.
    pub(crate) fn capture_companion_saves(&mut self) -> Result<(), ServerError> {
        if self.companion_persistence.is_none() {
            return Ok(());
        }
        let aggregate = self.validate_companion_ownership()?;
        self.companion
            .chat
            .validate_persisted(aggregate, &self.residents.runtimes)
            .map_err(|_| OWNERSHIP)?;
        let mut body_updates: [Option<(usize, storage::CompanionBody)>; 4] = [const { None }; 4];
        let mut body_update_len = 0usize;
        let mut bodies_changed = false;
        for actor in &self.residents.actors {
            let ActorKey::Companion(id) = actor.key else {
                continue;
            };
            if actor.lifecycle != ActorLifecycle::Active {
                continue;
            }
            let body = project_companion(actor, self.residents.inventories.get(&actor.key))
                .map_err(|_| OWNERSHIP)?;
            let index = aggregate
                .records
                .iter()
                .position(|existing| existing.id.to_bytes() == id.bytes())
                .ok_or(OWNERSHIP)?;
            if aggregate.records[index] != body {
                bodies_changed = true;
                body_updates[body_update_len] = Some((index, body));
                body_update_len += 1;
            }
        }
        if !self.companion.chat.has_persisted_queues() {
            let queues_changed = !aggregate.queues.is_empty();
            let tasks_changed = !self
                .companion_persistence
                .as_ref()
                .unwrap()
                .last_tasks
                .is_empty();
            if bodies_changed || queues_changed {
                let mut next = aggregate.clone();
                for slot in &mut body_updates[..body_update_len] {
                    if let Some((index, body)) = slot.take() {
                        next.records[index] = body;
                    }
                }
                next.queues.clear();
                let ledger = self.actor_saves.as_mut().ok_or(OWNERSHIP)?;
                ledger.observe(SaveValue::Companions(next), true, false)?;
                if tasks_changed {
                    ledger.mark_observation_changed(&SaveKey::Companions)?;
                }
            } else {
                let ledger = self.actor_saves.as_mut().ok_or(OWNERSHIP)?;
                ledger.check_observation_open(&SaveKey::Companions)?;
                if tasks_changed {
                    ledger.mark_observation_changed(&SaveKey::Companions)?;
                }
            }
            if tasks_changed {
                self.companion_persistence
                    .as_mut()
                    .unwrap()
                    .last_tasks
                    .clear();
            }
            return Ok(());
        }
        let queues = self
            .companion
            .chat
            .build_persisted_queues(&self.residents.runtimes)
            .map_err(|_| OWNERSHIP)?;
        let tasks = self
            .companion
            .chat
            .persistence_observation(&queues)
            .map_err(|_| OWNERSHIP)?;
        let queues_changed = queues != aggregate.queues;
        let tasks_changed = tasks != self.companion_persistence.as_ref().unwrap().last_tasks;
        if bodies_changed || queues_changed {
            let mut next = aggregate.clone();
            for slot in &mut body_updates[..body_update_len] {
                if let Some((index, body)) = slot.take() {
                    next.records[index] = body;
                }
            }
            next.queues = queues;
            let ledger = self.actor_saves.as_mut().ok_or(OWNERSHIP)?;
            ledger.observe(SaveValue::Companions(next), true, false)?;
            if tasks_changed {
                ledger.mark_observation_changed(&SaveKey::Companions)?;
            }
        } else {
            let ledger = self.actor_saves.as_mut().ok_or(OWNERSHIP)?;
            ledger.check_observation_open(&SaveKey::Companions)?;
            if tasks_changed {
                ledger.mark_observation_changed(&SaveKey::Companions)?;
            }
        }
        self.companion_persistence.as_mut().unwrap().last_tasks = tasks;
        Ok(())
    }

    fn current_companion_aggregate(&self) -> Result<&CompanionSave, ServerError> {
        let (_, SaveValue::Companions(save)) = self
            .actor_saves
            .as_ref()
            .and_then(|ledger| ledger.current(&SaveKey::Companions))
            .ok_or(OWNERSHIP)?
        else {
            return Err(OWNERSHIP);
        };
        // Ledger admission already validates variable sizes; repeat fixed counts before cloning.
        if save.records.len() > 64 || save.lifecycles.len() > 64 || save.queues.len() > 4 {
            return Err(OWNERSHIP);
        }
        Ok(save)
    }
}

#[cfg(test)]
#[path = "memory_tests.rs"]
mod memory_tests;
