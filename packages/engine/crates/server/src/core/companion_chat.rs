//! Configured companion chat admission and task ownership.
//!
//! This module is the single serial owner for configured companion chat
//! addressing, bounded task FIFOs, captured issuer facts, the current
//! generation and phase, and the decided chat facts the publication family
//! drains. The existing external model networking and composition stay
//! caller-owned; this module performs no I/O and never infers task state
//! from position, path, or broadcast output.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use domain::{
    BlockPos, ChatBody, CommandText, CompanionId, CompanionName, CompanionSpeaker, DisplayName,
    FiniteVec3, LookAngles, PlayerId, TaskState,
};

use super::contracts::{AgentPlan, PlanStep, ServerError, SessionKey};

mod address;
mod queue;
pub(crate) use address::{Addressed, parse_chat_address};

mod persistence;
pub(crate) use persistence::CompanionTaskObservation;
pub use persistence::RestoredCompanionTasks;

/// Maximum immutable configured companions.
pub const MAX_CONFIGURED_COMPANIONS: usize = 4;
/// Maximum pending commands per companion besides the current task.
pub const MAX_PENDING_COMMANDS: usize = 16;
/// Transport intake ceiling for staged chat between two ticks.
pub const MAX_CHAT_INGRESS: usize = 256;
/// Decided fact ceiling: ingress facts plus external lifecycle facts.
pub const MAX_DECIDED_FACTS: usize = MAX_CHAT_INGRESS + 4;
/// External lifecycle facts allowed between two publication drains.
///
/// Install-started and terminal facts reserve this quota; tick-boundary
/// ingress facts (including successful stop facts) never consume it.
pub const MAX_EXTERNAL_LIFECYCLE: usize = 4;
/// Exact trimmed stop instruction.
pub const STOP_COMMAND: &str = "停止";

/// Issuer facts captured at the authoritative chat ingress boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct CompanionChatIssuer {
    /// Original issuing session; restored provenance has no live human session.
    pub session: Option<SessionKey>,
    /// Player identity of the issuer.
    pub player_id: PlayerId,
    /// Display name of the issuer.
    pub player_name: DisplayName,
    /// Actor position at ingress, or the source fallback.
    pub position: FiniteVec3,
    /// Actor look at ingress, or zero look.
    pub look: LookAngles,
    /// Ray hit at ingress, if any.
    pub look_hit: Option<BlockPos>,
}

/// Current task phase owned by the chat book.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompanionChatPhase {
    /// Waiting for a planning take.
    Queued,
    /// Taken for planning, awaiting a validated plan install.
    Planning,
    /// Running with checked steps installed or restored into authoritative runtime ownership.
    Running,
}

/// One current task with its captured ingress facts.
#[derive(Clone, Debug, PartialEq)]
pub struct CompanionChatTask {
    /// Checked generation naming this task.
    pub generation: u64,
    /// Exact admitted instruction, including source-valid saved whitespace.
    pub command: CommandText,
    /// Original issuer captured at ingress.
    pub issuer: CompanionChatIssuer,
    /// Tick that staged the instruction.
    pub source_tick: u64,
    /// Current phase.
    pub phase: CompanionChatPhase,
    /// Installed model plan; restored running steps stay in the authoritative runtime.
    pub plan: Option<AgentPlan>,
}

/// Bounded queue view cloned for one companion.
#[derive(Clone, Debug, PartialEq)]
pub struct CompanionChatQueueView {
    /// Current task, if any.
    pub current: Option<CompanionChatTask>,
    /// Pending commands with captured issuers and source ticks.
    pub pending: Vec<(CommandText, CompanionChatIssuer, u64)>,
}

/// One slot: the generation counter and the bounded FIFO.
#[derive(Clone, Debug, PartialEq)]
struct ChatSlot {
    generation: u64,
    current: Option<CompanionChatTask>,
    pending: VecDeque<(CommandText, CompanionChatIssuer, u64)>,
    /// Saved terminal-follow ownership without fabricating a missing model summary.
    restored_follow: bool,
}

/// One decided chat fact awaiting the publication drain.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DecidedChatFact {
    pub(crate) player_id: PlayerId,
    pub(crate) player_name: DisplayName,
    /// `None` broadcasts, `Some` rejects to the sender only.
    pub(crate) recipient: Option<SessionKey>,
    pub(crate) body: ChatBody,
}

impl DecidedChatFact {
    pub(crate) fn broadcast(player_id: PlayerId, player_name: DisplayName, body: ChatBody) -> Self {
        Self {
            player_id,
            player_name,
            recipient: None,
            body,
        }
    }

    pub(crate) fn sender_only(
        player_id: PlayerId,
        player_name: DisplayName,
        session: SessionKey,
        body: ChatBody,
    ) -> Self {
        Self {
            player_id,
            player_name,
            recipient: Some(session),
            body,
        }
    }
}

/// Serial owner for configured chat addressing and task queues.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompanionChatBook {
    pub(crate) configured: BTreeMap<CompanionId, CompanionName>,
    pub(crate) by_name: BTreeMap<String, CompanionId>,
    slots: BTreeMap<CompanionId, ChatSlot>,
    pub(crate) decided: Vec<DecidedChatFact>,
    pub(crate) ever_configured: bool,
    external_lifecycle: usize,
}

impl CompanionChatBook {
    /// Empty book with no addressed companion.
    pub fn new() -> Self {
        Self::default()
    }

