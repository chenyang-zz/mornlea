use super::*;
use crate::contracts::DialogueFailure;
use crate::core::companion_runner::TICKS_PER_MINUTE;

fn idle_deadline(id: [u8; 16], seed: u64) -> u64 {
    let hash = id
        .into_iter()
        .chain(seed.to_le_bytes())
        .fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    seed.wrapping_add(TICKS_PER_MINUTE + hash % (TICKS_PER_MINUTE + 1))
}

fn idle_due(now: u64, deadline: u64) -> bool {
    now.wrapping_sub(deadline) as i64 >= 0
}

pub(super) struct Audience {
    generation: u64,
    issuer: CompanionChatIssuer,
    node: Node,
}

#[derive(Clone, Copy)]
enum Node {
    Idle,
    Running(usize),
    Terminal,
}

fn terminal_fact(state: TaskState) -> Option<DialogueFact> {
    match state {
        TaskState::Completed => Some(DialogueFact::Terminal {
            failed: false,
            reason: DialogueFailure::None,
        }),
        TaskState::Failed(failure) => Some(DialogueFact::Terminal {
            failed: true,
            reason: match failure {
                TaskFailure::PlannerUnavailable => DialogueFailure::PlannerUnavailable,
                TaskFailure::InvalidPlan => DialogueFailure::InvalidPlan,
                TaskFailure::PathUnreachable => DialogueFailure::PathUnreachable,
                TaskFailure::WorldChanged => DialogueFailure::WorldChanged,
                TaskFailure::InventoryFull => DialogueFailure::InventoryFull,
            },
        }),
        TaskState::TimedOut => Some(DialogueFact::TimedOut),
        TaskState::Stopped => Some(DialogueFact::Stopped),
        TaskState::Progress | TaskState::Started => None,
    }
}

impl CompanionPlanLoop {
    pub(super) fn audience_current(&self, state: &AuthorityState, id: CompanionId) -> bool {
        let Some(audience) = self.audiences.get(&id) else {
            return true;
        };
        if state.companion_chat_generation(id) != Some(audience.generation)
            || self.last_issuers.get(&id) != Some(&audience.issuer)
        {
            return false;
        }
        if let Node::Running(step) = audience.node
            && state.companion_running_step(id) != Some(step)
        {
            return false;
        }
        if !matches!(audience.node, Node::Idle) {
            return state
                .active_speakers()
                .iter()
                .any(|speaker| speaker.player_id == audience.issuer.player_id);
        }
        state
            .companion_chat_queue(id)
            .is_some_and(|view| view.current.is_none() && view.pending.is_empty())
            && idle_dialogue_audience(state, &audience.issuer, id)
    }

