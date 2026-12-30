use crate::native::contracts::light::{
    ChunkLightColumn, LIGHT_MAX_Y, LIGHT_MIN_Y, LIGHT_SECTIONS_PER_CHUNK, LightBlockAccess,
    LightFieldScratch, LightOpticalCell, LightOpticalTable,
};

use super::pack_chunk_light;

const W: usize = 48;
const WORLD_HEIGHT: usize = LIGHT_SECTIONS_PER_CHUNK * 16;

const Y_SHIFT: u32 = 12;
const Z_SHIFT: u32 = 6;
const DIR_SHIFT: u32 = 26;
const POS_MASK: u32 = (1 << DIR_SHIFT) - 1;
const Y_MASK: u32 = (1 << (DIR_SHIFT - Y_SHIFT)) - 1;
const Y_STEP: u32 = 1 << Y_SHIFT;
const Z_STEP: u32 = 1 << Z_SHIFT;
const X_STEP: u32 = 1;

const DIR_DOWN: u32 = 1 << 0;
const DIR_UP: u32 = 1 << 1;
const DIR_NORTH: u32 = 1 << 2;
const DIR_SOUTH: u32 = 1 << 3;
const DIR_WEST: u32 = 1 << 4;
const DIR_EAST: u32 = 1 << 5;
const ALL_DIRS: u32 = 0x3F;

const DIR_DOWN_BIT: u32 = DIR_DOWN << DIR_SHIFT;
const DIR_UP_BIT: u32 = DIR_UP << DIR_SHIFT;
const DIR_NORTH_BIT: u32 = DIR_NORTH << DIR_SHIFT;
const DIR_SOUTH_BIT: u32 = DIR_SOUTH << DIR_SHIFT;
const DIR_WEST_BIT: u32 = DIR_WEST << DIR_SHIFT;
const DIR_EAST_BIT: u32 = DIR_EAST << DIR_SHIFT;

const NO_COLUMN: u8 = u8::MAX;

#[inline(always)]
const fn pack_pos(x: usize, y: usize, z: usize) -> u32 {
    pack_pos_dir(x, y, z, ALL_DIRS)
}

#[inline(always)]
const fn pack_pos_dir(x: usize, y: usize, z: usize, dirs: u32) -> u32 {
    (dirs << DIR_SHIFT) | ((y as u32) << Y_SHIFT) | ((z as u32) << Z_SHIFT) | (x as u32)
}

const fn steps_to_centre(x: usize, z: usize) -> u8 {
    const fn along(v: usize) -> usize {
        16usize.saturating_sub(v) + v.saturating_sub(31)
    }
    (along(x) + along(z)) as u8
}

