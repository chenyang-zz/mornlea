use crate::identity::DomainError;
use crate::input::control::Command;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommandEnvelopeParts {
    pub tick: u64,
    pub session: u64,
    pub sequence: u64,
    pub arrival_index: u64,
    pub command: Command,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommandEnvelope {
    tick: u64,
    session: u64,
    sequence: u64,
    arrival_index: u64,
    command: Command,
}

impl CommandEnvelope {
    pub fn try_new(parts: CommandEnvelopeParts) -> Result<Self, DomainError> {
        Ok(Self {
            tick: parts.tick,
            session: parts.session,
            sequence: parts.sequence,
            arrival_index: parts.arrival_index,
            command: parts.command,
        })
    }

    pub fn tick(self) -> u64 {
        self.tick
    }

    pub fn session(self) -> u64 {
        self.session
    }

    pub fn sequence(self) -> u64 {
        self.sequence
    }

    pub fn arrival_index(self) -> u64 {
        self.arrival_index
    }

    pub fn command(self) -> Command {
        self.command
    }
}

/// Fixed-capacity reusable key storage for [`order_commands`]; never grows implicitly.
#[derive(Clone, Debug)]
pub struct CommandOrderScratch {
    keys: Vec<(u64, u64, u64)>,
}

impl CommandOrderScratch {
    pub fn try_with_capacity(max_commands: usize) -> Result<Self, DomainError> {
        let mut keys: Vec<(u64, u64, u64)> = Vec::new();
        keys.try_reserve_exact(max_commands)
            .map_err(|_| DomainError::InsufficientScratch)?;
        keys.resize(max_commands, (0, 0, 0));
        Ok(Self { keys })
    }

    pub fn capacity(&self) -> usize {
        self.keys.len()
    }
}

/// Validates arrival-key uniqueness and sorts `commands` in place by `(tick, session, sequence, arrival_index)`.
/// Leaves `commands` unchanged on error and performs no allocations.
pub fn order_commands(
    commands: &mut [CommandEnvelope],
    scratch: &mut CommandOrderScratch,
) -> Result<(), DomainError> {
    if commands.len() > scratch.capacity() {
        return Err(DomainError::InsufficientScratch);
    }
    let keys = &mut scratch.keys[..commands.len()];
    for (key, envelope) in keys.iter_mut().zip(commands.iter()) {
        *key = (
            envelope.tick(),
            envelope.session(),
            envelope.arrival_index(),
        );
    }
    keys.sort_unstable();
    for pair in keys.windows(2) {
        if pair[0] == pair[1] {
            return Err(DomainError::DuplicateArrival);
        }
    }
    commands.sort_unstable_by_key(|envelope| {
        (
            envelope.tick(),
            envelope.session(),
            envelope.sequence(),
            envelope.arrival_index(),
        )
    });
    Ok(())
}
