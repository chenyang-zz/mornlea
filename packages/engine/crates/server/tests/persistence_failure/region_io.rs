use server::contracts::{IoFaultPoint, Operation, SaveKey, ServerError, StorageFailure};
use server::store::io::{DiskIo, IoCancellation, IoPhase, NativeDiskIo};
use server::store::region_io::RegionIo;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use storage::{
    BANK_A_START_SECTOR, BANK_B_START_SECTOR, BANK_SIZE, ChestSlot, Chunk, ChunkKey, ChunkSave,
    ContainerSnapshot, DropSlot, FurnaceSlot, RegionKey, SECTOR_SIZE, StorageKind, crc32c,
    decode_region_bank, encode_region_bank,
};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

struct TempRegion {
    dir: PathBuf,
    path: PathBuf,
}
impl TempRegion {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "mornlea-region-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("r.0.0.region");
        Self { dir, path }
    }
}
impl Drop for TempRegion {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}
fn region_key() -> RegionKey {
    RegionKey {
        dimension: 0,
        x: 0,
        z: 0,
    }
}
fn chunk_key(x: i32) -> ChunkKey {
    ChunkKey {
        dimension: 0,
        x,
        z: 0,
    }
}
fn save(x: i32, revision: u64, block: u16) -> ChunkSave {
    ChunkSave {
        key: chunk_key(x),
        revision,
        chunk: Chunk {
            sections: vec![
                ContainerSnapshot {
                    kind: StorageKind::Single,
                    bits: 0,
                    single: block,
                    palette: Vec::new(),
                    packed: Vec::new(),
                };
                24
            ],
            drops: vec![DropSlot::default(); 32],
            furnaces: vec![FurnaceSlot::default(); 32],
            chests: vec![ChestSlot::default(); 16],
        },
    }
}
fn committed(x: i32, revision: u64) -> Vec<(SaveKey, u64)> {
    vec![(
        SaveKey::Chunk(server::contracts::ChunkKey {
            dimension: domain::Dimension::new(0).unwrap(),
            pos: domain::ChunkPos::new(x, 0),
        }),
        revision,
    )]
}

struct Fault {
    point: IoFaultPoint,
    phase: IoPhase,
    crash: bool,
}
impl DiskIo for Fault {
    fn boundary(&mut self, point: IoFaultPoint, phase: IoPhase) -> io::Result<()> {
        if point == self.point && phase == self.phase {
            if self.crash {
                std::process::exit(86);
            }
            return Err(io::ErrorKind::Other.into());
        }
        Ok(())
    }
}

#[derive(Default)]
struct ParentFaultState {
    rename_after: bool,
    directory_sync: bool,
    directory_close: bool,
    directory_sync_attempts: usize,
}

struct ParentFault(Arc<Mutex<ParentFaultState>>);

impl DiskIo for ParentFault {
    fn boundary(&mut self, point: IoFaultPoint, phase: IoPhase) -> io::Result<()> {
        let mut fault = self.0.lock().unwrap();
        if point == IoFaultPoint::DirectorySync && phase == IoPhase::Before {
            fault.directory_sync_attempts += 1;
        }
        if (fault.rename_after && point == IoFaultPoint::Rename && phase == IoPhase::After)
            || (fault.directory_sync
                && point == IoFaultPoint::DirectorySync
                && phase == IoPhase::Before)
        {
            return Err(io::ErrorKind::Other.into());
        }
        Ok(())
    }

    fn close(&mut self, file: File) -> io::Result<()> {
        let is_directory = file.metadata()?.is_dir();
        NativeDiskIo.close(file)?;
        if is_directory && self.0.lock().unwrap().directory_close {
            Err(io::ErrorKind::Other.into())
        } else {
            Ok(())
        }
    }
}

fn parent_barrier_error() -> ServerError {
    ServerError::Io {
        operation: Operation::DirectorySync,
        kind: io::ErrorKind::Other,
    }
}

