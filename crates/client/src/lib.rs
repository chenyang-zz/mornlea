//! Semantic client session, confirmed mirror, reversible prediction, and presentation frames.
//!
//! Depends only on `domain`, `protocol`, `world`, and `engine`; keep server, storage, and
//! presentation host code outside this crate.
//!
//! # Invariants
//! - Start at [`ClientCore::new`] and [`ClientEndpoint`] in [`contracts`]; [`session`] owns
//!   login, confirmed mirrors, and lifecycle over shared `protocol` codecs for Memory and TCP.
//! - [`input`] validates each bounded semantic input batch as a whole before advancing sequence
//!   numbers or committing view tokens; [`prediction`] replays pending inputs in the current epoch.
//! - `session::publication` assembles a complete candidate before consuming source state or
//!   retiring resources, and `presentation::frame` validates epoch, revision, family records,
//!   and resource budgets before publication so rejected frames leave the prior frame intact.
//! - The confirmed mirror owns compact immutable columns retired on chunk forget or epoch reset;
//!   [`preparation`] holds near/far terrain resource charges until reclaimed and drops stale epochs.

#![deny(unsafe_code)]

pub mod contracts;
pub mod input;
pub mod prediction;
pub mod preparation;
pub mod presentation;
pub mod session;

pub(crate) mod runtime_data;

pub use contracts::{
    ClientConfig, ClientCore, ClientEndpoint, ClientError, ClientIdentity, ClientLimits,
    ClientWorkBudget, CloseReason, ConfirmedRevision, Connector, ConnectorRegistry, Endpoint,
    FamilyKey, FamilyOperation, InputReceipt, MonotonicClock, ObservationKey, PreparationPort,
    RecordHeader, SessionEpoch, SessionPhase, StdMonotonicClock, StepReport, TransportLaunch,
    TransportPoll, TransportTicket,
};
pub use engine::native::contracts::raycast::RayFace;
pub use engine::native::contracts::world::{LodFace, LodQuad};
pub use input::{
    ClientIntent, ClientIntentKind, ContainerOperation, ContainerToken, CraftingViewToken,
    InputAction, InputAdmissionState, InputBatch, InputTranslator, LocalCueSource,
    LocalViewValidity, ValidatedInputBatch,
};
pub use prediction::{
    CrosshairTarget, JournalEntry, PlayerProjectionParts, PlayerProjectionState, TargetedBlock,
};
pub use preparation::{
    InvalidationReport, LightSummary, LodConfig, LodStep, OwnedLodRequest, OwnedMeshView,
    PreparationJob, PreparationPayload, PreparationResult, PreparationTicket, PreparedGeometry,
    PreparedResourceKey, RejectedPreparation, SectionKey, TerrainKey, TerrainVisibility, TilePos,
};
pub use presentation::geometry::{block_outline_boxes, drop_position};
pub use presentation::{
    AcceptedObservation, ActorDetail, ActorDimension, ActorId, ActorKind, AudioCueCategory,
    AudioCueRecord, AudioDedupDelta, AudioDedupKey, AudioProjection, AudioProjectionState,
    BoundedText, Correction, CorrectionReason, CueId, CueProvenance, DiagnosticProjectionState,
    DiagnosticRecord, EnvironmentView, ErrorClassCounters, FRAME_LAYOUT_MAJOR, FRAME_LAYOUT_MINOR,
    FamilyFrame, FamilyRecords, FinitePositive, FiniteRay, FiniteUnit, InputAdmissionOwner,
    InputReceiptState, InputRecord, InventoryTopic, InventoryUiRecord, InventoryUiView,
    LifecycleProjectionState, LifecycleRecord, LifecycleTransition, MovementIntent, OrderedRecord,
    PlayerViewRecord, PresentationFrame, ProjectionOrder, ProjectionView, ProjectionViewParts,
    PromptView, PublicationConsumption, PublicationOwners, PublicationReservation, QueueCounters,
    ResolvedActor, ResourceKey, SessionRecord, StableRecordKey, SurvivalView, TaskView,
    TerrainMaterial, TerrainRecord, TextKind, UiOutcome, WorldTopic, WorldUiRecord, WorldUiView,
};
pub use session::{
    ActorConfirmed, ConfirmedMirror, ConfirmedMirrorParts, InventoryConfirmed, WorldBlockCursor,
    WorldConfirmed, WorldUiConfirmed,
};
