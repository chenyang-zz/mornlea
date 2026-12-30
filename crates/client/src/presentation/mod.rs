mod values;
pub use values::{
    BoundedText, Correction, CorrectionReason, CueId, CueProvenance, EnvironmentView,
    FinitePositive, FiniteRay, FiniteUnit, InventoryUiView, MovementIntent, Pose, PromptView,
    ResourceKey, SurvivalView, TaskView, TextKind, UiOutcome, WorldUiView,
};
mod counters;
pub use counters::{ErrorClassCounters, ProducerIdentity, QueueCounters};
mod projection_state;
pub use projection_state::{
    AcceptedObservation, AudioDedupDelta, AudioDedupKey, AudioProjection, AudioProjectionState,
    DiagnosticProjectionState, InventoryTopic, LifecycleProjectionState, OrderedRecord,
    ProjectionOrder, ResolvedActor, StableRecordKey, WorldTopic,
};

pub mod frame;
pub mod geometry;

pub mod assembly;
pub mod family_actors;
pub mod family_audio;
pub mod family_diagnostics;
pub mod family_inventory_ui;
pub mod family_player_view;
pub mod family_terrain;
pub mod family_world_ui;

pub mod actors {
    pub mod companion;
    pub mod drop;
    pub mod falling_block;
    pub mod hostile;
    pub mod passive;
    pub mod primed_tnt;
    pub mod projectile;
    pub mod remote_player;
}

pub mod inventory_ui {
    pub mod container;
    pub mod crafting;
    pub mod furnace;
    pub mod inventory;
}

pub mod world_ui {
    pub mod chat;
    pub mod environment;
    pub mod prompt;
    pub mod survival;
    pub mod task;
}

pub use frame::{
    ActorDetail, ActorDimension, ActorId, ActorKind, AudioCueCategory, AudioCueRecord,
    DiagnosticRecord, FRAME_LAYOUT_MAJOR, FRAME_LAYOUT_MINOR, FamilyFrame, FamilyRecords,
    InputReceiptState, InputRecord, InventoryUiRecord, LifecycleRecord, LifecycleTransition,
    PlayerViewRecord, PresentationFrame, SessionRecord, TerrainMaterial, TerrainRecord,
    WorldUiRecord,
};

use std::sync::Arc;

use domain::{
    BlockPos, ChatEvent, CommandText, InventoryState, SurvivalState, TaskState, WorldState,
};

use crate::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, ObservationKey, SessionEpoch,
};
use crate::input::InputProjectionState;
use crate::session::ConfirmedMirror;

#[derive(Clone, Copy)]
pub struct ProjectionView<'a> {
    mirror: &'a ConfirmedMirror,
    observations: &'a [AcceptedObservation],
    input: &'a InputProjectionState,
    player: &'a crate::prediction::PlayerProjectionState,
    audio: &'a AudioProjectionState,
    lifecycle: &'a LifecycleProjectionState,
    diagnostics: &'a DiagnosticProjectionState,
    frame_epoch: SessionEpoch,
    frame_revision: ConfirmedRevision,
    frame_index: u64,
    limits: &'a ClientLimits,
}

#[derive(Clone, Copy)]
pub struct ProjectionViewParts<'a> {
    pub mirror: &'a ConfirmedMirror,
    pub observations: &'a [AcceptedObservation],
    pub input: &'a InputProjectionState,
    pub player: &'a crate::prediction::PlayerProjectionState,
    pub audio: &'a AudioProjectionState,
    pub lifecycle: &'a LifecycleProjectionState,
    pub diagnostics: &'a DiagnosticProjectionState,
    pub frame_epoch: SessionEpoch,
    pub frame_revision: ConfirmedRevision,
    pub frame_index: u64,
    pub limits: &'a ClientLimits,
}

impl<'a> ProjectionView<'a> {
    pub fn try_new(parts: ProjectionViewParts<'a>) -> Result<Self, ClientError> {
        Ok(Self {
            mirror: parts.mirror,
            observations: parts.observations,
            input: parts.input,
            player: parts.player,
            audio: parts.audio,
            lifecycle: parts.lifecycle,
            diagnostics: parts.diagnostics,
            frame_epoch: parts.frame_epoch,
            frame_revision: parts.frame_revision,
            frame_index: parts.frame_index,
            limits: parts.limits,
        })
    }

    pub fn mirror(&self) -> &ConfirmedMirror {
        self.mirror
    }

    pub fn observations(&self) -> &[AcceptedObservation] {
        self.observations
    }

    pub fn input(&self) -> &InputProjectionState {
        self.input
    }

    pub fn player(&self) -> &crate::prediction::PlayerProjectionState {
        self.player
    }

