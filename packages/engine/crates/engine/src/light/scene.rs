mod table;
pub(crate) use table::{SceneLightCell, SceneLightTable};

use super::{BLOCK_MASK, LIGHT_MIN, LIGHT_SIDE, MAX_REGISTRY_ENTRIES, SKY_MASK};
use crate::native::contracts::{KernelError, MeshScratch, MeshView};

const STRIDE: usize = LIGHT_SIDE + 2;
const COLUMNS: usize = STRIDE * STRIDE;
const FULL: u64 = (1 << LIGHT_SIDE) - 1;
const END: i32 = LIGHT_MIN + LIGHT_SIDE as i32;
type Rows = [u64; STRIDE];
type Plane = [[u32; 2]; COLUMNS];

struct ActiveCols {
    rows: Rows,
    row_mask: u64,
}

impl ActiveCols {
    fn empty() -> Self {
        Self {
            rows: [0_u64; STRIDE],
            row_mask: 0,
        }
    }

    fn clear_plane(&mut self, plane: &mut Plane) {
        clear_active(plane, &self.rows, self.row_mask);
        self.rows.fill(0);
        self.row_mask = 0;
    }
}

#[inline]
fn read(plane: &Plane, col: usize) -> u64 {
    let pair = plane[col];
    u64::from(pair[0]) | (u64::from(pair[1]) << 32)
}

#[inline]
fn write(plane: &mut Plane, col: usize, bits: u64) {
    plane[col] = [bits as u32, (bits >> 32) as u32];
}

fn clear_active(plane: &mut Plane, rows: &Rows, mut row_mask: u64) {
    while row_mask != 0 {
        let rx = row_mask.trailing_zeros() as usize;
        row_mask &= row_mask - 1;
        let base = rx * STRIDE;
        let mut cols = rows[rx];
        while cols != 0 {
            let rz = cols.trailing_zeros() as usize;
            cols &= cols - 1;
            plane[base + rz] = [0, 0];
        }
    }
}

#[inline]
fn direct_mask(direct: u64, bottom: u64, height: i32) -> u64 {
    let edge = 1u64 << (height.clamp(LIGHT_MIN - 1, END - 1) - LIGHT_MIN + 1);
    let stops = (!direct & ((edge << 1) - 1)) | ((bottom >> 1) & (edge - 1));
    direct & (u64::MAX << (64 - stops.leading_zeros()))
}

fn write_sky(plane: &mut [u8], masks: &[u64; LIGHT_SIDE]) {
    let mut any_sun = 0_u64;
    let mut all_sun = FULL;
    for &mask in masks {
        any_sun |= mask;
        all_sun &= mask;
    }
    let y_lo = (any_sun.trailing_zeros() as usize).min(LIGHT_SIDE);
    let missing = !all_sun & FULL;
    let y_hi = if missing == 0 {
        0
    } else {
        64 - missing.leading_zeros() as usize
    };
    if y_lo > 0 {
        plane[..y_lo * LIGHT_SIDE].fill(0);
    }
    if y_hi < LIGHT_SIDE {
        plane[y_hi * LIGHT_SIDE..].fill(SKY_MASK);
    }
    for y in y_lo..y_hi {
        let bit = 1_u64 << y;
        let row = &mut plane[y * LIGHT_SIDE..(y + 1) * LIGHT_SIDE];
        for (dst, &mask) in row.iter_mut().zip(masks.iter()) {
            *dst = if mask & bit != 0 { SKY_MASK } else { 0 };
        }
    }
}

