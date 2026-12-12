//! The C2 presentation seam: checked supporting values, the projection
//! context, source-order envelopes and the frozen publication ownership.
//!
//! This module declares the checked values every family record reuses, the
//! `ProjectionView` immutable context with its exact borrowed inputs, the
//! private `OrderedRecord`/`ProjectionOrder`/`StableRecordKey` source-order
//! envelopes, the state-owner private types their owning nodes replace, and
//! the publication ownership bundle the serial assembler consumes. The
//! per-kind `project_*` and serial `assemble_*` functions named by the
//! contract are defined inside their owning provider files with exactly the
//! frozen signatures recorded in the contract landing; nothing here
//! implements them early.

mod values;
pub(crate) use values::bump;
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

// The split families are declared inline so each per-topic provider file is
// registered once by the contract landing and no provider ever edits a root,
// export or registration.
pub mod actors {
    pub mod companion;
    pub mod drop;
    pub mod hostile;
    pub mod passive;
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

// The record and frame shapes are declared in `frame` and re-exported here so
// the presentation seam has one surface.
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

/// The one immutable projection context every private projection function
/// borrows. It grants read-only access to the owner-maintained inputs and
/// never owns a second authority; the frame identity and limits are checked
/// controller-owned values that projections cannot change.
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

impl<'a> ProjectionView<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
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
    ) -> Result<Self, ClientError> {
        Ok(Self {
            mirror,
            observations,
            input,
            player,
            audio,
            lifecycle,
            diagnostics,
            frame_epoch,
            frame_revision,
            frame_index,
            limits,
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

/// The controller's exclusive borrowed publication ownership bundle: the
/// visible Arc, the staged observation queue, the pending input and local
/// cue state, the committed audio dedup and cancellation state, and the
/// pending lifecycle state. It grants no authority over the confirmed
/// mirror.
pub struct PublicationOwners<'a> {
    visible: &'a mut Arc<PresentationFrame>,
    observations: &'a mut Vec<AcceptedObservation>,
    input: &'a mut InputAdmissionOwner,
    audio: &'a mut AudioProjectionState,
    lifecycle: &'a mut LifecycleProjectionState,
}

/// The pending input publication owner: the input projection state beside the
/// admission owner's pending local cue-source metadata that a successful
/// publication consumes.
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

    /// Exclusive admission and publication mutation of the one input projection.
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
///
/// The reservation also carries the staged input-projection replacement: the
/// rebuilt survivor state is constructed and staged by `prepare`, and `commit`
/// only swaps it into the owner — the commit path performs no staging
/// allocation of its own, so it stays allocation-free by construction. A
/// reservation carries the empty replacement until `with_staged_input` stages
/// one; staging replaces, never appends.
pub struct PublicationReservation {
    frame: Arc<PresentationFrame>,
    audio: AudioDedupDelta,
    consume: PublicationConsumption,
    staged_input: InputProjectionState,
    staged_audio: AudioProjectionState,
}

impl PublicationReservation {
    /// Crate-only construction: a reservation may only be built by the
    /// assembly owner's checked `prepare` path, so no external forger can
    /// bypass its validation and reach the commit critical section.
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

    /// Stages the prebuilt input-projection replacement this reservation's
    /// commit will swap in. The staged state is already a checked value, so
    /// staging is total; it replaces any previously staged replacement.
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

    /// The staged input-projection replacement. Commit swaps this value into
    /// the owner by move; it allocates nothing.
    pub fn staged_input(&self) -> &InputProjectionState {
        &self.staged_input
    }
}

/// The frozen serial assembly merge: entries sort by their retained
/// `ProjectionOrder` (confirmed before local at the same sampled revision,
/// observation revision/ordinal, then record ordinal) with the stable key as
/// the final tiebreak, so topic vectors interleave by actual source order,
/// never by parts order or equal source ticks. A duplicate stable record key
/// or an over-limit total rejects. This is the checked double of the private
/// assembly contract; each family assembler implements the same rule in its
/// owning file.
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
