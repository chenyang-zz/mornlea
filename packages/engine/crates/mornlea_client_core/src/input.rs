//! Semantic input admission: the twenty closed actions, whole-batch token
//! rules, the F1 mapping table and the single-owner atomic commit.
//!
//! The C1 action set is the closed F1 domain command set plus separate chat.
//! A whole batch validates before any queue, journal, sequence or overlay
//! owner changes: `InputTranslator::validate_batch` is read-only over the
//! confirmed mirror, `commit` simulates the local view-validity overlay and
//! all capacities, encodes every action into reserved temporary buffers, and
//! only then advances sequence, journal, queue, overlay and local cue-source
//! metadata in one critical section. A rejected batch leaves every owner
//! unchanged. Chat is never sequenced and a local receipt is admission, not
//! server confirmation. The admission owner's own epoch — not a validate-time
//! snapshot's — governs commit, so a reset can never mix one epoch's journal
//! entries into another epoch's restarted sequences.

use domain::{
    ChatIntent, Command, ContainerMove, ContainerRef, CraftingMove, CraftingSize, DomainError,
    HotbarSlot, InventoryMove, LookAngles, PartialMove, PlacementIntent, PlayerControl,
    ResyncIntent, StackSource, StackView,
};
use protocol::{ClientPacket, PlayIntent, ProtocolError};

use crate::contracts::{ClientError, ClientLimits, ConfirmedRevision, InputReceipt, SessionEpoch};
use crate::presentation::InputAdmissionOwner;
use crate::session::ConfirmedMirror;

mod action;
pub use action::{ClientIntent, ClientIntentKind, ContainerOperation};
mod admission;
mod translation;
pub use translation::InputTranslator;

/// One semantic client action with its optional view tokens.
///
/// The tokens ride outside the unchanged F1 payload. Inventory-only
/// operations require both token fields to be `None`; a supplied irrelevant
/// token or a missing required token rejects the entire batch.
#[derive(Clone, Debug, PartialEq)]
pub struct InputAction {
    pub intent: ClientIntent,
    pub container: Option<ContainerToken>,
    pub crafting: Option<CraftingViewToken>,
}

/// The bounded semantic input batch: 0..=128 checked actions for one epoch.
#[derive(Clone, Debug, PartialEq)]
pub struct InputBatch {
    epoch: SessionEpoch,
    actions: Vec<InputAction>,
}

impl InputBatch {
    /// Wraps a batch, enforcing the 128-action ceiling before any per-action
    /// scan. Every action's tokens are already checked values by type.
    pub fn try_new(epoch: SessionEpoch, actions: Vec<InputAction>) -> Result<Self, ClientError> {
        if actions.len() > crate::contracts::ClientLimits::MAX_QUEUED_INPUT_EVENTS {
            return Err(ClientError::Capacity);
        }
        Ok(Self { epoch, actions })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn actions(&self) -> &[InputAction] {
        &self.actions
    }

    pub fn into_actions(self) -> Vec<InputAction> {
        self.actions
    }
}

/// The local attribution of one confirmed external container view.
///
/// The confirmed revision is mirror attribution, not a wire field; the
/// reference itself is the accepted overworld-only F1 value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContainerToken {
    epoch: SessionEpoch,
    reference: ContainerRef,
    confirmed_revision: ConfirmedRevision,
}

impl ContainerToken {
    pub fn try_new(
        epoch: SessionEpoch,
        reference: ContainerRef,
        confirmed_revision: ConfirmedRevision,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            epoch,
            reference,
            confirmed_revision,
        })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn reference(&self) -> ContainerRef {
        self.reference
    }

    pub fn confirmed_revision(&self) -> ConfirmedRevision {
        self.confirmed_revision
    }
}

