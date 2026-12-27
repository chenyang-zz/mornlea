//! The frozen C1 external contract: epochs, limits, errors, endpoint and
//! transport substitution ports, the shared family header and the bounded
//! preparation port.
//!
//! Every checked struct here has private fields and a validated creation
//! path; validation precedes any state change, and every bound admits N and
//! rejects N + 1 with a typed `ClientError::Capacity` before allocation,
//! sequence advance or partial publication. The numeric values frozen here
//! come from the measured client capability inventory: the fixed ceilings
//! (128 input actions, 4096 message/mesh work items, 2 MiB protocol body,
//! 256 journal entries) plus the measured revision of the inbound receiver
//! (8192, which contains every supported run) and the proposed retained
//! bounds (8 MiB inbound/outbound/frame bytes, 4104 outbound commands,
//! 4096 preparation results, 64 MiB preparation bytes, 4096 family records).

use std::num::NonZeroU64;

use crate::presentation::BoundedText;

/// The session epoch: a nonzero identity of one connection attempt.
///
/// A pending connection already owns an epoch; reset issues a new one and old
/// epochs never resurrect. The value is a client-issued identity, not a
/// fabricated server tick.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SessionEpoch(NonZeroU64);

impl SessionEpoch {
    pub fn try_new(value: u64) -> Result<Self, ClientError> {
        let value = NonZeroU64::try_from(value).map_err(|_| ClientError::InvalidInput)?;
        Ok(Self(value))
    }

    pub fn get(self) -> u64 {
        self.0.get()
    }
}

/// The confirmed revision: one complete accepted authoritative observation.
///
/// Zero is reserved for pending-connection local, session, lifecycle,
/// diagnostics and local input frames before the first complete server
/// observation; the revision increases exactly once per complete accepted
/// observation and never regresses.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ConfirmedRevision(u64);

impl ConfirmedRevision {
    pub fn new(value: u64) -> Self {
        Self(value)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

/// The closed failure class set every client-core rejection reports.
///
/// Validation failures precede allocation and never publish a partial frame;
/// the class is the only failure surface, so consumers classify without
/// inspecting internals.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClientError {
    InvalidInput,
    IncompatibleVersion,
    InvalidState,
    StaleEpoch,
    Capacity,
    Timeout,
    Disconnected,
    Io,
    Internal,
}

/// The monotonic session phase. It only advances within one epoch; a reset
/// starts a fresh epoch at `Disconnected`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionPhase {
    Disconnected,
    Connecting,
    Handshaking,
    Admitted,
    Closing,
}

/// The local close reason of a terminal session observation.
///
/// Source disconnect and login-reject text is preserved byte-for-byte as
/// `Control` bounded text; no other prose is invented here.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CloseReason {
    LocalClose,
    RemoteDisconnect(BoundedText),
    LoginRejected(BoundedText),
    Timeout,
    Capacity,
    Internal,
}

/// The frozen client limits, measured by the prerequisite inventory.
///
/// `try_new` publishes the frozen values; `try_new_with` admits a
/// configuration that is nonzero and at or below each frozen ceiling, so a
/// tighter cap is a legal deployment choice while an injected over-limit
/// value is rejected before any state change. Accessors are read-only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClientLimits {
    queued_input_events: usize,
    inbound_observations: usize,
    inbound_bytes: usize,
    outbound_commands: usize,
    outbound_bytes: usize,
    prediction_journal: usize,
    message_work: usize,
    mesh_work: usize,
    preparation_results: usize,
    preparation_bytes: usize,
    family_records: usize,
    frame_bytes: usize,
}