fn scan_section(
    blocks: &[u16],
    table: &SceneLightTable,
    masks: &[u64; MAX_REGISTRY_ENTRIES],
    emits: &[u16; MAX_REGISTRY_ENTRIES],
    col_pack: &mut [u64; 256],
    col_emit: &mut [u16; 256],
) -> (u64, u16, bool) {
    let first = blocks[0];
    if blocks.iter().all(|&b| b == first) {
        let (mask, emit) = table.mask_and_emit(first, masks, emits);
        return (mask * 0xFFFF_u64, emit, false);
    }
    let mut uni_pack = 0_u64;
    let mut uni_emit = 0_u16;
    let mut varied = false;
    for ly in 0..16 {
        let layer = &blocks[ly * 256..(ly + 1) * 256];
        let lf = layer[0];
        if layer.iter().all(|&b| b == lf) {
            let (mask, emit) = table.mask_and_emit(lf, masks, emits);
            uni_pack |= mask << ly;
            uni_emit |= emit;
            continue;
        }
        if !varied {
            col_pack.fill(0);
            col_emit.fill(0);
            varied = true;
        }
        if table.dense_zero_based {
            let len = table.len();
            for (idx, &id) in layer.iter().enumerate() {
                let u = usize::from(id);
                if u < len {
                    col_pack[idx] |= masks[u] << ly;
                    let e = emits[u];
                    if e != 0 {
                        col_emit[idx] |= e;
                    }
                }
            }
        } else {
            for (idx, &id) in layer.iter().enumerate() {
                let (mask, e) = table.mask_and_emit(id, masks, emits);
                col_pack[idx] |= mask << ly;
                if e != 0 {
                    col_emit[idx] |= e;
                }
            }
        }
    }
    (uni_pack, uni_emit, varied)
}

