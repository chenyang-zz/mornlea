use super::*;

/// Merges the configured bodies into the stored aggregate and, when the
/// merge changed it, saves the result durably before returning it.
pub(super) fn merge_and_save(
    disk: &mut dyn DiskBackend,
    loaded: &CompanionSave,
    active: &[storage::CompanionBody],
    identity: &mut dyn FnMut() -> Result<[u8; 16], ServerError>,
) -> Result<CompanionSave, CompanionStartError> {
    let mut generate = || identity().map(PlayerId::from_bytes);
    let (merged, changed) = storage::merge_companions(loaded, active, Some(&mut generate))
        .map_err(|error| match error {
            CompanionMergeError::Identity(error) => CompanionStartError::Identity(error),
            CompanionMergeError::Storage(error) => CompanionStartError::Merge(error.to_string()),
        })?;
    if changed {
        save_companions(disk, &merged)?;
    }
    Ok(merged)
}

fn save_companions(
    disk: &mut dyn DiskBackend,
    merged: &CompanionSave,
) -> Result<(), CompanionStartError> {
    let bytes = storage::companions_encoded_len(merged).map_err(|_| {
        CompanionStartError::Save(ServerError::InvalidInput {
            field: "companions",
        })
    })?;
    let snapshot = OwnedSnapshot::try_new(
        SaveKey::Companions,
        merged.revision,
        bytes,
        SaveUrgency::Autosave,
        SaveValue::Companions(merged.clone()),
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
