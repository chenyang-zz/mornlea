use std::collections::VecDeque;

use crate::native::contracts::light::{
    ChunkLightColumn, LIGHT_MAX_Y, LIGHT_MIN_Y, LIGHT_SECTIONS_PER_CHUNK, LightFieldScratch,
    LightOpticalTable, LightSection, LightWorldAccess,
};

use super::session::{
    RelightSession, reseed_cleared_block, reseed_cleared_sky, run_decrease_bfs, run_increase_bfs,
};
use super::{
    ALL_DIRS_U8, DIR_EAST_U8, DIR_NORTH_U8, DIR_SOUTH_U8, DIR_WEST_U8, compute_column_sky_source,
    section_cell_index,
};

const FACES: [(i32, i32, u8, usize, usize); 4] = [
    (-1, 0, DIR_WEST_U8, 0, 15),
    (1, 0, DIR_EAST_U8, 15, 0),
    (0, -1, DIR_NORTH_U8, 0, 15),
    (0, 1, DIR_SOUTH_U8, 15, 0),
];

pub(crate) fn propagate_chunk_seams<W: LightWorldAccess + ?Sized>(
    world: &mut W,
    table: &LightOpticalTable,
    cx: i32,
    cz: i32,
    has_skylight: bool,
    scratch: &mut LightFieldScratch,
) {
    if world.chunk_light(cx, cz).is_none() {
        return;
    }
    scratch.clear_relight_all();
    {
        let mut session = RelightSession::new(world, &mut scratch.slots, &mut scratch.slot_index);
        propagate_seam_layer(&mut session, table, cx, cz, false, &mut scratch.increase);
        if has_skylight {
            propagate_seam_layer(&mut session, table, cx, cz, true, &mut scratch.increase);
        }
        session.finish();
    }
    scratch.clear_relight_all();
}

fn propagate_seam_layer<W: LightWorldAccess + ?Sized>(
    session: &mut RelightSession<'_, '_, W>,
    table: &LightOpticalTable,
    cx: i32,
    cz: i32,
    sky: bool,
    increase: &mut [Vec<([i32; 3], u8)>; 14],
) {
    let (Some(x_base), Some(z_base)) = (cx.checked_mul(16), cz.checked_mul(16)) else {
        return;
    };
    for bucket in increase.iter_mut() {
        bucket.clear();
    }
    let mut any_seeded = false;
    for &(dx, dz, out_dir, src_coord, dst_coord) in &FACES {
        let (Some(ncx), Some(ncz)) = (cx.checked_add(dx), cz.checked_add(dz)) else {
            continue;
        };
        if ncx.checked_mul(16).is_none() || ncz.checked_mul(16).is_none() {
            continue;
        }
        if session.world.chunk_light(ncx, ncz).is_none() {
            continue;
        }
        for s in 0..LIGHT_SECTIONS_PER_CHUNK {
            let (Some(src_col), Some(dst_col)) = (
                session.world.chunk_light(cx, cz),
                session.world.chunk_light(ncx, ncz),
            ) else {
                continue;
            };
            let src_sec = src_col.section(s);
            let dst_sec = dst_col.section(s);
            if let LightSection::Uniform(sv) = **src_sec {
                let sl = if sky { sv >> 4 } else { sv & 0x0F };
                if sl <= 1 {
                    continue;
                }
                if let LightSection::Uniform(dv) = **dst_sec {
                    let dl = if sky { dv >> 4 } else { dv & 0x0F };
                    if dl >= sl - 1 {
                        continue;
                    }
                }
            }
            let y_base = LIGHT_MIN_Y + ((s as i32) << 4);
            for ly in 0..16usize {
                let y = y_base + ly as i32;
                let y_bits = ly << 8;
                for along in 0..16usize {
                    let (src_lx, src_lz, dst_lx, dst_lz) = if dx != 0 {
                        (src_coord, along, dst_coord, along)
                    } else {
                        (along, src_coord, along, dst_coord)
                    };
                    let src_cell = y_bits | (src_lz << 4) | src_lx;
                    let sl = if sky {
                        src_sec.sky(src_cell)
                    } else {
                        src_sec.block(src_cell)
                    };
                    if sl <= 1 {
                        continue;
                    }
                    let dst_cell = y_bits | (dst_lz << 4) | dst_lx;
                    let dl = if sky {
                        dst_sec.sky(dst_cell)
                    } else {
                        dst_sec.block(dst_cell)
                    };
                    if dl >= sl - 1 {
                        continue;
                    }
                    increase[(sl - 2) as usize]
                        .push(([x_base + src_lx as i32, y, z_base + src_lz as i32], out_dir));
                    any_seeded = true;
                }
            }
        }
    }
    if any_seeded {
        run_increase_bfs(session, table, sky, increase);
    }
}

