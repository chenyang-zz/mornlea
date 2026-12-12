use super::*;

impl RegionIo {
    pub fn open(path: &Path, key: RegionKey) -> Result<Self, ServerError> {
        Self::with_io(path, key, Box::new(NativeDiskIo))
    }
    pub fn with_io(path: &Path, key: RegionKey, io: Box<dyn DiskIo>) -> Result<Self, ServerError> {
        let mut owner = Self {
            path: path.to_owned(),
            key,
            io,
            file: None,
            bank: None,
            active: 0,
            standby: None,
            bank_uncertain: false,
            parent_uncertain: false,
            closed: false,
        };
        match OpenOptions::new().read(true).write(true).open(path) {
            Ok(file) => {
                owner.file = Some(file);
                // A prior owner may have left the bank or name unsynced.
                owner.bank_uncertain = true;
                owner.parent_uncertain = true;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                owner.create()?;
                owner.file = Some(
                    OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(path)
                        .map_err(|e| io_error(Operation::Load, e))?,
                );
            }
            Err(error) => return Err(io_error(Operation::Load, error)),
        }
        owner.refresh()?;
        Ok(owner)
    }
    pub fn load(&mut self, key: ChunkKey) -> Result<RecoveredChunk, ServerError> {
        self.ensure_view()?;
        let (owner, slot) = region_for(key);
        if owner != self.key {
            return Err(corrupt());
        }
        let active = self.bank.as_ref().ok_or(closed())?.entries[slot];
        if active.offset_sector == 0 {
            return Err(io_error(Operation::Load, io::ErrorKind::NotFound.into()));
        }
        match self.load_entry(key, active) {
            Ok(decoded) => Ok(RecoveredChunk {
                chunk: decoded.chunk,
                revision: decoded.revision,
                persisted_revision: active.revision,
                needs_rewrite: false,
                recovered: false,
            }),
            Err(EntryLoadError::RetiredSchema) => Err(corrupt()),
            Err(EntryLoadError::Failure(
                error @ ServerError::Storage {
                    kind: StorageFailure::FutureVersion,
                    ..
                },
            )) => Err(error),
            Err(EntryLoadError::Failure(error @ ServerError::Io { .. })) => Err(error),
            Err(EntryLoadError::Failure(_)) => {
                let standby = self.recovery_entry(slot, active).ok_or(corrupt())?;
                let revision = active.revision.checked_add(1).ok_or(corrupt())?;
                let old = self
                    .load_entry(key, standby)
                    .map_err(EntryLoadError::into_server_error)?;
                Ok(RecoveredChunk {
                    chunk: old.chunk,
                    revision,
                    persisted_revision: standby.revision,
                    needs_rewrite: true,
                    recovered: true,
                })
            }
        }
    }
    fn recovery_entry(&self, slot: usize, active: RegionEntry) -> Option<RegionEntry> {
        self.standby
            .as_ref()
            .map(|bank| bank.entries[slot])
            .filter(|&standby| {
                standby.offset_sector != 0
                    && standby.revision < active.revision
                    && !overlaps(active, standby)
            })
    }

