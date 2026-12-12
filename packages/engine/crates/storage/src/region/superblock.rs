use super::*;

/// Encodes the region superblock for `key`.
pub fn encode_superblock(key: RegionKey) -> [u8; SUPERBLOCK_LENGTH] {
    let mut encoded = [0u8; SUPERBLOCK_LENGTH];
    encode_superblock_into(key, &mut encoded).expect("fixed superblock output capacity");
    encoded
}

/// Writes a complete superblock into a caller buffer, preserving the tail and
/// leaving the entire buffer unchanged if it is too short.
pub fn encode_superblock_into(key: RegionKey, dst: &mut [u8]) -> StorageResult<usize> {
    if dst.len() < SUPERBLOCK_LENGTH {
        return Err(StorageError::OutputTooSmall {
            needed: SUPERBLOCK_LENGTH,
            available: dst.len(),
        });
    }
    let encoded = &mut dst[..SUPERBLOCK_LENGTH];
    encoded.fill(0);
    encoded[SUPER_MAGIC..SUPER_MAGIC + 4].copy_from_slice(&SUPERBLOCK_MAGIC);
    put_u32(encoded, SUPER_VERSION, CURRENT_VERSION);
    put_u32(encoded, SUPER_SECTOR_SIZE, SECTOR_SIZE);
    put_u32(encoded, SUPER_DIMENSION, key.dimension as u32);
    put_u32(encoded, SUPER_REGION_X, key.x as u32);
    put_u32(encoded, SUPER_REGION_Z, key.z as u32);
    put_u32(encoded, SUPER_BANK_A_START, BANK_A_START_SECTOR);
    put_u32(encoded, SUPER_BANK_B_START, BANK_B_START_SECTOR);
    put_u32(encoded, SUPER_BANK_SECTORS, BANK_SECTORS);
    put_u32(encoded, SUPER_DATA_START, DATA_START_SECTOR);
    let checksum = crc32c(&encoded[..SUPERBLOCK_CRC_OFFSET]);
    put_u32(encoded, SUPERBLOCK_CRC_OFFSET, checksum);
    Ok(SUPERBLOCK_LENGTH)
}

/// Decodes and validates the region superblock against `key`.
pub fn decode_superblock(key: RegionKey, encoded: &[u8]) -> StorageResult<()> {
    if encoded.len() != SUPERBLOCK_LENGTH {
        return Err(corrupt(
            "superblock length",
            format!("{}, want {SUPERBLOCK_LENGTH}", encoded.len()),
        ));
    }
    if encoded[SUPER_MAGIC..SUPER_MAGIC + 4] != SUPERBLOCK_MAGIC {
        return Err(corrupt("superblock magic", "unexpected magic"));
    }
    let version = u32_at(encoded, SUPER_VERSION);
    if version > CURRENT_VERSION {
        return Err(future_version("region version", version));
    }
    if version != CURRENT_VERSION {
        return Err(corrupt(
            "region version",
            format!("unsupported version {version}"),
        ));
    }
    if crc32c(&encoded[..SUPERBLOCK_CRC_OFFSET]) != u32_at(encoded, SUPERBLOCK_CRC_OFFSET) {
        return Err(corrupt("superblock CRC32C", "checksum mismatch"));
    }
    if u32_at(encoded, SUPER_SECTOR_SIZE) != SECTOR_SIZE
        || u32_at(encoded, SUPER_BANK_A_START) != BANK_A_START_SECTOR
        || u32_at(encoded, SUPER_BANK_B_START) != BANK_B_START_SECTOR
        || u32_at(encoded, SUPER_BANK_SECTORS) != BANK_SECTORS
        || u32_at(encoded, SUPER_DATA_START) != DATA_START_SECTOR
    {
        return Err(corrupt("superblock fixed geometry", "unexpected layout"));
    }
    if u32_at(encoded, SUPER_DIMENSION) as i32 != key.dimension
        || u32_at(encoded, SUPER_REGION_X) as i32 != key.x
        || u32_at(encoded, SUPER_REGION_Z) as i32 != key.z
    {
        return Err(corrupt("superblock region key", "key mismatch"));
    }
    if !is_zero(&encoded[SUPER_RESERVED..SUPERBLOCK_CRC_OFFSET]) {
        return Err(corrupt("superblock reserved bytes", "nonzero"));
    }
    Ok(())
}