pub(crate) fn compute_chunk_light<B: LightBlockAccess + ?Sized>(
    blocks: &B,
    table: &LightOpticalTable,
    cx: i32,
    cz: i32,
    has_skylight: bool,
    scratch: &mut LightFieldScratch,
) -> ChunkLightColumn {
    let open = if has_skylight { 0xF0 } else { 0x00 };
    let default_sky_source = if has_skylight {
        LIGHT_MIN_Y as i16
    } else {
        LIGHT_MAX_Y as i16
    };
    if !blocks.chunk_present(cx, cz) {
        return ChunkLightColumn::uniform(open, default_sky_source);
    }

    let air_cell = table.get(0);
    let air_is_plain = air_cell == LightOpticalCell::TRANSPARENT;
    let mut present = [false; 9];
    let mut chunk_top = [0usize; 9];
    let mut top_section = 0usize;
    let mut any_emitters = !air_is_plain && air_cell.emission() > 0;

    for dz in 0..3usize {
        let Some(ncz) = cz.checked_add(dz as i32 - 1) else {
            continue;
        };
        for dx in 0..3usize {
            let Some(ncx) = cx.checked_add(dx as i32 - 1) else {
                continue;
            };
            let idx = dz * 3 + dx;
            if !blocks.chunk_present(ncx, ncz) {
                continue;
            }
            present[idx] = true;
            let ct = if !air_is_plain {
                LIGHT_SECTIONS_PER_CHUNK
            } else {
                (0..LIGHT_SECTIONS_PER_CHUNK)
                    .rev()
                    .find(|&s| blocks.section_uniform_block(ncx, ncz, s) != Some(0))
                    .map_or(0, |s| s + 1)
            };
            chunk_top[idx] = ct;
            top_section = top_section.max(ct);
            if !any_emitters {
                any_emitters = (0..ct).any(|s| blocks.section_has_emitters(ncx, ncz, s));
            }
        }
    }

    if top_section == 0 && !any_emitters {
        return ChunkLightColumn::uniform(open, default_sky_source);
    }

    let h = ((top_section + 1) * 16).min(WORLD_HEIGHT);
    let total = W * W * h;
    scratch.cells.resize(total, air_cell);
    scratch.light.clear();
    scratch.light.resize(total, 0);
    scratch.away.resize(W * W, NO_COLUMN);
    scratch.sky_lowest.resize(W * W, 0);
    if scratch.section_buf.len() < 4096 {
        scratch.section_buf.resize(4096, 0);
    }
    scratch.clear_chunk_buckets();

    for z in 0..W {
        let dz = z / 16;
        for x in 0..W {
            scratch.away[z * W + x] = if present[dz * 3 + x / 16] {
                steps_to_centre(x, z)
            } else {
                NO_COLUMN
            };
        }
    }

    populate_region(
        blocks,
        table,
        cx,
        cz,
        &present,
        &chunk_top,
        h,
        air_cell,
        any_emitters,
        scratch,
    );

    if any_emitters && scratch.chunk_buckets.iter().any(|b| !b.is_empty()) {
        spread_pass::<false>(
            &mut scratch.light[..total],
            &mut scratch.chunk_buckets,
            &scratch.cells[..total],
            &scratch.away[..W * W],
            h,
        );
    }

    let mut sky_sources = [LIGHT_MAX_Y as i16; 256];
    if has_skylight {
        seed_and_spread_sky(
            &present,
            &chunk_top,
            h,
            air_cell.blocks_direct_sky(),
            scratch,
            &mut sky_sources,
        );
    }

    let column = pack_chunk_light(h, W, &scratch.light[..total], has_skylight, sky_sources);
    scratch.clear_chunk_buckets();
    column
}

