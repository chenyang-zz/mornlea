pub use domain::{
    BLOCKS_PER_SECTION, MAX_Y, MIN_Y, SECTION_SIZE, SECTIONS_PER_CHUNK, registered_block,
};

pub fn inside_world(y: i32) -> bool {
    (MIN_Y..MAX_Y).contains(&y)
}

pub fn chunk_of(x: i32, z: i32) -> (i32, i32) {
    (x >> 4, z >> 4)
}

pub fn section_index(y: i32) -> usize {
    (((y - MIN_Y) >> 4) as usize) % SECTIONS_PER_CHUNK
}

pub fn chunk_block_index(x: i32, y: i32, z: i32) -> u32 {
    let (local_x, local_y, local_z) = (x & 15, (y - MIN_Y) & 15, z & 15);
    (section_index(y) * BLOCKS_PER_SECTION
        + local_y as usize * 256
        + local_z as usize * 16
        + local_x as usize) as u32
}

/// Exclusive upper bound of the chunk-ordered block index.
pub const MAX_CHUNK_BLOCK_INDEX: u32 = (SECTIONS_PER_CHUNK * BLOCKS_PER_SECTION) as u32;

mod changes;

pub use changes::{BlockChange, BlockChanges, MAX_BLOCK_CHANGES};