pub(crate) fn build_scene_light(
    view: &MeshView<'_>,
    scratch: &mut MeshScratch,
) -> Result<(), KernelError> {
    let table = SceneLightTable::new(view)?;
    let (masks, emits) = table.build_column_tables();
    let [front_raw, back_raw, sky_raw, block_raw, bottom_raw, ..] =
        scratch.queue.as_chunks_mut::<{ COLUMNS * 2 }>().0
    else {
        return Err(KernelError::QueueOverflow);
    };
    let mut front: &mut Plane = front_raw
        .as_chunks_mut::<2>()
        .0
        .try_into()
        .expect("front plane");
    let mut back: &mut Plane = back_raw
        .as_chunks_mut::<2>()
        .0
        .try_into()
        .expect("back plane");
    let sky: &mut Plane = sky_raw
        .as_chunks_mut::<2>()
        .0
        .try_into()
        .expect("sky plane");
    let block: &mut Plane = block_raw
        .as_chunks_mut::<2>()
        .0
        .try_into()
        .expect("block plane");
    let bottom: &mut Plane = bottom_raw
        .as_chunks_mut::<2>()
        .0
        .try_into()
        .expect("bottom plane");

    // Zero back once and clear front's 1-cell halo border; every interior cell is overwritten.
    back.fill([0, 0]);
    front[..STRIDE].fill([0, 0]);
    front[(STRIDE - 1) * STRIDE..].fill([0, 0]);
    for rx in 1..STRIDE - 1 {
        front[rx * STRIDE] = [0, 0];
        front[rx * STRIDE + STRIDE - 1] = [0, 0];
    }

    let levels = &mut scratch.levels[..];
    let mut active_cols = ActiveCols::empty();
    let mut emit_cols = ActiveCols::empty();
    let mut emissions = [0_u16; COLUMNS];
    let mut sources = 0_u16;

    let mut sec_pack = [[0_u64; 256]; 3];
    let mut sec_emit = [[0_u16; 256]; 3];
    let mut sun_masks = [[0_u64; LIGHT_SIDE]; 16];

    for cx in 0..3 {
        for cz in 0..3 {
            let chunk_col = cx * 3 + cz;
            let mut uni_direct = 0_u64;
            let mut uni_sky = 0_u64;
            let mut uni_block = 0_u64;
            let mut uni_floor = 0_u64;
            let mut uni_emit = 0_u16;
            let mut varied_mask = 0_u8;

            for sy in 0..3 {
                let sec_idx = ((cx * 3 + sy) * 3 + cz) * 4096;
                let (up, ue, varied) = scan_section(
                    &view.blocks[sec_idx..sec_idx + 4096],
                    &table,
                    &masks,
                    &emits,
                    &mut sec_pack[sy],
                    &mut sec_emit[sy],
                );
                let shift = sy * 16;
                uni_direct |= (up & 0xFFFF) << shift;
                uni_sky |= ((up >> 16) & 0xFFFF) << shift;
                uni_block |= ((up >> 32) & 0xFFFF) << shift;
                uni_floor |= ((up >> 48) & 0xFFFF) << shift;
                uni_emit |= ue;
                if varied {
                    varied_mask |= 1 << sy;
                }
            }

            let present = view.heights_present[chunk_col];
            let heights = &view.heights[chunk_col];
            let z_base = cz * 16;
            for (lx, sun_row) in sun_masks.iter_mut().enumerate() {
                let x = cx * 16 + lx;
                let rx = x + 1;
                let mut rbits = active_cols.rows[rx];
                let mut ebits = emit_cols.rows[rx];
                for lz in 0..16 {
                    let idx = (lz << 4) | lx;
                    let mut direct = uni_direct;
                    let mut accepts_sky = uni_sky;
                    let mut accepts_block = uni_block;
                    let mut floor = uni_floor;
                    let mut emit = uni_emit;
                    if varied_mask != 0 {
                        let mut m = varied_mask;
                        while m != 0 {
                            let sy = m.trailing_zeros() as usize;
                            m &= m - 1;
                            let p = sec_pack[sy][idx];
                            let shift = sy * 16;
                            direct |= (p & 0xFFFF) << shift;
                            accepts_sky |= ((p >> 16) & 0xFFFF) << shift;
                            accepts_block |= ((p >> 32) & 0xFFFF) << shift;
                            floor |= ((p >> 48) & 0xFFFF) << shift;
                            emit |= sec_emit[sy][idx];
                        }
                    }
                    let height = if present {
                        i32::from(heights[idx]).saturating_sub(view.section_origin_y)
                    } else {
                        i32::MAX
                    };
                    let mask = direct_mask(direct, floor, height);
                    let z = z_base + lz;
                    let col = rx * STRIDE + z + 1;
                    sun_row[z] = mask;
                    write(front, col, mask);
                    write(sky, col, accepts_sky & !mask);
                    write(block, col, accepts_block);
                    write(bottom, col, floor);
                    if mask != 0 {
                        rbits |= 1_u64 << (z + 1);
                    }
                    emissions[col] = emit;
                    if emit != 0 {
                        ebits |= 1_u64 << (z + 1);
                        sources |= emit;
                    }
                }
                active_cols.rows[rx] = rbits;
                if rbits != 0 {
                    active_cols.row_mask |= 1_u64 << rx;
                }
                emit_cols.rows[rx] = ebits;
                if ebits != 0 {
                    emit_cols.row_mask |= 1_u64 << rx;
                }
            }
        }
        for (lx, row_masks) in sun_masks.iter().enumerate() {
            let start = (cx * 16 + lx) * LIGHT_SIDE * LIGHT_SIDE;
            write_sky(
                &mut levels[start..start + LIGHT_SIDE * LIGHT_SIDE],
                row_masks,
            );
        }
    }

    for level in (1..=14).rev() {
        if !advance(
            levels,
            front,
            back,
            sky,
            bottom,
            &mut active_cols,
            level << 4,
        ) {
            break;
        }
        std::mem::swap(&mut front, &mut back);
    }
    if sources == 0 {
        return Ok(());
    }
    active_cols.clear_plane(front);

    let mut active = false;
    for level in (1..=15).rev() {
        if sources & (1 << level) != 0 {
            let level_bit = 1_u16 << level;
            let mut em_rows = emit_cols.row_mask;
            while em_rows != 0 {
                let rx = em_rows.trailing_zeros() as usize;
                em_rows &= em_rows - 1;
                let x = rx - 1;
                let mut ecols = emit_cols.rows[rx];
                while ecols != 0 {
                    let rz = ecols.trailing_zeros() as usize;
                    ecols &= ecols - 1;
                    let col = rx * STRIDE + rz;
                    if emissions[col] & level_bit == 0 {
                        continue;
                    }
                    let z = rz - 1;
                    let mut seeds = 0_u64;
                    let x_off = SceneLightTable::x_offset(x);
                    let z_off = SceneLightTable::z_offset(z);
                    let level_base = x * LIGHT_SIDE * LIGHT_SIDE + z;
                    for y in 0..LIGHT_SIDE {
                        let i = level_base + y * LIGHT_SIDE;
                        if levels[i] & BLOCK_MASK < level
                            && table
                                .get(view.blocks[x_off + SceneLightTable::y_offset(y) + z_off])
                                .emission()
                                == level
                        {
                            levels[i] = (levels[i] & SKY_MASK) | level;
                            seeds |= 1_u64 << y;
                        }
                    }
                    if seeds != 0 {
                        write(front, col, read(front, col) | seeds);
                        write(block, col, read(block, col) & !seeds);
                        active_cols.rows[rx] |= 1_u64 << rz;
                        active_cols.row_mask |= 1_u64 << rx;
                    }
                }
            }
            active = active_cols.row_mask != 0;
        }
        if active && level > 1 {
            active = advance(
                levels,
                front,
                back,
                block,
                bottom,
                &mut active_cols,
                level - 1,
            );
            std::mem::swap(&mut front, &mut back);
        }
    }
    Ok(())
}