fn assert_parent_retry_after_compaction(rename_after: bool, directory_close: bool) {
    let temp = TempRegion::new();
    let fault = Arc::new(Mutex::new(ParentFaultState::default()));
    let mut region = RegionIo::with_io(
        &temp.path,
        region_key(),
        Box::new(ParentFault(fault.clone())),
    )
    .unwrap();
    assert_eq!(
        region
            .save(&[save(0, 1, 1)], &IoCancellation::new())
            .committed,
        committed(0, 1)
    );
    *fault.lock().unwrap() = ParentFaultState {
        rename_after,
        directory_sync: !directory_close,
        directory_close,
        directory_sync_attempts: 0,
    };
    let expected = if rename_after {
        ServerError::Io {
            operation: Operation::Replace,
            kind: io::ErrorKind::Other,
        }
    } else {
        parent_barrier_error()
    };
    assert_eq!(region.compact(&IoCancellation::new()), Err(expected));
    assert_eq!(fault.lock().unwrap().directory_sync_attempts, 1);
    fault.lock().unwrap().rename_after = false;
    for revision in [2, 1] {
        let refused = region.save(
            &[save(0, revision, revision as u16)],
            &IoCancellation::new(),
        );
        assert!(
            refused.committed.is_empty(),
            "uncertain parent acknowledged a revision"
        );
        assert_eq!(refused.error, Some(parent_barrier_error()));
    }
    assert_eq!(region.sync(), Err(parent_barrier_error()));
    assert_eq!(region.close(), Err(parent_barrier_error()));
    assert_eq!(region.load(chunk_key(0)).unwrap().revision, 1);
    *fault.lock().unwrap() = ParentFaultState::default();
    let retried = region.save(&[save(0, 2, 2)], &IoCancellation::new());
    assert_eq!(retried.error, None);
    assert_eq!(retried.committed, committed(0, 2));
    region.close().unwrap();
    assert_eq!(
        RegionIo::open(&temp.path, region_key())
            .unwrap()
            .load(chunk_key(0))
            .unwrap()
            .revision,
        2
    );
}

#[test]
fn compaction_parent_retry_after_rename_fault() {
    assert_parent_retry_after_compaction(true, false);
}

#[test]
fn compaction_parent_retry_after_directory_sync_fault() {
    assert_parent_retry_after_compaction(false, false);
}

#[test]
fn compaction_parent_retry_after_directory_close_fault() {
    assert_parent_retry_after_compaction(false, true);
}

#[test]
fn creation_parent_retry_on_reopen() {
    let temp = TempRegion::new();
    let fault = Arc::new(Mutex::new(ParentFaultState {
        rename_after: true,
        directory_sync: true,
        directory_close: false,
        directory_sync_attempts: 0,
    }));
    assert!(matches!(
        RegionIo::with_io(
            &temp.path,
            region_key(),
            Box::new(ParentFault(fault.clone()))
        ),
        Err(ServerError::Io {
            operation: Operation::Replace,
            kind: io::ErrorKind::Other,
        })
    ));
    assert!(temp.path.exists());
    assert_eq!(fault.lock().unwrap().directory_sync_attempts, 1);
    fault.lock().unwrap().rename_after = false;
    let mut region = RegionIo::with_io(
        &temp.path,
        region_key(),
        Box::new(ParentFault(fault.clone())),
    )
    .unwrap();
    let refused = region.save(&[save(0, 1, 1)], &IoCancellation::new());
    assert!(refused.committed.is_empty());
    assert_eq!(refused.error, Some(parent_barrier_error()));
    *fault.lock().unwrap() = ParentFaultState::default();
    let retried = region.save(&[save(0, 1, 1)], &IoCancellation::new());
    assert_eq!(retried.error, None);
    assert_eq!(retried.committed, committed(0, 1));
    region.close().unwrap();
}

#[test]
fn roundtrip_and_revision_conflict() {
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    assert_eq!(
        region
            .save(&[save(0, 7, 1)], &IoCancellation::new())
            .committed,
        committed(0, 7)
    );
    let loaded = region.load(chunk_key(0)).unwrap();
    assert_eq!(
        (loaded.revision, loaded.persisted_revision, loaded.recovered),
        (7, 7, false)
    );
    assert_eq!(loaded.chunk, save(0, 7, 1).chunk);
    assert_eq!(
        region.save(&[save(0, 7, 2)], &IoCancellation::new()).error,
        Some(ServerError::Storage {
            family: "region",
            kind: StorageFailure::Corrupt
        })
    );
    assert_eq!(
        region
            .save(&[save(0, 6, 2)], &IoCancellation::new())
            .committed,
        committed(0, 7)
    );
    region.close().unwrap();
    assert_eq!(
        RegionIo::open(&temp.path, region_key())
            .unwrap()
            .load(chunk_key(0))
            .unwrap()
            .chunk,
        save(0, 7, 1).chunk
    );
}

#[test]
fn highest_revision_wins_irrespective_of_lower_conflicts() {
    for requests in [
        vec![save(0, 7, 1), save(0, 7, 2), save(0, 8, 3)],
        vec![save(0, 8, 3), save(0, 7, 1), save(0, 7, 2)],
    ] {
        let temp = TempRegion::new();
        let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
        let result = region.save(&requests, &IoCancellation::new());
        assert_eq!(result.error, None);
        assert_eq!(result.committed, committed(0, 8));
        assert_eq!(
            region.load(chunk_key(0)).unwrap().chunk,
            save(0, 8, 3).chunk
        );
    }
}

