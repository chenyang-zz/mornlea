//! Retryable shutdown: one final unpublished tick and ordered closure.

use std::time::{Duration, Instant};

use super::contracts::{
    ActorPersistence, AgentHandle, Clock, Deadline, FinalReducer, McpLifecycle, MemoryFinalizer,
    Operation, SaveKey, ServerError, ServerPhase, ShutdownFailure, ShutdownPhase, ShutdownReport,
    StoreHandle, WorkerLifecycle,
};
use super::state::AuthorityState;

/// Mutable lifecycle ports for one shutdown attempt.
pub struct ShutdownPorts<'a> {
    pub reducer: &'a mut dyn FinalReducer,
    pub workers: &'a mut dyn WorkerLifecycle,
    pub actors: &'a mut dyn ActorPersistence,
    pub memory: &'a mut dyn MemoryFinalizer,
    pub store: &'a mut dyn StoreHandle,
    pub agent: &'a mut dyn AgentHandle,
    pub mcp: &'a mut dyn McpLifecycle,
    pub clock: &'a dyn Clock,
}

/// Runs the resumable shutdown phase machine; completed phases are never replayed and `Closed` is idempotent.
pub fn shutdown(
    state: &mut AuthorityState,
    ports: &mut ShutdownPorts<'_>,
    deadline: Deadline,
) -> Result<ShutdownReport, ShutdownFailure> {
    if state.phase() == ServerPhase::Closed {
        return Ok(state.shutdown_progress());
    }
    let mut report = state.shutdown_progress();
    for phase in ShutdownPhase::successors() {
        if *phase == ShutdownPhase::Closed {
            break;
        }
        if report.completed.contains(phase) {
            continue;
        }
        if deadline.expired(ports.clock.monotonic()) {
            if *phase == ShutdownPhase::FinalizeMemory {
                report.outstanding = ports.memory.pending().outstanding;
            }
            let error = ServerError::Timeout {
                operation: Operation::Shutdown,
            };
            return Err(fail(state, report, *phase, error));
        }
        if let Err(error) = run_phase(state, ports, *phase, &mut report, deadline) {
            return Err(fail(state, report, *phase, error));
        }
        report.completed.push(*phase);
        report.next = phase.next();
        state.record_progress(report.clone());
    }
    state.mark_closed();
    Ok(state.shutdown_progress())
}

fn run_phase(
    state: &mut AuthorityState,
    ports: &mut ShutdownPorts<'_>,
    phase: ShutdownPhase,
    report: &mut ShutdownReport,
    deadline: Deadline,
) -> Result<(), ServerError> {
    match phase {
        ShutdownPhase::StopAdmission => {
            let _ = state.begin_close();
            Ok(())
        }
        ShutdownPhase::FinalTick => {
            let tick = state.run_final(ports.reducer)?;
            report.final_tick = Some(tick);
            Ok(())
        }
        ShutdownPhase::Freeze => {
            let _ = state.freeze();
            if let Some(lease) = ports.agent.freeze(ports.clock) {
                ports.memory.bind_frozen_lease(&lease)?;
            }
            Ok(())
        }
        ShutdownPhase::WaitWorkers => {
            ports.workers.stop_new()?;
            ports.workers.cancel()?;
            ports.workers.wait(deadline)
        }
        ShutdownPhase::FinalizeMemory => {
            finalize_memory(state, ports.memory, ports.clock, deadline, report)
        }
        ShutdownPhase::FlushPlayers => {
            if let Some(error) = state.tick_failure() {
                return Err(error);
            }
            flush_lane(state, ports, phase, deadline, report)
        }
        ShutdownPhase::FlushWorld => flush_lane(state, ports, phase, deadline, report),
        ShutdownPhase::FlushCompanions
        | ShutdownPhase::FlushHostiles
        | ShutdownPhase::FlushPassives
        | ShutdownPhase::FlushMetadata => flush_family(state, ports, phase, deadline, report),
        ShutdownPhase::StoreSync => {
            ports.store.sync(deadline)?;
            report.outstanding = 0;
            Ok(())
        }
        ShutdownPhase::ReleaseAgent => {
            if let Some(lease) = ports.agent.freeze(ports.clock) {
                ports.agent.release(&lease, deadline)?;
            }
            Ok(())
        }
        ShutdownPhase::AgentClose => ports.agent.close(deadline),
        ShutdownPhase::McpClose => ports.mcp.close(deadline),
        ShutdownPhase::StoreClose => ports.store.close(deadline),
        ShutdownPhase::CloseWorkers => ports.workers.close(deadline),
        ShutdownPhase::Closed => Ok(()),
    }
}

