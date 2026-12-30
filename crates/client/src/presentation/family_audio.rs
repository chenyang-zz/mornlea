use domain::Event;

use crate::contracts::{ClientError, FAMILY_AUDIO_CUES, FamilyKey, FamilyOperation, RecordHeader};
use crate::input::ClientIntentKind;
use crate::presentation::frame::{
    AudioCueCategory, AudioCueRecord, FamilyFrame, FamilyRecords, PresentationFrame,
};
use crate::presentation::{
    AudioDedupDelta, AudioDedupKey, AudioProjection, CorrectionReason, CueId, CueProvenance,
    FinitePositive, FiniteUnit, ProjectionView,
};

const CUE_UI_CLICK: u16 = 0;
const CUE_WATER_SPLASH: u16 = 4;
const CUE_COMBAT_HIT: u16 = 5;
const CUE_SNOW_STEP: u16 = 6;

const PLAYBACK_GAIN: f32 = 1.0;
const PLAYBACK_PITCH: f32 = 1.0;

fn cue(value: u16) -> Result<CueId, ClientError> {
    CueId::try_new(value)
}

struct CueCandidate {
    cue: CueId,
    category: AudioCueCategory,
    provenance: CueProvenance,
    key: AudioDedupKey,
    source_tick: Option<u64>,
}

fn confirmed_duplicate(candidate: &AudioDedupKey, held: &AudioDedupKey) -> bool {
    match (candidate, held) {
        (
            AudioDedupKey::Confirmed {
                epoch,
                authoritative_event_id: Some(id),
                cue,
                ..
            },
            AudioDedupKey::Confirmed {
                epoch: held_epoch,
                authoritative_event_id: Some(held_id),
                cue: held_cue,
                ..
            },
        ) => epoch == held_epoch && id == held_id && cue == held_cue,
        (
            AudioDedupKey::Confirmed {
                epoch,
                observation,
                authoritative_event_id: None,
                cue,
            },
            AudioDedupKey::Confirmed {
                epoch: held_epoch,
                observation: held_observation,
                authoritative_event_id: None,
                cue: held_cue,
            },
        ) => epoch == held_epoch && observation == held_observation && cue == held_cue,
        _ => false,
    }
}

pub(super) fn duplicates(candidate: &AudioDedupKey, held: &[AudioDedupKey]) -> bool {
    held.iter().any(|key| match (candidate, key) {
        (AudioDedupKey::Confirmed { .. }, AudioDedupKey::Confirmed { .. }) => {
            confirmed_duplicate(candidate, key)
        }
        _ => candidate == key,
    })
}

