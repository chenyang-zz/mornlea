pub const STATUS_OK: u32 = 0;
pub const STATUS_INPUT_REJECTED: u32 = 3;
pub const STATUS_INSUFFICIENT_CAPACITY: u32 = 4;
pub const STATUS_INVALID_STATE: u32 = 6;
pub const STATUS_INTERNAL: u32 = 8;
pub const STATUS_PANIC: u32 = 9;

pub const SECTION_EDGE_BLOCKS: u32 = 16;
pub const WORLD_Y_BIAS_BLOCKS: u32 = 64;

pub const MAX_WORLD_BATCH_OPERATIONS: u32 = 4096;
pub const MAX_SECTION_MESH_QUADS: u32 =
    SECTION_EDGE_BLOCKS * SECTION_EDGE_BLOCKS * SECTION_EDGE_BLOCKS * 6;
pub const MAX_WORLD_BATCH_QUADS: u32 = (4 * 1024 * 1024) / 8;

#[path = "abi/boundary.rs"]
pub mod boundary;
