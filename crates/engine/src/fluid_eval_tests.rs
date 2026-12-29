use super::*;
use crate::native::contracts::fluid::OCCLUDES_ALL;
use std::collections::BTreeMap;

const AIR: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: true,
    can_waterlog: false,
    solid_support: false,
    raw_water: RawWater::None,
    occludes_faces: OCCLUDES_NONE,
};
const SOLID: FluidBlockInfo = FluidBlockInfo::SEALED;
const DOOR: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: false,
    can_waterlog: false,
    solid_support: true,
    raw_water: RawWater::None,
    occludes_faces: OCCLUDES_ALL,
};
const SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: false,
    can_waterlog: false,
    solid_support: false,
    raw_water: RawWater::Source,
    occludes_faces: OCCLUDES_NONE,
};

fn flowing(amount: u8) -> FluidBlockInfo {
    FluidBlockInfo {
        can_hold_water: true,
        can_waterlog: false,
        solid_support: false,
        raw_water: RawWater::Flowing(amount),
        occludes_faces: OCCLUDES_NONE,
    }
}

const fn dry_waterloggable(occludes_faces: u8, solid_support: bool) -> FluidBlockInfo {
    FluidBlockInfo {
        can_hold_water: false,
        can_waterlog: true,
        solid_support,
        raw_water: RawWater::None,
        occludes_faces,
    }
}

const fn waterlogged_source(occludes_faces: u8, solid_support: bool) -> FluidBlockInfo {
    FluidBlockInfo {
        can_hold_water: false,
        can_waterlog: true,
        solid_support,
        raw_water: RawWater::Source,
        occludes_faces,
    }
}

struct TestWorld {
    default: FluidBlockInfo,
    cells: BTreeMap<[i32; 3], FluidBlockInfo>,
}

impl TestWorld {
    fn new(default: FluidBlockInfo) -> Self {
        Self {
            default,
            cells: BTreeMap::new(),
        }
    }

    fn set(&mut self, pos: [i32; 3], info: FluidBlockInfo) {
        self.cells.insert(pos, info);
    }

    fn floor(&mut self, x0: i32, x1: i32, z0: i32, z1: i32, y: i32) {
        for x in x0..=x1 {
            for z in z0..=z1 {
                self.set([x, y, z], SOLID);
            }
        }
    }
}

impl FluidWorld for TestWorld {
    fn block_info(&mut self, pos: [i32; 3]) -> FluidBlockInfo {
        self.cells.get(&pos).copied().unwrap_or(self.default)
    }
}

#[test]
fn slope_finding_prefers_shortest_drop_within_four_blocks() {
    let mut w = TestWorld::new(AIR);
    w.floor(-6, 6, -6, 6, 0);
    w.set([0, 1, 0], SOURCE);
    w.set([3, 0, 0], AIR);
    let out = tick_fluid_cell(&mut w, [0, 1, 0]);
    assert_eq!(out.spread_writes().len(), 1);
    assert_eq!(out.spread_writes()[0].pos, [1, 1, 0]);
    assert_eq!(
        out.spread_writes()[0].state,
        WaterState::Flowing { amount: 7 }
    );

    let mut far = TestWorld::new(AIR);
    far.floor(-6, 6, -6, 6, 0);
    far.set([0, 1, 0], SOURCE);
    far.set([6, 0, 0], AIR);
    let out_far = tick_fluid_cell(&mut far, [0, 1, 0]);
    assert_eq!(out_far.spread_writes().len(), 4);
}

#[test]
fn existing_flowing_water_on_shorter_slope_suppresses_longer_spread() {
    let mut w = TestWorld::new(AIR);
    w.floor(-6, 6, -6, 6, 0);
    w.set([0, 1, 0], SOURCE);
    w.set([1, 1, 0], flowing(7));
    w.set([2, 0, 0], AIR);
    let out = tick_fluid_cell(&mut w, [0, 1, 0]);
    assert!(out.spread_writes().is_empty());
}

