use super::*;

impl AuthorityState {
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

    pub(crate) fn queued_command_len(&self) -> usize {
        self.commands.len()
    }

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
