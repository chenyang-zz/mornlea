//! Both mob files use the same little-endian envelope and canonical ID order.

use crate::bytes::{ByteReader, SliceWriter};
use crate::crc32c::crc32c_join;
use crate::error::{StorageError, StorageResult, corrupt, future_version};

pub const ENVELOPE_VERSION: u32 = 1;
const HEADER_LENGTH: usize = 32;
const CRC_OFFSET: usize = 28;

pub(super) struct MobCodec<T, const LIMIT: usize> {
    pub name: &'static str,
    pub magic: [u8; 4],
    pub schema: u32,
    pub stride: usize,
    pub id: fn(&T) -> u64,
    pub validate: fn(&T) -> Result<(), String>,
    pub read: fn(&mut ByteReader<'_>) -> Result<T, String>,
    pub write: fn(&mut SliceWriter<'_>, &T),
}

impl<T, const LIMIT: usize> MobCodec<T, LIMIT> {
    pub const fn max_length(&self) -> usize {
        HEADER_LENGTH + LIMIT * self.stride
    }

    pub fn prepare<'a>(
        &'a self,
        revision: u64,
        records: &'a [T],
    ) -> StorageResult<Prepared<'a, T, LIMIT>> {
        let name = self.name;
        if revision == 0 {
            return Err(corrupt(&format!("{name} revision"), "zero revision"));
        }
        if records.len() > LIMIT {
            return Err(corrupt(
                &format!("{name} count"),
                format!("{} exceeds limit {LIMIT}", records.len()),
            ));
        }
        let mut indices = [0; LIMIT];
        for (i, record) in records.iter().enumerate() {
            (self.validate)(record)
                .map_err(|detail| corrupt(&format!("{name} record"), format!("{i}: {detail}")))?;
            indices[i] = i;
        }
        let order = &mut indices[..records.len()];
        let id = |&i: &usize| (self.id)(&records[i]);
        order.sort_unstable_by_key(id);
        if order.windows(2).any(|pair| id(&pair[0]) == id(&pair[1])) {
            return Err(corrupt(
                &format!("{name} records"),
                format!("duplicate {name} ID"),
            ));
        }
        Ok(Prepared {
            codec: self,
            revision,
            records,
            indices,
        })
    }

    pub fn decode(&self, data: &[u8]) -> StorageResult<(u64, Vec<T>)> {
        let max_length = self.max_length();
        if data.len() > max_length {
            return Err(corrupt(
                &format!("{} file length", self.name),
                format!("{} exceeds limit {max_length}", data.len()),
            ));
        }
        let mut reader = ByteReader::new(data);
        let magic = reader
            .array::<4>()
            .map_err(|detail| corrupt(&format!("{} envelope magic", self.name), detail))?;
        if magic != self.magic {
            return Err(corrupt(
                &format!("{} envelope magic", self.name),
                "unexpected magic",
            ));
        }
        let version = reader
            .u32()
            .map_err(|detail| corrupt(&format!("{} envelope version", self.name), detail))?;
        if version != ENVELOPE_VERSION {
            if version > ENVELOPE_VERSION {
                return Err(future_version(
                    &format!("{} envelope version", self.name),
                    version,
                ));
            }
            return Err(corrupt(
                &format!("{} envelope version", self.name),
                format!("unsupported version {version}"),
            ));
        }
        let schema = reader
            .u32()
            .map_err(|detail| corrupt(&format!("{} schema", self.name), detail))?;
        if schema > self.schema {
            return Err(future_version(&format!("{} schema", self.name), schema));
        }
        if schema != self.schema {
            return Err(corrupt(
                &format!("{} schema", self.name),
                format!("unsupported schema {schema}"),
            ));
        }
        let revision = reader
            .u64()
            .map_err(|detail| corrupt(&format!("{} revision", self.name), detail))?;
        if revision == 0 {
            return Err(corrupt(&format!("{} revision", self.name), "zero revision"));
        }
        let count = reader
            .u32()
            .map_err(|detail| corrupt(&format!("{} count", self.name), detail))?;
        if count as usize > LIMIT {
            return Err(corrupt(
                &format!("{} count", self.name),
                format!("{count} exceeds limit {LIMIT}"),
            ));
        }
        let payload_length = reader
            .u32()
            .map_err(|detail| corrupt(&format!("{} payload length", self.name), detail))?;
        if payload_length as usize != count as usize * self.stride {
            return Err(corrupt(
                &format!("{} payload length", self.name),
                "does not match count",
            ));
        }
        let want_crc = reader
            .u32()
            .map_err(|detail| corrupt(&format!("{} CRC32C", self.name), detail))?;
        if reader.remaining() != payload_length as usize {
            return Err(corrupt(
                &format!("{} payload length", self.name),
                "does not match file",
            ));
        }
        let mut records: Vec<T> = Vec::with_capacity(count as usize);
        for index in 0..count as usize {
            let record = (self.read)(&mut reader).map_err(|detail| {
                corrupt(
                    &format!("{} record", self.name),
                    format!("{index}: {detail}"),
                )
            })?;
            if index > 0 && (self.id)(&records[index - 1]) >= (self.id)(&record) {
                return Err(corrupt(
                    &format!("{} records", self.name),
                    "IDs are not strictly sorted",
                ));
            }
            records.push(record);
        }
        if reader.remaining() != 0 {
            return Err(corrupt(
                &format!("{} payload", self.name),
                format!("{} trailing bytes", reader.remaining()),
            ));
        }
        if crc32c_join(&[&data[8..CRC_OFFSET], &data[HEADER_LENGTH..]]) != want_crc {
            return Err(corrupt(
                &format!("{} CRC32C", self.name),
                "checksum mismatch",
            ));
        }
        Ok((revision, records))
    }
}

/// The bounded order is computed once while borrowing the exact records to emit.
pub(super) struct Prepared<'a, T, const LIMIT: usize> {
    codec: &'a MobCodec<T, LIMIT>,
    revision: u64,
    records: &'a [T],
    indices: [usize; LIMIT],
}

impl<T, const LIMIT: usize> Prepared<'_, T, LIMIT> {
    pub fn len(&self) -> usize {
        HEADER_LENGTH + self.records.len() * self.codec.stride
    }

    pub fn encode(&self) -> StorageResult<Vec<u8>> {
        let mut bytes = vec![0; self.len()];
        self.write_into(&mut bytes)?;
        Ok(bytes)
    }

    pub fn write_into(&self, dst: &mut [u8]) -> StorageResult<usize> {
        let needed = self.len();
        if dst.len() < needed {
            return Err(StorageError::OutputTooSmall {
                needed,
                available: dst.len(),
            });
        }
        let mut writer = SliceWriter::new(&mut dst[..needed]);
        writer.bytes(&self.codec.magic);
        writer.u32(ENVELOPE_VERSION);
        writer.u32(self.codec.schema);
        writer.u64(self.revision);
        writer.u32(self.records.len() as u32);
        writer.u32((needed - HEADER_LENGTH) as u32);
        writer.u32(0);
        debug_assert_eq!(writer.pos(), HEADER_LENGTH);
        for &index in &self.indices[..self.records.len()] {
            (self.codec.write)(&mut writer, &self.records[index]);
        }
        debug_assert_eq!(writer.pos(), needed);
        let checksum = crc32c_join(&[&dst[8..CRC_OFFSET], &dst[HEADER_LENGTH..needed]]);
        dst[CRC_OFFSET..HEADER_LENGTH].copy_from_slice(&checksum.to_le_bytes());
        Ok(needed)
    }
}