    pub(super) fn dispatch_dialogues(
        &mut self,
        state: &mut AuthorityState,
        companions: &[CompanionId],
        ports: CompanionPlanningPorts<'_>,
        memory: Option<&MemoryOwner>,
    ) -> Result<usize, ServerError> {
        let mut dispatched = 0;
        for &id in companions {
            let finished = state.take_companion_terminal(id);
            let running = state.take_running_dialogue(id);
            let Some(generation) = state.companion_chat_generation(id).filter(|&n| n > 0) else {
                continue;
            };
            let Some(issuer) = self.last_issuers.get(&id) else {
                continue;
            };
            if issuer.session.is_none() {
                self.idle_due_tick.remove(&id);
                continue;
            }
            let (fact, node) = if let Some((finished_generation, outcome, original)) = finished
                && memory.is_some()
            {
                if finished_generation != generation || &original != issuer {
                    continue;
                }
                let Some(fact) = terminal_fact(outcome) else {
                    continue;
                };
                (fact, Node::Terminal)
            } else if let Some((step, fact)) = running {
                self.idle_due_tick.remove(&id);
                (fact, Node::Running(step))
            } else {
                let Some(view) = state.companion_chat_queue(id) else {
                    continue;
                };
                if view.current.is_some() || !view.pending.is_empty() {
                    self.idle_due_tick.remove(&id);
                    continue;
                }
                let now = state.next_tick();
                let due = self
                    .idle_due_tick
                    .entry(id)
                    .or_insert_with(|| idle_deadline(id.bytes(), now));
                if !idle_due(now, *due) {
                    continue;
                }
                *due = idle_deadline(id.bytes(), *due);
                if !idle_dialogue_audience(state, issuer, id) {
                    continue;
                }
                (DialogueFact::Idle, Node::Idle)
            };
            let Some((lease, lease_fence)) = ports.lease else {
                continue;
            };
            if self.host.plan_inflight(id)
                || self.host.dialogue_inflight(id)
                || memory
                    .is_some_and(|memory| !memory.is_ready(id) || memory.reservation(id).is_some())
            {
                continue;
            }
            let Some(environment) = state.companion_dialogue_environment(id)? else {
                continue;
            };
            let dispatch = DialogueDispatch {
                companion: id,
                generation,
                lease,
                lease_fence,
                memory_epoch: state
                    .companion_memory_lifecycle(id)
                    .map_or(0, |lifecycle| lifecycle.memory_epoch),
                request_id: AgentRequestId::try_from_bytes((ports.mint_id)()?)?,
                run_id: RunId::try_from_bytes((ports.mint_id)()?)?,
                client: ports.client,
                namespace: ports.namespace,
                persona: self.personas.get(&id).cloned().unwrap_or_default(),
                fact,
                environment,
                terminal: matches!(node, Node::Terminal),
                deadline_unix_ms: ports.clock.unix_ms().saturating_add(PLAN_DEADLINE_MS),
            };
            match self
                .host
                .dispatch_dialogue(ports.agent, ports.clock, dispatch)
            {
                Ok(DialogueAdmit::Admitted { .. }) => {
                    self.audiences.insert(
                        id,
                        Audience {
                            generation,
                            issuer: issuer.clone(),
                            node,
                        },
                    );
                    dispatched += 1;
                }
                Ok(DialogueAdmit::Skipped)
                | Err(
                    ServerError::Agent { .. }
                    | ServerError::Capacity { .. }
                    | ServerError::Disconnected,
                ) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(dispatched)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_deadline_matches_go_even_across_tick_wrap() {
        let id = std::array::from_fn(|i| i as u8);
        let seed = 0x0102030405060708;
        assert_eq!(idle_deadline(id, seed), seed + 1369);
        let seed = u64::MAX - 100;
        let due = idle_deadline(id, seed);
        assert!(!idle_due(seed, due));
        assert!(!idle_due(due - 1, due));
        assert!(idle_due(due, due));
    }

    #[test]
    fn terminal_states_match_the_agent_wire() {
        use super::super::tests::uuid;
        use crate::agent::http::request_json;
        use crate::contracts::{AgentRequest, BaseIdentity, DialogueRequest, LeasedIdentity};
        for (outcome, expected, reason) in [
            (TaskState::Completed, "completed", "none"),
            (TaskState::TimedOut, "timed_out", "none"),
            (TaskState::Stopped, "stopped", "none"),
            (
                TaskState::Failed(TaskFailure::InventoryFull),
                "failed",
                "inventory_full",
            ),
        ] {
            let request = AgentRequest::Dialogue(DialogueRequest {
                leased: LeasedIdentity {
                    base: BaseIdentity {
                        request_id: AgentRequestId::try_from_bytes(uuid(1)).unwrap(),
                        client_instance_id: ClientInstanceId::try_from_bytes(uuid(2)).unwrap(),
                        namespace_id: NamespaceId::try_from_bytes(uuid(3)).unwrap(),
                    },
                    lease_id: LeaseId::try_from_bytes(uuid(4)).unwrap(),
                },
                companion_id: CompanionId::try_from_bytes(uuid(5)).unwrap(),
                run_id: RunId::try_from_bytes(uuid(6)).unwrap(),
                generation: 1,
                memory_epoch: 1,
                deadline_unix_ms: 1_800_000_000_000,
                persona: String::new(),
                terminal: true,
                fact_node: terminal_fact(outcome).unwrap(),
                environment: crate::contracts::DialogueEnvironment {
                    exposed_blocks: Vec::new(),
                    heights: Vec::new(),
                },
            });
            let json = request_json(&request).unwrap();
            let fact = json.get("fact_node").unwrap();
            assert_eq!(fact.get("state").unwrap().as_str(), expected);
            assert_eq!(fact.get("reason").unwrap().as_str(), reason);
        }
    }
}
