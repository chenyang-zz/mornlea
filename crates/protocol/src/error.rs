#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtocolError {
    EmptyFrame,
    FrameTooLarge,
    Truncated,
    NonCanonicalUvarint,
    InvalidUvarint,
    TrailingBytes,
    InvalidEnum,
    InvalidString,
    InvalidIdentity,
    InvalidRange,
    InvalidFloat,
    UnknownPacket,
    OutputTooSmall {
        needed: usize,
        available: usize,
    },
    Allocation,
    /// Compressed frame failed integrity verification (e.g. zstd content checksum).
    Integrity,
}