pub(crate) fn relight_positions<W: LightWorldAccess + ?Sized>(
    world: &mut W,
    table: &LightOpticalTable,
    positions: &[[i32; 3]],
    has_skylight: bool,
    scratch: &mut LightFieldScratch,
) {
    if positions.is_empty() {
        return;
    }
    scratch.clear_relight_all();
    {
        let mut session = RelightSession::new(world, &mut scratch.slots, &mut scratch.slot_index);
        relight_block_positions(
            &mut session,
            table,
            positions,
            &mut scratch.decrease,
            &mut scratch.cleared,
            &mut scratch.increase,
        );
        if has_skylight {
            relight_sky_positions(
                &mut session,
                table,
                positions,
                &mut scratch.unique_columns,
                &mut scratch.sky_seeds,
                &mut scratch.decrease,
                &mut scratch.cleared,
                &mut scratch.increase,
            );
        }
        session.finish();
    }
    scratch.clear_relight_all();
}

pub(crate) fn relight_removed_chunk_seams<W: LightWorldAccess + ?Sized>(
    world: &mut W,
    table: &LightOpticalTable,
    removed_cx: i32,
    removed_cz: i32,
    removed: &ChunkLightColumn,
    has_skylight: bool,
    scratch: &mut LightFieldScratch,
) {
    scratch.clear_relight_all();
    {
        let mut session = RelightSession::new(world, &mut scratch.slots, &mut scratch.slot_index);
        relight_removed_layer(
            &mut session,
            table,
            removed_cx,
            removed_cz,
            removed,
            false,
            &mut scratch.decrease,
            &mut scratch.cleared,
            &mut scratch.increase,
        );
        if has_skylight {
            relight_removed_layer(
                &mut session,
                table,
                removed_cx,
                removed_cz,
                removed,
                true,
                &mut scratch.decrease,
                &mut scratch.cleared,
                &mut scratch.increase,
            );
        }
        session.finish();
    }
    scratch.clear_relight_all();
}

fn relight_block_positions<W: LightWorldAccess + ?Sized>(
    session: &mut RelightSession<'_, '_, W>,
    table: &LightOpticalTable,
    positions: &[[i32; 3]],
    decrease: &mut VecDeque<([i32; 3], u8)>,
    cleared: &mut Vec<[i32; 3]>,
    increase: &mut [Vec<([i32; 3], u8)>; 14],
) {
    decrease.clear();
    cleared.clear();
    for bucket in increase.iter_mut() {
        bucket.clear();
    }

    for &p in positions {
        let Some(slot_idx) = session.slot(p[0], p[1], p[2]) else {
            continue;
        };
        let cell = section_cell_index(p[0], p[1], p[2]);
        let old = session.level_at(slot_idx, false, cell);
        if old > 0 {
            let em = session.optical_at(slot_idx, cell, table).emission();
            if em >= old {
                if em > old {
                    session.set_level_at(slot_idx, false, cell, em);
                }
                decrease.push_back((p, 0));
                if em > 1 {
                    increase[(em - 2) as usize].push((p, ALL_DIRS_U8));
                }
                continue;
            }
            session.set_level_at(slot_idx, false, cell, 0);
        }
        cleared.push(p);
        decrease.push_back((p, old));
    }

    if decrease.is_empty() && increase.iter().all(Vec::is_empty) {
        return;
    }
    run_decrease_bfs(session, false, decrease, cleared, increase);
    reseed_cleared_block(session, table, cleared, increase);
    run_increase_bfs(session, table, false, increase);
}

