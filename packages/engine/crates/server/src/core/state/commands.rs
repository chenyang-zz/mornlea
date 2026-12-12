use super::*;

impl AuthorityState {
    /// Active sessions' published identities in ascending session order.
    pub(crate) fn active_speakers(&self) -> Vec<Speaker> {
        self.sessions
            .iter()
            .filter(|(session, record)| {
                record.phase == SessionPhase::Active && !self.is_trusted_observer(**session)
            })
            .filter_map(|(session, record)| {
                Some(Speaker {
                    session: *session,
                    player_id: record.player_id,
                    display_name: DisplayName::try_from_canonical(record.display_name.clone())
                        .ok()?,
                })
            })
            .collect()
    }

    /// Whether the named session is still an active chat sender.
    pub fn freeze_eligible(&mut self, tick: u64) -> Vec<CommandEnvelope> {
        let mut kept = Vec::new();
        let mut frozen = Vec::new();
        for command in self.commands.drain(..) {
            if command.tick() <= tick {
                frozen.push(command);
            } else {
                kept.push(command);
            }
        }
        self.commands = kept;
        frozen
    }

    /// Current length of the shared command queue. Reducers record it before
    /// `freeze_eligible` so `requeue_frozen` can bound the put-back.
    pub(crate) fn queued_command_len(&self) -> usize {
        self.commands.len()
    }

    /// Puts envelopes taken by `freeze_eligible` back on the shared queue.
    ///
    /// These envelopes already passed intake and reoccupy the slots they held
    /// before the take, so this is not a new admission and never consults the
    /// queue limit: with no intake between take and put-back, the queue cannot
    /// end longer than `queued_before_freeze`. A longer queue means a reducer
    /// returned envelopes it never took; that is reported as an internal error
    /// rather than left as an over-full queue that later refuses intake with
    /// no recorded cause. The envelopes stay queued either way, so nothing
    /// accepted is dropped.
    pub(crate) fn requeue_frozen(
        &mut self,
        frozen: Vec<CommandEnvelope>,
        queued_before_freeze: usize,
    ) -> Result<(), ServerError> {
        self.commands.extend(frozen);
        debug_assert!(
            self.commands.len() <= queued_before_freeze,
            "command requeue exceeded the frozen queue length: {} > {}",
            self.commands.len(),
            queued_before_freeze,
        );
        if self.commands.len() > queued_before_freeze {
            return Err(ServerError::Internal {
                invariant: "command requeue exceeded the frozen queue length",
            });
        }
        Ok(())
    }

    /// Puts envelopes onto the shared command queue under the intake limit.
    /// Enqueues before returning `Capacity`, so a refused batch is not dropped.
    /// Production tick paths use `requeue_frozen` instead; this stays for
    /// in-crate and trait callers that restore a previously frozen batch.
    pub(crate) fn carry(&mut self, batch: Vec<CommandEnvelope>) -> Result<(), ServerError> {
        let observed = self.commands.len().saturating_add(batch.len());
        if observed > self.limits.queued_commands() {
            self.commands.extend(batch);
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: self.limits.queued_commands(),
                observed,
            });
        }
        self.commands.extend(batch);
        Ok(())
    }
}
