use super::*;

impl AudioCueRecord {
    pub fn try_new(
        header: RecordHeader,
        cue_id: CueId,
        provenance: CueProvenance,
        category: AudioCueCategory,
        position: Option<[f64; 3]>,
        gain: FiniteUnit,
        pitch: FinitePositive,
    ) -> Result<Self, ClientError> {
        if position.is_some_and(|values| values.iter().any(|value| !value.is_finite())) {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            header,
            cue_id,
            provenance,
            category,
            position,
            gain,
            pitch,
        })
    }

    pub fn header(&self) -> &RecordHeader {
        &self.header
    }

    pub fn cue_id(&self) -> CueId {
        self.cue_id
    }

    pub fn provenance(&self) -> &CueProvenance {
        &self.provenance
    }

    pub fn category(&self) -> &AudioCueCategory {
        &self.category
    }

    pub fn position(&self) -> Option<[f64; 3]> {
        self.position
    }

    pub fn gain(&self) -> FiniteUnit {
        self.gain
    }

    pub fn pitch(&self) -> FinitePositive {
        self.pitch
    }
}