#[test]
fn falling_water_lands_with_full_spread_and_does_not_fan_mid_air() {
    let mut mid = TestWorld::new(AIR);
    mid.set([0, 6, 0], SOURCE);
    mid.set([0, 5, 0], flowing(7));
    mid.set([0, 4, 0], flowing(7));
    let out_mid = tick_fluid_cell(&mut mid, [0, 5, 0]);
    assert!(out_mid.spread_writes().is_empty());

    let mut land = TestWorld::new(AIR);
    land.floor(-2, 2, -2, 2, 0);
    land.set([0, 2, 0], SOURCE);
    land.set([0, 1, 0], flowing(7));
    let out_land = tick_fluid_cell(&mut land, [0, 1, 0]);
    assert_eq!(out_land.spread_writes().len(), 4);
    for write in out_land.spread_writes() {
        assert_eq!(write.state, WaterState::Flowing { amount: 7 });
    }
}

#[test]
fn infinite_water_requires_solid_or_source_support() {
    let mut over_air = TestWorld::new(AIR);
    over_air.set([0, 1, 0], flowing(6));
    over_air.set([1, 1, 0], SOURCE);
    over_air.set([-1, 1, 0], SOURCE);
    let out_air = tick_fluid_cell(&mut over_air, [0, 1, 0]);
    assert_eq!(out_air.self_write, Some(WaterState::Flowing { amount: 7 }));

    let mut over_solid = TestWorld::new(AIR);
    over_solid.set([0, 0, 0], SOLID);
    over_solid.set([0, 1, 0], flowing(6));
    over_solid.set([1, 1, 0], SOURCE);
    over_solid.set([-1, 1, 0], SOURCE);
    let out_solid = tick_fluid_cell(&mut over_solid, [0, 1, 0]);
    assert_eq!(out_solid.self_write, Some(WaterState::Source));

    let mut over_source = TestWorld::new(AIR);
    over_source.set([0, 0, 0], SOURCE);
    over_source.set([0, 1, 0], flowing(6));
    over_source.set([1, 1, 0], SOURCE);
    over_source.set([-1, 1, 0], SOURCE);
    let out_src = tick_fluid_cell(&mut over_source, [0, 1, 0]);
    assert_eq!(out_src.self_write, Some(WaterState::Source));
}

#[test]
fn source_with_three_source_neighbors_falls_and_spreads_sideways() {
    let mut w = TestWorld::new(AIR);
    w.set([0, 5, 0], SOURCE);
    w.set([1, 5, 0], SOURCE);
    w.set([-1, 5, 0], SOURCE);
    w.set([0, 5, 1], SOURCE);
    let out = tick_fluid_cell(&mut w, [0, 5, 0]);
    assert!(out.spread_writes().iter().any(|wr| wr.pos == [0, 4, 0]));
    assert!(out.spread_writes().iter().any(|wr| wr.pos == [0, 5, -1]));
}

#[test]
fn drain_steps_down_one_level_and_doors_block_flow() {
    let mut drain = TestWorld::new(AIR);
    drain.floor(-2, 2, -2, 2, 0);
    drain.set([0, 1, 0], flowing(7));
    drain.set([1, 1, 0], flowing(5));
    let out = tick_fluid_cell(&mut drain, [0, 1, 0]);
    assert_eq!(out.self_write, Some(WaterState::Flowing { amount: 4 }));
    assert!(out.requeue_self);

    let mut blocked = TestWorld::new(AIR);
    blocked.floor(-2, 2, -2, 2, 0);
    blocked.set([0, 1, 0], SOURCE);
    blocked.set([1, 1, 0], DOOR);
    blocked.set([-1, 1, 0], SOLID);
    blocked.set([0, 1, 1], SOLID);
    blocked.set([0, 1, -1], SOLID);
    let out_door = tick_fluid_cell(&mut blocked, [0, 1, 0]);
    assert!(out_door.spread_writes().is_empty());
}

fn ref_slope_distance<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    pass: i32,
    from: FluidDirection,
    state: FluidBlockInfo,
    ov: Option<OriginOverride>,
) -> i32 {
    let mut lowest = 1000;
    for dir in FluidDirection::HORIZONTAL {
        if dir == from {
            continue;
        }
        let Some(test_pos) = rel(pos, dir) else {
            continue;
        };
        let test_state = info_at(world, test_pos, ov);
        if test_state.is_source()
            || !test_state.can_hold_water
            || !can_pass_through_wall(dir, state, test_state)
        {
            continue;
        }
        if is_hole_at(world, test_pos, test_state, ov) {
            return pass;
        }
        if pass < SLOPE_FIND_DISTANCE {
            let distance =
                ref_slope_distance(world, test_pos, pass + 1, dir.opposite(), test_state, ov);
            lowest = lowest.min(distance);
        }
    }
    lowest
}