/// The local attribution of one confirmed crafting view, personal or
/// workbench. It deliberately carries no container reference or generation:
/// crafting never fabricates a workbench `ContainerRef`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CraftingViewToken {
    epoch: SessionEpoch,
    confirmed_revision: ConfirmedRevision,
    size: CraftingSize,
}

impl CraftingViewToken {
    pub fn try_new(
        epoch: SessionEpoch,
        confirmed_revision: ConfirmedRevision,
        size: CraftingSize,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            epoch,
            confirmed_revision,
            size,
        })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn confirmed_revision(&self) -> ConfirmedRevision {
        self.confirmed_revision
    }

    pub fn size(&self) -> CraftingSize {
        self.size
    }
}

/// The outcome of the read-only validator: everything `commit` needs,
/// precomputed, with no owner mutated and no owner borrowed. It carries the
/// validate-time confirmed mirror snapshot it was validated against — the
/// checked token/shape view — so the frozen two-argument
/// `InputTranslator::commit(ValidatedInputBatch, &mut InputAdmissionState)`
/// form stays self-sufficient.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedInputBatch {
    epoch: SessionEpoch,
    mirror: ConfirmedMirror,
    actions: Vec<InputAction>,
    required_encoded_bytes: usize,
    sequenced_count: u16,
    chat_count: u16,
    required_journal: usize,
}

impl ValidatedInputBatch {
    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    /// The validate-time confirmed mirror snapshot this batch was validated
    /// against. Commit reads it read-only; no path mutates it.
    pub fn mirror(&self) -> &ConfirmedMirror {
        &self.mirror
    }

    pub fn actions(&self) -> &[InputAction] {
        &self.actions
    }

    pub fn required_encoded_bytes(&self) -> usize {
        self.required_encoded_bytes
    }

    pub fn sequenced_count(&self) -> u16 {
        self.sequenced_count
    }

    pub fn chat_count(&self) -> u16 {
        self.chat_count
    }

    pub fn required_journal(&self) -> usize {
        self.required_journal
    }
}

/// One encoded outbound command owned by the admission queue, carrying the
/// complete prefix-inclusive F1 frame and the local sequence it attests.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutboundRecord {
    pub sequence: Option<u64>,
    pub frame: Vec<u8>,
}

/// One prediction journal entry, counted once per accepted local sequence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct JournalEntry {
    pub epoch: SessionEpoch,
    pub sequence: u64,
    pub kind: ClientIntentKind,
    control: Option<PlayerControl>,
    predicted: bool,
    confirmed: bool,
}

/// A pending local cue-source event emitted by an accepted semantic UI
/// action. The audio projection reads these without consuming them until a
/// successful publication commits them. The local event sequence is native to
/// the admission owner's epoch — it is not the input sequence and never
/// claims server confirmation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalCueSource {
    pub local_event_sequence: u64,
    pub kind: ClientIntentKind,
}

/// The measured source cue inventory's closed local cue-source set. Exactly
/// one semantic UI action is identified there with a local audio source — the
/// bucket action's row carries the local water-splash fixture — so an
/// accepted `CollectWater` emits one pending local cue-source event and every
/// other admitted action emits none. The audio family derives the concrete
/// cue from this attribution; no cue id, device handle or ingestion path
/// exists on this owner.
fn is_local_cue_source(intent: &ClientIntent) -> bool {
    matches!(intent, ClientIntent::CollectWater(_))
}

/// The bounded epoch-scoped tombstone of locally closed external container
/// attribution.
///
/// It is not authoritative inventory state: the confirmed mirror is untouched
/// by a local close. Each tombstone records the confirmed revision the view
/// carried when it was locally closed. It retires when the confirmed view is
/// removed (an accepted confirmed close) or replaced by a newer revision, so
/// a later explicit reopened or replaced view supplies fresh attribution; an
/// unrelated observation leaves a still-locally-closed view closed, and a
/// reset clears the epoch overlay entirely.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalViewValidity {
    epoch: SessionEpoch,
    tombstones: Vec<(ContainerRef, ConfirmedRevision)>,
}

