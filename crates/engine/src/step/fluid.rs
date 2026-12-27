use crate::native::contracts::collision::{CollisionBox, CollisionError};
use crate::native::contracts::physics::{FluidCellInfo, MovementWorld};

const BOX_DEFLATE: f64 = 0.001;
const MIN_FLOW_LEN_SQ: f64 = 1.0e-5_f32 as f64;
const WATER_CURRENT_SPEED: f64 = 0.014;
const MIN_CURRENT_PUSH: f64 = 0.0045000000000000005;
const FALLING_OFFSET: f32 = 0.8888889_f32;
const NORMALIZE_EPS: f64 = 1.0e-4;
const CARDINALS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FluidImmersion {
    pub in_water: bool,
    pub fluid_height: f64,
    pub eye_in_water: bool,
    pub current: [f64; 3],
    pub current_count: u32,
}

#[inline]
pub(crate) fn checked_floor(value: f64) -> Option<i32> {
    let floored = value.floor();
    if !floored.is_finite() || floored < f64::from(i32::MIN) || floored > f64::from(i32::MAX) {
        return None;
    }
    Some(floored as i32)
}

#[inline]
fn checked_ceil(value: f64) -> Option<i32> {
    let ceiling = value.ceil();
    if !ceiling.is_finite() || ceiling < f64::from(i32::MIN) || ceiling > f64::from(i32::MAX) {
        return None;
    }
    Some(ceiling as i32)
}

