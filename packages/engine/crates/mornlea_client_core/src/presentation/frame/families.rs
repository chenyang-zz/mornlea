use super::*;

impl FamilyRecords {
    /// The logical family name this variant publishes under.
    pub fn key(&self) -> FamilyKey {
        let name = match self {
            FamilyRecords::Session(_) => FAMILY_SESSION,
            FamilyRecords::Input(_) => FAMILY_INPUT,
            FamilyRecords::Terrain(_) => FAMILY_TERRAIN,
            FamilyRecords::Actors(_) => FAMILY_ACTORS,
            FamilyRecords::PlayerView(_) => FAMILY_PLAYER_VIEW,
            FamilyRecords::InventoryUi(_) => FAMILY_INVENTORY_UI,
            FamilyRecords::WorldUi(_) => FAMILY_WORLD_UI,
            FamilyRecords::AudioCues(_) => FAMILY_AUDIO_CUES,
            FamilyRecords::Lifecycle(_) => FAMILY_LIFECYCLE,
            FamilyRecords::Diagnostics(_) => FAMILY_DIAGNOSTICS,
        };
        FamilyKey::try_new(name).expect("contract family names are known")
    }

    pub fn record_count(&self) -> usize {
        match self {
            FamilyRecords::Session(records) => records.len(),
            FamilyRecords::Input(records) => records.len(),
            FamilyRecords::Terrain(records) => records.len(),
            FamilyRecords::Actors(records) => records.len(),
            FamilyRecords::PlayerView(records) => records.len(),
            FamilyRecords::InventoryUi(records) => records.len(),
            FamilyRecords::WorldUi(records) => records.len(),
            FamilyRecords::AudioCues(records) => records.len(),
            FamilyRecords::Lifecycle(records) => records.len(),
            FamilyRecords::Diagnostics(records) => records.len(),
        }
    }

    /// Whether this family may carry records at confirmed revision zero:
    /// only session, lifecycle, diagnostics and local input records may.
    fn allowed_at_revision_zero(&self) -> bool {
        matches!(
            self,
            FamilyRecords::Session(_)
                | FamilyRecords::Input(_)
                | FamilyRecords::Lifecycle(_)
                | FamilyRecords::Diagnostics(_)
        )
    }

    /// The family's entire owned payload in bytes.
    pub(crate) fn owned_bytes(&self) -> usize {
        let record_bytes = match self {
            FamilyRecords::Session(records) => {
                records.iter().map(session_record_bytes).sum::<usize>()
            }
            FamilyRecords::Input(records) => records.iter().map(input_record_bytes).sum::<usize>(),
            FamilyRecords::Terrain(records) => {
                records.iter().map(terrain_record_bytes).sum::<usize>()
            }
            FamilyRecords::Actors(records) => records.iter().map(actor_record_bytes).sum::<usize>(),
            FamilyRecords::PlayerView(records) => {
                records.iter().map(player_view_record_bytes).sum::<usize>()
            }
            FamilyRecords::InventoryUi(records) => {
                records.iter().map(inventory_ui_record_bytes).sum::<usize>()
            }
            FamilyRecords::WorldUi(records) => {
                records.iter().map(world_ui_record_bytes).sum::<usize>()
            }
            FamilyRecords::AudioCues(records) => {
                records.iter().map(audio_cue_record_bytes).sum::<usize>()
            }
            FamilyRecords::Lifecycle(records) => {
                records.iter().map(lifecycle_record_bytes).sum::<usize>()
            }
            FamilyRecords::Diagnostics(records) => {
                records.iter().map(diagnostic_record_bytes).sum::<usize>()
            }
        };
        // One vector length field plus the key tag beside the record payload.
        record_bytes.saturating_add(8).saturating_add(1)
    }
}

impl FamilyFrame {
    /// Publishes a family entry, rejecting a key that disagrees with the
    /// record vector it is paired with.
    pub fn try_new(key: FamilyKey, records: FamilyRecords) -> Result<Self, ClientError> {
        if records.key() != key {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self { key, records })
    }

    pub fn key(&self) -> &FamilyKey {
        &self.key
    }

    pub fn records(&self) -> &FamilyRecords {
        &self.records
    }
}

