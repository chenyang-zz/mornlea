//! The owned C2 semantic records, the checked family frame representation
//! and the frame validator.
//!
//! Every family record carries one shared checked header; every `Option` is a
//! tagged value, never a magic zero; and `validated_size` counts the entire
//! owned payload once per family and once per frame. The validator belongs to
//! this contract landing: it rejects a family count above the frozen ceiling
//! and a total above the frozen frame cap, mixed epoch or revision, duplicate
//! family keys, incompatible layout versions and revision-zero frames that
//! carry world records, before one immutable `Arc` is swapped. The real
//! assembler and the atomic swap are a later serial provider.

use crate::prediction::MiningFeedback;
use domain::{ChatBody, MiningState, PlayerId};

use crate::contracts::{
    ClientError, ClientLimits, CloseReason, ConfirmedRevision, FAMILY_ACTORS, FAMILY_AUDIO_CUES,
    FAMILY_DIAGNOSTICS, FAMILY_INPUT, FAMILY_INVENTORY_UI, FAMILY_LIFECYCLE, FAMILY_PLAYER_VIEW,
    FAMILY_SESSION, FAMILY_TERRAIN, FAMILY_WORLD_UI, FamilyKey, RecordHeader, SessionEpoch,
    SessionPhase,
};
use crate::input::{ClientIntentKind, ContainerToken};
use crate::preparation::{LightSummary, PreparedResourceKey, TerrainKey, TerrainVisibility};
use crate::presentation::{
    BoundedText, Correction, CueId, CueProvenance, ErrorClassCounters, FinitePositive, FiniteRay,
    FiniteUnit, InventoryUiView, MovementIntent, Pose, ProducerIdentity, QueueCounters,
    ResourceKey, UiOutcome, WorldUiView,
};

mod actors;
mod audio;
mod bytes;
mod families;
mod lifecycle;
mod player_view;
mod session_input;
mod terrain;
mod ui;
use bytes::{
    actor_record_bytes, audio_cue_record_bytes, diagnostic_record_bytes, input_record_bytes,
    inventory_ui_record_bytes, lifecycle_record_bytes, player_view_record_bytes,
    session_record_bytes, terrain_record_bytes, world_ui_record_bytes,
};

/// The `session@1` record: protocol hello/login/disconnect meaning with a
/// monotonic phase and exactly one terminal record per epoch.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionRecord {
    header: RecordHeader,
    phase: SessionPhase,
    player_id: Option<PlayerId>,
    terminal: Option<CloseReason>,
}

/// The receipt state of one locally admitted or acknowledged input record.
/// Chat is never labeled confirmed merely because similar chat text arrives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputReceiptState {
    Queued,
    Rejected { class: ClientError },
    Confirmed { server_tick: Option<u64> },
}

/// The `input@1` record: local semantic ingress and any correlatable server
/// acknowledgment. No device scan code and no fabricated confirmation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputRecord {
    header: RecordHeader,
    local_sequence: Option<u64>,
    intent_kind: ClientIntentKind,
    receipt: InputReceiptState,
}

/// The terrain material class of one published section or tile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerrainMaterial {
    Opaque,
    Cutout,
    Water,
}

/// The `terrain@1` record: chunk snapshot, change or forget plus preparation,
/// with no GPU handle and an ordered remove before same-key reuse.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainRecord {
    header: RecordHeader,
    dimension: domain::Dimension,
    key: TerrainKey,
    content_revision: u64,
    generation: u64,
    material: TerrainMaterial,
    visibility: TerrainVisibility,
    light: LightSummary,
    resource: Option<PreparedResourceKey>,
}

/// The closed actor kind set, in contract variant order.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ActorKind {
    RemotePlayer,
    Drop,
    Hostile,
    Passive,
    Projectile,
    Companion,
}

/// The closed actor identity union. The tag must match `ActorRecord.kind`
/// and every source identity is preserved without numeric conversion.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ActorId {
    RemotePlayer(PlayerId),
    Drop(domain::DropId),
    Hostile(domain::HostileId),
    Passive(domain::PassiveId),
    Projectile(domain::ProjectileId),
    Companion(domain::CompanionId),
}

/// The actor dimension. Typed F1 actor dimensions are `Known`; the accepted
/// drop identity deliberately carries an open raw dimension that is never
/// silently coerced into a known world.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ActorDimension {
    Known(domain::Dimension),
    DropRaw(i32),
}

/// The kind-tagged actor detail union. The detail tag must match the record
/// kind; `None` is legal only for a packet with no additional actor fields.
#[derive(Clone, Debug, PartialEq)]
pub enum ActorDetail {
    RemotePlayer {
        display_name: Option<BoundedText>,
        reset: Option<bool>,
    },
    Drop {
        block_index: u32,
        stack: domain::ItemStack,
    },
    Hostile {
        archetype: u8,
        health: u8,
    },
    Passive {
        health: Option<u8>,
        grazing: Option<u8>,
        despawn_reason: Option<domain::PassiveDespawnReason>,
    },
    Projectile {
        archetype: Option<u8>,
    },
    Companion {
        name: Option<BoundedText>,
        reset: Option<bool>,
    },
}