#[test]
fn failed_reopen_never_uses_stale_bank_view() {
    struct CorruptCompactionHeader;
    impl DiskIo for CorruptCompactionHeader {
        fn write(&mut self, file: &mut File, bytes: &[u8]) -> io::Result<usize> {
            if bytes.starts_with(b"MCGR") {
                let mut corrupt_header = bytes.to_vec();
                corrupt_header[0] = b'X';
                file.write(&corrupt_header)
            } else {
                file.write(bytes)
            }
        }
    }
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    region.save(&[save(0, 7, 1)], &IoCancellation::new());
    region.close().unwrap();
    let valid_before = fs::read(&temp.path).unwrap();
    let mut region =
        RegionIo::with_io(&temp.path, region_key(), Box::new(CorruptCompactionHeader)).unwrap();
    assert_eq!(
        region.compact(&IoCancellation::new()),
        Err(ServerError::Storage {
            family: "region",
            kind: StorageFailure::Corrupt
        })
    );
    let bytes = fs::read(&temp.path).unwrap();
    assert_eq!(
        region.load(chunk_key(0)),
        Err(ServerError::Storage {
            family: "region",
            kind: StorageFailure::Corrupt
        })
    );
    let retry = region.save(&[save(0, 8, 2)], &IoCancellation::new());
    assert!(retry.committed.is_empty());
    assert_eq!(
        retry.error,
        Some(ServerError::Storage {
            family: "region",
            kind: StorageFailure::Corrupt
        })
    );
    assert_eq!(fs::read(&temp.path).unwrap(), bytes);
    fs::write(&temp.path, valid_before).unwrap();
    assert_eq!(region.load(chunk_key(0)).unwrap().revision, 7);
    let retry = region.save(&[save(0, 8, 2)], &IoCancellation::new());
    assert_eq!(retry.error, None);
    assert_eq!(retry.committed, committed(0, 8));
}

#[test]
fn directory_close_failure_is_not_durable_success() {
    struct FailDirectoryClose;
    impl DiskIo for FailDirectoryClose {
        fn close(&mut self, file: File) -> io::Result<()> {
            let is_directory = file.metadata()?.is_dir();
            NativeDiskIo.close(file)?;
            if is_directory {
                Err(io::ErrorKind::Other.into())
            } else {
                Ok(())
            }
        }
    }
    let temp = TempRegion::new();
    assert!(matches!(
        RegionIo::with_io(&temp.path, region_key(), Box::new(FailDirectoryClose)),
        Err(ServerError::Io {
            operation: Operation::DirectorySync,
            kind: io::ErrorKind::Other
        })
    ));
    assert!(temp.path.exists());
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    region.save(&[save(0, 7, 1)], &IoCancellation::new());
    region.close().unwrap();
    let mut region =
        RegionIo::with_io(&temp.path, region_key(), Box::new(FailDirectoryClose)).unwrap();
    assert_eq!(
        region.compact(&IoCancellation::new()),
        Err(ServerError::Io {
            operation: Operation::DirectorySync,
            kind: io::ErrorKind::Other
        })
    );
    assert_eq!(region.load(chunk_key(0)).unwrap().revision, 7);
}

#[test]
fn active_extent_not_overwritten() {
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    region.save(&[save(0, 7, 1)], &IoCancellation::new());
    let before = fs::read(&temp.path).unwrap();
    region.save(&[save(0, 8, 2)], &IoCancellation::new());
    let after = fs::read(&temp.path).unwrap();
    assert_eq!(&after[15 * 4096..before.len()], &before[15 * 4096..]);
    assert_eq!(
        region.load(chunk_key(0)).unwrap().chunk,
        save(0, 8, 2).chunk
    );
}

#[test]
fn uncertain_bank_retry_refreshes_and_syncs() {
    struct FailFirstBankSync(bool);
    impl DiskIo for FailFirstBankSync {
        fn boundary(&mut self, point: IoFaultPoint, phase: IoPhase) -> io::Result<()> {
            if self.0 && point == IoFaultPoint::BankSync && phase == IoPhase::After {
                self.0 = false;
                return Err(io::ErrorKind::Other.into());
            }
            Ok(())
        }
    }
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    region.save(&[save(0, 7, 1)], &IoCancellation::new());
    region.close().unwrap();
    let mut region =
        RegionIo::with_io(&temp.path, region_key(), Box::new(FailFirstBankSync(true))).unwrap();
    region.sync().unwrap();
    let failed = region.save(&[save(0, 8, 2)], &IoCancellation::new());
    assert!(failed.committed.is_empty());
    assert_eq!(
        failed.error,
        Some(ServerError::Io {
            operation: Operation::SyncBank,
            kind: io::ErrorKind::Other
        })
    );
    assert_eq!(region.load(chunk_key(0)).unwrap().revision, 8);
    let retry = region.save(&[save(0, 8, 2)], &IoCancellation::new());
    assert_eq!(retry.committed, committed(0, 8));
    assert_eq!(retry.error, None);
    assert_eq!(
        region.load(chunk_key(0)).unwrap().chunk,
        save(0, 8, 2).chunk
    );
}

