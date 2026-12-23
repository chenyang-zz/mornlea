//! Complete saved-task transfers belong to the serial chat owner, with no disk or actor mutation.
use super::*;
use crate::core::contracts::{ActorAux, ActorKey, ActorRuntime};
use std::convert::Infallible;
use storage::{
    BorrowedCompanionQueue, BorrowedCompanionTask, COMPANION_MAX_PLAN_STEPS, COMPANION_MAX_STORED,
    COMPANION_MAX_TASK_COMMAND_BYTES, COMPANION_TASK_PLANNING, COMPANION_TASK_QUEUED,
    COMPANION_TASK_RUNNING, COMPANION_TASK_VALIDATING, CompanionSave, PlanStep as StoredPlanStep,
    StoredCompanionQueue, StoredCompanionTask, companions_encoded_len,
    companions_encoded_len_borrowed, merge_companions,
};

/// Fresh task generations and saved runtime payloads, independent of actor placement.
pub type RestoredCompanionTasks = BTreeMap<CompanionId, (u64, StoredCompanionTask)>;

/// Source dirty comparison includes volatile task facts omitted by the durable wire format.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CompanionTaskObservation {
    queue: StoredCompanionQueue,
    generation: Option<u64>,
    phase: Option<CompanionChatPhase>,
    summary: String,
}

const INVALID: ServerError = ServerError::InvalidInput {
    field: "companion_task_persistence",
};
const INVARIANT: ServerError = ServerError::Internal {
    invariant: "companion task persistence",
};

impl CompanionChatBook {
    /// Captures bounded raw facts only after the complete normalized queue join is validated.
    /// Idle slots are absent, matching the source owner's nil-to-empty quiet observation.
    pub(crate) fn persistence_observation(
        &self,
        queues: &[StoredCompanionQueue],
    ) -> Result<Vec<CompanionTaskObservation>, ServerError> {
        if queues.len() > MAX_CONFIGURED_COMPANIONS {
            return Err(INVARIANT);
        }
        let mut observations = Vec::with_capacity(queues.len());
        for queue in queues {
            let id = CompanionId::try_from_bytes(queue.id.to_bytes()).map_err(|_| INVARIANT)?;
            let slot = self.slots.get(&id).ok_or(INVARIANT)?;
            let current = slot.current.as_ref();
            let summary = current
                .and_then(|task| task.plan.as_ref())
                .map_or("", |plan| plan.summary.as_str());
            if queue.pending.len() > MAX_PENDING_COMMANDS
                || queue.current.command.len() > storage::COMPANION_MAX_TASK_COMMAND_BYTES
                || queue.current.plan_steps.len() > COMPANION_MAX_PLAN_STEPS
                || queue
                    .pending
                    .iter()
                    .any(|command| command.len() > storage::COMPANION_MAX_TASK_COMMAND_BYTES)
                || summary.len() > 512
                || current
                    .and_then(|task| task.plan.as_ref())
                    .is_some_and(|plan| plan.steps.len() > COMPANION_MAX_PLAN_STEPS)
                || queue.has_current != current.is_some()
            {
                return Err(INVARIANT);
            }
            observations.push(CompanionTaskObservation {
                queue: queue.clone(),
                generation: current.map(|task| task.generation),
                phase: current.map(|task| task.phase),
                summary: summary.to_owned(),
            });
        }
        Ok(observations)
    }

    /// Prepares the whole configured owner and runtime handoff without events or partial mutation.
    /// The caller must first durably accept the merge, then install neutral actor runtimes.
    pub fn from_persisted(
        definitions: &[(CompanionId, CompanionName)],
        loaded: &CompanionSave,
    ) -> Result<(Self, RestoredCompanionTasks), ServerError> {
        let mut book = Self::new();
        book.apply_configuration(definitions).map_err(|_| INVALID)?;
        let loaded = book.checked_persisted_aggregate(loaded)?;
        let issuer = restored_issuer();
        let mut tasks = BTreeMap::new();
        for queue in loaded.queues {
            let id = CompanionId::try_from_bytes(queue.id.to_bytes()).map_err(|_| INVALID)?;
            let slot = book.slots.get_mut(&id).ok_or(INVALID)?;
            if queue.has_current {
                let mut task = queue.current;
                if matches!(
                    task.state,
                    COMPANION_TASK_QUEUED
                        | COMPANION_TASK_PLANNING
                        | COMPANION_TASK_VALIDATING
                        | COMPANION_TASK_RUNNING
                ) {
                    let running = task.state == COMPANION_TASK_RUNNING;
                    if !running {
                        task.state = COMPANION_TASK_QUEUED;
                        task.plan_steps.clear();
                        task.step_index = 0;
                        task.start_tick = 0;
                        task.deadline_ticks = 0;
                    }
                    slot.generation = 1;
                    slot.restored_follow = running
                        && task
                            .plan_steps
                            .last()
                            .is_some_and(|step| matches!(step, StoredPlanStep::Follow(_)));
                    slot.current = Some(CompanionChatTask {
                        generation: 1,
                        command: CommandText::try_from_persisted(task.command.clone())
                            .map_err(|_| INVALID)?,
                        issuer: issuer.clone(),
                        source_tick: 0,
                        phase: if running {
                            CompanionChatPhase::Running
                        } else {
                            CompanionChatPhase::Queued
                        },
                        // Saves carry no model summary; the checked steps stay in runtime ownership.
                        plan: None,
                    });
                    tasks.insert(id, (1, task));
                }
            }
            for command in queue.pending {
                slot.pending.push_back((
                    CommandText::try_from_persisted(command).map_err(|_| INVALID)?,
                    issuer.clone(),
                    0,
                ));
            }
        }
        Ok((book, tasks))
    }

