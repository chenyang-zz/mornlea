use super::*;

/// Merges the configured bodies into the stored aggregate and, when the
/// merge changed it, saves the result durably before returning it.
pub(super) fn merge_and_save(
    disk: &mut dyn DiskBackend,
    loaded: &StoredCompanions,
    active: &[storage::CompanionBody],
    identity: &mut dyn FnMut() -> Result<[u8; 16], ServerError>,
) -> Result<StoredCompanions, CompanionStartError> {
    let mut generate = || identity().map(PlayerId::from_bytes);
    let (merged, changed) = storage::merge_companions_v5(loaded, active, Some(&mut generate))
        .map_err(|error| match error {
            CompanionMergeError::Identity(error) => CompanionStartError::Identity(error),
            CompanionMergeError::Storage(error) => CompanionStartError::Merge(error.to_string()),
        })?;
    if changed {
        save_companions(disk, &merged)?;
    }
    Ok(merged)
}
pub(super) fn save_companions(
    disk: &mut dyn DiskBackend,
    merged: &StoredCompanions,
) -> Result<(), CompanionStartError> {
    let save = CompanionSave {
        revision: merged.revision,
        agent_namespace_id: merged.agent_namespace_id,
        records: merged.records.clone(),
        lifecycles: merged.lifecycles.clone(),
        queues: merged.queues.clone(),
    };
    let bytes = storage::companions_encoded_len(&save).map_err(|_| {
        CompanionStartError::Save(ServerError::InvalidInput {
            field: "companions",
        })
    })?;
    let snapshot = OwnedSnapshot::try_new(
        SaveKey::Companions,
        merged.revision,
        bytes,
        SaveUrgency::Autosave,
        SaveValue::Companions(save),
    )
    .map_err(CompanionStartError::Save)?;
    let ticket = SaveTicket::try_from_raw(1).map_err(CompanionStartError::Save)?;
    let completion = disk.write(
        ticket,
        SaveRequest {
            snapshots: vec![snapshot],
        },
    );
    if let Some(error) = completion.error {
        return Err(CompanionStartError::Save(error));
    }
    if completion.committed != [(SaveKey::Companions, merged.revision)] {
        return Err(CompanionStartError::Save(ServerError::Internal {
            invariant: "companion bootstrap commit",
        }));
    }
    Ok(())
}