pub(crate) fn finalize_memory(
    authority: &mut AuthorityState,
    memory: &mut dyn MemoryFinalizer,
    clock: &dyn Clock,
    deadline: Deadline,
    report: &mut ShutdownReport,
) -> Result<(), ServerError> {
    report.outstanding = memory.pending().outstanding;
    let remaining = deadline
        .instant()
        .saturating_duration_since(clock.monotonic());
    let wall_deadline = Instant::now() + remaining.min(Duration::from_secs(30));
    if let Err(error) = memory.begin_attempt(deadline) {
        report.outstanding = memory.pending().outstanding;
        return Err(error);
    }
    loop {
        if deadline.expired(clock.monotonic()) || Instant::now() >= wall_deadline {
            report.outstanding = memory.pending().outstanding;
            return Err(ServerError::Timeout {
                operation: Operation::Shutdown,
            });
        }
        let progress = match memory.drain_authority(authority, deadline) {
            Ok(memory) => memory,
            Err(error) => {
                report.outstanding = memory.pending().outstanding;
                return Err(error);
            }
        };
        report.outstanding = progress.outstanding.max(memory.pending().outstanding);
        if deadline.expired(clock.monotonic()) || Instant::now() >= wall_deadline {
            report.outstanding = memory.pending().outstanding;
            return Err(ServerError::Timeout {
                operation: Operation::Shutdown,
            });
        }
        if report.outstanding == 0 {
            return Ok(());
        }
        std::thread::sleep(
            Duration::from_millis(1).min(wall_deadline.saturating_duration_since(Instant::now())),
        );
    }
}

/// Fixed shutdown flush barrier order; each family must become durable before the next starts.
pub const FLUSH_ORDER: [ShutdownPhase; 6] = [
    ShutdownPhase::FlushPlayers,
    ShutdownPhase::FlushCompanions,
    ShutdownPhase::FlushHostiles,
    ShutdownPhase::FlushPassives,
    ShutdownPhase::FlushWorld,
    ShutdownPhase::FlushMetadata,
];

/// Selects the save keys for one flush phase; aggregate families and metadata are always visited once.
pub fn family_keys(phase: ShutdownPhase, pending: &[SaveKey]) -> Vec<SaveKey> {
    match phase {
        ShutdownPhase::FlushPlayers | ShutdownPhase::FlushWorld => pending
            .iter()
            .filter(|key| flush_phase(key) == phase)
            .cloned()
            .collect(),
        ShutdownPhase::FlushCompanions => vec![SaveKey::Companions],
        ShutdownPhase::FlushHostiles => vec![SaveKey::Hostiles],
        ShutdownPhase::FlushPassives => vec![SaveKey::Passives],
        ShutdownPhase::FlushMetadata => vec![SaveKey::Metadata],
        _ => Vec::new(),
    }
}

/// The flush phase that owns one save key. Pure; a store uses it to keep
/// every write it issues during a phase inside that phase's family.
pub fn flush_phase(key: &SaveKey) -> ShutdownPhase {
    match key {
        SaveKey::Player(_) => ShutdownPhase::FlushPlayers,
        SaveKey::Companions => ShutdownPhase::FlushCompanions,
        SaveKey::Hostiles => ShutdownPhase::FlushHostiles,
        SaveKey::Passives => ShutdownPhase::FlushPassives,
        SaveKey::Chunk(_) => ShutdownPhase::FlushWorld,
        SaveKey::Metadata => ShutdownPhase::FlushMetadata,
    }
}

fn flush_lane(
    state: &mut AuthorityState,
    ports: &mut ShutdownPorts<'_>,
    phase: ShutdownPhase,
    deadline: Deadline,
    report: &mut ShutdownReport,
) -> Result<(), ServerError> {
    let frozen = state.freeze();
    for key in family_keys(phase, &frozen.save_keys) {
        let flushed = ports.actors.flush_authority(state, key, deadline)?;
        report.durable = report.durable.saturating_add(flushed.durable);
    }
    Ok(())
}

fn flush_family(
    state: &mut AuthorityState,
    ports: &mut ShutdownPorts<'_>,
    phase: ShutdownPhase,
    deadline: Deadline,
    report: &mut ShutdownReport,
) -> Result<(), ServerError> {
    for family in family_keys(phase, &[]) {
        let flushed = ports.actors.flush_authority(state, family, deadline)?;
        report.durable = report.durable.saturating_add(flushed.durable);
        report.failed = report.failed.saturating_add(flushed.failed);
        report.outstanding = flushed.outstanding;
    }
    Ok(())
}

fn fail(
    state: &mut AuthorityState,
    mut report: ShutdownReport,
    phase: ShutdownPhase,
    error: ServerError,
) -> ShutdownFailure {
    report.next = phase;
    report.failed = report.failed.saturating_add(1);
    report.retryable = state.tick_failure().is_none() && is_transient(&error);
    if state.phase() == ServerPhase::Running {
        let _ = state.begin_close();
    }
    state.record_progress(report.clone());
    ShutdownFailure { error, report }
}

pub(crate) fn is_transient(error: &ServerError) -> bool {
    matches!(
        error,
        ServerError::Timeout { .. }
            | ServerError::Io { .. }
            | ServerError::Cancelled
            | ServerError::Disconnected
            | ServerError::Agent { .. }
    )
}

#[cfg(test)]
mod flush_order_tests;