    /// Captures complete task queues while leaving body, lifecycle and memory ownership untouched.
    /// Planning saves as queued; running progress comes only from its matching authoritative runtime.
    pub fn snapshot_persisted(
        &self,
        aggregate: &CompanionSave,
        runtimes: &BTreeMap<ActorKey, ActorRuntime>,
    ) -> Result<Vec<StoredCompanionQueue>, ServerError> {
        let mut candidate = self.checked_persisted_aggregate(aggregate)?;
        candidate.queues = self.build_persisted_queues(runtimes)?;
        companions_encoded_len(&candidate).map_err(|_| INVALID)?;
        Ok(candidate.queues)
    }

    /// Validates canonical aggregate structure, slot/runtime invariants, and encoded length
    /// through `storage::companions_encoded_len_borrowed` without cloning `CompanionSave`.
    pub(crate) fn validate_persisted(
        &self,
        aggregate: &CompanionSave,
        runtimes: &BTreeMap<ActorKey, ActorRuntime>,
    ) -> Result<(), ServerError> {
        if self.configured.len() > MAX_CONFIGURED_COMPANIONS
            || self.slots.len() != self.configured.len()
            || aggregate.records.len() > COMPANION_MAX_STORED
            || aggregate.lifecycles.len() != aggregate.records.len()
            || aggregate.queues.len() > MAX_CONFIGURED_COMPANIONS
        {
            return Err(INVALID);
        }
        let mut active_count = 0usize;
        for lifecycle in &aggregate.lifecycles {
            let configured = CompanionId::try_from_bytes(lifecycle.id.to_bytes())
                .ok()
                .is_some_and(|id| self.configured.contains_key(&id));
            if lifecycle.active != configured {
                return Err(INVALID);
            }
            if lifecycle.active {
                active_count += 1;
            }
        }
        if active_count != self.configured.len() {
            return Err(INVALID);
        }
        let mut pending_bufs: [[&str; MAX_PENDING_COMMANDS]; MAX_CONFIGURED_COMPANIONS] =
            [[""; MAX_PENDING_COMMANDS]; MAX_CONFIGURED_COMPANIONS];
        let mut pending_lens = [0usize; MAX_CONFIGURED_COMPANIONS];
        let mut queue_ids = [storage::PlayerId::default(); MAX_CONFIGURED_COMPANIONS];
        let mut queue_currents: [Option<BorrowedCompanionTask<'_>>; MAX_CONFIGURED_COMPANIONS] =
            [None; MAX_CONFIGURED_COMPANIONS];
        let mut queue_len = 0usize;

        for &id in self.configured.keys() {
            let slot = self.slots.get(&id).ok_or(INVARIANT)?;
            if slot.pending.len() > MAX_PENDING_COMMANDS {
                return Err(INVARIANT);
            }
            let current = match &slot.current {
                Some(current) => {
                    if current.generation == 0 || current.generation != slot.generation {
                        return Err(INVARIANT);
                    }
                    Some(match current.phase {
                        CompanionChatPhase::Queued | CompanionChatPhase::Planning => {
                            BorrowedCompanionTask::Queued(current.command.as_str())
                        }
                        CompanionChatPhase::Running => {
                            let task = validated_running_task(id, current, runtimes)?;
                            BorrowedCompanionTask::Running(task)
                        }
                    })
                }
                None => None,
            };
            if current.is_some() || !slot.pending.is_empty() {
                queue_ids[queue_len] = storage::PlayerId::from_bytes(id.bytes());
                queue_currents[queue_len] = current;
                for (index, (command, _, _)) in slot.pending.iter().enumerate() {
                    pending_bufs[queue_len][index] = command.as_str();
                }
                pending_lens[queue_len] = slot.pending.len();
                queue_len += 1;
            }
        }

        let mut borrowed_queues = [BorrowedCompanionQueue {
            id: storage::PlayerId::default(),
            current: None,
            pending: &[],
        }; MAX_CONFIGURED_COMPANIONS];
        for i in 0..queue_len {
            borrowed_queues[i] = BorrowedCompanionQueue {
                id: queue_ids[i],
                current: queue_currents[i],
                pending: &pending_bufs[i][..pending_lens[i]],
            };
        }
        companions_encoded_len_borrowed(aggregate, &borrowed_queues[..queue_len])
            .map_err(|_| INVALID)?;
        Ok(())
    }

    pub(crate) fn has_persisted_queues(&self) -> bool {
        self.configured.keys().any(|id| {
            self.slots
                .get(id)
                .is_some_and(|slot| slot.current.is_some() || !slot.pending.is_empty())
        })
    }

    pub(crate) fn build_persisted_queues(
        &self,
        runtimes: &BTreeMap<ActorKey, ActorRuntime>,
    ) -> Result<Vec<StoredCompanionQueue>, ServerError> {
        if self.slots.len() != self.configured.len() {
            return Err(INVARIANT);
        }
        let mut queues = Vec::with_capacity(self.configured.len());
        for &id in self.configured.keys() {
            let slot = self.slots.get(&id).ok_or(INVARIANT)?;
            if slot.pending.len() > MAX_PENDING_COMMANDS {
                return Err(INVARIANT);
            }
            let mut queue = StoredCompanionQueue {
                id: storage::PlayerId::from_bytes(id.bytes()),
                ..Default::default()
            };
            if let Some(current) = &slot.current {
                if current.generation == 0 || current.generation != slot.generation {
                    return Err(INVARIANT);
                }
                queue.has_current = true;
                queue.current = match current.phase {
                    CompanionChatPhase::Queued | CompanionChatPhase::Planning => {
                        StoredCompanionTask {
                            command: current.command.as_str().to_owned(),
                            state: COMPANION_TASK_QUEUED,
                            ..Default::default()
                        }
                    }
                    CompanionChatPhase::Running => {
                        validated_running_task(id, current, runtimes)?.clone()
                    }
                };
            }
            queue.pending = slot
                .pending
                .iter()
                .map(|(command, _, _)| command.as_str().to_owned())
                .collect();
            if queue.has_current || !queue.pending.is_empty() {
                queues.push(queue);
            }
        }
        Ok(queues)
    }

    fn checked_persisted_aggregate(
        &self,
        loaded: &CompanionSave,
    ) -> Result<CompanionSave, ServerError> {
        // The fixed-size body union can be prepared only after every collection count is bounded.
        if self.configured.len() > MAX_CONFIGURED_COMPANIONS
            || loaded.records.len() > storage::COMPANION_MAX_STORED
            || loaded.lifecycles.len() > storage::COMPANION_MAX_STORED
            || loaded.queues.len() > MAX_CONFIGURED_COMPANIONS
        {
            return Err(INVALID);
        }
        let mut active = Vec::with_capacity(self.configured.len());
        for id in self.configured.keys() {
            let body = loaded
                .records
                .iter()
                .find(|body| body.id.to_bytes() == id.bytes())
                .ok_or(INVALID)?;
            active.push(body.clone());
        }
        let (value, changed) =
            merge_companions::<Infallible>(loaded, &active, None).map_err(|_| INVALID)?;
        if changed {
            return Err(INVALID);
        }
        Ok(value)
    }
}

fn validated_running_task<'a>(
    id: CompanionId,
    current: &CompanionChatTask,
    runtimes: &'a BTreeMap<ActorKey, ActorRuntime>,
) -> Result<&'a StoredCompanionTask, ServerError> {
    let key = ActorKey::Companion(id);
    let runtime = runtimes.get(&key).ok_or(INVARIANT)?;
    let ActorAux::Companion {
        generation, task, ..
    } = &runtime.aux
    else {
        return Err(INVARIANT);
    };
    if task.command.len() > COMPANION_MAX_TASK_COMMAND_BYTES
        || task.plan_steps.len() > COMPANION_MAX_PLAN_STEPS
    {
        return Err(INVALID);
    }
    if runtime.key != key
        || *generation != current.generation
        || task.state != COMPANION_TASK_RUNNING
        || task.command != current.command.as_str()
    {
        return Err(INVARIANT);
    }
    Ok(task)
}

fn restored_issuer() -> CompanionChatIssuer {
    let mut bytes = [0; 16];
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    CompanionChatIssuer {
        session: None,
        player_id: PlayerId::try_from_bytes(bytes).expect("source restored identity is canonical"),
        player_name: DisplayName::try_from_canonical("未知发令者".into())
            .expect("source restored name is valid"),
        position: FiniteVec3::try_new([0.0, 1.0, 0.0]).expect("source restored pose is finite"),
        look: LookAngles::try_new(0.0, 0.0).expect("source restored look is finite"),
        look_hit: None,
    }
}

#[cfg(test)]
#[path = "observation_tests.rs"]
mod observation_tests;
