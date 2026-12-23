//! Shared numeric status codes, terrain geometry bounds, and the
//! engine-neutral Rust client-core boundary layer.

pub const STATUS_OK: u32 = 0;
pub const STATUS_INPUT_REJECTED: u32 = 3;
pub const STATUS_INSUFFICIENT_CAPACITY: u32 = 4;
pub const STATUS_INVALID_STATE: u32 = 6;
pub const STATUS_INTERNAL: u32 = 8;
pub const STATUS_PANIC: u32 = 9;

/// Blocks along one section edge.
pub const SECTION_EDGE_BLOCKS: u32 = 16;
/// Block offset subtracted after converting a zero-based section Y index.
pub const WORLD_Y_BIAS_BLOCKS: u32 = 64;

/// Maximum section operations in one terrain batch.
pub const MAX_WORLD_BATCH_OPERATIONS: u32 = 4096;
/// Maximum packed quads in one section mesh payload (six faces per block).
pub const MAX_SECTION_MESH_QUADS: u32 = 24576;
/// Maximum packed quads retained across one terrain batch (4 MiB at 8 B/quad).
pub const MAX_WORLD_BATCH_QUADS: u32 = 524288;

#[path = "abi/boundary.rs"]
pub mod boundary;
