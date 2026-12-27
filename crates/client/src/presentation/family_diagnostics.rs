use crate::contracts::{ClientError, FAMILY_DIAGNOSTICS, FamilyKey, FamilyOperation, RecordHeader};
use crate::presentation::ProducerIdentity;
use crate::presentation::ProjectionView;
use crate::presentation::frame::{DiagnosticRecord, FamilyFrame, FamilyRecords, PresentationFrame};

fn names_no_producer(identity: &ProducerIdentity) -> bool {
    identity.source_sha() == [0u8; 20] || identity.contract_sha() == [0u8; 32]
}

/// Projects the diagnostics record of one immutable view.
pub fn project_diagnostics(
    view: &ProjectionView<'_>,
) -> Result<Vec<DiagnosticRecord>, ClientError> {
    let state = view.diagnostics();
    if names_no_producer(state.producer()) {
        return Err(ClientError::InvalidInput);
    }
    let header = RecordHeader::try_new(
        view.frame_epoch(),
        view.frame_revision(),
        None,
        FamilyOperation::Upsert,
    )?;
    let record = DiagnosticRecord::try_new(
        header,
        *state.producer(),
        view.frame_index(),
        *state.queues(),
        *state.rejected(),
    )?;
    let candidate = PresentationFrame::try_new(
        view.frame_epoch(),
        view.frame_revision(),
        view.frame_index(),
        vec![FamilyFrame::try_new(
            FamilyKey::try_new(FAMILY_DIAGNOSTICS)?,
            FamilyRecords::Diagnostics(vec![record]),
        )?],
    )?;
    candidate.validate(view.limits())?;
    Ok(vec![record])
}