#[allow(clippy::too_many_arguments)]
fn populate_region<B: LightBlockAccess + ?Sized>(
    blocks: &B,
    table: &LightOpticalTable,
    cx: i32,
    cz: i32,
    present: &[bool; 9],
    chunk_top: &[usize; 9],
    h: usize,
    air_cell: LightOpticalCell,
    any_emitters: bool,
    scratch: &mut LightFieldScratch,
) {
    let total = W * W * h;
    let cells = &mut scratch.cells[..total];
    let light = &mut scratch.light[..total];
    let buckets = &mut scratch.chunk_buckets;
    let away = &scratch.away[..W * W];
    let buf: &mut [u16; 4096] = (&mut scratch.section_buf[..4096])
        .try_into()
        .expect("section scratch has 4096 cells");

    for dz in 0..3usize {
        let z_base = dz * 16;
        let ncz = cz.checked_add(dz as i32 - 1);
        for dx in 0..3usize {
            let x_base = dx * 16;
            let ncx = cx.checked_add(dx as i32 - 1);
            let chunk_idx = dz * 3 + dx;
            let ct = chunk_top[chunk_idx];

            for y in ct * 16..h {
                let y_off = y * (W * W);
                for lz in 0..16 {
                    let row = y_off + (z_base + lz) * W + x_base;
                    cells[row..row + 16].fill(air_cell);
                }
            }
            if !present[chunk_idx] {
                continue;
            }
            let (Some(ncx), Some(ncz)) = (ncx, ncz) else {
                continue;
            };

            for si in 0..ct {
                let y_base = si * 16;
                if let Some(uniform_id) = blocks.section_uniform_block(ncx, ncz, si) {
                    let opt = table.get(uniform_id);
                    let em = opt.emission();
                    for ly in 0..16 {
                        let y = y_base + ly;
                        let y_off = y * (W * W);
                        for lz in 0..16 {
                            let z = z_base + lz;
                            let row = y_off + z * W + x_base;
                            cells[row..row + 16].fill(opt);
                            if em > 0 {
                                light[row..row + 16].fill(em);
                                if em > 1 {
                                    let inner = (1..15).contains(&ly) && (1..15).contains(&lz);
                                    for lx in (0..16).step_by(if inner { 15 } else { 1 }) {
                                        let x = x_base + lx;
                                        if em > away[z * W + x] {
                                            buckets[(em - 2) as usize].push(pack_pos(x, y, z));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }

                blocks.fill_section_blocks(ncx, ncz, si, buf);
                let sec_emits = any_emitters && blocks.section_has_emitters(ncx, ncz, si);
                for ly in 0..16 {
                    let y = y_base + ly;
                    let y_off = y * (W * W);
                    let sec_y = ly << 8;
                    for lz in 0..16 {
                        let z = z_base + lz;
                        let row = y_off + z * W + x_base;
                        let sec_row = sec_y | (lz << 4);
                        for lx in 0..16 {
                            let opt = table.get(buf[sec_row + lx]);
                            cells[row + lx] = opt;
                            if sec_emits {
                                let em = opt.emission();
                                if em > 0 {
                                    light[row + lx] = em;
                                    let x = x_base + lx;
                                    if em > 1 && em > away[z * W + x] {
                                        buckets[(em - 2) as usize].push(pack_pos(x, y, z));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn seed_and_spread_sky(
    present: &[bool; 9],
    chunk_top: &[usize; 9],
    h: usize,
    air_blocks_sky: bool,
    scratch: &mut LightFieldScratch,
    center_sky_sources: &mut [i16; 256],
) {
    let total = W * W * h;
    let cells = &scratch.cells[..total];
    let light = &mut scratch.light[..total];
    let buckets = &mut scratch.chunk_buckets;
    let away = &scratch.away[..W * W];
    let lowest = &mut scratch.sky_lowest[..W * W];
    let mut any_sky_blocked = false;

    for dz in 0..3usize {
        let z_base = dz * 16;
        for dx in 0..3usize {
            let x_base = dx * 16;
            let chunk_idx = dz * 3 + dx;
            if !present[chunk_idx] {
                for lz in 0..16 {
                    let start = (z_base + lz) * W + x_base;
                    lowest[start..start + 16].fill(0);
                }
                continue;
            }
            let scan_top = if air_blocks_sky {
                h
            } else {
                (chunk_top[chunk_idx] * 16).min(h)
            };
            for lz in 0..16 {
                let z = z_base + lz;
                for lx in 0..16 {
                    let x = x_base + lx;
                    let col = z * W + x;
                    let mut source = 0usize;
                    let mut y = scan_top;
                    while y > 0 {
                        if cells[(y - 1) * (W * W) + col].blocks_direct_sky() {
                            source = y;
                            break;
                        }
                        y -= 1;
                    }
                    lowest[col] = source as i16;
                    any_sky_blocked |= source > 0;
                    for yy in source..h {
                        light[yy * (W * W) + col] |= 0xF0;
                    }
                    if source == WORLD_HEIGHT {
                        let top_p = (WORLD_HEIGHT - 1) * (W * W) + col;
                        if !cells[top_p].is_opaque() {
                            light[top_p] = (light[top_p] & 0x0F) | (14 << 4);
                            if away[col] < 14 {
                                buckets[12].push(pack_pos_dir(
                                    x,
                                    WORLD_HEIGHT - 1,
                                    z,
                                    ALL_DIRS & !DIR_UP,
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    for lz in 0..16 {
        let row = (16 + lz) * W + 16;
        for lx in 0..16 {
            center_sky_sources[(lz << 4) | lx] = (LIGHT_MIN_Y + i32::from(lowest[row + lx])) as i16;
        }
    }
    if !any_sky_blocked {
        return;
    }

    for z in 0..W {
        for x in 0..W {
            let col = z * W + x;
            let own = lowest[col] as usize;
            if away[col] >= 15 || own >= h {
                continue;
            }
            let low_w = if x > 0 { lowest[col - 1] as usize } else { 0 };
            let low_e = if x + 1 < W {
                lowest[col + 1] as usize
            } else {
                0
            };
            let low_n = if z > 0 { lowest[col - W] as usize } else { 0 };
            let low_s = if z + 1 < W {
                lowest[col + W] as usize
            } else {
                0
            };
            let deepest = own.max(low_w).max(low_e).max(low_n).max(low_s);
            let mut down_bit = if own > 0 && !cells[(own - 1) * (W * W) + col].is_opaque() {
                DIR_DOWN_BIT
            } else {
                0
            };
            if deepest > own {
                let mut pos = ((own as u32) << Y_SHIFT) | ((z as u32) << Z_SHIFT) | (x as u32);
                for y in own..deepest.min(h) {
                    let mut entry = pos | down_bit;
                    down_bit = 0;
                    if y < low_n {
                        entry |= DIR_NORTH_BIT;
                    }
                    if y < low_s {
                        entry |= DIR_SOUTH_BIT;
                    }
                    if y < low_w {
                        entry |= DIR_WEST_BIT;
                    }
                    if y < low_e {
                        entry |= DIR_EAST_BIT;
                    }
                    if entry & (ALL_DIRS << DIR_SHIFT) != 0 {
                        buckets[13].push(entry);
                    }
                    pos += Y_STEP;
                }
            } else if down_bit != 0 {
                buckets[13].push(pack_pos_dir(x, own, z, DIR_DOWN));
            }
        }
    }

    if !buckets[13].is_empty() || !buckets[12].is_empty() {
        spread_pass::<true>(light, buckets, cells, away, h);
    }
}

fn spread_pass<const SKY: bool>(
    light: &mut [u8],
    buckets: &mut [Vec<u32>; 14],
    cells: &[LightOpticalCell],
    away: &[u8],
    h: usize,
) {
    let shift = if SKY { 4 } else { 0 };
    for b in (0..14).rev() {
        let level = (b + 2) as u8;
        let min_threshold = level - 1;
        let (lower, rest) = buckets.split_at_mut(b);
        for &entry in &rest[0] {
            let x = (entry & 63) as usize;
            let z = ((entry >> Z_SHIFT) & 63) as usize;
            let y = ((entry >> Y_SHIFT) & Y_MASK) as usize;
            let col = z * W + x;
            let own_away = away[col];
            if level <= own_away {
                continue;
            }
            let p = y * (W * W) + col;
            let cur_from = if SKY { light[p] >> 4 } else { light[p] & 0x0F };
            if cur_from != level {
                continue;
            }

            macro_rules! step_neighbour {
                ($d:expr, $q:expr, $next_away:expr, $next_pos:expr) => {{
                    let next_away = $next_away;
                    let q = $q;
                    if min_threshold > next_away {
                        let cur = if SKY { light[q] >> 4 } else { light[q] & 0x0F };
                        if cur < min_threshold {
                            let to = cells[q];
                            if !to.is_opaque() {
                                let cost = if SKY { 1 } else { to.block_step_cost() };
                                if level > cur + cost {
                                    let new_level = level - cost;
                                    light[q] = if SKY {
                                        (light[q] & 0x0F) | (new_level << shift)
                                    } else {
                                        new_level
                                    };
                                    if new_level > next_away.max(1) {
                                        const NEXT_DIRS: u32 =
                                            (ALL_DIRS & !(1u32 << ($d ^ 1))) << DIR_SHIFT;
                                        lower[(new_level - 2) as usize].push(NEXT_DIRS | $next_pos);
                                    }
                                }
                            }
                        }
                    }
                }};
            }

            if entry & DIR_DOWN_BIT != 0 && y > 0 {
                step_neighbour!(0, p - W * W, own_away, (entry & POS_MASK) - Y_STEP);
            }
            if entry & DIR_UP_BIT != 0 && y + 1 < h {
                step_neighbour!(1, p + W * W, own_away, (entry & POS_MASK) + Y_STEP);
            }
            if entry & DIR_NORTH_BIT != 0 && z > 0 {
                step_neighbour!(2, p - W, away[col - W], (entry & POS_MASK) - Z_STEP);
            }
            if entry & DIR_SOUTH_BIT != 0 && z + 1 < W {
                step_neighbour!(3, p + W, away[col + W], (entry & POS_MASK) + Z_STEP);
            }
            if entry & DIR_WEST_BIT != 0 && x > 0 {
                step_neighbour!(4, p - 1, away[col - 1], (entry & POS_MASK) - X_STEP);
            }
            if entry & DIR_EAST_BIT != 0 && x + 1 < W {
                step_neighbour!(5, p + 1, away[col + 1], (entry & POS_MASK) + X_STEP);
            }
        }
        rest[0].clear();
    }
}