#[allow(clippy::too_many_arguments)]
fn relight_sky_positions<W: LightWorldAccess + ?Sized>(
    session: &mut RelightSession<'_, '_, W>,
    table: &LightOpticalTable,
    positions: &[[i32; 3]],
    unique_columns: &mut Vec<(i32, i32)>,
    sky_seeds: &mut Vec<[i32; 3]>,
    decrease: &mut VecDeque<([i32; 3], u8)>,
    cleared: &mut Vec<[i32; 3]>,
    increase: &mut [Vec<([i32; 3], u8)>; 14],
) {
    unique_columns.clear();
    sky_seeds.clear();
    for &p in positions {
        if !(LIGHT_MIN_Y..LIGHT_MAX_Y).contains(&p[1])
            || session.world.chunk_light(p[0] >> 4, p[2] >> 4).is_none()
        {
            continue;
        }
        unique_columns.push((p[0], p[2]));
        sky_seeds.push(p);
    }
    if unique_columns.is_empty() {
        return;
    }
    unique_columns.sort_unstable();
    unique_columns.dedup();

    for &(x, z) in unique_columns.iter() {
        let (cx, cz) = (x >> 4, z >> 4);
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        let Some(old_source) = session
            .world
            .chunk_light(cx, cz)
            .map(|c| i32::from(c.sky_source(lx, lz)))
        else {
            continue;
        };
        let new_source = compute_column_sky_source(session.world, table, cx, cz, lx, lz);
        if let Some(col) = session.world.chunk_light_mut(cx, cz) {
            col.set_sky_source(lx, lz, new_source as i16);
        }
        if new_source != old_source {
            let lo = old_source.min(new_source).max(LIGHT_MIN_Y);
            let hi = old_source.max(new_source).min(LIGHT_MAX_Y);
            for y in lo..hi {
                sky_seeds.push([x, y, z]);
            }
        }
    }

    decrease.clear();
    cleared.clear();
    for bucket in increase.iter_mut() {
        bucket.clear();
    }

    for &p in sky_seeds.iter() {
        let Some(slot_idx) = session.slot(p[0], p[1], p[2]) else {
            continue;
        };
        let cell = section_cell_index(p[0], p[1], p[2]);
        let old = session.level_at(slot_idx, true, cell);
        if old == 15 {
            let source = session
                .world
                .chunk_light(p[0] >> 4, p[2] >> 4)
                .map_or(LIGHT_MAX_Y, |c| {
                    i32::from(c.sky_source((p[0] & 15) as usize, (p[2] & 15) as usize))
                });
            if p[1] >= source {
                continue;
            }
        }
        if old > 0 {
            session.set_level_at(slot_idx, true, cell, 0);
        }
        cleared.push(p);
        decrease.push_back((p, old));
    }

    if decrease.is_empty() {
        return;
    }
    run_decrease_bfs(session, true, decrease, cleared, increase);
    reseed_cleared_sky(session, table, cleared, increase);
    run_increase_bfs(session, table, true, increase);
}

#[allow(clippy::too_many_arguments)]
fn relight_removed_layer<W: LightWorldAccess + ?Sized>(
    session: &mut RelightSession<'_, '_, W>,
    table: &LightOpticalTable,
    removed_cx: i32,
    removed_cz: i32,
    removed: &ChunkLightColumn,
    sky: bool,
    decrease: &mut VecDeque<([i32; 3], u8)>,
    cleared: &mut Vec<[i32; 3]>,
    increase: &mut [Vec<([i32; 3], u8)>; 14],
) {
    decrease.clear();
    cleared.clear();
    for bucket in increase.iter_mut() {
        bucket.clear();
    }

    for &(dx, dz, _, rem_coord, nb_coord) in &FACES {
        let (Some(ncx), Some(ncz)) = (removed_cx.checked_add(dx), removed_cz.checked_add(dz))
        else {
            continue;
        };
        let (Some(nb_x_base), Some(nb_z_base)) = (ncx.checked_mul(16), ncz.checked_mul(16)) else {
            continue;
        };
        if session.world.chunk_light(ncx, ncz).is_none() {
            continue;
        }
        for s in 0..LIGHT_SECTIONS_PER_CHUNK {
            let rem_sec = removed.section(s);
            if let LightSection::Uniform(rv) = **rem_sec {
                let rl = if sky { rv >> 4 } else { rv & 0x0F };
                if rl < 2 {
                    continue;
                }
            }
            if let Some(nb_col) = session.world.chunk_light(ncx, ncz)
                && let LightSection::Uniform(nv) = **nb_col.section(s)
            {
                let nl = if sky { nv >> 4 } else { nv & 0x0F };
                if nl == 0 || (sky && nl == 15) {
                    continue;
                }
            }
            let y_base = LIGHT_MIN_Y + ((s as i32) << 4);
            for ly in 0..16usize {
                let y = y_base + ly as i32;
                let y_bits = ly << 8;
                for along in 0..16usize {
                    let (rem_lx, rem_lz, nb_lx, nb_lz) = if dx != 0 {
                        (rem_coord, along, nb_coord, along)
                    } else {
                        (along, rem_coord, along, nb_coord)
                    };
                    let rem_cell = y_bits | (rem_lz << 4) | rem_lx;
                    let from = if sky {
                        rem_sec.sky(rem_cell)
                    } else {
                        rem_sec.block(rem_cell)
                    };
                    if from < 2 {
                        continue;
                    }
                    let q = [nb_x_base + nb_lx as i32, y, nb_z_base + nb_lz as i32];
                    let Some(slot_idx) = session.slot(q[0], q[1], q[2]) else {
                        continue;
                    };
                    let nb_cell = y_bits | (nb_lz << 4) | nb_lx;
                    let l = session.level_at(slot_idx, sky, nb_cell);
                    if l != 0 && l < from {
                        session.set_level_at(slot_idx, sky, nb_cell, 0);
                        cleared.push(q);
                        decrease.push_back((q, l));
                    }
                }
            }
        }
    }

    if decrease.is_empty() {
        return;
    }
    run_decrease_bfs(session, sky, decrease, cleared, increase);
    if sky {
        reseed_cleared_sky(session, table, cleared, increase);
    } else {
        reseed_cleared_block(session, table, cleared, increase);
    }
    run_increase_bfs(session, table, sky, increase);
}