#[inline]
fn normalize_vec3(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < NORMALIZE_EPS {
        [0.0; 3]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

fn halo_has_fluid<W: MovementWorld>(world: &mut W, low: [i32; 3], high: [i32; 3]) -> bool {
    let min_cx = low[0].saturating_sub(1) >> 4;
    let max_cx = high[0].saturating_add(1) >> 4;
    let min_cz = low[2].saturating_sub(1) >> 4;
    let max_cz = high[2].saturating_add(1) >> 4;
    let min_sy = low[1] >> 4;
    let max_sy = high[1] >> 4;
    for cz in min_cz..=max_cz {
        for cx in min_cx..=max_cx {
            for sy in min_sy..=max_sy {
                if world.section_has_fluid([cx, cz], sy) {
                    return true;
                }
            }
        }
    }
    false
}

fn read_fluid<W: MovementWorld>(
    world: &mut W,
    pos: [i32; 3],
) -> Result<Option<FluidCellInfo>, CollisionError<W::Error>> {
    world.fluid_cell(pos).map_err(CollisionError::World)
}

fn wall_deflects<W: MovementWorld>(
    world: &mut W,
    pos: [i32; 3],
) -> Result<bool, CollisionError<W::Error>> {
    let Some(cell) = read_fluid(world, pos)? else {
        return Ok(false);
    };
    Ok(!cell.is_water && cell.solid_wall)
}

fn flow_at<W: MovementWorld>(
    world: &mut W,
    cell: FluidCellInfo,
    pos: [i32; 3],
) -> Result<[f64; 3], CollisionError<W::Error>> {
    let mut fx = 0.0f64;
    let mut fz = 0.0f64;
    for (dx, dz) in CARDINALS {
        let Some(nx) = pos[0].checked_add(dx) else {
            continue;
        };
        let Some(nz) = pos[2].checked_add(dz) else {
            continue;
        };
        let neighbor_pos = [nx, pos[1], nz];
        let neighbor = match read_fluid(world, neighbor_pos)? {
            Some(info) => info,
            None => continue,
        };
        let mut diff = 0.0f32;
        if neighbor.is_water {
            if neighbor.own_height > 0.0 {
                diff = cell.own_height - neighbor.own_height;
            }
        } else if !neighbor.blocks_flow
            && let Some(ny) = pos[1].checked_sub(1)
            && let Some(below) = read_fluid(world, [nx, ny, nz])?
            && below.is_water
            && below.own_height > 0.0
        {
            diff = cell.own_height - (below.own_height - FALLING_OFFSET);
        }
        if diff != 0.0 {
            fx += f64::from(dx as f32 * diff);
            fz += f64::from(dz as f32 * diff);
        }
    }
    let mut result = [fx, 0.0, fz];
    if cell.is_falling {
        for (dx, dz) in CARDINALS {
            let (Some(nx), Some(nz)) = (pos[0].checked_add(dx), pos[2].checked_add(dz)) else {
                continue;
            };
            let hit_same = wall_deflects(world, [nx, pos[1], nz])?;
            let hit_above = if !hit_same && let Some(py) = pos[1].checked_add(1) {
                wall_deflects(world, [nx, py, nz])?
            } else {
                false
            };
            if hit_same || hit_above {
                let norm = normalize_vec3(result);
                result = [norm[0], norm[1] - 6.0, norm[2]];
                break;
            }
        }
    }
    Ok(normalize_vec3(result))
}

pub fn sample_fluid_immersion<W: MovementWorld>(
    world: &mut W,
    position: [f32; 3],
    width: f64,
    height: f64,
    eye_height: f64,
    compute_current: bool,
) -> Result<FluidImmersion, CollisionError<W::Error>> {
    if !position.into_iter().all(f32::is_finite)
        || !width.is_finite()
        || !height.is_finite()
        || !eye_height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return Err(CollisionError::InvalidInput);
    }
    let pos_x = f64::from(position[0]);
    let pos_y = f64::from(position[1]);
    let pos_z = f64::from(position[2]);
    let half = width / 2.0;
    let a = [
        pos_x - half + BOX_DEFLATE,
        pos_y + BOX_DEFLATE,
        pos_z - half + BOX_DEFLATE,
    ];
    let b = [
        pos_x + half - BOX_DEFLATE,
        pos_y + height - BOX_DEFLATE,
        pos_z + half - BOX_DEFLATE,
    ];
    let low = [
        checked_floor(a[0]).ok_or(CollisionError::InvalidInput)?,
        checked_floor(a[1]).ok_or(CollisionError::InvalidInput)?,
        checked_floor(a[2]).ok_or(CollisionError::InvalidInput)?,
    ];
    let high = [
        checked_ceil(b[0])
            .ok_or(CollisionError::InvalidInput)?
            .checked_sub(1)
            .ok_or(CollisionError::InvalidInput)?
            .max(low[0]),
        checked_ceil(b[1])
            .ok_or(CollisionError::InvalidInput)?
            .checked_sub(1)
            .ok_or(CollisionError::InvalidInput)?
            .max(low[1]),
        checked_ceil(b[2])
            .ok_or(CollisionError::InvalidInput)?
            .checked_sub(1)
            .ok_or(CollisionError::InvalidInput)?
            .max(low[2]),
    ];
    let block_x = checked_floor(pos_x).ok_or(CollisionError::InvalidInput)?;
    let block_z = checked_floor(pos_z).ok_or(CollisionError::InvalidInput)?;
    let eye_y = pos_y + eye_height;
    let eye_cell_y = checked_floor(eye_y).ok_or(CollisionError::InvalidInput)?;

    let mut result = FluidImmersion::default();
    if halo_has_fluid(world, low, high) {
        let mut current_height = 0.0f64;
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    let pos = [x, y, z];
                    let Some(cell) = read_fluid(world, pos)? else {
                        continue;
                    };
                    if !cell.is_water {
                        continue;
                    }
                    let above = if let Some(py) = y.checked_add(1) {
                        read_fluid(world, [x, py, z])?
                    } else {
                        None
                    };
                    let height_at = if above.is_some_and(|a| a.is_water) {
                        1.0f32
                    } else {
                        cell.own_height
                    };
                    let surface = f64::from(y) + f64::from(height_at);
                    if surface < a[1] {
                        continue;
                    }
                    result.in_water = true;
                    result.fluid_height = result.fluid_height.max(surface - pos_y);
                    if x == block_x && z == block_z && eye_y >= f64::from(y) {
                        let cam_h = if cell.is_source && above.is_some_and(|a| a.sturdy_down) {
                            1.0f32
                        } else {
                            height_at
                        };
                        if eye_y <= f64::from(y) + f64::from(cam_h) {
                            result.eye_in_water = true;
                        }
                    }
                    if compute_current {
                        let mut flow = flow_at(world, cell, pos)?;
                        current_height = current_height.max(result.fluid_height);
                        if current_height < 0.4 {
                            flow = [
                                flow[0] * current_height,
                                flow[1] * current_height,
                                flow[2] * current_height,
                            ];
                        }
                        result.current[0] += flow[0];
                        result.current[1] += flow[1];
                        result.current[2] += flow[2];
                        result.current_count = result.current_count.wrapping_add(1);
                    }
                }
            }
        }
    }
    if !result.eye_in_water && (eye_cell_y < low[1] || eye_cell_y > high[1]) {
        let eye_pos = [block_x, eye_cell_y, block_z];
        if let Some(cell) = read_fluid(world, eye_pos)?
            && cell.is_water
        {
            let above = if let Some(py) = eye_cell_y.checked_add(1) {
                read_fluid(world, [block_x, py, block_z])?
            } else {
                None
            };
            let cam_h = if above.is_some_and(|a| a.is_water || (cell.is_source && a.sturdy_down)) {
                1.0f32
            } else {
                cell.own_height
            };
            if eye_y <= f64::from(eye_cell_y) + f64::from(cam_h) {
                result.eye_in_water = true;
            }
        }
    }
    Ok(result)
}