fn advance(
    levels: &mut [u8],
    front: &mut Plane,
    back: &mut Plane,
    open: &mut Plane,
    bottom: &Plane,
    active_cols: &mut ActiveCols,
    candidate: u8,
) -> bool {
    let mut next = [0_u64; STRIDE];
    let mut next_mask = 0_u64;
    let mut active_rows =
        (active_cols.row_mask | (active_cols.row_mask << 1) | (active_cols.row_mask >> 1))
            & (FULL << 1);
    while active_rows != 0 {
        let rx = active_rows.trailing_zeros() as usize;
        active_rows &= active_rows - 1;
        let own_row = active_cols.rows[rx];
        let neighbor = active_cols.rows[rx - 1]
            | active_cols.rows[rx + 1]
            | own_row
            | (own_row >> 1)
            | (own_row << 1);
        let mut active = (neighbor >> 1) & FULL;
        if active == 0 {
            continue;
        }
        let x = rx - 1;
        let base = rx * STRIDE;
        let level_x = x * LIGHT_SIDE * LIGHT_SIDE;
        let mut nbits = 0_u64;
        while active != 0 {
            let z = active.trailing_zeros() as usize;
            active &= active - 1;
            let rz = z + 1;
            let col = base + rz;
            let available = read(open, col);
            if available == 0 {
                continue;
            }
            let own = read(front, col);
            let floor = read(bottom, col);
            let adjacent = ((own & !floor) >> 1)
                | ((own << 1) & !floor)
                | read(front, col - 1)
                | read(front, col + 1)
                | read(front, col - STRIDE)
                | read(front, col + STRIDE);
            let mut found = adjacent & available;
            if found == 0 {
                continue;
            }
            nbits |= 1_u64 << rz;
            write(open, col, available ^ found);
            write(back, col, found);
            let level_col = level_x + z;
            while found != 0 {
                let y = found.trailing_zeros() as usize;
                found &= found - 1;
                levels[level_col + y * LIGHT_SIDE] |= candidate;
            }
        }
        if nbits != 0 {
            next[rx] = nbits;
            next_mask |= 1_u64 << rx;
        }
    }
    clear_active(front, &active_cols.rows, active_cols.row_mask);
    active_cols.rows = next;
    active_cols.row_mask = next_mask;
    next_mask != 0
}
