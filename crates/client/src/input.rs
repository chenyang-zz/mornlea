use domain::{
    ChatIntent, Command, ContainerRef, CraftingSize, DomainError, HotbarSlot, LookAngles,
    MenuClick, MenuTarget, PlacementIntent, PlayerControl, ResyncIntent,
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
/// Inventory-only operations require both token fields to be `None`; a
/// supplied irrelevant token or a missing required token rejects the entire
/// batch.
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

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutboundRecord {
    pub sequence: Option<u64>,
    pub frame: Vec<u8>,
}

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

fn is_local_cue_source(intent: &ClientIntent) -> bool {
    matches!(intent, ClientIntent::CollectWater(_))
}

/// The bounded epoch-scoped tombstone of locally closed external container
/// attribution.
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
}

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

    pub(crate) fn stage_local_cues(&mut self, cues: &[LocalCueSource]) {
        self.pending_local_cues.extend_from_slice(cues);
    }
}

#[cfg(test)]
mod tests;