#[test]
fn uncertain_bank_barrier_failure_never_acknowledges() {
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    region.save(&[save(0, 7, 1)], &IoCancellation::new());
    region.close().unwrap();
    let mut region = RegionIo::with_io(
        &temp.path,
        region_key(),
        Box::new(Fault {
            point: IoFaultPoint::BankSync,
            phase: IoPhase::After,
            crash: false,
        }),
    )
    .unwrap();
    region.sync().unwrap();
    for _ in 0..2 {
        let result = region.save(&[save(0, 8, 2)], &IoCancellation::new());
        assert!(result.committed.is_empty());
        assert_eq!(
            result.error,
            Some(ServerError::Io {
                operation: Operation::SyncBank,
                kind: io::ErrorKind::Other,
            })
        );
    }
    assert_eq!(region.load(chunk_key(0)).unwrap().revision, 8);
}

#[test]
fn failed_bank_sync_protects_durable_sectors_before_another_slot_is_written() {
    for reopen in [true, false] {
        let temp = TempRegion::new();
        let cancel = IoCancellation::new();
        let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
        assert_eq!(region.save(&[save(0, 7, 1)], &cancel).error, None);
        region.close().unwrap();
        let open = || {
            RegionIo::with_io(
                &temp.path,
                region_key(),
                Box::new(Fault {
                    point: IoFaultPoint::BankSync,
                    phase: IoPhase::Before,
                    crash: false,
                }),
            )
            .unwrap()
        };
        let mut region = open();
        region.sync().unwrap();
        let failed = region.save(&[save(0, 8, 2)], &cancel);
        assert!(failed.committed.is_empty());
        assert_eq!(region.load(chunk_key(0)).unwrap().revision, 8);
        let interrupted = fs::read(&temp.path).unwrap();
        if reopen {
            region.close().unwrap();
            region = open();
        }
        let retry = region.save(&[save(1, 1, 3)], &cancel);
        assert!(retry.committed.is_empty());
        assert_eq!(
            retry.error,
            Some(ServerError::Io {
                operation: Operation::SyncBank,
                kind: io::ErrorKind::Other,
            })
        );
        assert!(
            fs::read(&temp.path).unwrap() == interrupted,
            "reopen={reopen}"
        );
    }
}

#[test]
fn compact_atomic() {
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    for revision in 1..=8 {
        assert_eq!(
            region
                .save(
                    &[save(0, revision, revision as u16)],
                    &IoCancellation::new()
                )
                .error,
            None
        );
    }
    let before = fs::metadata(&temp.path).unwrap().len();
    region.compact(&IoCancellation::new()).unwrap();
    let after = fs::metadata(&temp.path).unwrap().len();
    assert!(after < before);
    assert_eq!(region.load(chunk_key(0)).unwrap().revision, 8);
    region.close().unwrap();
    assert_eq!(
        RegionIo::open(&temp.path, region_key())
            .unwrap()
            .load(chunk_key(0))
            .unwrap()
            .chunk,
        save(0, 8, 8).chunk
    );
}

#[test]
fn partial_regions() {
    let first = TempRegion::new();
    let second = TempRegion::new();
    let mut a = RegionIo::open(&first.path, region_key()).unwrap();
    let mut b = RegionIo::with_io(
        &second.path,
        region_key(),
        Box::new(Fault {
            point: IoFaultPoint::PayloadWrite,
            phase: IoPhase::Before,
            crash: false,
        }),
    )
    .unwrap();
    let committed = a.save(&[save(0, 7, 1)], &IoCancellation::new()).committed;
    let failed = b.save(&[save(0, 7, 2)], &IoCancellation::new());
    assert_eq!(committed.len(), 1);
    assert!(failed.committed.is_empty());
    assert!(failed.error.is_some());
    assert_eq!(a.load(chunk_key(0)).unwrap().revision, 7);
}

#[test]
fn corrupt_active_recovers_older_payload_without_rewrite() {
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    region.save(&[save(0, 7, 1)], &IoCancellation::new());
    region.save(&[save(0, 8, 2)], &IoCancellation::new());
    let mut bytes = fs::read(&temp.path).unwrap();
    let active = decode_region_bank(
        region_key(),
        &bytes[BANK_A_START_SECTOR as usize * SECTOR_SIZE as usize
            ..BANK_A_START_SECTOR as usize * SECTOR_SIZE as usize + BANK_SIZE],
        bytes.len() as i64,
    )
    .unwrap();
    let payload_at = active.entries[0].offset_sector as usize * SECTOR_SIZE as usize;
    bytes[payload_at + 8..payload_at + 12].copy_from_slice(&1u32.to_le_bytes());
    fs::write(&temp.path, &bytes).unwrap();
    let loaded = region.load(chunk_key(0)).unwrap();
    assert_eq!(
        (
            loaded.revision,
            loaded.persisted_revision,
            loaded.needs_rewrite,
            loaded.recovered
        ),
        (9, 7, true, true)
    );
    assert_eq!(loaded.chunk, save(0, 7, 1).chunk);
    assert_eq!(fs::read(&temp.path).unwrap(), bytes);
    let repaired = region.save(&[save(0, loaded.revision, 1)], &IoCancellation::new());
    assert_eq!(repaired.error, None);
    assert_eq!(repaired.committed, committed(0, 9));
    region.close().unwrap();
    let mut reopened = RegionIo::open(&temp.path, region_key()).unwrap();
    let restored = reopened.load(chunk_key(0)).unwrap();
    assert_eq!(restored.chunk, loaded.chunk);
    assert_eq!(restored.persisted_revision, 9);
    assert!(!restored.recovered && !restored.needs_rewrite);
}