impl PresentationFrame {
    /// Publishes an immutable candidate frame. The layout version and the
    /// family coherence are validated separately by [`Self::validate`], so a
    /// candidate that would fail publication can be built and rejected
    /// without ever becoming visible.
    pub fn try_new(
        session_epoch: SessionEpoch,
        confirmed_revision: ConfirmedRevision,
        frame_index: u64,
        families: Vec<FamilyFrame>,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            layout_major: FRAME_LAYOUT_MAJOR,
            layout_minor: FRAME_LAYOUT_MINOR,
            session_epoch,
            confirmed_revision,
            frame_index,
            families,
        })
    }

    pub fn layout_major(&self) -> u16 {
        self.layout_major
    }

    pub fn layout_minor(&self) -> u16 {
        self.layout_minor
    }

    pub fn session_epoch(&self) -> SessionEpoch {
        self.session_epoch
    }

    pub fn confirmed_revision(&self) -> ConfirmedRevision {
        self.confirmed_revision
    }

    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    pub fn families(&self) -> &[FamilyFrame] {
        &self.families
    }

    /// The frame's entire owned payload: the fixed scalar fields, every
    /// family's key and record vectors, and every record's header, tags,
    /// text bytes, vector elements and opaque keys. Checked throughout.
    pub fn validated_size(&self) -> Result<usize, ClientError> {
        let mut total: usize = 2 + 2 + 8 + 8 + 8 + 8;
        for family in &self.families {
            // Logical-name byte length, major/minor and the records vector.
            total = total
                .checked_add(family.key.logical_name.len())
                .and_then(|value| value.checked_add(2 + 2))
                .ok_or(ClientError::Capacity)?;
            total = total
                .checked_add(family.records.owned_bytes())
                .ok_or(ClientError::Capacity)?;
        }
        Ok(total)
    }

    /// The frame validator. A frame publishes only when every family child
    /// passes epoch/revision coherence, the per-family count and whole-frame
    /// byte caps, the required-family revision-zero restriction and the
    /// layout compatibility rule. Any failure is typed and leaves the
    /// previously visible frame untouched.
    pub fn validate(&self, limits: &ClientLimits) -> Result<(), ClientError> {
        if self.layout_major != FRAME_LAYOUT_MAJOR {
            return Err(ClientError::IncompatibleVersion);
        }
        if self.layout_minor != FRAME_LAYOUT_MINOR {
            return Err(ClientError::IncompatibleVersion);
        }
        let mut seen: Vec<&'static str> = Vec::new();
        for family in &self.families {
            if seen.contains(&family.key.logical_name) {
                return Err(ClientError::InvalidInput);
            }
            seen.push(family.key.logical_name);
            if family.records.record_count() > limits.family_records() {
                return Err(ClientError::Capacity);
            }
            if self.confirmed_revision.get() == 0
                && family.records.record_count() > 0
                && !family.records.allowed_at_revision_zero()
            {
                return Err(ClientError::InvalidInput);
            }
            check_family_headers(family, self.session_epoch, self.confirmed_revision)?;
        }
        let size = self.validated_size()?;
        if size > limits.frame_bytes() {
            return Err(ClientError::Capacity);
        }
        Ok(())
    }
}

/// Header coherence: every record header must carry the frame's epoch and
/// revision, because child headers are rebased onto the coherent candidate.
fn check_family_headers(
    family: &FamilyFrame,
    epoch: SessionEpoch,
    revision: ConfirmedRevision,
) -> Result<(), ClientError> {
    let check = |header: &RecordHeader| -> Result<(), ClientError> {
        if header.epoch() != epoch {
            return Err(ClientError::InvalidInput);
        }
        if header.revision() != revision {
            return Err(ClientError::InvalidInput);
        }
        Ok(())
    };
    match &family.records {
        FamilyRecords::Session(records) => records.iter().try_for_each(|r| check(r.header())),
        FamilyRecords::Input(records) => records.iter().try_for_each(|r| check(r.header())),
        FamilyRecords::Terrain(records) => records.iter().try_for_each(|r| check(r.header())),
        FamilyRecords::Actors(records) => records.iter().try_for_each(|r| check(r.header())),
        FamilyRecords::PlayerView(records) => records.iter().try_for_each(|r| check(r.header())),
        FamilyRecords::InventoryUi(records) => records.iter().try_for_each(|r| check(r.header())),
        FamilyRecords::WorldUi(records) => records.iter().try_for_each(|r| check(r.header())),
        FamilyRecords::AudioCues(records) => records.iter().try_for_each(|r| check(r.header())),
        FamilyRecords::Lifecycle(records) => records.iter().try_for_each(|r| check(r.header())),
        FamilyRecords::Diagnostics(records) => records.iter().try_for_each(|r| check(r.header())),
    }
}
