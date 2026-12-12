use super::*;

/// Mailbox-exact drain counters. Every frozen envelope is counted exactly
/// once across the three counters: dispatched into the rows, stale by
/// watermark or retirement, or carried back by the budget split.
pub(super) struct MailboxDrain {
    pub(super) dispatched: Vec<CommandEnvelope>,
    pub(super) commands: usize,
    pub(super) carried: usize,
    pub(super) stale: usize,
}

pub(super) fn drain_mailbox(
    state: &mut AuthorityState,
    tick: u64,
    command_budget: usize,
) -> Result<MailboxDrain, ServerError> {
    let queued_before_freeze = state.queued_command_len();
    let mut batch = state.freeze_eligible(tick);
    let commands = batch.len();
    let sorted = match CommandOrderScratch::try_with_capacity(batch.len()) {
        Ok(mut scratch) => order_commands(&mut batch, &mut scratch).is_ok(),
        Err(_) => false,
    };
    if !sorted {
        state.requeue_frozen(batch, queued_before_freeze)?;
        return Ok(MailboxDrain {
            dispatched: Vec::new(),
            commands,
            carried: commands,
            stale: 0,
        });
    }
    let suffix = batch.split_off(command_budget.min(batch.len()));
    let carried = suffix.len();
    state.requeue_frozen(suffix, queued_before_freeze)?;
    let prefix_len = batch.len();
    batch.retain(|envelope| {
        let Some(key) = SessionKey::from_raw(envelope.session()) else {
            return false;
        };
        state.apply_sequence(key, envelope.sequence())
            && matches!(state.session(key), Some(facts) if facts.phase == SessionPhase::Active)
    });
    Ok(MailboxDrain {
        stale: prefix_len - batch.len(),
        dispatched: batch,
        commands,
        carried,
    })
}