/// The fixed and measured ceiling each limit may not exceed.
///
/// The frozen contract values and the maximum an injected configuration may
/// name are the same numbers: the queue byte, 8192 observation record, 4096
/// pending-preparation and 8 MiB frame bounds contain every supported run of
/// the measured inventory, and 4 MiB is invalid for the 4,325,408-byte world
/// aggregate.
impl ClientLimits {
    pub const MAX_QUEUED_INPUT_EVENTS: usize = 128;
    pub const MAX_INBOUND_OBSERVATIONS: usize = 8192;
    pub const MAX_INBOUND_BYTES: usize = 8 << 20;
    pub const MAX_OUTBOUND_COMMANDS: usize = 4104;
    pub const MAX_OUTBOUND_BYTES: usize = 8 << 20;
    pub const MAX_PREDICTION_JOURNAL: usize = 256;
    pub const MAX_MESSAGE_WORK: usize = 4096;
    pub const MAX_MESH_WORK: usize = 4096;
    pub const MAX_PREPARATION_RESULTS: usize = 4096;
    pub const MAX_PREPARATION_BYTES: usize = 64 << 20;
    pub const MAX_FAMILY_RECORDS: usize = 4096;
    pub const MAX_FRAME_BYTES: usize = 8 << 20;

    /// Publishes the frozen measured values.
    pub fn try_new() -> Result<Self, ClientError> {
        Self::try_new_with(
            Self::MAX_QUEUED_INPUT_EVENTS,
            Self::MAX_INBOUND_OBSERVATIONS,
            Self::MAX_INBOUND_BYTES,
            Self::MAX_OUTBOUND_COMMANDS,
            Self::MAX_OUTBOUND_BYTES,
            Self::MAX_PREDICTION_JOURNAL,
            Self::MAX_MESSAGE_WORK,
            Self::MAX_MESH_WORK,
            Self::MAX_PREPARATION_RESULTS,
            Self::MAX_PREPARATION_BYTES,
            Self::MAX_FAMILY_RECORDS,
            Self::MAX_FRAME_BYTES,
        )
    }

    /// Admits a configuration at or below every frozen ceiling.
    ///
    /// A zero limit would make the matching owner reject every batch, so it
    /// is an invalid configuration rather than a degenerate one; the check
    /// runs before the value is stored, so no partially configured limits
    /// value can exist.
    #[allow(clippy::too_many_arguments)]
    pub fn try_new_with(
        queued_input_events: usize,
        inbound_observations: usize,
        inbound_bytes: usize,
        outbound_commands: usize,
        outbound_bytes: usize,
        prediction_journal: usize,
        message_work: usize,
        mesh_work: usize,
        preparation_results: usize,
        preparation_bytes: usize,
        family_records: usize,
        frame_bytes: usize,
    ) -> Result<Self, ClientError> {
        let ok = |value: usize, max: usize| value != 0 && value <= max;
        if !ok(queued_input_events, Self::MAX_QUEUED_INPUT_EVENTS)
            || !ok(inbound_observations, Self::MAX_INBOUND_OBSERVATIONS)
            || !ok(inbound_bytes, Self::MAX_INBOUND_BYTES)
            || !ok(outbound_commands, Self::MAX_OUTBOUND_COMMANDS)
            || !ok(outbound_bytes, Self::MAX_OUTBOUND_BYTES)
            || !ok(prediction_journal, Self::MAX_PREDICTION_JOURNAL)
            || !ok(message_work, Self::MAX_MESSAGE_WORK)
            || !ok(mesh_work, Self::MAX_MESH_WORK)
            || !ok(preparation_results, Self::MAX_PREPARATION_RESULTS)
            || !ok(preparation_bytes, Self::MAX_PREPARATION_BYTES)
            || !ok(family_records, Self::MAX_FAMILY_RECORDS)
            || !ok(frame_bytes, Self::MAX_FRAME_BYTES)
        {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            queued_input_events,
            inbound_observations,
            inbound_bytes,
            outbound_commands,
            outbound_bytes,
            prediction_journal,
            message_work,
            mesh_work,
            preparation_results,
            preparation_bytes,
            family_records,
            frame_bytes,
        })
    }

    pub fn queued_input_events(&self) -> usize {
        self.queued_input_events
    }

    pub fn inbound_observations(&self) -> usize {
        self.inbound_observations
    }

    pub fn inbound_bytes(&self) -> usize {
        self.inbound_bytes
    }

    pub fn outbound_commands(&self) -> usize {
        self.outbound_commands
    }

    pub fn outbound_bytes(&self) -> usize {
        self.outbound_bytes
    }

    pub fn prediction_journal(&self) -> usize {
        self.prediction_journal
    }

    pub fn message_work(&self) -> usize {
        self.message_work
    }

    pub fn mesh_work(&self) -> usize {
        self.mesh_work
    }

    pub fn preparation_results(&self) -> usize {
        self.preparation_results
    }

    pub fn preparation_bytes(&self) -> usize {
        self.preparation_bytes
    }

    pub fn family_records(&self) -> usize {
        self.family_records
    }

    pub fn frame_bytes(&self) -> usize {
        self.frame_bytes
    }
}