    pub fn audio(&self) -> &AudioProjectionState {
        self.audio
    }

    pub fn lifecycle(&self) -> &LifecycleProjectionState {
        self.lifecycle
    }

    pub fn diagnostics(&self) -> &DiagnosticProjectionState {
        self.diagnostics
    }

    pub fn frame_epoch(&self) -> SessionEpoch {
        self.frame_epoch
    }

    pub fn frame_revision(&self) -> ConfirmedRevision {
        self.frame_revision
    }

    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    pub fn limits(&self) -> &ClientLimits {
        self.limits
    }
}

pub struct PublicationOwners<'a> {
    visible: &'a mut Arc<PresentationFrame>,
    observations: &'a mut Vec<AcceptedObservation>,
    input: &'a mut InputAdmissionOwner,
    audio: &'a mut AudioProjectionState,
    lifecycle: &'a mut LifecycleProjectionState,
}

pub struct InputAdmissionOwner {
    projection: InputProjectionState,
}

impl InputAdmissionOwner {
    pub fn try_new(projection: InputProjectionState) -> Result<Self, ClientError> {
        Ok(Self { projection })
    }

    pub fn projection(&self) -> &InputProjectionState {
        &self.projection
    }

    pub(crate) fn projection_mut(&mut self) -> &mut InputProjectionState {
        &mut self.projection
    }
}

/// The checked consumption cursors of one publication: prefix counts for the
/// pending observation, input, local cue and lifecycle queues, never
/// arbitrary removal indices.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PublicationConsumption {
    observations: usize,
    input_records: usize,
    local_cues: usize,
    lifecycle_records: usize,
}

impl PublicationConsumption {
    pub fn try_new(
        observations: usize,
        input_records: usize,
        local_cues: usize,
        lifecycle_records: usize,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            observations,
            input_records,
            local_cues,
            lifecycle_records,
        })
    }

    pub fn observations(&self) -> usize {
        self.observations
    }

    pub fn input_records(&self) -> usize {
        self.input_records
    }

    pub fn local_cues(&self) -> usize {
        self.local_cues
    }

    pub fn lifecycle_records(&self) -> usize {
        self.lifecycle_records
    }
}

/// The checked publication reservation: the validated new Arc, the
/// preallocated proposed audio dedup state and the consumption cursors. All
/// bytes and counts are checked and staging state allocated before any owner
/// mutates; the final commit contains only infallible swaps.
pub struct PublicationReservation {
    frame: Arc<PresentationFrame>,
    audio: AudioDedupDelta,
    consume: PublicationConsumption,
    staged_input: InputProjectionState,
    staged_audio: AudioProjectionState,
}

impl PublicationReservation {
    pub(crate) fn try_new(
        frame: Arc<PresentationFrame>,
        audio: AudioDedupDelta,
        consume: PublicationConsumption,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            frame,
            audio,
            consume,
            staged_input: InputProjectionState::default(),
            staged_audio: AudioProjectionState::default(),
        })
    }

    pub fn with_staged_input(mut self, staged: InputProjectionState) -> Self {
        self.staged_input = staged;
        self
    }

    pub fn staged_audio(&self) -> &AudioProjectionState {
        &self.staged_audio
    }

    pub fn frame(&self) -> &Arc<PresentationFrame> {
        &self.frame
    }

    pub fn audio(&self) -> &AudioDedupDelta {
        &self.audio
    }

    pub fn consume(&self) -> &PublicationConsumption {
        &self.consume
    }

    pub fn staged_input(&self) -> &InputProjectionState {
        &self.staged_input
    }
}

/// Merges ordered record vectors by `ProjectionOrder` with `StableRecordKey`
/// as final tiebreak; rejects duplicate keys or totals exceeding `limit`.
pub fn merge_ordered<R: Clone>(
    parts: Vec<Vec<OrderedRecord<R>>>,
    limit: usize,
) -> Result<Vec<OrderedRecord<R>>, ClientError> {
    let mut merged: Vec<OrderedRecord<R>> = parts.into_iter().flatten().collect();
    if merged.len() > limit {
        return Err(ClientError::Capacity);
    }
    let mut seen: Vec<StableRecordKey> = Vec::new();
    for entry in &merged {
        let identity = *entry.stable_key();
        if seen.contains(&identity) {
            return Err(ClientError::InvalidInput);
        }
        seen.push(identity);
    }
    merged.sort_by(|left, right| {
        left.order()
            .cmp(right.order())
            .then_with(|| left.stable_key().cmp(right.stable_key()))
    });
    Ok(merged)
}

#[cfg(test)]
mod publication_reservation_tests;
