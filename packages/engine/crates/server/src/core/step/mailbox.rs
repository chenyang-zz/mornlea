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

/// Freezes, orders and budget-splits one tick's sequenced batch, then drops
/// retired sessions before any provider dispatch.
///
/// The composition mirrors the mailbox port piece for piece (eligible
/// freeze, domain sort with reusable scratch, budgeted prefix with the
/// remainder carried back, per-session watermark walk) with the retired
/// filter folded into the walk: a retired session never executes and never
/// returns, so its commands count stale instead of riding back. A refused
/// sort carries the whole frozen batch back and dispatches nothing. Carried
/// envelopes reoccupy the slots they held before the freeze, so the
/// put-back cannot fail on the queue limit; a broken bound is an internal
/// error that fails the tick.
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
    let mut dispatched = Vec::with_capacity(batch.len());
    let mut stale = 0;
    for envelope in batch {
        let Some(key) = SessionKey::from_raw(envelope.session()) else {
            stale += 1;
            continue;
        };
        if !state.apply_sequence(key, envelope.sequence()) {
            stale += 1;
            continue;
        }
        if !matches!(state.session(key), Some(facts) if facts.phase == SessionPhase::Active) {
            stale += 1;
            continue;
        }
        dispatched.push(envelope);
    }
    Ok(MailboxDrain {
        dispatched,
        commands,
        carried,
        stale,
    })
}
