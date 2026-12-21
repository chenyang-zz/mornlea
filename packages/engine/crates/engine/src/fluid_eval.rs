use crate::native::contracts::fluid::{
    FluidBlockInfo, FluidDirection, FluidStepOutput, FluidTargetWrite, FluidWorld, RawWater,
    WallOcclusion, WaterState,
};

const DROP_OFF: i32 = 1;
const SLOPE_FIND_DISTANCE: i32 = 4;
const SPREAD_REACH: i32 = 5;
const SPREAD_SIDE: i32 = 2 * SPREAD_REACH + 1;
const SPREAD_CELLS: usize = (SPREAD_SIDE * SPREAD_SIDE) as usize;
const SLOPE_NONE: i32 = 1000;

#[derive(Clone, Copy)]
struct OriginOverride {
    pos: [i32; 3],
    info: FluidBlockInfo,
    water: WaterState,
}

struct SpreadContext {
    origin: [i32; 3],
    states: [Option<FluidBlockInfo>; SPREAD_CELLS],
    holes: [Option<bool>; SPREAD_CELLS],
}

impl SpreadContext {
    fn new(origin: [i32; 3]) -> Self {
        Self {
            origin,
            states: [None; SPREAD_CELLS],
            holes: [None; SPREAD_CELLS],
        }
    }

    fn index(&self, pos: [i32; 3]) -> Option<usize> {
        let x = pos[0]
            .wrapping_sub(self.origin[0])
            .checked_add(SPREAD_REACH)?;
        let z = pos[2]
            .wrapping_sub(self.origin[2])
            .checked_add(SPREAD_REACH)?;
        if (0..SPREAD_SIDE).contains(&x) && (0..SPREAD_SIDE).contains(&z) {
            Some((x * SPREAD_SIDE + z) as usize)
        } else {
            None
        }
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
    _dir: FluidDirection,
    source: FluidBlockInfo,
    target: FluidBlockInfo,
) -> bool {
    matches!(source.occludes_wall, WallOcclusion::Empty)
        && matches!(target.occludes_wall, WallOcclusion::Empty)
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
            solid_support: false,
            raw_water: RawWater::None,
            occludes_wall: WallOcclusion::Empty,
        },
        WaterState::Source => FluidBlockInfo {
            can_hold_water: false,
            solid_support: false,
            raw_water: RawWater::Source,
            occludes_wall: WallOcclusion::Empty,
        },
        WaterState::Falling => FluidBlockInfo {
            can_hold_water: true,
            solid_support: false,
            raw_water: RawWater::Flowing(7),
            occludes_wall: WallOcclusion::Empty,
        },
        WaterState::Flowing { amount } => FluidBlockInfo {
            can_hold_water: true,
            solid_support: false,
            raw_water: RawWater::Flowing(amount),
            occludes_wall: WallOcclusion::Empty,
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
    target_water: WaterState,
) -> bool {
    !target_water.is_source() && target.can_hold_water && can_pass_through_wall(dir, source, target)
}

fn can_be_replaced_with(target_water: WaterState) -> bool {
    target_water.is_empty()
}

fn context_state<W: FluidWorld + ?Sized>(
    world: &mut W,
    ctx: &mut SpreadContext,
    pos: [i32; 3],
    ov: Option<OriginOverride>,
) -> FluidBlockInfo {
    let Some(i) = ctx.index(pos) else {
        return info_at(world, pos, ov);
    };
    if let Some(info) = ctx.states[i] {
        return info;
    }
    let info = info_at(world, pos, ov);
    ctx.states[i] = Some(info);
    info
}

fn context_is_hole<W: FluidWorld + ?Sized>(
    world: &mut W,
    ctx: &mut SpreadContext,
    pos: [i32; 3],
    ov: Option<OriginOverride>,
) -> bool {
    let index = ctx.index(pos);
    if let Some(hole) = index.and_then(|i| ctx.holes[i]) {
        return hole;
    }
    let state = context_state(world, ctx, pos, ov);
    let below = rel(pos, FluidDirection::Down)
        .map_or(FluidBlockInfo::SEALED, |bpos| info_at(world, bpos, ov));
    let hole = is_water_hole(state, below);
    if let Some(i) = index {
        ctx.holes[i] = Some(hole);
    }
    hole
}

fn slope_distance<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    pass: i32,
    from: FluidDirection,
    state: FluidBlockInfo,
    ctx: &mut SpreadContext,
    ov: Option<OriginOverride>,
) -> i32 {
    let mut lowest = SLOPE_NONE;
    for dir in FluidDirection::HORIZONTAL {
        if dir == from {
            continue;
        }
        let Some(test_pos) = rel(pos, dir) else {
            continue;
        };
        let test_state = context_state(world, ctx, test_pos, ov);
        let test_water = effective_water(world, test_pos, test_state, ov);
        if can_maybe_pass_through(state, dir, test_state, test_water) {
            if context_is_hole(world, ctx, test_pos, ov) {
                return pass;
            }
            if pass < SLOPE_FIND_DISTANCE {
                let distance = slope_distance(
                    world,
                    test_pos,
                    pass + 1,
                    dir.opposite(),
                    test_state,
                    ctx,
                    ov,
                );
                lowest = lowest.min(distance);
            }
        }
    }
    lowest
}

fn source_neighbour_count<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    ov: Option<OriginOverride>,
) -> i32 {
    let mut count = 0_i32;
    for dir in FluidDirection::HORIZONTAL {
        if let Some(npos) = rel(pos, dir) {
            let ninfo = info_at(world, npos, ov);
            if effective_water(world, npos, ninfo, ov).is_source() {
                count += 1;
            }
        }
    }
    count
}

fn push_write(out: &mut FluidStepOutput, pos: [i32; 3], state: WaterState) {
    let idx = usize::from(out.spread_len);
    out.spread_writes[idx] = FluidTargetWrite { pos, state };
    out.spread_len += 1;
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
    let mut lowest = SLOPE_NONE;
    let mut chosen = [FluidTargetWrite {
        pos: [0; 3],
        state: WaterState::Empty,
    }; 4];
    let mut chosen_len = 0_usize;
    let mut ctx: Option<SpreadContext> = None;
    for dir in FluidDirection::HORIZONTAL {
        let Some(test_pos) = rel(pos, dir) else {
            continue;
        };
        let test_state = info_at(world, test_pos, ov);
        let test_water = effective_water(world, test_pos, test_state, ov);
        if !can_maybe_pass_through(state, dir, test_state, test_water) {
            continue;
        }
        let new_fluid = new_liquid(world, test_pos, test_state, ov);
        let spread_ctx = ctx.get_or_insert_with(|| SpreadContext::new(pos));
        let distance = if context_is_hole(world, spread_ctx, test_pos, ov) {
            0
        } else {
            slope_distance(
                world,
                test_pos,
                1,
                dir.opposite(),
                test_state,
                spread_ctx,
                ov,
            )
        };
        if distance < lowest {
            chosen_len = 0;
        }
        if distance <= lowest {
            if can_be_replaced_with(test_water) {
                chosen[chosen_len] = FluidTargetWrite {
                    pos: test_pos,
                    state: new_fluid,
                };
                chosen_len += 1;
            }
            lowest = distance;
        }
    }
    for &write in &chosen[..chosen_len] {
        push_write(out, write.pos, write.state);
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
        let bwater = effective_water(world, bpos, binfo, ov);
        if can_maybe_pass_through(origin_info, FluidDirection::Down, binfo, bwater) {
            let new_below = new_liquid(world, bpos, binfo, ov);
            if can_be_replaced_with(bwater) {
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