fn ref_tick_fluid_cell<W: FluidWorld + ?Sized>(world: &mut W, pos: [i32; 3]) -> FluidStepOutput {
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
    let spread_sides = |w: &mut W, o: &mut FluidStepOutput| {
        let neighbour = if fluid.is_falling() || fluid.is_source() {
            7
        } else {
            i32::from(fluid.amount()) - DROP_OFF
        };
        if neighbour <= 0 {
            return;
        }
        let mut lowest = 1000;
        let mut chosen = [FluidTargetWrite {
            pos: [0; 3],
            state: WaterState::Empty,
        }; 4];
        let mut chosen_len = 0_usize;
        for dir in FluidDirection::HORIZONTAL {
            let Some(test_pos) = rel(pos, dir) else {
                continue;
            };
            let test_state = info_at(w, test_pos, ov);
            if !can_maybe_pass_through(origin_info, dir, test_state) {
                continue;
            }
            let new_fluid = new_liquid(w, test_pos, test_state, ov);
            if !test_state.can_accept_water(new_fluid) {
                continue;
            }
            let distance = if is_hole_at(w, test_pos, test_state, ov) {
                0
            } else {
                ref_slope_distance(w, test_pos, 1, dir.opposite(), test_state, ov)
            };
            if distance < lowest {
                chosen_len = 0;
            }
            if distance <= lowest {
                if can_be_replaced_with(test_state) {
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
            push_write(o, write.pos, write.state);
        }
    };
    if let Some(bpos) = rel(pos, FluidDirection::Down) {
        let binfo = info_at(world, bpos, ov);
        if can_maybe_pass_through(origin_info, FluidDirection::Down, binfo) {
            let new_below = new_liquid(world, bpos, binfo, ov);
            if can_be_replaced_with(binfo) && binfo.can_accept_water(new_below) {
                push_write(&mut out, bpos, new_below);
                if source_neighbour_count(world, pos, ov) >= 3 {
                    spread_sides(world, &mut out);
                }
                return out;
            }
        }
        if fluid.is_source() || !is_water_hole(origin_info, binfo) {
            spread_sides(world, &mut out);
        }
    } else {
        spread_sides(world, &mut out);
    }
    out
}

#[test]
fn bfs_slope_matches_recursive_horizon_reference() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut grid = TestWorld::new(SOLID);
    let directional_masks = [
        FluidDirection::Down.bit(),
        FluidDirection::Up.bit(),
        FluidDirection::Down.bit() | FluidDirection::North.bit(),
        FluidDirection::East.bit(),
        FluidDirection::West.bit() | FluidDirection::South.bit(),
    ];
    for case in 0..600_u32 {
        grid.cells.clear();
        let origin_roll = next_u64() % 12;
        let origin = match origin_roll {
            0..=3 => SOURCE,
            4..=8 => flowing((1 + (next_u64() % 7)) as u8),
            9..=10 => waterlogged_source(
                directional_masks[(next_u64() as usize) % directional_masks.len()],
                false,
            ),
            _ => AIR,
        };
        let hole_bias = (case % 4) as u64;
        for x in -5..=5 {
            for z in -5..=5 {
                let floor_roll = next_u64() % 14;
                let floor = if floor_roll < hole_bias {
                    AIR
                } else if floor_roll == 11 {
                    SOURCE
                } else if floor_roll == 12 {
                    dry_waterloggable(
                        directional_masks[(next_u64() as usize) % directional_masks.len()],
                        false,
                    )
                } else if floor_roll == 13 {
                    waterlogged_source(
                        directional_masks[(next_u64() as usize) % directional_masks.len()],
                        false,
                    )
                } else {
                    SOLID
                };
                grid.set([x, 0, z], floor);
                let mid = match next_u64() % 20 {
                    0..=7 => AIR,
                    8..=9 => SOLID,
                    10 => DOOR,
                    11 => SOURCE,
                    12..=13 => dry_waterloggable(
                        directional_masks[(next_u64() as usize) % directional_masks.len()],
                        false,
                    ),
                    14..=15 => waterlogged_source(
                        directional_masks[(next_u64() as usize) % directional_masks.len()],
                        false,
                    ),
                    _ => flowing((1 + (next_u64() % 7)) as u8),
                };
                grid.set([x, 1, z], mid);
                let top = match next_u64() % 10 {
                    0 => SOURCE,
                    1 => flowing(7),
                    _ => AIR,
                };
                grid.set([x, 2, z], top);
            }
        }
        grid.set([0, 1, 0], origin);
        let actual = tick_fluid_cell(&mut grid, [0, 1, 0]);
        let expected = ref_tick_fluid_cell(&mut grid, [0, 1, 0]);
        assert_eq!(actual, expected, "mismatch in case {case}");
    }
}

#[test]
fn directional_occlusion_controls_outflow_and_infinite_source_formation() {
    let bottom_slab_wl = waterlogged_source(FluidDirection::Down.bit(), false);
    let stair_wl = waterlogged_source(
        FluidDirection::Down.bit() | FluidDirection::North.bit(),
        false,
    );
    let trapdoor_east_wl = waterlogged_source(FluidDirection::East.bit(), false);

    // Bottom slab occludes Down only: does not fall into air below, flows out all 4 sides.
    let mut slab_world = TestWorld::new(AIR);
    slab_world.set([0, 5, 0], bottom_slab_wl);
    let slab_out = tick_fluid_cell(&mut slab_world, [0, 5, 0]);
    assert_eq!(slab_out.self_write, None);
    let slab_targets: Vec<[i32; 3]> = slab_out.spread_writes().iter().map(|w| w.pos).collect();
    assert!(!slab_targets.contains(&[0, 4, 0]));
    assert_eq!(slab_targets.len(), 4);

    // Straight stair occludes Down and North: blocked North/Down, flows South/West/East.
    let mut stair_world = TestWorld::new(AIR);
    stair_world.floor(-2, 2, -2, 2, 0);
    stair_world.set([0, 1, 0], stair_wl);
    let stair_out = tick_fluid_cell(&mut stair_world, [0, 1, 0]);
    let stair_targets: Vec<[i32; 3]> = stair_out.spread_writes().iter().map(|w| w.pos).collect();
    assert!(!stair_targets.contains(&[0, 1, -1]));
    assert_eq!(stair_targets.len(), 3);
    assert!(stair_targets.contains(&[0, 1, 1]));
    assert!(stair_targets.contains(&[-1, 1, 0]));
    assert!(stair_targets.contains(&[1, 1, 0]));

    // Vertical trapdoor occludes East: falls down when open below, blocked East when on floor.
    let mut trap_floor = TestWorld::new(AIR);
    trap_floor.floor(-2, 2, -2, 2, 0);
    trap_floor.set([0, 1, 0], trapdoor_east_wl);
    let trap_out = tick_fluid_cell(&mut trap_floor, [0, 1, 0]);
    let trap_targets: Vec<[i32; 3]> = trap_out.spread_writes().iter().map(|w| w.pos).collect();
    assert!(!trap_targets.contains(&[1, 1, 0]));
    assert_eq!(trap_targets.len(), 3);

    // Infinite water source forms through open faces and is blocked by occluded facing walls.
    let mut open_inf = TestWorld::new(AIR);
    open_inf.floor(-2, 2, -2, 2, 0);
    open_inf.set(
        [-1, 1, 0],
        waterlogged_source(FluidDirection::West.bit(), false),
    );
    open_inf.set(
        [1, 1, 0],
        waterlogged_source(FluidDirection::East.bit(), false),
    );
    open_inf.set([0, 1, 0], flowing(7));
    assert_eq!(
        tick_fluid_cell(&mut open_inf, [0, 1, 0]).self_write,
        Some(WaterState::Source)
    );

    let mut blocked_inf = TestWorld::new(AIR);
    blocked_inf.floor(-2, 2, -2, 2, 0);
    blocked_inf.set(
        [-1, 1, 0],
        waterlogged_source(FluidDirection::East.bit(), false),
    );
    blocked_inf.set(
        [1, 1, 0],
        waterlogged_source(FluidDirection::East.bit(), false),
    );
    blocked_inf.set([0, 1, 0], flowing(7));
    assert_eq!(
        tick_fluid_cell(&mut blocked_inf, [0, 1, 0]).self_write,
        None
    );
}

#[test]
fn dry_waterloggable_rejects_flowing_but_accepts_infinite_source() {
    let dry_slab = dry_waterloggable(FluidDirection::Down.bit(), false);

    // Single side source must not waterlog a dry slab with flowing water.
    let mut side = TestWorld::new(SOLID);
    side.set([0, 1, 0], SOURCE);
    side.set([1, 1, 0], dry_slab);
    assert!(
        tick_fluid_cell(&mut side, [0, 1, 0])
            .spread_writes()
            .is_empty()
    );

    // Falling water above a dry slab must not waterlog it and must fan sideways instead.
    let mut falling = TestWorld::new(AIR);
    falling.set([0, 3, 0], SOURCE);
    falling.set([0, 2, 0], flowing(7));
    falling.set([0, 1, 0], dry_slab);
    let fall_out = tick_fluid_cell(&mut falling, [0, 2, 0]);
    assert!(fall_out.spread_writes().iter().all(|w| w.pos != [0, 1, 0]));
    assert_eq!(fall_out.spread_writes().len(), 4);

    // Two adjacent sources plus solid support convert a dry waterloggable block into Source.
    let mut inf_side = TestWorld::new(SOLID);
    inf_side.set([-1, 1, 0], SOURCE);
    inf_side.set([1, 1, 0], SOURCE);
    inf_side.set([0, 1, 0], dry_slab);
    let inf_out = tick_fluid_cell(&mut inf_side, [-1, 1, 0]);
    assert_eq!(
        inf_out.spread_writes(),
        &[FluidTargetWrite {
            pos: [0, 1, 0],
            state: WaterState::Source,
        }]
    );

    // Downward spread also waterlogs when two horizontal sources + support make Source.
    let mut inf_down = TestWorld::new(SOLID);
    inf_down.set([0, 2, 0], SOURCE);
    inf_down.set([-1, 1, 0], SOURCE);
    inf_down.set([1, 1, 0], SOURCE);
    inf_down.set([0, 1, 0], dry_slab);
    let down_out = tick_fluid_cell(&mut inf_down, [0, 2, 0]);
    assert_eq!(
        down_out.spread_writes(),
        &[FluidTargetWrite {
            pos: [0, 1, 0],
            state: WaterState::Source,
        }]
    );
}

#[test]
fn waterlogged_source_is_never_overwritten_and_counts_as_source_neighbor() {
    let wl = waterlogged_source(FluidDirection::Down.bit(), false);

    // Waterlogged source never writes self or requeues self, even with no neighbor sources.
    let mut solo = TestWorld::new(SOLID);
    solo.set([0, 1, 0], wl);
    let solo_out = tick_fluid_cell(&mut solo, [0, 1, 0]);
    assert_eq!(solo_out.self_write, None);
    assert!(!solo_out.requeue_self);
    assert!(solo_out.spread_writes().is_empty());

    // Flowing water next to a waterlogged source never overwrites the waterlogged cell.
    let mut adjacent = TestWorld::new(SOLID);
    adjacent.set([0, 1, 0], flowing(7));
    adjacent.set([1, 1, 0], wl);
    let adj_out = tick_fluid_cell(&mut adjacent, [0, 1, 0]);
    assert!(adj_out.spread_writes().iter().all(|w| w.pos != [1, 1, 0]));

    // Two waterlogged sources act as source neighbors for infinite water source creation.
    let mut pair = TestWorld::new(SOLID);
    pair.set([-1, 1, 0], wl);
    pair.set([1, 1, 0], wl);
    pair.set([0, 1, 0], AIR);
    let pair_out = tick_fluid_cell(&mut pair, [-1, 1, 0]);
    assert_eq!(
        pair_out.spread_writes(),
        &[FluidTargetWrite {
            pos: [0, 1, 0],
            state: WaterState::Source,
        }]
    );
}
