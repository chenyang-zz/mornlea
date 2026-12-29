use crate::native::contracts::fluid::{
    FluidBlockInfo, FluidDirection, FluidStepOutput, FluidTargetWrite, FluidWorld, OCCLUDES_NONE,
    RawWater, WaterState,
};

const DROP_OFF: i32 = 1;
const SLOPE_FIND_DISTANCE: i32 = 4;
const SPREAD_REACH: i32 = 5;
const SPREAD_SIDE: i32 = 2 * SPREAD_REACH + 1;
const SPREAD_CELLS: usize = (SPREAD_SIDE * SPREAD_SIDE) as usize;
const BLOCKED_MARK: u8 = 0x80;
const BFS_QUEUE_CAP: usize = 64;

#[derive(Clone, Copy)]
struct OriginOverride {
    pos: [i32; 3],
    info: FluidBlockInfo,
    water: WaterState,
}

#[derive(Clone, Copy)]
struct SideCandidate {
    pos: [i32; 3],
    info: FluidBlockInfo,
    new_fluid: WaterState,
    replaceable: bool,
}

fn spread_index(origin: [i32; 3], pos: [i32; 3]) -> Option<usize> {
    let x = pos[0].wrapping_sub(origin[0]).checked_add(SPREAD_REACH)?;
    let z = pos[2].wrapping_sub(origin[2]).checked_add(SPREAD_REACH)?;
    if (0..SPREAD_SIDE).contains(&x) && (0..SPREAD_SIDE).contains(&z) {
        Some((x * SPREAD_SIDE + z) as usize)
    } else {
        None
    }
}

fn rel(pos: [i32; 3], dir: FluidDirection) -> Option<[i32; 3]> {
    let [dx, dy, dz] = dir.offset();
    Some([
        pos[0].checked_add(dx)?,
        pos[1].checked_add(dy)?,
        pos[2].checked_add(dz)?,
    ])
}

fn info_at<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    ov: Option<OriginOverride>,
) -> FluidBlockInfo {
    match ov {
        Some(override_cell) if override_cell.pos == pos => override_cell.info,
        _ => world.block_info(pos),
    }
}

fn can_pass_through_wall(
    dir: FluidDirection,
    source: FluidBlockInfo,
    target: FluidBlockInfo,
) -> bool {
    !source.occludes_face(dir) && !target.occludes_face(dir.opposite())
}

fn effective_water<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    info: FluidBlockInfo,
    ov: Option<OriginOverride>,
) -> WaterState {
    if let Some(override_cell) = ov
        && override_cell.pos == pos
    {
        return override_cell.water;
    }
    match info.raw_water {
        RawWater::None => WaterState::Empty,
        RawWater::Source => WaterState::Source,
        RawWater::Flowing(amount) => {
            if amount == 7
                && let Some(apos) = rel(pos, FluidDirection::Up)
            {
                let above = info_at(world, apos, ov);
                if above.is_water() && can_pass_through_wall(FluidDirection::Up, info, above) {
                    return WaterState::Falling;
                }
            }
            WaterState::Flowing { amount }
        }
    }
}

fn state_info(water: WaterState) -> FluidBlockInfo {
    match water {
        WaterState::Empty => FluidBlockInfo {
            can_hold_water: true,
            can_waterlog: false,
            solid_support: false,
            raw_water: RawWater::None,
            occludes_faces: OCCLUDES_NONE,
        },
        WaterState::Source => FluidBlockInfo {
            can_hold_water: false,
            can_waterlog: false,
            solid_support: false,
            raw_water: RawWater::Source,
            occludes_faces: OCCLUDES_NONE,
        },
        WaterState::Falling => FluidBlockInfo {
            can_hold_water: true,
            can_waterlog: false,
            solid_support: false,
            raw_water: RawWater::Flowing(7),
            occludes_faces: OCCLUDES_NONE,
        },
        WaterState::Flowing { amount } => FluidBlockInfo {
            can_hold_water: true,
            can_waterlog: false,
            solid_support: false,
            raw_water: RawWater::Flowing(amount),
            occludes_faces: OCCLUDES_NONE,
        },
    }
}