pub(crate) fn apply_water_current(
    velocity: &mut [f64; 3],
    is_player: bool,
    immersion: &FluidImmersion,
) {
    if immersion.current_count == 0 {
        return;
    }
    let acc = immersion.current;
    let len_sq = acc[0] * acc[0] + acc[1] * acc[1] + acc[2] * acc[2];
    if len_sq < MIN_FLOW_LEN_SQ {
        return;
    }
    let mut push = if is_player {
        let inv = 1.0 / f64::from(immersion.current_count);
        [acc[0] * inv, acc[1] * inv, acc[2] * inv]
    } else {
        normalize_vec3(acc)
    };
    push = [
        push[0] * WATER_CURRENT_SPEED,
        push[1] * WATER_CURRENT_SPEED,
        push[2] * WATER_CURRENT_SPEED,
    ];
    let push_len = (push[0] * push[0] + push[1] * push[1] + push[2] * push[2]).sqrt();
    if velocity[0].abs() < 0.003 && velocity[2].abs() < 0.003 && push_len < MIN_CURRENT_PUSH {
        let norm = normalize_vec3(push);
        push = [
            norm[0] * MIN_CURRENT_PUSH,
            norm[1] * MIN_CURRENT_PUSH,
            norm[2] * MIN_CURRENT_PUSH,
        ];
    }
    if push.into_iter().all(f64::is_finite) {
        velocity[0] += push[0];
        velocity[1] += push[1];
        velocity[2] += push[2];
    }
}

fn sections_have_fluid<W: MovementWorld>(world: &mut W, low: [i32; 3], high: [i32; 3]) -> bool {
    let min_cx = low[0] >> 4;
    let max_cx = high[0] >> 4;
    let min_cz = low[2] >> 4;
    let max_cz = high[2] >> 4;
    let min_sy = low[1] >> 4;
    let max_sy = high[1] >> 4;
    for cz in min_cz..=max_cz {
        for cx in min_cx..=max_cx {
            for sy in min_sy..=max_sy {
                if world.section_has_fluid([cx, cz], sy) {
                    return true;
                }
            }
        }
    }
    false
}

pub(crate) fn box_contains_fluid<W: MovementWorld>(
    world: &mut W,
    bounds: CollisionBox,
) -> Result<bool, CollisionError<W::Error>> {
    let low = [
        checked_floor(bounds.minimum[0]).ok_or(CollisionError::InvalidInput)?,
        checked_floor(bounds.minimum[1]).ok_or(CollisionError::InvalidInput)?,
        checked_floor(bounds.minimum[2]).ok_or(CollisionError::InvalidInput)?,
    ];
    let high = [
        checked_ceil(bounds.maximum[0])
            .ok_or(CollisionError::InvalidInput)?
            .checked_sub(1)
            .ok_or(CollisionError::InvalidInput)?
            .max(low[0]),
        checked_ceil(bounds.maximum[1])
            .ok_or(CollisionError::InvalidInput)?
            .checked_sub(1)
            .ok_or(CollisionError::InvalidInput)?
            .max(low[1]),
        checked_ceil(bounds.maximum[2])
            .ok_or(CollisionError::InvalidInput)?
            .checked_sub(1)
            .ok_or(CollisionError::InvalidInput)?
            .max(low[2]),
    ];
    if !sections_have_fluid(world, low, high) {
        return Ok(false);
    }
    for x in low[0]..=high[0] {
        for y in low[1]..=high[1] {
            for z in low[2]..=high[2] {
                if read_fluid(world, [x, y, z])?.is_some_and(|cell| cell.is_water) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

pub fn feet_in_water<W: MovementWorld>(
    world: &mut W,
    position: [f64; 3],
) -> Result<bool, CollisionError<W::Error>> {
    let (Some(x), Some(y), Some(z)) = (
        checked_floor(position[0]),
        checked_floor(position[1]),
        checked_floor(position[2]),
    ) else {
        return Err(CollisionError::InvalidInput);
    };
    Ok(read_fluid(world, [x, y, z])?.is_some_and(|c| c.is_water))
}
