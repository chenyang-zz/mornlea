use super::*;
use domain::Command;

fn envelope(sequence: u64) -> CommandEnvelope {
    CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: 1,
        sequence,
        arrival_index: sequence,
        command: Command::CloseContainer,
    })
    .unwrap()
}

/// A full queue of `count` envelopes under a `cap` command limit.
fn queue(cap: usize, count: u64) -> AuthorityState {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, cap, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    for sequence in 1..=count {
        state.commands.push(envelope(sequence));
    }
    state
}

#[test]
fn requeue_at_the_limit_restores_the_taken_suffix() {
    let mut state = queue(4, 4);
    let before = state.queued_command_len();
    let mut frozen = state.freeze_eligible(0);
    let suffix = frozen.split_off(1);
    assert_eq!(state.requeue_frozen(suffix, before), Ok(()));
    assert_eq!(
        state
            .commands
            .iter()
            .map(|envelope| envelope.sequence())
            .collect::<Vec<_>>(),
        vec![2, 3, 4]
    );
}

/// Returning more envelopes than were taken breaks the queue bound: debug
/// builds stop on the assertion, release builds fail with an internal
/// error instead of silently leaving an over-full queue.
#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "command requeue exceeded the frozen queue length")
)]
fn requeue_beyond_the_taken_length_is_internal() {
    let mut state = queue(4, 4);
    let before = state.queued_command_len();
    let mut frozen = state.freeze_eligible(0);
    frozen.push(envelope(5));
    assert_eq!(
        state.requeue_frozen(frozen, before),
        Err(ServerError::Internal {
            invariant: "command requeue exceeded the frozen queue length",
        })
    );
    assert_eq!(state.queued_command_len(), 5, "nothing accepted is dropped");
}