fn new_liquid<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    state: FluidBlockInfo,
    ov: Option<OriginOverride>,
) -> WaterState {
    let mut highest = 0_i32;
    let mut sources = 0_i32;
    for dir in FluidDirection::HORIZONTAL {
        let Some(npos) = rel(pos, dir) else {
            continue;
        };
        let ninfo = info_at(world, npos, ov);
        let nwater = effective_water(world, npos, ninfo, ov);
        if !nwater.is_empty() && can_pass_through_wall(dir, state, ninfo) {
            if nwater.is_source() {
                sources += 1;
            }
            highest = highest.max(i32::from(nwater.amount()));
        }
    }
    if sources >= 2 {
        let below_info = rel(pos, FluidDirection::Down)
            .map_or(FluidBlockInfo::SEALED, |bpos| info_at(world, bpos, ov));
        if below_info.supports_infinite_water() {
            return WaterState::Source;
        }
    }
    if let Some(apos) = rel(pos, FluidDirection::Up) {
        let ainfo = info_at(world, apos, ov);
        if ainfo.is_water() && can_pass_through_wall(FluidDirection::Up, state, ainfo) {
            return WaterState::Falling;
        }
    }
    let amount = highest - DROP_OFF;
    if amount <= 0 {
        WaterState::Empty
    } else {
        WaterState::Flowing {
            amount: amount as u8,
        }
    }
}

fn is_water_hole(top: FluidBlockInfo, bottom: FluidBlockInfo) -> bool {
    can_pass_through_wall(FluidDirection::Down, top, bottom)
        && (bottom.is_water() || bottom.can_hold_water)
}

fn can_maybe_pass_through(
    source: FluidBlockInfo,
    dir: FluidDirection,
    target: FluidBlockInfo,
) -> bool {
    !target.is_source()
        && (target.can_hold_water || target.can_waterlog)
        && can_pass_through_wall(dir, source, target)
}

fn can_be_replaced_with(target: FluidBlockInfo) -> bool {
    !target.is_water()
}

fn is_hole_at<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    state: FluidBlockInfo,
    ov: Option<OriginOverride>,
) -> bool {
    let below = rel(pos, FluidDirection::Down)
        .map_or(FluidBlockInfo::SEALED, |bpos| info_at(world, bpos, ov));
    is_water_hole(state, below)
}

fn source_neighbour_count<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    ov: Option<OriginOverride>,
) -> i32 {
    let mut count = 0_i32;
    for dir in FluidDirection::HORIZONTAL {
        if let Some(npos) = rel(pos, dir)
            && info_at(world, npos, ov).is_source()
        {
            count += 1;
        }
    }
    count
}

fn push_write(out: &mut FluidStepOutput, pos: [i32; 3], state: WaterState) {
    let idx = usize::from(out.spread_len);
    out.spread_writes[idx] = FluidTargetWrite { pos, state };
    out.spread_len += 1;
}

fn find_slope_winners<W: FluidWorld + ?Sized>(
    world: &mut W,
    origin: [i32; 3],
    candidates: &[SideCandidate],
    ov: Option<OriginOverride>,
) -> u8 {
    let mut winning_mask = 0_u8;
    for (i, cand) in candidates.iter().enumerate() {
        if is_hole_at(world, cand.pos, cand.info, ov) {
            winning_mask |= 1_u8 << i;
        }
    }
    if winning_mask != 0 {
        return winning_mask;
    }

    let mut reach_mask = [0_u8; SPREAD_CELLS];
    let mut reach_depth = [u8::MAX; SPREAD_CELLS];
    let mut hole_cache = [false; SPREAD_CELLS];
    let center = (SPREAD_REACH * SPREAD_SIDE + SPREAD_REACH) as usize;
    reach_mask[center] = BLOCKED_MARK;

    let mut curr = [([0_i32; 3], 0_usize); BFS_QUEUE_CAP];
    let mut next = [([0_i32; 3], 0_usize); BFS_QUEUE_CAP];
    let mut curr_len = 0_usize;
    for (i, cand) in candidates.iter().enumerate() {
        if let Some(idx) = spread_index(origin, cand.pos) {
            reach_mask[idx] = 1_u8 << i;
            reach_depth[idx] = 0;
            curr[curr_len] = (cand.pos, idx);
            curr_len += 1;
        }
    }

    let max_depth = SLOPE_FIND_DISTANCE as u8;
    for depth in 1..=max_depth {
        let mut found_mask = 0_u8;
        let mut next_len = 0_usize;
        for &(u_pos, u_idx) in &curr[..curr_len] {
            let u_mask = reach_mask[u_idx];
            let u_state = info_at(world, u_pos, ov);
            for dir in FluidDirection::HORIZONTAL {
                if u_state.occludes_face(dir) {
                    continue;
                }
                let Some(v_pos) = rel(u_pos, dir) else {
                    continue;
                };
                let Some(v_idx) = spread_index(origin, v_pos) else {
                    continue;
                };
                if reach_mask[v_idx] == BLOCKED_MARK
                    || (reach_mask[v_idx] != 0 && reach_depth[v_idx] < depth)
                {
                    continue;
                }
                let v_state = info_at(world, v_pos, ov);
                if v_state.is_source() || !v_state.can_hold_water {
                    reach_mask[v_idx] = BLOCKED_MARK;
                    continue;
                }
                if !can_pass_through_wall(dir, u_state, v_state) {
                    continue;
                }
                if reach_mask[v_idx] != 0 {
                    reach_mask[v_idx] |= u_mask;
                    if hole_cache[v_idx] {
                        found_mask |= u_mask;
                    }
                    continue;
                }
                reach_mask[v_idx] = u_mask;
                reach_depth[v_idx] = depth;
                let hole = is_hole_at(world, v_pos, v_state, ov);
                hole_cache[v_idx] = hole;
                if hole {
                    found_mask |= u_mask;
                } else if found_mask == 0 && depth < max_depth {
                    next[next_len] = (v_pos, v_idx);
                    next_len += 1;
                }
            }
        }
        if found_mask != 0 {
            return found_mask;
        }
        if next_len == 0 {
            break;
        }
        std::mem::swap(&mut curr, &mut next);
        curr_len = next_len;
    }

    (1_u8 << candidates.len()) - 1
}

