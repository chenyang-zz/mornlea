use super::*;

pub(super) fn validate_snapshot(snapshot: &OwnedSnapshot) -> Result<(), ServerError> {
    let revision = match (&snapshot.key, &snapshot.value) {
        (SaveKey::Chunk(key), SaveValue::Chunk(save)) => {
            if storage_key(*key)? != save.key {
                return Err(ServerError::InvalidInput {
                    field: "save_value",
                });
            }
            storage::encode_chunk(save).map_err(|error| storage_error("chunk", error))?;
            Some(save.revision)
        }
        (SaveKey::Player(id), SaveValue::Player(save))
            if id.bytes() == save.player_id.to_bytes() =>
        {
            storage::encode_player(save).map_err(|error| storage_error("player", error))?;
            Some(save.revision)
        }
        (SaveKey::Companions, SaveValue::Companions(save)) => {
            storage::encode_companions(save).map_err(|error| storage_error("companions", error))?;
            Some(save.revision)
        }
        (SaveKey::Hostiles, SaveValue::Hostiles(save)) => {
            storage::encode_hostile_mobs(save).map_err(|error| storage_error("hostiles", error))?;
            Some(save.revision)
        }
        (SaveKey::Passives, SaveValue::Passives(save)) => {
            storage::encode_passive_mobs(save).map_err(|error| storage_error("passives", error))?;
            Some(save.revision)
        }
        (SaveKey::Metadata, SaveValue::Metadata(save)) => {
            if snapshot.revision == 0 {
                return Err(ServerError::InvalidInput {
                    field: "metadata_sequence",
                });
            }
            storage::encode_world_metadata(save)
                .map_err(|error| storage_error("metadata", error))?;
            None
        }
        _ => {
            return Err(ServerError::InvalidInput {
                field: "save_value",
            });
        }
    };
    if let Some(revision) = revision
        && revision != snapshot.revision
    {
        return Err(ServerError::InvalidInput { field: "revision" });
    }
    Ok(())
}