    /// Atomically validates and installs the immutable configuration.
    ///
    /// At most four entries, no duplicate ids or names; the map stays
    /// sorted by identity. Identical repeated configuration is idempotent.
    pub(crate) fn apply_configuration(
        &mut self,
        definitions: &[(CompanionId, CompanionName)],
    ) -> Result<(), ServerError> {
        if definitions.len() > MAX_CONFIGURED_COMPANIONS {
            return Err(ServerError::InvalidInput {
                field: "companion_chat_config",
            });
        }
        let mut configured = BTreeMap::new();
        let mut by_name: BTreeMap<String, CompanionId> = BTreeMap::new();
        for (id, name) in definitions {
            if configured.contains_key(id) || by_name.contains_key(name.as_str()) {
                return Err(ServerError::InvalidInput {
                    field: "companion_chat_config",
                });
            }
            configured.insert(*id, name.clone());
            if by_name.insert(name.as_str().to_owned(), *id).is_some() {
                return Err(ServerError::InvalidInput {
                    field: "companion_chat_config",
                });
            }
        }
        if configured.len() != definitions.len() {
            return Err(ServerError::InvalidInput {
                field: "companion_chat_config",
            });
        }
        self.configured = configured;
        self.by_name = by_name;
        self.slots.retain(|id, _| self.configured.contains_key(id));
        for id in self.configured.keys() {
            self.slots.entry(*id).or_insert(ChatSlot {
                generation: 0,
                current: None,
                pending: VecDeque::new(),
                restored_follow: false,
            });
        }
        self.ever_configured = true;
        Ok(())
    }

    /// Whether the exact configuration is already installed.
    ///
    /// Length alone never proves identity: the candidate pairs are checked
    /// for unique ids and names first, so a duplicate-heavy request with a
    /// matching length (for example existing `[A, B]` against `[A, A]`) is
    /// not reported identical. Only the complete checked map comparison
    /// decides.
    pub(crate) fn same_configuration(&self, definitions: &[(CompanionId, CompanionName)]) -> bool {
        if definitions.len() != self.configured.len() {
            return false;
        }
        let mut seen_ids = BTreeSet::new();
        let mut seen_names = BTreeSet::new();
        for (id, name) in definitions {
            if !seen_ids.insert(*id) || !seen_names.insert(name.as_str()) {
                return false;
            }
        }
        definitions.iter().all(|(id, name)| {
            self.configured
                .get(id)
                .is_some_and(|existing| existing.as_str() == name.as_str())
        })
    }

    /// Whether any task or decided fact exists.
    pub(crate) fn has_activity(&self) -> bool {
        !self.decided.is_empty()
            || self.slots.values().any(|slot| {
                slot.current.is_some() || !slot.pending.is_empty() || slot.generation != 0
            })
    }

    /// Whether one companion id is configured.
    pub(crate) fn is_configured(&self, id: CompanionId) -> bool {
        self.configured.contains_key(&id)
    }

    /// Current task of one companion, if any.
    pub(crate) fn current_task(&self, id: CompanionId) -> Option<&CompanionChatTask> {
        self.slots.get(&id)?.current.as_ref()
    }

    /// Bounded queue view for one companion.
    pub(crate) fn queue_view(&self, id: CompanionId) -> Option<CompanionChatQueueView> {
        let slot = self.slots.get(&id)?;
        Some(CompanionChatQueueView {
            current: slot.current.clone(),
            pending: slot.pending.iter().cloned().collect(),
        })
    }

    /// Generation counter for the companion slot (survives an empty current).
    pub(crate) fn slot_generation(&self, id: CompanionId) -> Option<u64> {
        Some(self.slots.get(&id)?.generation)
    }

    /// Speaker for one configured companion.
    pub(crate) fn speaker(&self, id: CompanionId) -> Option<CompanionSpeaker> {
        Some(CompanionSpeaker::new(id, self.configured.get(&id)?.clone()))
    }

    /// Pushes one decided fact within the bounded buffer.
    pub(crate) fn push_decided(&mut self, fact: DecidedChatFact) -> Result<(), ServerError> {
        if self.decided.len() >= MAX_DECIDED_FACTS {
            return Err(ServerError::Capacity {
                resource: super::contracts::Resource::Commands,
                limit: MAX_DECIDED_FACTS,
                observed: self.decided.len() + 1,
            });
        }
        self.decided.push(fact);
        Ok(())
    }

    /// Drains decided facts for one publication pass.
    ///
    /// Draining also resets the external lifecycle quota: a new budget of
    /// install and terminal facts opens after every publication.
    pub(crate) fn take_decided(&mut self) -> Vec<DecidedChatFact> {
        self.external_lifecycle = 0;
        std::mem::take(&mut self.decided)
    }

    /// External lifecycle facts reserved since the last drain.
    pub(crate) fn external_lifecycle_used(&self) -> usize {
        self.external_lifecycle
    }

    /// Reserves one external lifecycle fact without mutating any task.
    ///
    /// Refuses once four external facts are already reserved. Decided-buffer
    /// and event-id headroom stay the caller's atomic preflight, which covers
    /// the already staged chat plus the new fact before any mutation.
    pub(crate) fn reserve_external_lifecycle(&mut self) -> Result<(), ServerError> {
        if self.external_lifecycle >= MAX_EXTERNAL_LIFECYCLE {
            return Err(ServerError::Capacity {
                resource: super::contracts::Resource::Commands,
                limit: MAX_EXTERNAL_LIFECYCLE,
                observed: self.external_lifecycle + 1,
            });
        }
        self.external_lifecycle += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod persistence_tests;
