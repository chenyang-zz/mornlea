//! One region's serialized file ownership and durable bank publication.

use crate::core::contracts::{
    ChunkKey as ServerChunkKey, DiskWriteOutcome, IoFaultPoint, Operation, RecoveredChunk, SaveKey,
    ServerError, StorageFailure,
};
use crate::store::io::{
    DiskIo, IoCancellation, IoPhase, NativeDiskIo, io_error, storage_error, write_all,
};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use storage::{
    BANK_A_START_SECTOR, BANK_B_START_SECTOR, BANK_SIZE, ChunkKey, ChunkSave, ChunkSchema,
    DATA_START_SECTOR, RegionBank, RegionEntry, RegionKey, SECTOR_SIZE, crc32c, decode_chunk,
    decode_region_bank, decode_superblock, encode_chunk, encode_region_bank, encode_superblock,
    inspect_chunk_schema, region_for, select_region_bank,
};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
const HEADER_LEN: usize = DATA_START_SECTOR as usize * SECTOR_SIZE as usize;

enum EntryLoadError {
    RetiredSchema,
    Failure(ServerError),
}

impl EntryLoadError {
    fn into_server_error(self) -> ServerError {
        match self {
            Self::RetiredSchema => corrupt(),
            Self::Failure(error) => error,
        }
    }
}

/// The sole mutable owner of a region descriptor and its selected bank.
/// A possible bank publication invalidates the cached allocation view until
/// both copies have been reread from the canonical file.
pub struct RegionIo {
    path: PathBuf,
    key: RegionKey,
    io: Box<dyn DiskIo>,
    file: Option<File>,
    bank: Option<RegionBank>,
    active: usize,
    standby: Option<RegionBank>,
    bank_uncertain: bool,
    parent_uncertain: bool,
    closed: bool,
}

fn corrupt() -> ServerError {
    ServerError::Storage {
        family: "region",
        kind: StorageFailure::Corrupt,
    }
}
fn closed() -> ServerError {
    io_error(Operation::Load, io::ErrorKind::NotConnected.into())
}
fn bank_offset(index: usize) -> u64 {
    u64::from(if index == 0 {
        BANK_A_START_SECTOR
    } else {
        BANK_B_START_SECTOR
    }) * u64::from(SECTOR_SIZE)
}
fn header(key: RegionKey, first: &RegionBank) -> Result<Vec<u8>, ServerError> {
    let a = encode_region_bank(key, first).map_err(|e| storage_error("region", e))?;
    let b =
        encode_region_bank(key, &RegionBank::empty()).map_err(|e| storage_error("region", e))?;
    let mut header = vec![0; HEADER_LEN];
    header[..SECTOR_SIZE as usize].copy_from_slice(&encode_superblock(key));
    header[bank_offset(0) as usize..bank_offset(0) as usize + BANK_SIZE].copy_from_slice(&a);
    header[bank_offset(1) as usize..bank_offset(1) as usize + BANK_SIZE].copy_from_slice(&b);
    Ok(header)
}
fn overlaps(a: RegionEntry, b: RegionEntry) -> bool {
    let a0 = a.offset_sector as u64;
    let b0 = b.offset_sector as u64;
    a0 < b0 + b.sector_count as u64 && b0 < a0 + a.sector_count as u64
}
fn free_extents(
    bank: &RegionBank,
    protected_standby: &[RegionEntry],
    file_size: u64,
) -> Result<Vec<(u64, u64)>, ServerError> {
    let end = file_size.div_ceil(SECTOR_SIZE as u64);
    if end > u32::MAX as u64 {
        return Err(corrupt());
    }
    let mut used: Vec<_> = bank
        .entries
        .iter()
        .chain(protected_standby)
        .filter(|e| e.offset_sector != 0)
        .map(|e| {
            (
                e.offset_sector as u64,
                e.offset_sector as u64 + e.sector_count as u64,
            )
        })
        .collect();
    used.sort_unstable();
    let mut free = Vec::new();
    let mut cursor = DATA_START_SECTOR as u64;
    for (start, stop) in used {
        if cursor < start {
            free.push((cursor, start - cursor));
        }
        cursor = cursor.max(stop);
    }
    if cursor < end {
        free.push((cursor, end - cursor));
    }
    Ok(free)
}
fn allocate(
    free: &mut Vec<(u64, u64)>,
    append: &mut u64,
    sectors: u64,
) -> Result<u64, ServerError> {
    if sectors == 0 {
        return Err(corrupt());
    }
    if let Some(index) = free.iter().position(|(_, length)| *length >= sectors) {
        let start = free[index].0;
        free[index].0 += sectors;
        free[index].1 -= sectors;
        if free[index].1 == 0 {
            free.remove(index);
        }
        return Ok(start);
    }
    let start = *append;
    *append = append.checked_add(sectors).ok_or(corrupt())?;
    if *append > u32::MAX as u64 {
        return Err(corrupt());
    }
    Ok(start)
}
fn new_temp(path: &Path) -> io::Result<(PathBuf, File)> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .ok_or(io::ErrorKind::InvalidInput)?
        .to_string_lossy();
    for _ in 0..32 {
        let next = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(".{name}.{}-{next}.tmp", std::process::id()));
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}
fn save_key(key: ChunkKey) -> Result<SaveKey, ServerError> {
    let dimension = u8::try_from(key.dimension)
        .ok()
        .and_then(|raw| domain::Dimension::new(raw).ok())
        .ok_or(ServerError::InvalidInput { field: "dimension" })?;
    Ok(SaveKey::Chunk(ServerChunkKey {
        dimension,
        pos: domain::ChunkPos::new(key.x, key.z),
    }))
}
fn key_for_slot(region: RegionKey, slot: usize) -> Result<ChunkKey, ServerError> {
    Ok(ChunkKey {
        dimension: region.dimension,
        x: region
            .x
            .checked_mul(32)
            .and_then(|x| x.checked_add((slot % 32) as i32))
            .ok_or(corrupt())?,
        z: region
            .z
            .checked_mul(32)
            .and_then(|z| z.checked_add((slot / 32) as i32))
            .ok_or(corrupt())?,
    })
}

mod operations;
mod recovery;