    pub fn save(&mut self, saves: &[ChunkSave], cancel: &IoCancellation) -> DiskWriteOutcome {
        let mut outcome = DiskWriteOutcome::default();
        if let Err(error) = self.save_into(saves, cancel, &mut outcome.committed) {
            outcome.error = Some(error);
        }
        outcome
    }
    pub(super) fn save_into(
        &mut self,
        saves: &[ChunkSave],
        cancel: &IoCancellation,
        committed: &mut Vec<(SaveKey, u64)>,
    ) -> Result<(), ServerError> {
        cancel.check()?;
        self.ensure_view()?;
        self.repair_parent()?;
        // Validation and duplicate arbitration complete before the first payload byte.
        let mut pending: BTreeMap<usize, (ChunkSave, Vec<u8>, bool)> = BTreeMap::new();
        for save in saves {
            let (owner, slot) = region_for(save.key);
            if owner != self.key {
                return Err(corrupt());
            }
            save_key(save.key)?;
            let payload = encode_chunk(save).map_err(|e| storage_error("chunk", e))?;
            match pending.get_mut(&slot) {
                Some((prior, old_payload, conflicting)) if prior.revision == save.revision => {
                    if old_payload != &payload {
                        *conflicting = true;
                    }
                }
                Some((prior, _, _)) if prior.revision > save.revision => {}
                _ => {
                    pending.insert(slot, (save.clone(), payload, false));
                }
            }
        }
        // A superseded lower revision cannot veto the selected highest value.
        if pending.values().any(|(_, _, conflicting)| *conflicting) {
            return Err(corrupt());
        }
        let mut writes = Vec::new();
        let mut known = Vec::new();
        let mut protected_standby = Vec::new();
        for (slot, (save, payload, _)) in pending {
            let entry = self.bank.as_ref().ok_or(closed())?.entries[slot];
            if entry.offset_sector != 0 && save.revision <= entry.revision {
                if save.revision == entry.revision {
                    let loaded = self.load(save.key)?;
                    if loaded.recovered || loaded.chunk != save.chunk {
                        return Err(corrupt());
                    }
                }
                known.push((save_key(save.key)?, entry.revision));
                continue;
            }
            if entry.offset_sector != 0 {
                let mut header = [0; storage::CHUNK_ENVELOPE_LENGTH];
                let length = header.len().min(entry.payload_length as usize);
                let offset = u64::from(entry.offset_sector) * u64::from(SECTOR_SIZE);
                self.read_at(offset, &mut header[..length])?;
                if !matches!(
                    inspect_chunk_schema(&header[..length]),
                    Ok(ChunkSchema::Current)
                ) {
                    // Check the active record's CRC before trusting its schema.
                    // A validated newer snapshot can repair corruption even if
                    // an earlier publication attempt damaged the standby bank.
                    match self.load_entry(save.key, entry) {
                        Err(EntryLoadError::Failure(ServerError::Storage {
                            kind: StorageFailure::Corrupt,
                            ..
                        })) => {
                            // Preserve the fallback payload through prepublication faults.
                            protected_standby.extend(self.recovery_entry(slot, entry));
                        }
                        Err(error) => return Err(error.into_server_error()),
                        Ok(_) => {}
                    }
                }
            }
            writes.push((slot, save, payload));
        }
        // An older bank may still be durable and reference sectors we would reuse.
        if self.bank_uncertain && !saves.is_empty() {
            self.sync_bank()?;
        }
        committed.extend(known);
        if writes.is_empty() {
            return Ok(());
        }
        let mut next = self.bank.as_ref().ok_or(closed())?.clone();
        next.generation = next.generation.checked_add(1).ok_or(corrupt())?;
        let file_size = self
            .file()?
            .metadata()
            .map_err(|e| io_error(Operation::Load, e))?
            .len();
        let mut free = free_extents(&next, &protected_standby, file_size)?;
        let mut append = file_size.div_ceil(SECTOR_SIZE as u64);
        let mut allocated = Vec::new();
        for (slot, save, payload) in writes {
            let acknowledgment = save_key(save.key)?;
            let sectors = (payload.len() as u64).div_ceil(SECTOR_SIZE as u64);
            let start = allocate(&mut free, &mut append, sectors)?;
            next.entries[slot] = RegionEntry {
                offset_sector: start as u32,
                sector_count: sectors as u32,
                payload_length: payload.len() as u32,
                revision: save.revision,
                payload_crc32c: crc32c(&payload),
            };
            let mut padded = vec![0; sectors as usize * SECTOR_SIZE as usize];
            padded[..payload.len()].copy_from_slice(&payload);
            allocated.push((acknowledgment, save.revision, start, padded));
        }
        let encoded =
            encode_region_bank(self.key, &next).map_err(|e| storage_error("region", e))?;
        for (_, _, sector, bytes) in &allocated {
            cancel.check()?;
            self.at(
                IoFaultPoint::PayloadWrite,
                Operation::WritePayload,
                |owner| owner.write_at(*sector * SECTOR_SIZE as u64, bytes),
            )?;
        }
        self.at(IoFaultPoint::PayloadSync, Operation::SyncPayload, |owner| {
            owner
                .file
                .as_mut()
                .ok_or(io::ErrorKind::NotConnected)?
                .sync_all()
        })?;
        cancel.check()?;
        // From this point cancellation cannot unwind a potentially published bank.
        self.standby = self.bank.take();
        self.bank_uncertain = true;
        let inactive = 1 - self.active;
        self.at(IoFaultPoint::BankWrite, Operation::WriteBank, |owner| {
            owner.write_at(bank_offset(inactive), &encoded)
        })?;
        self.sync_bank()?;
        self.active = inactive;
        self.bank = Some(next);
        committed.extend(
            allocated
                .into_iter()
                .map(|(key, revision, _, _)| (key, revision)),
        );
        Ok(())
    }
    fn sync_bank(&mut self) -> Result<(), ServerError> {
        self.at(IoFaultPoint::BankSync, Operation::SyncBank, |owner| {
            owner
                .file
                .as_mut()
                .ok_or(io::ErrorKind::NotConnected)?
                .sync_all()
        })?;
        self.bank_uncertain = false;
        Ok(())
    }
    pub fn compact(&mut self, cancel: &IoCancellation) -> Result<(), ServerError> {
        cancel.check()?;
        self.ensure_view()?;
        let (temp_path, temporary) =
            new_temp(&self.path).map_err(|e| io_error(Operation::Replace, e))?;
        let result = self.compact_to(temporary, &temp_path, cancel);
        if result.is_err() {
            let _ = fs::remove_file(&temp_path);
        }
        result
    }
    pub(super) fn compact_to(
        &mut self,
        mut temporary: File,
        temp_path: &Path,
        cancel: &IoCancellation,
    ) -> Result<(), ServerError> {
        let mut next = self.bank.as_ref().ok_or(closed())?.clone();
        let mut sector = DATA_START_SECTOR as u64;
        self.io
            .boundary(IoFaultPoint::TempWrite, IoPhase::Before)
            .map_err(|e| io_error(Operation::Replace, e))?;
        // Copy one bounded payload at a time; a full region must not be
        // retained in worker memory during compaction.
        for (slot, entry) in next.entries.iter_mut().enumerate() {
            if entry.offset_sector == 0 {
                continue;
            }
            cancel.check()?;
            let payload = self.read_payload(*entry)?;
            if crc32c(&payload) != entry.payload_crc32c {
                return Err(corrupt());
            }
            let key = key_for_slot(self.key, slot)?;
            decode_chunk(key, entry.revision, &payload).map_err(|e| storage_error("chunk", e))?;
            let sectors = (payload.len() as u64).div_ceil(SECTOR_SIZE as u64);
            if sector + sectors > u32::MAX as u64 {
                return Err(corrupt());
            }
            entry.offset_sector = sector as u32;
            entry.sector_count = sectors as u32;
            let mut padded = vec![0; sectors as usize * SECTOR_SIZE as usize];
            padded[..payload.len()].copy_from_slice(&payload);
            temporary
                .seek(SeekFrom::Start(sector * SECTOR_SIZE as u64))
                .map_err(|e| io_error(Operation::Replace, e))?;
            write_all(self.io.as_mut(), &mut temporary, &padded)
                .map_err(|e| io_error(Operation::Replace, e))?;
            sector += sectors;
        }
        let header = header(self.key, &next)?;
        temporary
            .seek(SeekFrom::Start(0))
            .map_err(|e| io_error(Operation::Replace, e))?;
        write_all(self.io.as_mut(), &mut temporary, &header)
            .map_err(|e| io_error(Operation::Replace, e))?;
        self.io
            .boundary(IoFaultPoint::TempWrite, IoPhase::After)
            .map_err(|e| io_error(Operation::Replace, e))?;
        self.sync_temp(&mut temporary)?;
        // The temporary descriptor is consumed once; no replacement follows a close failure.
        self.io
            .close(temporary)
            .map_err(|e| io_error(Operation::Close, e))?;
        cancel.check()?;
        self.file()?
            .sync_all()
            .map_err(|e| io_error(Operation::Sync, e))?;
        // The canonical descriptor is about to be consumed. A failed reopen
        // must never pair the replacement file with the old allocation view.
        self.bank = None;
        self.standby = None;
        let canonical = self.file.take().ok_or(closed())?;
        if let Err(error) = self.io.close(canonical) {
            let _ = self.reopen();
            return Err(io_error(Operation::Close, error));
        }
        let renamed = self.publish_temporary(temp_path);
        let reopened = self.reopen();
        renamed?;
        reopened?;
        self.repair_parent()?;
        if self.active != 0 || self.bank.as_ref() != Some(&next) {
            return Err(corrupt());
        }
        Ok(())
    }
    pub fn sync(&mut self) -> Result<(), ServerError> {
        self.ensure_view()?;
        self.repair_parent()?;
        self.file()?
            .sync_all()
            .map_err(|e| io_error(Operation::Sync, e))?;
        self.bank_uncertain = false;
        Ok(())
    }
    /// Use the selected bank and actual file length; unused tail and replaced
    /// extents both count as waste, while malformed lengths never trigger work.
    pub fn should_compact(&mut self, min_waste: u64, ratio: f64) -> Result<bool, ServerError> {
        self.ensure_view()?;
        if !ratio.is_finite() || ratio <= 0.0 {
            return Ok(false);
        }
        let file_size = self
            .file()?
            .metadata()
            .map_err(|error| io_error(Operation::Load, error))?
            .len();
        let data_start = u64::from(DATA_START_SECTOR) * u64::from(SECTOR_SIZE);
        let Some(data_bytes) = file_size.checked_sub(data_start) else {
            return Ok(false);
        };
        if data_bytes == 0 {
            return Ok(false);
        }
        let live_bytes =
            self.bank
                .as_ref()
                .ok_or(closed())?
                .entries
                .iter()
                .try_fold(0u64, |total, entry| {
                    total.checked_add(u64::from(entry.sector_count) * u64::from(SECTOR_SIZE))
                });
        let Some(live_bytes) = live_bytes else {
            return Ok(false);
        };
        let Some(waste) = data_bytes.checked_sub(live_bytes) else {
            return Ok(false);
        };
        Ok(waste >= min_waste && (waste as f64) >= ratio * (data_bytes as f64))
    }
    pub fn close(&mut self) -> Result<(), ServerError> {
        self.repair_parent()?;
        self.closed = true;
        if let Some(file) = self.file.take() {
            self.bank = None;
            self.standby = None;
            self.io
                .close(file)
                .map_err(|e| io_error(Operation::Close, e))?;
        }
        Ok(())
    }
}