#[test]
fn interrupted_repair_preserves_standby_payload_and_can_retry() {
    assert_interrupted_repair_retries(
        Box::new(Fault {
            point: IoFaultPoint::PayloadSync,
            phase: IoPhase::Before,
            crash: false,
        }),
        Operation::SyncPayload,
        true,
    );
}

#[test]
fn interrupted_repair_can_retry_after_losing_the_standby_bank() {
    assert_interrupted_repair_retries(Box::new(TornBank), Operation::WriteBank, false);
}

fn assert_interrupted_repair_retries(
    fault: Box<dyn DiskIo>,
    failed_operation: Operation,
    standby_survives: bool,
) {
    let temp = TempRegion::new();
    let cancel = IoCancellation::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    let x = TornBank::UNWRITTEN_SLOT;
    let standby = save(x, 7, 1);
    let active = save(x, 8, 2);
    for snapshot in [&standby, &active] {
        let outcome = region.save(std::slice::from_ref(snapshot), &cancel);
        assert_eq!(outcome.error, None);
        assert_eq!(outcome.committed, committed(x, snapshot.revision));
    }
    region.close().unwrap();

    let mut bytes = fs::read(&temp.path).unwrap();
    let start = BANK_A_START_SECTOR as usize * SECTOR_SIZE as usize;
    let bank = decode_region_bank(
        region_key(),
        &bytes[start..start + BANK_SIZE],
        bytes.len() as i64,
    )
    .unwrap();
    let (_, slot) = storage::region_for(active.key);
    let payload_at = bank.entries[slot].offset_sector as usize * SECTOR_SIZE as usize;
    bytes[payload_at + 8..payload_at + 12].copy_from_slice(&1u32.to_le_bytes());
    fs::write(&temp.path, &bytes).unwrap();

    let mut region = RegionIo::with_io(&temp.path, region_key(), fault).unwrap();
    let recovered = region.load(standby.key).unwrap();
    assert!(recovered.recovered && recovered.needs_rewrite);
    assert_eq!(recovered.chunk, standby.chunk);
    assert_eq!(recovered.revision, 9);
    let repair = ChunkSave {
        key: standby.key,
        revision: recovered.revision,
        chunk: recovered.chunk.clone(),
    };
    let failed = region.save(std::slice::from_ref(&repair), &cancel);
    assert!(failed.committed.is_empty());
    assert_eq!(
        failed.error,
        Some(ServerError::Io {
            operation: failed_operation,
            kind: io::ErrorKind::Other,
        })
    );
    drop(region);

    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    if standby_survives {
        assert_eq!(region.load(repair.key).unwrap(), recovered);
    } else {
        assert_eq!(
            region.load(repair.key),
            Err(ServerError::Storage {
                family: "region",
                kind: StorageFailure::Corrupt,
            })
        );
    }
    let retried = region.save(std::slice::from_ref(&repair), &cancel);
    assert_eq!(retried.error, None);
    assert_eq!(retried.committed, committed(x, 9));
    region.close().unwrap();

    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    let restored = region.load(repair.key).unwrap();
    assert_eq!(restored.chunk, repair.chunk);
    assert_eq!(restored.persisted_revision, repair.revision);
    assert!(!restored.recovered && !restored.needs_rewrite);
}

#[test]
fn retired_active_chunk_schema_does_not_recover_or_rewrite_standby() {
    assert_incompatible_chunk_preserved(
        1,
        ServerError::Storage {
            family: "region",
            kind: StorageFailure::Corrupt,
        },
    );
}

#[test]
fn future_active_chunk_schema_does_not_recover_or_rewrite_standby() {
    assert_incompatible_chunk_preserved(
        storage::CHUNK_CURRENT_SCHEMA + 1,
        ServerError::Storage {
            family: "chunk",
            kind: StorageFailure::FutureVersion,
        },
    );
}

