use std::collections::VecDeque;
use std::num::NonZeroU64;

mod connection;
mod frames;
mod live;
mod step;
use frames::{
    handle_frame, install_frame, login_frame_bytes, prepare_frame, transport_close_reason,
};

#[path = "publication.rs"]
mod publication;
use std::sync::Arc;
use std::time::{Duration, Instant};

use domain::{BlockPos, ChunkPos, Dimension, Event, PlayerId};
use protocol::{
    ClientPacket, KeepAliveReply, LoginStart, ProtocolCodec, ProtocolError, ServerPacket, State,
    encode_client_into, read_frame_ref, write_frame,
};

use crate::contracts::{
    ClientConfig, ClientEndpoint, ClientError, ClientIdentity, ClientLimits, ClientWorkBudget,
    CloseReason, ConfirmedRevision, Connector, ConnectorRegistry, Endpoint, FAMILY_SESSION,
    FamilyKey, FamilyOperation, InputReceipt, MonotonicClock, ObservationKey, RecordHeader,
    SessionEpoch, SessionPhase, StepReport, TransportPoll, TransportTicket,
};
use crate::input::{ClientIntentKind, InputAdmissionState, InputBatch, InputTranslator};
use crate::prediction::{
    MiningFeedback, PlayerProjectionParts, PlayerProjectionState, PredictionReplay,
};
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
    MovementIntent, Pose, ProjectionView, ProjectionViewParts, PublicationConsumption,
    PublicationOwners,
};
use crate::session::io::TcpConnector;
use crate::session::lifecycle::{
    LifecycleInvalidation, LifecycleOwner, close_projection, open_projection, reset_projection,
};
use crate::session::mirror::MirrorProvider;
use engine::native::contracts::{MeshRegistry, WorldgenParams};

/// The login/session state machine over the injected substitution ports.
pub struct LoginSession {
    pub(crate) parallel_near: bool,
    limits: ClientLimits,
    login_timeout: Duration,
    clock: Arc<dyn MonotonicClock>,
    connectors: Arc<ConnectorRegistry>,
    tcp: Arc<dyn Connector>,
    owner: LifecycleOwner,
    session: Option<LiveSession>,
}

struct LiveSession {
    epoch: SessionEpoch,
    phase: SessionPhase,
    endpoint: Endpoint,
    identity: ClientIdentity,
    connector: Arc<dyn Connector>,
    ticket: TransportTicket,
    login_deadline: Instant,
    outbound: VecDeque<Vec<u8>>,
    codec: ProtocolCodec,
    mirror: MirrorProvider,
    prediction: PredictionReplay,
    player_source: Option<(u64, Dimension, bool)>,
    effects_cursor: usize,
    world_seed: Option<u64>,
    world_preset: domain::WorldPreset,
    admission: InputAdmissionState,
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
