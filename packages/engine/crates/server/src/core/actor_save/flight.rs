use super::*;

impl ActorSaveLedger {
    /// Captures a whole ordered prefix before changing any selected ownership.
    ///
    /// The first whole target may exceed the count/byte budget. Subsequent
    /// targets must fit; checked revision overflow leaves all flights intact.
    /// Callers transfer these targets to the existing immutable mailbox.
    pub fn select(
        &mut self,
        mode: SaveMode,
        budget: SaveBudget,
    ) -> Result<Vec<OwnedSnapshot>, ServerError> {
        self.select_where(mode, budget, None)
    }

    /// Selects only the one target `key` names, with the same eligibility,
    /// revision and ownership rules as [`Self::select`]. A key that is not an
    /// actor family selects nothing.
    pub fn select_key(
        &mut self,
        key: &SaveKey,
        mode: SaveMode,
    ) -> Result<Vec<OwnedSnapshot>, ServerError> {
        let Some(only) = Key::from_save(key) else {
            return Ok(Vec::new());
        };
        self.select_where(mode, SaveBudget::default(), Some(only))
    }

    fn select_where(
        &mut self,
        mode: SaveMode,
        budget: SaveBudget,
        only: Option<Key>,
    ) -> Result<Vec<OwnedSnapshot>, ServerError> {
        self.check_open()?;
        let mut selected = Vec::new();
        let mut bytes = 0usize;
        for (key, entry) in &self.entries {
            if only.is_some_and(|only| only != *key) {
                continue;
            }
            if !entry.eligible
                || !entry.dirty
                || entry.flight.is_some()
                || (mode == SaveMode::Urgent && !entry.force)
            {
                continue;
            }
            if !selected.is_empty()
                && (selected.len() >= budget.chunks
                    || bytes.saturating_add(entry.estimate) > budget.estimated_bytes)
            {
                break;
            }
            let revision = entry
                .persisted
                .checked_add(1)
                .ok_or(ServerError::Internal {
                    invariant: "actor save revision space",
                })?;
            let mut value = entry.current.clone();
            stamp(&mut value, revision);
            let snapshot = OwnedSnapshot::try_new(
                key.save(),
                revision,
                entry.estimate,
                if entry.force {
                    SaveUrgency::Unload
                } else {
                    SaveUrgency::Autosave
                },
                value,
            )?;
            bytes = bytes.saturating_add(entry.estimate);
            selected.push(snapshot);
        }
        // All fallible preparation precedes ownership changes, avoiding orphan
        // flights if a later key exhausts revision space.
        for snapshot in &selected {
            let entry = self
                .entries
                .get_mut(&Key::from_save(&snapshot.key).expect("actor target key"))
                .expect("selected actor entry");
            entry.flight = Some(snapshot.clone());
            entry.different_from_flight = false;
            entry.force = false;
        }
        Ok(selected)
    }

    /// Reports whether an exact key/revision currently has a selected owner.
    pub fn has_target(&self, key: &SaveKey, revision: u64) -> bool {
        Key::from_save(key)
            .and_then(|key| self.entries.get(&key))
            .and_then(|entry| entry.flight.as_ref())
            .is_some_and(|flight| flight.revision == revision)
    }

    /// Matches body, estimate and urgency as well as key/revision. Immutable
    /// identity uses float bits, independently of source semantic equality.
    pub fn matches(&self, snapshot: &OwnedSnapshot) -> bool {
        Key::from_save(&snapshot.key)
            .and_then(|key| self.entries.get(&key))
            .and_then(|entry| entry.flight.as_ref())
            .is_some_and(|flight| {
                flight.key == snapshot.key
                    && flight.revision == snapshot.revision
                    && flight.estimated_bytes == snapshot.estimated_bytes
                    && flight.urgency == snapshot.urgency
                    && exact_value(&flight.value, &snapshot.value)
            })
    }

    /// Validates an echoed selected preimage before any cohort ACK mutation.
    /// Stale revisions are ignored; an altered current target is a hard error.
    pub fn validate_saved(&self, snapshot: &OwnedSnapshot) -> Result<(), ServerError> {
        if self.has_target(&snapshot.key, snapshot.revision) && !self.matches(snapshot) {
            return Err(IDENTITY);
        }
        Ok(())
    }

    /// Acknowledges only the exact immutable target, retaining any later current.
    /// Failed writes do not call this operation: their original flight remains
    /// charged until the scheduler's same-target retry succeeds.
    pub fn saved(&mut self, snapshot: &OwnedSnapshot) -> Result<bool, ServerError> {
        self.validate_saved(snapshot)?;
        if !self.matches(snapshot) {
            return Ok(false);
        }
        let entry = self
            .entries
            .get_mut(&Key::from_save(&snapshot.key).expect("matched actor key"))
            .expect("matched actor entry");
        entry.persisted = snapshot.revision;
        entry.flight = None;
        // Codec-valid absent respawn fields may contain NaN. The immutable
        // target remains reflexive, while source IEEE comparison keeps such
        // current content semantically dirty even after its exact ACK.
        let mut comparable = snapshot.value.clone();
        stamp(&mut comparable, 1);
        entry.dirty = entry.current != comparable;
        entry.different_from_flight = false;
        if !entry.dirty {
            entry.force = false;
        }
        Ok(true)
    }
}