fn assert_incompatible_chunk_preserved(schema: u32, expected: ServerError) {
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    let cancel = IoCancellation::new();
    assert_eq!(region.save(&[save(0, 7, 1)], &cancel).error, None);
    assert_eq!(region.save(&[save(0, 8, 2)], &cancel).error, None);
    region.close().unwrap();

    let mut bytes = fs::read(&temp.path).unwrap();
    let active_start = BANK_A_START_SECTOR as usize * SECTOR_SIZE as usize;
    let mut active = decode_region_bank(
        region_key(),
        &bytes[active_start..active_start + BANK_SIZE],
        bytes.len() as i64,
    )
    .unwrap();
    let entry = &mut active.entries[0];
    assert_eq!(entry.revision, 8);
    let payload_at = entry.offset_sector as usize * SECTOR_SIZE as usize;
    let payload_end = payload_at + entry.payload_length as usize;
    bytes[payload_at + 8..payload_at + 12].copy_from_slice(&schema.to_le_bytes());
    entry.payload_crc32c = crc32c(&bytes[payload_at..payload_end]);
    bytes[active_start..active_start + BANK_SIZE]
        .copy_from_slice(&encode_region_bank(region_key(), &active).unwrap());
    fs::write(&temp.path, &bytes).unwrap();

    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    assert_eq!(region.load(chunk_key(0)), Err(expected));
    assert!(fs::read(&temp.path).unwrap() == bytes);
    let result = region.save(&[save(1, 1, 3), save(0, 9, 3)], &cancel);
    assert_eq!(result.error, Some(expected));
    assert!(result.committed.is_empty());
    region.close().unwrap();
    assert!(fs::read(&temp.path).unwrap() == bytes);
}

#[test]
fn a_corrupt_bank_version_does_not_hide_the_committed_bank() {
    let temp = TempRegion::new();
    let cancel = IoCancellation::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    let old = save(0, 7, 1);
    assert_eq!(
        region.save(std::slice::from_ref(&old), &cancel).committed,
        committed(0, 7)
    );
    region.close().unwrap();

    let mut bytes = fs::read(&temp.path).unwrap();
    let standby_start = BANK_A_START_SECTOR as usize * SECTOR_SIZE as usize;
    bytes[standby_start + 4] ^= 2;
    fs::write(&temp.path, &bytes).unwrap();

    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    let loaded = region.load(old.key).unwrap();
    assert_eq!(loaded.persisted_revision, old.revision);
    assert_eq!(loaded.chunk, old.chunk);
    assert_eq!(fs::read(&temp.path).unwrap(), bytes);
    let next = save(0, 8, 2);
    assert_eq!(region.save(&[next], &cancel).committed, committed(0, 8));
}

#[test]
fn a_future_bank_prevents_opening_the_other_bank_for_writes() {
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    let saved = region.save(&[save(0, 7, 1)], &IoCancellation::new());
    assert_eq!(saved.error, None);
    region.close().unwrap();
    let original = fs::read(&temp.path).unwrap();
    for sector in [BANK_A_START_SECTOR, BANK_B_START_SECTOR] {
        let mut bytes = original.clone();
        let start = sector as usize * SECTOR_SIZE as usize;
        let bank = &mut bytes[start..start + BANK_SIZE];
        bank[4..8].copy_from_slice(&2u32.to_le_bytes());
        bank[60..64].fill(0);
        let checksum = crc32c(bank);
        bank[60..64].copy_from_slice(&checksum.to_le_bytes());
        fs::write(&temp.path, &bytes).unwrap();
        assert_eq!(
            RegionIo::open(&temp.path, region_key()).err(),
            Some(ServerError::Storage {
                family: "region",
                kind: StorageFailure::FutureVersion,
            })
        );
        assert!(fs::read(&temp.path).unwrap() == bytes);
    }
}

struct TornBank;
impl TornBank {
    const UNWRITTEN_SLOT: i32 = 31;
}
impl DiskIo for TornBank {
    fn write(&mut self, file: &mut File, bytes: &[u8]) -> io::Result<usize> {
        if bytes.starts_with(b"MCGB") {
            file.write_all(&bytes[..512])?;
            return Err(io::ErrorKind::Other.into());
        }
        file.write(bytes)
    }
}

#[test]
fn torn_bank_write_preserves_both_acknowledged_chunks() {
    let temp = TempRegion::new();
    let cancel = IoCancellation::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    let x = TornBank::UNWRITTEN_SLOT;
    let old = [save(0, 7, 1), save(x, 7, 2)];
    assert_eq!(region.save(&old, &cancel).committed.len(), 2);
    region.close().unwrap();
    let mut region = RegionIo::with_io(&temp.path, region_key(), Box::new(TornBank)).unwrap();
    let failed = region.save(&[save(0, 8, 3), save(x, 8, 4)], &cancel);
    assert!(failed.committed.is_empty());
    assert_eq!(
        failed.error,
        Some(ServerError::Io {
            operation: Operation::WriteBank,
            kind: io::ErrorKind::Other,
        })
    );
    region.close().unwrap();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    for saved in old {
        let loaded = region.load(saved.key).unwrap();
        assert_eq!(loaded.persisted_revision, saved.revision);
        assert_eq!(loaded.chunk, saved.chunk);
    }
}

