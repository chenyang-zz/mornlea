use super::*;

impl RegionIo {
    pub(super) fn create(&mut self) -> Result<(), ServerError> {
        let (temp_path, mut temp) =
            new_temp(&self.path).map_err(|e| io_error(Operation::Replace, e))?;
        let result = (|| {
            let mut first = RegionBank::empty();
            first.generation = 1;
            let bytes = header(self.key, &first)?;
            self.io
                .boundary(IoFaultPoint::TempWrite, IoPhase::Before)
                .map_err(|e| io_error(Operation::Replace, e))?;
            write_all(self.io.as_mut(), &mut temp, &bytes)
                .map_err(|e| io_error(Operation::Replace, e))?;
            self.io
                .boundary(IoFaultPoint::TempWrite, IoPhase::After)
                .map_err(|e| io_error(Operation::Replace, e))?;
            self.sync_temp(&mut temp)?;
            self.io
                .close(temp)
                .map_err(|e| io_error(Operation::Close, e))?;
            self.publish_temporary(&temp_path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp_path);
        }
        result
    }
    pub(super) fn reopen(&mut self) -> Result<(), ServerError> {
        self.bank = None;
        self.copies = [None, None];
        self.parent_uncertain = true;
        self.file = Some(
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(&self.path)
                .map_err(|e| io_error(Operation::Load, e))?,
        );
        self.closed = false;
        self.refresh()
    }
    pub(super) fn ensure_view(&mut self) -> Result<(), ServerError> {
        if self.closed {
            return Err(closed());
        }
        if self.file.is_none() {
            self.reopen()?;
        }
        if self.bank.is_none() {
            self.refresh()?;
        }
        Ok(())
    }
    pub(super) fn refresh(&mut self) -> Result<(), ServerError> {
        self.bank = None;
        self.copies = [None, None];
        let file_size = self
            .file()?
            .metadata()
            .map_err(|e| io_error(Operation::Load, e))?
            .len();
        if file_size < HEADER_LEN as u64 || file_size > i64::MAX as u64 {
            return Err(corrupt());
        }
        let mut header = vec![0; HEADER_LEN];
        self.read_at(0, &mut header)?;
        decode_superblock(self.key, &header[..SECTOR_SIZE as usize])
            .map_err(|e| storage_error("region", e))?;
        let a = decode_region_bank(
            self.key,
            &header[bank_offset(0) as usize..bank_offset(0) as usize + BANK_SIZE],
            file_size as i64,
        );
        let b = decode_region_bank(
            self.key,
            &header[bank_offset(1) as usize..bank_offset(1) as usize + BANK_SIZE],
            file_size as i64,
        );
        for copy in [&a, &b] {
            if matches!(copy, Err(storage::StorageError::FutureVersion(_))) {
                return Err(ServerError::Storage {
                    family: "region",
                    kind: StorageFailure::FutureVersion,
                });
            }
        }
        let copies = [a.clone().ok(), b.clone().ok()];
        let (bank, active) = select_region_bank(a, b).map_err(|e| storage_error("region", e))?;
        self.bank = Some(bank);
        self.active = active;
        self.copies = copies;
        Ok(())
    }
    pub(super) fn load_entry(
        &mut self,
        key: ChunkKey,
        entry: RegionEntry,
    ) -> Result<storage::DecodedChunk, EntryLoadError> {
        let payload = self.read_payload(entry).map_err(|error| match error {
            ServerError::Io {
                kind: io::ErrorKind::UnexpectedEof,
                ..
            } => EntryLoadError::Failure(corrupt()),
            other => EntryLoadError::Failure(other),
        })?;
        if crc32c(&payload) != entry.payload_crc32c {
            return Err(EntryLoadError::Failure(corrupt()));
        }
        decode_chunk(key, entry.revision, &payload).map_err(|error| {
            if matches!(&error, storage::StorageError::Corrupt(_))
                && matches!(inspect_chunk_schema(&payload), Ok(ChunkSchema::Retired(_)))
            {
                EntryLoadError::RetiredSchema
            } else {
                EntryLoadError::Failure(storage_error("chunk", error))
            }
        })
    }
    pub(super) fn read_payload(&mut self, entry: RegionEntry) -> Result<Vec<u8>, ServerError> {
        let mut payload = vec![0; entry.payload_length as usize];
        self.read_at(
            entry.offset_sector as u64 * SECTOR_SIZE as u64,
            &mut payload,
        )?;
        Ok(payload)
    }
    pub(super) fn read_at(&mut self, offset: u64, bytes: &mut [u8]) -> Result<(), ServerError> {
        let file = self.file()?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| io_error(Operation::Load, e))?;
        file.read_exact(bytes)
            .map_err(|e| io_error(Operation::Load, e))
    }
    pub(super) fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
        let file = self.file.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        file.seek(SeekFrom::Start(offset))?;
        write_all(self.io.as_mut(), file, bytes)
    }
    pub(super) fn file(&mut self) -> Result<&mut File, ServerError> {
        self.file.as_mut().ok_or(closed())
    }
    pub(super) fn at<T>(
        &mut self,
        point: IoFaultPoint,
        operation: Operation,
        action: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> Result<T, ServerError> {
        self.io
            .boundary(point, IoPhase::Before)
            .map_err(|e| io_error(operation, e))?;
        let value = action(self).map_err(|e| io_error(operation, e))?;
        self.io
            .boundary(point, IoPhase::After)
            .map_err(|e| io_error(operation, e))?;
        Ok(value)
    }
    pub(super) fn sync_temp(&mut self, temp: &mut File) -> Result<(), ServerError> {
        self.io
            .boundary(IoFaultPoint::TempSync, IoPhase::Before)
            .map_err(|e| io_error(Operation::Sync, e))?;
        temp.sync_all().map_err(|e| io_error(Operation::Sync, e))?;
        self.io
            .boundary(IoFaultPoint::TempSync, IoPhase::After)
            .map_err(|e| io_error(Operation::Sync, e))
    }
    pub(super) fn sync_parent(&mut self) -> Result<(), ServerError> {
        let parent = self.path.parent().unwrap_or(Path::new(".")).to_owned();
        let result = self.at(
            IoFaultPoint::DirectorySync,
            Operation::DirectorySync,
            |owner| {
                let directory = File::open(parent)?;
                let synced = directory.sync_all();
                // Close is part of the durability barrier even if sync failed.
                let closed = owner.io.close(directory);
                synced.and(closed)
            },
        );
        if result.is_ok() {
            self.parent_uncertain = false;
        }
        result
    }
    pub(super) fn repair_parent(&mut self) -> Result<(), ServerError> {
        if self.parent_uncertain {
            self.sync_parent()?;
        }
        Ok(())
    }
    pub(super) fn publish_temporary(&mut self, temporary: &Path) -> Result<(), ServerError> {
        self.io
            .boundary(IoFaultPoint::Rename, IoPhase::Before)
            .map_err(|error| io_error(Operation::Replace, error))?;
        // Retain the obligation before publication so neither a late fault nor
        // reopening can turn file durability into directory durability.
        self.parent_uncertain = true;
        fs::rename(temporary, &self.path).map_err(|error| io_error(Operation::Replace, error))?;
        let after = self
            .io
            .boundary(IoFaultPoint::Rename, IoPhase::After)
            .map_err(|error| io_error(Operation::Replace, error));
        // Publication cannot be undone by an after-hook error. Attempt its
        // barrier regardless, retaining the original failure precedence.
        let barrier = self.sync_parent();
        after.and(barrier)
    }
}