/// The per-step work demand. Message and mesh limits can be zero and are
/// rechecked by `step` before any dequeue. Full frames include far terrain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClientWorkBudget {
    messages: u16,
    meshes: u16,
    far_terrain: bool,
}

impl ClientWorkBudget {
    pub const MAX_PER_STEP: u16 = 4096;

    pub fn try_new(messages: u16, meshes: u16) -> Result<Self, ClientError> {
        if messages > Self::MAX_PER_STEP || meshes > Self::MAX_PER_STEP {
            return Err(ClientError::Capacity);
        }
        Ok(Self {
            messages,
            meshes,
            far_terrain: true,
        })
    }

    #[must_use]
    pub fn with_far_terrain(mut self, enabled: bool) -> Self {
        self.far_terrain = enabled;
        self
    }

    pub fn messages(&self) -> u16 {
        self.messages
    }

    pub fn meshes(&self) -> u16 {
        self.meshes
    }

    pub fn far_terrain(&self) -> bool {
        self.far_terrain
    }
}

/// The local admission receipt of one input batch.
///
/// A valid receipt attests local admission only; it is never a server
/// confirmation and implies no authoritative outcome.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputReceipt {
    Noop,
    Queued {
        epoch: SessionEpoch,
        first_sequence: Option<u64>,
        sequenced_count: u16,
        chat_count: u16,
    },
}

/// What one step drained and what remains owned work.
///
/// Pending counts describe owned accepted work, never dropped records.
#[derive(Clone, Debug, PartialEq)]
pub struct StepReport {
    epoch: SessionEpoch,
    confirmed_revision: ConfirmedRevision,
    frame_index: u64,
    processed_messages: u16,
    processed_meshes: u16,
    pending_input: usize,
    pending_inbound: usize,
    pending_preparation: usize,
    terminal: Option<CloseReason>,
}

impl StepReport {
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        epoch: SessionEpoch,
        confirmed_revision: ConfirmedRevision,
        frame_index: u64,
        processed_messages: u16,
        processed_meshes: u16,
        pending_input: usize,
        pending_inbound: usize,
        pending_preparation: usize,
        terminal: Option<CloseReason>,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            epoch,
            confirmed_revision,
            frame_index,
            processed_messages,
            processed_meshes,
            pending_input,
            pending_inbound,
            pending_preparation,
            terminal,
        })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn confirmed_revision(&self) -> ConfirmedRevision {
        self.confirmed_revision
    }

    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    pub fn processed_messages(&self) -> u16 {
        self.processed_messages
    }

    pub fn processed_meshes(&self) -> u16 {
        self.processed_meshes
    }

    pub fn pending_input(&self) -> usize {
        self.pending_input
    }

    pub fn pending_inbound(&self) -> usize {
        self.pending_inbound
    }

    pub fn pending_preparation(&self) -> usize {
        self.pending_preparation
    }

    pub fn terminal(&self) -> Option<&CloseReason> {
        self.terminal.as_ref()
    }
}

mod family;
mod preparation;
mod transport;
pub use family::*;
pub use preparation::*;
pub use transport::*;

#[cfg(test)]
mod registered_label_tests;