#[test]
fn generation_ties_and_overflow() {
    let temp = TempRegion::new();
    RegionIo::open(&temp.path, region_key())
        .unwrap()
        .close()
        .unwrap();
    let mut bytes = fs::read(&temp.path).unwrap();
    let a_start = BANK_A_START_SECTOR as usize * SECTOR_SIZE as usize;
    let b_start = BANK_B_START_SECTOR as usize * SECTOR_SIZE as usize;
    let first = bytes[a_start..a_start + BANK_SIZE].to_vec();
    bytes[b_start..b_start + BANK_SIZE].copy_from_slice(&first);
    fs::write(&temp.path, &bytes).unwrap();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    region.save(&[save(0, 7, 1)], &IoCancellation::new());
    region.close().unwrap();
    let bytes = fs::read(&temp.path).unwrap();
    let bank_b = decode_region_bank(
        region_key(),
        &bytes[b_start..b_start + BANK_SIZE],
        bytes.len() as i64,
    )
    .unwrap();
    assert_eq!(bank_b.generation, 2);

    let divergent = TempRegion::new();
    RegionIo::open(&divergent.path, region_key())
        .unwrap()
        .close()
        .unwrap();
    let mut region = RegionIo::open(&divergent.path, region_key()).unwrap();
    region.save(&[save(0, 7, 1)], &IoCancellation::new());
    region.save(&[save(0, 8, 2)], &IoCancellation::new());
    region.close().unwrap();
    let mut bytes = fs::read(&divergent.path).unwrap();
    let b = decode_region_bank(
        region_key(),
        &bytes[b_start..b_start + BANK_SIZE],
        bytes.len() as i64,
    )
    .unwrap();
    let mut tied = b.clone();
    tied.generation = 3;
    bytes[b_start..b_start + BANK_SIZE]
        .copy_from_slice(&encode_region_bank(region_key(), &tied).unwrap());
    fs::write(&divergent.path, &bytes).unwrap();
    assert!(matches!(
        RegionIo::open(&divergent.path, region_key()),
        Err(ServerError::Storage {
            family: "region",
            kind: StorageFailure::Corrupt
        })
    ));

    let overflow = TempRegion::new();
    RegionIo::open(&overflow.path, region_key())
        .unwrap()
        .close()
        .unwrap();
    let mut bytes = fs::read(&overflow.path).unwrap();
    let mut full = storage::RegionBank::empty();
    full.generation = u64::MAX;
    bytes[a_start..a_start + BANK_SIZE]
        .copy_from_slice(&encode_region_bank(region_key(), &full).unwrap());
    fs::write(&overflow.path, &bytes).unwrap();
    let mut region = RegionIo::open(&overflow.path, region_key()).unwrap();
    assert!(
        region
            .save(&[save(0, 1, 1)], &IoCancellation::new())
            .error
            .is_some()
    );
    assert_eq!(fs::read(&overflow.path).unwrap(), bytes);
}

#[test]
fn unsupported_dimension_refuses_before_publication() {
    let temp = TempRegion::new();
    let key = RegionKey {
        dimension: -1,
        x: 0,
        z: 0,
    };
    let mut region = RegionIo::open(&temp.path, key).unwrap();
    let before = fs::read(&temp.path).unwrap();
    let mut request = save(0, 1, 1);
    request.key.dimension = -1;
    let result = region.save(&[request], &IoCancellation::new());
    assert_eq!(
        result.error,
        Some(ServerError::InvalidInput { field: "dimension" })
    );
    assert!(result.committed.is_empty());
    assert_eq!(fs::read(&temp.path).unwrap(), before);
}

#[test]
fn compact_atomic_fault_boundaries() {
    for (point, phase, operation) in [
        (IoFaultPoint::TempWrite, IoPhase::Before, Operation::Replace),
        (IoFaultPoint::TempSync, IoPhase::Before, Operation::Sync),
        (IoFaultPoint::Rename, IoPhase::Before, Operation::Replace),
        (IoFaultPoint::Rename, IoPhase::After, Operation::Replace),
        (
            IoFaultPoint::DirectorySync,
            IoPhase::After,
            Operation::DirectorySync,
        ),
    ] {
        let temp = TempRegion::new();
        let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
        for revision in 1..=4 {
            region.save(
                &[save(0, revision, revision as u16)],
                &IoCancellation::new(),
            );
        }
        region.close().unwrap();
        let mut region = RegionIo::with_io(
            &temp.path,
            region_key(),
            Box::new(Fault {
                point,
                phase,
                crash: false,
            }),
        )
        .unwrap();
        assert_eq!(
            region.compact(&IoCancellation::new()),
            Err(ServerError::Io {
                operation,
                kind: io::ErrorKind::Other
            })
        );
        assert_eq!(
            region.load(chunk_key(0)).unwrap().chunk,
            save(0, 4, 4).chunk
        );
        if point == IoFaultPoint::DirectorySync {
            assert_eq!(region.close(), Err(parent_barrier_error()));
            drop(region);
        } else {
            region.close().unwrap();
        }
        assert_eq!(
            RegionIo::open(&temp.path, region_key())
                .unwrap()
                .load(chunk_key(0))
                .unwrap()
                .revision,
            4
        );
    }
}