fn spread_to_sides<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    fluid: WaterState,
    state: FluidBlockInfo,
    ov: Option<OriginOverride>,
    out: &mut FluidStepOutput,
) {
    let neighbour = if fluid.is_falling() || fluid.is_source() {
        7
    } else {
        i32::from(fluid.amount()) - DROP_OFF
    };
    if neighbour <= 0 {
        return;
    }
    let mut candidates = [SideCandidate {
        pos: [0; 3],
        info: FluidBlockInfo::SEALED,
        new_fluid: WaterState::Empty,
        replaceable: false,
    }; 4];
    let mut cand_len = 0_usize;
    let mut any_replaceable = false;
    for dir in FluidDirection::HORIZONTAL {
        let Some(test_pos) = rel(pos, dir) else {
            continue;
        };
        let test_state = info_at(world, test_pos, ov);
        if !can_maybe_pass_through(state, dir, test_state) {
            continue;
        }
        let new_fluid = new_liquid(world, test_pos, test_state, ov);
        if !test_state.can_accept_water(new_fluid) {
            continue;
        }
        let replaceable = can_be_replaced_with(test_state);
        any_replaceable |= replaceable;
        candidates[cand_len] = SideCandidate {
            pos: test_pos,
            info: test_state,
            new_fluid,
            replaceable,
        };
        cand_len += 1;
    }
    if !any_replaceable {
        return;
    }
    if cand_len == 1 {
        let cand = candidates[0];
        push_write(out, cand.pos, cand.new_fluid);
        return;
    }
    let winning_mask = find_slope_winners(world, pos, &candidates[..cand_len], ov);
    for (i, &cand) in candidates[..cand_len].iter().enumerate() {
        if (winning_mask & (1_u8 << i)) != 0 && cand.replaceable {
            push_write(out, cand.pos, cand.new_fluid);
        }
    }
}

pub(crate) fn tick_fluid_cell<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
) -> FluidStepOutput {
    let mut out = FluidStepOutput::default();
    let mut origin_info = world.block_info(pos);
    let mut fluid = effective_water(world, pos, origin_info, None);
    if fluid.is_empty() {
        return out;
    }
    if !fluid.is_source() {
        let new_fluid = new_liquid(world, pos, origin_info, None);
        if new_fluid.is_empty() {
            out.self_write = Some(WaterState::Empty);
            return out;
        }
        if new_fluid != fluid {
            fluid = new_fluid;
            out.self_write = Some(new_fluid);
            out.requeue_self = true;
            origin_info = state_info(new_fluid);
        }
    }
    let ov = Some(OriginOverride {
        pos,
        info: origin_info,
        water: fluid,
    });
    if let Some(bpos) = rel(pos, FluidDirection::Down) {
        let binfo = info_at(world, bpos, ov);
        if can_maybe_pass_through(origin_info, FluidDirection::Down, binfo) {
            let new_below = new_liquid(world, bpos, binfo, ov);
            if can_be_replaced_with(binfo) && binfo.can_accept_water(new_below) {
                push_write(&mut out, bpos, new_below);
                if source_neighbour_count(world, pos, ov) >= 3 {
                    spread_to_sides(world, pos, fluid, origin_info, ov, &mut out);
                }
                return out;
            }
        }
        if fluid.is_source() || !is_water_hole(origin_info, binfo) {
            spread_to_sides(world, pos, fluid, origin_info, ov, &mut out);
        }
    } else {
        spread_to_sides(world, pos, fluid, origin_info, ov, &mut out);
    }
    out
}

#[cfg(test)]
#[path = "fluid_eval_tests.rs"]
mod tests;