/// Projects the audio cue records and dedup delta of one immutable view, in
/// actual source order: confirmed observations first in observation order,
/// then the predicted journal in sequence order, then the pending local cue
/// events in native local event order.
pub fn project_audio(view: &ProjectionView<'_>) -> Result<AudioProjection, ClientError> {
    let epoch = view.frame_epoch();
    let player = view.player();
    if player.epoch() != epoch {
        return Err(ClientError::StaleEpoch);
    }

    let mut candidates: Vec<CueCandidate> = Vec::new();
    for observation in view.observations() {
        let key = *observation.key();
        if key.epoch() != epoch {
            return Err(ClientError::StaleEpoch);
        }
        let Some(event) = observation.event_if(|packet| {
            matches!(
                packet,
                protocol::ServerPacket::ChatEvent(_)
                    | protocol::ServerPacket::CombatHit(_)
                    | protocol::ServerPacket::PlaceBlockSucceeded(_)
            )
        })?
        else {
            continue;
        };
        let (cue_value, category, event_id) = match &event {
            Event::Chat(event) => (CUE_UI_CLICK, AudioCueCategory::Ui, Some(event.event_id())),
            Event::CombatHit(_) => (CUE_COMBAT_HIT, AudioCueCategory::Combat, None),
            Event::PlaceBlockSucceeded(_) => (CUE_UI_CLICK, AudioCueCategory::Ui, None),
            _ => continue,
        };
        let cue_id = cue(cue_value)?;
        candidates.push(CueCandidate {
            cue: cue_id,
            category,
            provenance: CueProvenance::Confirmed {
                observation: key,
                authoritative_event_id: event_id,
            },
            key: AudioDedupKey::Confirmed {
                epoch,
                observation: key,
                authoritative_event_id: event_id,
                cue: cue_id,
            },
            source_tick: observation.source_tick(),
        });
    }

    for sequence in player.predicted_snow_cues() {
        let cue_id = cue(CUE_SNOW_STEP)?;
        candidates.push(CueCandidate {
            cue: cue_id,
            category: AudioCueCategory::Footstep,
            provenance: CueProvenance::Predicted {
                input_sequence: *sequence,
            },
            key: AudioDedupKey::Predicted {
                epoch,
                input_sequence: *sequence,
                cue: cue_id,
            },
            source_tick: None,
        });
    }

    for source in view.input().pending_local_cues() {
        let cue_value = match source.kind {
            ClientIntentKind::CollectWater => CUE_WATER_SPLASH,
            _ => return Err(ClientError::InvalidInput),
        };
        let cue_id = cue(cue_value)?;
        candidates.push(CueCandidate {
            cue: cue_id,
            category: AudioCueCategory::World,
            provenance: CueProvenance::Local {
                local_event_sequence: source.local_event_sequence,
            },
            key: AudioDedupKey::Local {
                epoch,
                local_event_sequence: source.local_event_sequence,
                cue: cue_id,
            },
            source_tick: None,
        });
    }

    let mut cancellations: Vec<AudioDedupKey> = view.audio().pending_cancellations().to_vec();
    let mut refused: Vec<u64> = view
        .input()
        .rejected()
        .iter()
        .map(|(sequence, _)| *sequence)
        .collect();
    if let Some(correction) = player.correction()
        && correction.reason() == CorrectionReason::RejectedInput
    {
        refused.push(correction.last_input_sequence());
    }
    refused.sort_unstable();
    refused.dedup();
    for sequence in refused {
        let key = AudioDedupKey::Predicted {
            epoch,
            input_sequence: sequence,
            cue: cue(CUE_SNOW_STEP)?,
        };
        if !cancellations.contains(&key) {
            cancellations.push(key);
        }
    }

    let mut retirements = Vec::new();
    for key in view
        .audio()
        .committed()
        .iter()
        .chain(view.audio().pending_cancellations())
        .chain(&cancellations)
    {
        if let AudioDedupKey::Predicted {
            epoch: source_epoch,
            input_sequence,
            ..
        } = key
            && !player.journal().iter().any(|entry| {
                entry.epoch() == *source_epoch
                    && entry.sequence() == *input_sequence
                    && !entry.acknowledged()
            })
            && !retirements.contains(key)
        {
            retirements.push(*key);
        }
    }

    let mut records: Vec<AudioCueRecord> = Vec::new();
    let mut insertions: Vec<AudioDedupKey> = Vec::new();
    for candidate in candidates {
        if duplicates(&candidate.key, view.audio().committed())
            || duplicates(&candidate.key, &insertions)
            || cancellations.contains(&candidate.key)
        {
            continue;
        }
        let header = RecordHeader::try_new(
            epoch,
            view.frame_revision(),
            candidate.source_tick,
            FamilyOperation::Upsert,
        )?;
        records.push(AudioCueRecord::try_new(
            header,
            candidate.cue,
            candidate.provenance,
            candidate.category,
            None,
            FiniteUnit::try_new(PLAYBACK_GAIN)?,
            FinitePositive::try_new(PLAYBACK_PITCH)?,
        )?);
        insertions.push(candidate.key);
    }

    if !records.is_empty() {
        let candidate = PresentationFrame::try_new(
            epoch,
            view.frame_revision(),
            view.frame_index(),
            vec![FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_AUDIO_CUES)?,
                FamilyRecords::AudioCues(records.clone()),
            )?],
        )?;
        candidate.validate(view.limits())?;
    }

    AudioProjection::try_new(
        records,
        AudioDedupDelta::try_new(insertions, cancellations)?.with_retirements(retirements)?,
    )
}