#[test]
fn cancellation_before_bank_retains_old_generation() {
    struct CancelOnPayloadSync(IoCancellation);
    impl DiskIo for CancelOnPayloadSync {
        fn boundary(&mut self, point: IoFaultPoint, phase: IoPhase) -> io::Result<()> {
            if point == IoFaultPoint::PayloadSync && phase == IoPhase::After {
                self.0.cancel();
            }
            Ok(())
        }
    }
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    region.save(&[save(0, 7, 1)], &IoCancellation::new());
    region.close().unwrap();
    let token = IoCancellation::new();
    let mut region = RegionIo::with_io(
        &temp.path,
        region_key(),
        Box::new(CancelOnPayloadSync(token.clone())),
    )
    .unwrap();
    let result = region.save(&[save(0, 8, 2)], &token);
    assert_eq!(result.error, Some(ServerError::Cancelled));
    assert!(result.committed.is_empty());
    assert_eq!(region.load(chunk_key(0)).unwrap().revision, 7);
}

#[test]
fn zero_payload_write_preserves_old_bank() {
    struct ZeroWriter;
    impl DiskIo for ZeroWriter {
        fn write(&mut self, _file: &mut File, _bytes: &[u8]) -> io::Result<usize> {
            Ok(0)
        }
    }
    let temp = TempRegion::new();
    let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
    region.save(&[save(0, 7, 1)], &IoCancellation::new());
    region.close().unwrap();
    let mut region = RegionIo::with_io(&temp.path, region_key(), Box::new(ZeroWriter)).unwrap();
    let result = region.save(&[save(0, 8, 2)], &IoCancellation::new());
    assert!(result.committed.is_empty());
    assert_eq!(
        result.error,
        Some(ServerError::Io {
            operation: Operation::WritePayload,
            kind: io::ErrorKind::WriteZero,
        })
    );
    assert_eq!(
        region.load(chunk_key(0)).unwrap().chunk,
        save(0, 7, 1).chunk
    );
}

#[test]
fn four_crash_points_old_or_new() {
    for (point, new_required) in [
        (IoFaultPoint::PayloadWrite, false),
        (IoFaultPoint::PayloadSync, false),
        (IoFaultPoint::BankWrite, false),
        (IoFaultPoint::BankSync, true),
    ] {
        let temp = TempRegion::new();
        let mut region = RegionIo::open(&temp.path, region_key()).unwrap();
        region.save(&[save(0, 7, 1)], &IoCancellation::new());
        region.close().unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("region_io::crash_child")
            .env("MORNLEA_REGION_TEST_PATH", &temp.path)
            .env("MORNLEA_REGION_TEST_POINT", format!("{point:?}"))
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(86), "{child:?}");
        let mut reopened = RegionIo::open(&temp.path, region_key()).unwrap();
        let loaded = reopened.load(chunk_key(0)).unwrap();
        assert!(loaded.revision == 7 || loaded.revision == 8);
        if new_required {
            assert_eq!(loaded.revision, 8);
        }
        assert_eq!(
            loaded.chunk,
            save(0, loaded.revision, if loaded.revision == 7 { 1 } else { 2 }).chunk
        );
    }
}

#[test]
fn crash_child() {
    let Ok(path) = std::env::var("MORNLEA_REGION_TEST_PATH") else {
        return;
    };
    let point = match std::env::var("MORNLEA_REGION_TEST_POINT").unwrap().as_str() {
        "PayloadWrite" => IoFaultPoint::PayloadWrite,
        "PayloadSync" => IoFaultPoint::PayloadSync,
        "BankWrite" => IoFaultPoint::BankWrite,
        "BankSync" => IoFaultPoint::BankSync,
        _ => panic!("unknown point"),
    };
    let mut region = RegionIo::with_io(
        PathBuf::from(path).as_path(),
        region_key(),
        Box::new(Fault {
            point,
            phase: IoPhase::After,
            crash: true,
        }),
    )
    .unwrap();
    region.sync().unwrap();
    region.save(&[save(0, 8, 2)], &IoCancellation::new());
    panic!("fault not reached");
}
