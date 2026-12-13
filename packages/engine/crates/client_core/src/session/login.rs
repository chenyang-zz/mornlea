//! The sole live session composes the accepted transport, mirror and publication owners.
//! Wire packets use the shared protocol codec; observations retire only at full-frame commit.

use std::collections::VecDeque;
use std::num::NonZeroU64;

mod connection;
mod frames;
mod live;
mod step;
use frames::{
    handle_frame, hello_frame_bytes, install_frame, login_frame_bytes, prepare_frame,
    transport_close_reason,
};

#[path = "publication.rs"]
mod publication;
use std::sync::Arc;
use std::time::{Duration, Instant};

use domain::{BlockPos, ChunkPos, Dimension, Event, Identities, PlayerId};
use protocol::{
    ClientHello, ClientPacket, KeepAliveReply, LoginStart, ProtocolCodec, ProtocolError,
    ServerPacket, State, encode_client_into, read_frame_ref, write_frame,
};

use crate::contracts::{
    ClientConfig, ClientEndpoint, ClientError, ClientIdentity, ClientLimits, ClientWorkBudget,
    CloseReason, ConfirmedRevision, Connector, ConnectorRegistry, Endpoint, FAMILY_SESSION,
    FamilyKey, FamilyOperation, InputReceipt, MonotonicClock, ObservationKey, RecordHeader,
    SessionEpoch, SessionPhase, StepReport, TransportPoll, TransportTicket,
};
use crate::input::{ClientIntentKind, InputAdmissionState, InputBatch, InputTranslator};
use crate::prediction::{MiningFeedback, PlayerProjectionState, PredictionReplay};
use crate::preparation::{LodConfig, LodStep, PreparationQueue};
use crate::preparation::{lod::LodSelection, near::NearScheduler};
use crate::presentation::AudioProjectionState;
use crate::presentation::assembly::{commit_publication, prepare_publication};
use crate::presentation::family_terrain::TerrainPublisher;
use crate::presentation::frame::{
    FamilyFrame, FamilyRecords, LifecycleRecord, PresentationFrame, SessionRecord,
};
use crate::presentation::{AcceptedObservation, BoundedText, LifecycleProjectionState, TextKind};
use crate::presentation::{
    MovementIntent, Pose, ProjectionView, PublicationConsumption, PublicationOwners,
};
use crate::session::io::TcpConnector;
use crate::session::lifecycle::{
    LifecycleInvalidation, LifecycleOwner, close_projection, open_projection, reset_projection,
};
use crate::session::mirror::MirrorProvider;
use engine::native::contracts::{MeshRegistry, WorldgenParams};

/// The login/session state machine over the injected substitution ports.
///
/// One `LoginSession` owns at most one live epoch. Every mutation runs through
/// the checked paths of the contract landing: epochs are issued from a checked
/// nonzero counter, the transport is acquired through `try_connect` and
/// released exactly once, and every publication is a validator-checked frame.
pub struct LoginSession {
    pub(crate) parallel_near: bool,
    limits: ClientLimits,
    hello_timeout: Duration,
    login_timeout: Duration,
    clock: Arc<dyn MonotonicClock>,
    connectors: Arc<ConnectorRegistry>,
    tcp: Arc<dyn Connector>,
    owner: LifecycleOwner,
    session: Option<LiveSession>,
}

/// The state of one live epoch.
struct LiveSession {
    epoch: SessionEpoch,
    phase: SessionPhase,
    endpoint: Endpoint,
    identity: ClientIdentity,
    connector: Arc<dyn Connector>,
    ticket: TransportTicket,
    hello_deadline: Instant,
    login_deadline: Option<Instant>,
    /// The complete login start frame, encoded once at connect and sent only
    /// after a validated server hello admits the handshake.
    login_frame: Vec<u8>,
    /// Complete outbound frames retained after a `Capacity` or `Io` send
    /// refusal; the head is retried before any new poll.
    outbound: VecDeque<Vec<u8>>,
    codec: ProtocolCodec,
    mirror: MirrorProvider,
    prediction: PredictionReplay,
    player_source: Option<(u64, Dimension, bool)>,
    effects_cursor: usize,
    world_seed: Option<u64>,
    admission: InputAdmissionState,
    /// Correlated journal facts remain owned until their whole publication commits.
    confirmations: Vec<(u64, ClientIntentKind, Option<u64>)>,
    limits: ClientLimits,
    lifecycle: LifecycleProjectionState,
    player_id: Option<PlayerId>,
    terminal: Option<CloseReason>,
    pending_terminal: Option<CloseReason>,
    audio: AudioProjectionState,
    preparation: PreparationQueue,
    near: NearScheduler,
    terrain: TerrainPublisher,
    registry: Arc<MeshRegistry>,
    far: Option<(LodSelection, Arc<WorldgenParams>)>,
    terrain_generation: u64,
    visible: Option<Arc<PresentationFrame>>,
    frame_index: u64,
    queue_high_water: crate::presentation::QueueCounters,
    /// Invalid wire observations remain visible in epoch diagnostics after consumption.
    rejected_inbound: u64,
}

fn queue_control(session: &mut LiveSession, frame: Vec<u8>) -> Result<(), ClientError> {
    let count = session.outbound.len() + session.admission.outbound_records() + 1;
    let bytes = session
        .outbound
        .iter()
        .try_fold(session.admission.outbound_bytes(), |held, value| {
            held.checked_add(value.len())
        })
        .and_then(|held| held.checked_add(frame.len()))
        .ok_or(ClientError::Capacity)?;
    if count > session.limits.outbound_commands() || bytes > session.limits.outbound_bytes() {
        return Err(ClientError::Capacity);
    }
    session.outbound.push_back(frame);
    publication::observe_queues(session);
    Ok(())
}