/// The `actors@1` record: one actor observation with kind and dimension as
/// part of its identity. A late packet cannot resurrect a despawn.
#[derive(Clone, Debug, PartialEq)]
pub struct ActorRecord {
    header: RecordHeader,
    kind: ActorKind,
    id: ActorId,
    dimension: ActorDimension,
    position: Option<[f64; 3]>,
    yaw: Option<f64>,
    pitch: Option<f64>,
    velocity: Option<[f64; 3]>,
    detail: Option<ActorDetail>,
}

/// The `player-view@1` record. The predicted pose is always explicitly
/// attributed and a correction cannot relabel it confirmed.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerViewRecord {
    header: RecordHeader,
    confirmed_pose: Pose,
    predicted_pose: Option<Pose>,
    look_ray: Option<FiniteRay>,
    movement: MovementIntent,
    correction: Option<Correction>,
    mining: MiningState,
    mining_feedback: MiningFeedback,
    pose: domain::PlayerPose,
    eye_height: f32,
}

/// The `inventory-ui@1` record: the closed checked view payloads replace any
/// loose optional-field combination. Token/revision ownership and item
/// conservation stay in server authority.
#[derive(Clone, Debug, PartialEq)]
pub struct InventoryUiRecord {
    header: RecordHeader,
    view: InventoryUiView,
    token: Option<ContainerToken>,
    outcome: Option<UiOutcome>,
}

/// The `world-ui@1` record: one accepted revision per complete source
/// observation, with bounded display text.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldUiRecord {
    header: RecordHeader,
    view: WorldUiView,
}

/// The audio cue category.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioCueCategory {
    Ui,
    Footstep,
    World,
    Combat,
    Ambient,
}

/// The `audio-cues@1` record: semantic cue only, no device or stream.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioCueRecord {
    header: RecordHeader,
    cue_id: CueId,
    provenance: CueProvenance,
    category: AudioCueCategory,
    position: Option<[f64; 3]>,
    gain: FiniteUnit,
    pitch: FinitePositive,
}

/// The lifecycle transition of one record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LifecycleTransition {
    Open,
    Reset,
    Close,
    Invalidate,
}

/// The `lifecycle@1` record: epoch open/close/reset, feature activation
/// generation and the resource invalidation order. Reset invalidates input,
/// preparation and handles before the next epoch and releases consumers
/// before providers.
#[derive(Clone, Debug, PartialEq)]
pub struct LifecycleRecord {
    header: RecordHeader,
    transition: LifecycleTransition,
    generation: u64,
    resource_order: Vec<ResourceKey>,
}

/// The `diagnostics@1` record: bounded owner-maintained counters and
/// identity correlation only. Raw packet and command payloads are excluded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiagnosticRecord {
    header: RecordHeader,
    producer: ProducerIdentity,
    frame_index: u64,
    queue_high_water: QueueCounters,
    rejected: ErrorClassCounters,
}

/// The checked per-frame family entry: the logical key and the closed record
/// vector. The key/variant pairing is enforced by the constructor.
#[derive(Clone, Debug, PartialEq)]
pub struct FamilyFrame {
    key: FamilyKey,
    records: FamilyRecords,
}

/// The closed family record vectors in logical family order.
#[derive(Clone, Debug, PartialEq)]
pub enum FamilyRecords {
    Session(Vec<SessionRecord>),
    Input(Vec<InputRecord>),
    Terrain(Vec<TerrainRecord>),
    Actors(Vec<ActorRecord>),
    PlayerView(Vec<PlayerViewRecord>),
    InventoryUi(Vec<InventoryUiRecord>),
    WorldUi(Vec<WorldUiRecord>),
    AudioCues(Vec<AudioCueRecord>),
    Lifecycle(Vec<LifecycleRecord>),
    Diagnostics(Vec<DiagnosticRecord>),
}

/// The owned immutable presentation frame: the frozen layout version, the
/// frame identity and the checked family entries.
#[derive(Clone, Debug, PartialEq)]
pub struct PresentationFrame {
    layout_major: u16,
    layout_minor: u16,
    session_epoch: SessionEpoch,
    confirmed_revision: ConfirmedRevision,
    frame_index: u64,
    families: Vec<FamilyFrame>,
}

/// The frozen frame layout version this contract publishes.
pub const FRAME_LAYOUT_MAJOR: u16 = 1;
pub const FRAME_LAYOUT_MINOR: u16 = 0;
