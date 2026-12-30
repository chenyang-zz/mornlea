mod chunk;
mod relight;
mod session;

pub(crate) use chunk::compute_chunk_light;
pub(crate) use relight::{propagate_chunk_seams, relight_positions, relight_removed_chunk_seams};

use std::sync::Arc;

use crate::native::contracts::light::{
    ChunkLightColumn, LIGHT_MAX_Y, LIGHT_MIN_Y, LightBlockAccess, LightOpticalTable, LightSection,
};

pub(super) const DIR_DOWN_U8: u8 = 1 << 0;
pub(super) const DIR_UP_U8: u8 = 1 << 1;
pub(super) const DIR_NORTH_U8: u8 = 1 << 2;
pub(super) const DIR_SOUTH_U8: u8 = 1 << 3;
pub(super) const DIR_WEST_U8: u8 = 1 << 4;
pub(super) const DIR_EAST_U8: u8 = 1 << 5;
pub(super) const ALL_DIRS_U8: u8 = 0x3F;

#[inline(always)]
pub(super) fn section_cell_index(x: i32, y: i32, z: i32) -> usize {
    (((y & 15) as usize) << 8) | (((z & 15) as usize) << 4) | ((x & 15) as usize)
}

#[inline(always)]
pub(super) fn section_index(y: i32) -> Option<usize> {
    if !(LIGHT_MIN_Y..LIGHT_MAX_Y).contains(&y) {
        None
    } else {
        Some(((y - LIGHT_MIN_Y) >> 4) as usize)
    }
}

pub(super) fn compute_column_sky_source<B: LightBlockAccess + ?Sized>(
    blocks: &B,
    table: &LightOpticalTable,
    cx: i32,
    cz: i32,
    lx: usize,
    lz: usize,
) -> i32 {
    let air_blocks_sky = table.get(0).blocks_direct_sky();
    let start_y = if air_blocks_sky {
        LIGHT_MAX_Y - 1
    } else {
        let highest = blocks.highest_non_air(cx, cz, lx, lz);
        if highest < LIGHT_MIN_Y {
            return LIGHT_MIN_Y;
        }
        highest.min(LIGHT_MAX_Y - 1)
    };
    let col = (lz << 4) | lx;
    let mut y = start_y;
    while y >= LIGHT_MIN_Y {
        let s = ((y - LIGHT_MIN_Y) >> 4) as usize;
        let sec_min_y = LIGHT_MIN_Y + ((s as i32) << 4);
        if let Some(uniform) = blocks.section_uniform_block(cx, cz, s) {
            if table.get(uniform).blocks_direct_sky() {
                return y + 1;
            }
            y = sec_min_y - 1;
            continue;
        }
        let mut yy = y;
        while yy >= sec_min_y {
            let cell = (((yy & 15) as usize) << 8) | col;
            if table
                .get(blocks.block_at(cx, cz, s, cell))
                .blocks_direct_sky()
            {
                return yy + 1;
            }
            yy -= 1;
        }
        y = sec_min_y - 1;
    }
    LIGHT_MIN_Y
}

pub(super) fn pack_chunk_light(
    h: usize,
    region_w: usize,
    light: &[u8],
    has_skylight: bool,
    sky_sources: [i16; 256],
) -> ChunkLightColumn {
    let open = if has_skylight { 0xF0 } else { 0x00 };
    let open_arc = Arc::new(LightSection::Uniform(open));
    let dark_arc = if open == 0 {
        Arc::clone(&open_arc)
    } else {
        Arc::new(LightSection::Uniform(0))
    };
    let stride_y = region_w * region_w;

    let sections = std::array::from_fn(|si| {
        let y0 = si * 16;
        if y0 >= h {
            return Arc::clone(&open_arc);
        }
        let first = light[y0 * stride_y + 16 * region_w + 16];
        let mut uniform = true;
        'scan: for ly in 0..16 {
            let y_off = (y0 + ly) * stride_y;
            for lz in 0..16 {
                let start = y_off + (16 + lz) * region_w + 16;
                if light[start..start + 16].iter().any(|&v| v != first) {
                    uniform = false;
                    break 'scan;
                }
            }
        }
        if uniform {
            if first == open {
                return Arc::clone(&open_arc);
            }
            if first == 0 {
                return Arc::clone(&dark_arc);
            }
            return Arc::new(LightSection::Uniform(first));
        }
        let mut values = Box::new([0u8; 4096]);
        for ly in 0..16 {
            let y_off = (y0 + ly) * stride_y;
            let sec_y = ly << 8;
            for lz in 0..16 {
                let start = y_off + (16 + lz) * region_w + 16;
                let dst = sec_y | (lz << 4);
                values[dst..dst + 16].copy_from_slice(&light[start..start + 16]);
            }
        }
        Arc::new(LightSection::Dense(values))
    });

    ChunkLightColumn::new(sections, sky_sources)
}

#[cfg(test)]
mod tests;