impl LocalViewValidity {
    pub fn try_new(epoch: SessionEpoch) -> Result<Self, ClientError> {
        Ok(Self {
            epoch,
            tombstones: Vec::new(),
        })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn is_closed(&self, reference: &ContainerRef) -> bool {
        self.tombstones
            .iter()
            .any(|(staged, _)| staged == reference)
    }

    pub fn tombstones(&self) -> &[(ContainerRef, ConfirmedRevision)] {
        &self.tombstones
    }

    /// Retires tombstones whose confirmed view has been removed or replaced.
    /// A view still present at the revision it carried when it was locally
    /// closed stays closed.
    pub fn retire_confirmed(&mut self, mirror: &ConfirmedMirror) {
        self.tombstones
            .retain(|(reference, closing)| mirror.container_revision(reference) == Some(*closing));
    }

    pub(crate) fn mark_closed(&mut self, reference: ContainerRef, revision: ConfirmedRevision) {
        if !self.is_closed(&reference) {
            self.tombstones.push((reference, revision));
        }
    }

    pub(crate) fn clear(&mut self) {
        self.tombstones.clear();
    }
}

/// The C1-owned single-owner admission state: outbound queue, prediction
/// journal, next sequence, the local view-validity overlay and the pending
/// local cue-source metadata beside its native local event sequence, all
/// epoch-scoped beside the frozen `ClientLimits` it was constructed with,
/// plus the single projection owner the publication transaction consumes.
/// Transport, prediction and observation integration retire held sources
/// through crate-private operations; host callbacks never mutate this owner.
pub struct InputAdmissionState {
    limits: ClientLimits,
    outbound: Vec<OutboundRecord>,
    outbound_bytes: usize,
    journal: Vec<JournalEntry>,
    next_sequence: u64,
    overlay: LocalViewValidity,
    next_local_event_sequence: u64,
    projection: InputAdmissionOwner,
}

/// The per-batch input projection state owner declared by the contract
/// landing: checked admitted/rejected input metadata, the sequence hint and
/// pending local cue-source events. Admission stages every accepted source
/// once; the serial publication transaction consumes these same facts.
#[derive(Clone, Debug, Default)]
pub struct InputProjectionState {
    admitted: Vec<(u64, ClientIntentKind)>,
    rejected: Vec<(u64, ClientError)>,
    sequence_hint: u64,
    pending_local_cues: Vec<LocalCueSource>,
}

impl InputProjectionState {
    pub fn try_new(sequence_hint: u64) -> Result<Self, ClientError> {
        Ok(Self {
            admitted: Vec::new(),
            rejected: Vec::new(),
            sequence_hint,
            pending_local_cues: Vec::new(),
        })
    }

    pub fn record_admitted(&mut self, sequence: u64, kind: ClientIntentKind) {
        self.admitted.push((sequence, kind));
    }

    pub fn record_rejected(&mut self, sequence: u64, class: ClientError) {
        self.rejected.push((sequence, class));
    }

    pub fn admitted(&self) -> &[(u64, ClientIntentKind)] {
        &self.admitted
    }

    pub fn rejected(&self) -> &[(u64, ClientError)] {
        &self.rejected
    }

    pub fn sequence_hint(&self) -> u64 {
        self.sequence_hint
    }

    pub fn pending_local_cues(&self) -> &[LocalCueSource] {
        &self.pending_local_cues
    }

    /// Stages the cue events one successful whole-batch commit emitted. The
    /// admission owner calls this inside its critical section so the exposed
    /// projection input carries the accepted native local events; the caller
    /// has already enforced the cue ceiling, and publication owns the drain.
    pub(crate) fn stage_local_cues(&mut self, cues: &[LocalCueSource]) {
        self.pending_local_cues.extend_from_slice(cues);
    }
}

#[cfg(test)]
mod tests;
