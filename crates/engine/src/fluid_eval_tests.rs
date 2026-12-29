use super::*;
use std::collections::BTreeMap;

const AIR: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: true,
    solid_support: false,
    raw_fluid: RawFluid::None,
    occludes_wall: WallOcclusion::Empty,
    lava_catalyst: false,
};
const SOLID: FluidBlockInfo = FluidBlockInfo::SEALED;
const DOOR: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: false,
    solid_support: true,
    raw_fluid: RawFluid::None,
    occludes_wall: WallOcclusion::Partial,
    lava_catalyst: false,
};
const WATER_SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: false,
    solid_support: false,
    raw_fluid: RawFluid::Source(FluidKind::Water),
    occludes_wall: WallOcclusion::Empty,
    lava_catalyst: false,
};
const LAVA_SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: false,
    solid_support: false,
    raw_fluid: RawFluid::Source(FluidKind::Lava),
    occludes_wall: WallOcclusion::Empty,
    lava_catalyst: false,
};

fn flowing_water(amount: u8) -> FluidBlockInfo {
    FluidBlockInfo {
        can_hold_fluid: true,
        solid_support: false,
        raw_fluid: RawFluid::Flowing {
            kind: FluidKind::Water,
            amount,
        },
        occludes_wall: WallOcclusion::Empty,
        lava_catalyst: false,
    }
}

fn flowing_lava(amount: u8) -> FluidBlockInfo {
    FluidBlockInfo {
        can_hold_fluid: true,
        solid_support: false,
        raw_fluid: RawFluid::Flowing {
            kind: FluidKind::Lava,
            amount,
        },
        occludes_wall: WallOcclusion::Empty,
        lava_catalyst: false,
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

    fn apply_step(&mut self, pos: [i32; 3], out: FluidStepOutput) {
        if let Some(state) = out.self_write {
            self.set(pos, state_info(state));
        }
        for write in out.spread_writes() {
            match write.action {
                FluidTargetAction::SetFluid(state) => self.set(write.pos, state_info(state)),
                FluidTargetAction::SolidifyStone => self.set(write.pos, SOLID),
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
    w.set([0, 1, 0], WATER_SOURCE);
    w.set([3, 0, 0], AIR);
    let out = tick_fluid_cell(&mut w, [0, 1, 0], false);
    assert_eq!(out.spread_writes().len(), 1);
    assert_eq!(out.spread_writes()[0].pos, [1, 1, 0]);
    assert_eq!(
        out.spread_writes()[0].action,
        FluidTargetAction::SetFluid(FluidState::Flowing {
            kind: FluidKind::Water,
            amount: 7,
        })
    );

    let mut far = TestWorld::new(AIR);
    far.floor(-6, 6, -6, 6, 0);
    far.set([0, 1, 0], WATER_SOURCE);
    far.set([6, 0, 0], AIR);
    let out_far = tick_fluid_cell(&mut far, [0, 1, 0], false);
    assert_eq!(out_far.spread_writes().len(), 4);
}

#[test]
fn existing_flowing_water_on_shorter_slope_suppresses_longer_spread() {
    let mut w = TestWorld::new(AIR);
    w.floor(-6, 6, -6, 6, 0);
    w.set([0, 1, 0], WATER_SOURCE);
    w.set([1, 1, 0], flowing_water(7));
    w.set([2, 0, 0], AIR);
    let out = tick_fluid_cell(&mut w, [0, 1, 0], false);
    assert!(out.spread_writes().is_empty());
}

#[test]
fn falling_water_lands_with_full_spread_and_does_not_fan_mid_air() {
    let mut mid = TestWorld::new(AIR);
    mid.set([0, 6, 0], WATER_SOURCE);
    mid.set([0, 5, 0], flowing_water(7));
    mid.set([0, 4, 0], flowing_water(7));
    let out_mid = tick_fluid_cell(&mut mid, [0, 5, 0], false);
    assert!(out_mid.spread_writes().is_empty());

    let mut land = TestWorld::new(AIR);
    land.floor(-2, 2, -2, 2, 0);
    land.set([0, 2, 0], WATER_SOURCE);
    land.set([0, 1, 0], flowing_water(7));
    let out_land = tick_fluid_cell(&mut land, [0, 1, 0], false);
    assert_eq!(out_land.spread_writes().len(), 4);
    for write in out_land.spread_writes() {
        assert_eq!(
            write.action,
            FluidTargetAction::SetFluid(FluidState::Flowing {
                kind: FluidKind::Water,
                amount: 7,
            })
        );
    }
}

#[test]
fn infinite_water_requires_solid_or_source_support() {
    let mut over_air = TestWorld::new(AIR);
    over_air.set([0, 1, 0], flowing_water(6));
    over_air.set([1, 1, 0], WATER_SOURCE);
    over_air.set([-1, 1, 0], WATER_SOURCE);
    let out_air = tick_fluid_cell(&mut over_air, [0, 1, 0], false);
    assert_eq!(
        out_air.self_write,
        Some(FluidState::Flowing {
            kind: FluidKind::Water,
            amount: 7,
        })
    );

    let mut over_solid = TestWorld::new(AIR);
    over_solid.set([0, 0, 0], SOLID);
    over_solid.set([0, 1, 0], flowing_water(6));
    over_solid.set([1, 1, 0], WATER_SOURCE);
    over_solid.set([-1, 1, 0], WATER_SOURCE);
    let out_solid = tick_fluid_cell(&mut over_solid, [0, 1, 0], false);
    assert_eq!(
        out_solid.self_write,
        Some(FluidState::Source(FluidKind::Water))
    );

    let mut over_source = TestWorld::new(AIR);
    over_source.set([0, 0, 0], WATER_SOURCE);
    over_source.set([0, 1, 0], flowing_water(6));
    over_source.set([1, 1, 0], WATER_SOURCE);
    over_source.set([-1, 1, 0], WATER_SOURCE);
    let out_src = tick_fluid_cell(&mut over_source, [0, 1, 0], false);
    assert_eq!(
        out_src.self_write,
        Some(FluidState::Source(FluidKind::Water))
    );
}

#[test]
fn source_with_three_source_neighbors_falls_and_spreads_sideways() {
    let mut w = TestWorld::new(AIR);
    w.set([0, 5, 0], WATER_SOURCE);
    w.set([1, 5, 0], WATER_SOURCE);
    w.set([-1, 5, 0], WATER_SOURCE);
    w.set([0, 5, 1], WATER_SOURCE);
    let out = tick_fluid_cell(&mut w, [0, 5, 0], false);
    assert!(out.spread_writes().iter().any(|wr| wr.pos == [0, 4, 0]));
    assert!(out.spread_writes().iter().any(|wr| wr.pos == [0, 5, -1]));
}

#[test]
fn drain_steps_down_one_level_and_doors_block_flow() {
    let mut drain = TestWorld::new(AIR);
    drain.floor(-2, 2, -2, 2, 0);
    drain.set([0, 1, 0], flowing_water(7));
    drain.set([1, 1, 0], flowing_water(5));
    let out = tick_fluid_cell(&mut drain, [0, 1, 0], false);
    assert_eq!(
        out.self_write,
        Some(FluidState::Flowing {
            kind: FluidKind::Water,
            amount: 4,
        })
    );
    assert!(out.requeue_self);

    let mut blocked = TestWorld::new(AIR);
    blocked.floor(-2, 2, -2, 2, 0);
    blocked.set([0, 1, 0], WATER_SOURCE);
    blocked.set([1, 1, 0], DOOR);
    blocked.set([-1, 1, 0], SOLID);
    blocked.set([0, 1, 1], SOLID);
    blocked.set([0, 1, -1], SOLID);
    let out_door = tick_fluid_cell(&mut blocked, [0, 1, 0], false);
    assert!(out_door.spread_writes().is_empty());
}

#[test]
fn overworld_lava_spreads_three_blocks_with_drop_off_two_and_slope_two() {
    let mut w = TestWorld::new(AIR);
    w.floor(-5, 5, -5, 5, 0);
    for x in -1..=5 {
        w.set([x, 1, -1], SOLID);
        w.set([x, 1, 1], SOLID);
    }
    w.set([-1, 1, 0], SOLID);
    w.set([0, 1, 0], LAVA_SOURCE);

    for x in 0..=4 {
        let out = tick_fluid_cell(&mut w, [x, 1, 0], false);
        w.apply_step([x, 1, 0], out);
    }
    assert_eq!(
        w.block_info([1, 1, 0]).raw_fluid,
        RawFluid::Flowing {
            kind: FluidKind::Lava,
            amount: 6,
        }
    );
    assert_eq!(
        w.block_info([2, 1, 0]).raw_fluid,
        RawFluid::Flowing {
            kind: FluidKind::Lava,
            amount: 4,
        }
    );
    assert_eq!(
        w.block_info([3, 1, 0]).raw_fluid,
        RawFluid::Flowing {
            kind: FluidKind::Lava,
            amount: 2,
        }
    );
    assert_eq!(w.block_info([4, 1, 0]).raw_fluid, RawFluid::None);

    let mut slope_in = TestWorld::new(AIR);
    slope_in.floor(-5, 5, -5, 5, 0);
    slope_in.set([0, 1, 0], LAVA_SOURCE);
    slope_in.set([3, 0, 0], AIR);
    let out_in = tick_fluid_cell(&mut slope_in, [0, 1, 0], false);
    assert_eq!(out_in.spread_writes().len(), 1);
    assert_eq!(out_in.spread_writes()[0].pos, [1, 1, 0]);

    let mut slope_out = TestWorld::new(AIR);
    slope_out.floor(-5, 5, -5, 5, 0);
    slope_out.set([0, 1, 0], LAVA_SOURCE);
    slope_out.set([4, 0, 0], AIR);
    let out_far = tick_fluid_cell(&mut slope_out, [0, 1, 0], false);
    assert_eq!(out_far.spread_writes().len(), 4);
}

#[test]
fn depths_fast_lava_spreads_seven_blocks_with_slope_four_and_no_infinite_source() {
    let mut w = TestWorld::new(AIR);
    w.floor(-1, 9, -2, 2, 0);
    for x in -1..=9 {
        w.set([x, 1, -1], SOLID);
        w.set([x, 1, 1], SOLID);
    }
    w.set([-1, 1, 0], SOLID);
    w.set([0, 1, 0], LAVA_SOURCE);

    for x in 0..=8 {
        let out = tick_fluid_cell(&mut w, [x, 1, 0], true);
        w.apply_step([x, 1, 0], out);
    }
    for d in 1..=7 {
        assert_eq!(
            w.block_info([d, 1, 0]).raw_fluid,
            RawFluid::Flowing {
                kind: FluidKind::Lava,
                amount: (8 - d) as u8,
            },
            "fast lava at distance {d}"
        );
    }
    assert_eq!(w.block_info([8, 1, 0]).raw_fluid, RawFluid::None);

    let mut slope_in = TestWorld::new(AIR);
    slope_in.floor(-6, 6, -6, 6, 0);
    slope_in.set([0, 1, 0], LAVA_SOURCE);
    slope_in.set([5, 0, 0], AIR);
    let out_in = tick_fluid_cell(&mut slope_in, [0, 1, 0], true);
    assert_eq!(out_in.spread_writes().len(), 1);
    assert_eq!(out_in.spread_writes()[0].pos, [1, 1, 0]);

    let mut slope_out = TestWorld::new(AIR);
    slope_out.floor(-6, 6, -6, 6, 0);
    slope_out.set([0, 1, 0], LAVA_SOURCE);
    slope_out.set([6, 0, 0], AIR);
    let out_far = tick_fluid_cell(&mut slope_out, [0, 1, 0], true);
    assert_eq!(out_far.spread_writes().len(), 4);

    for fast in [false, true] {
        let mut pool = TestWorld::new(AIR);
        pool.set([0, 0, 0], SOLID);
        pool.set([0, 1, 0], flowing_lava(4));
        pool.set([1, 1, 0], LAVA_SOURCE);
        pool.set([-1, 1, 0], LAVA_SOURCE);
        let out = tick_fluid_cell(&mut pool, [0, 1, 0], fast);
        let expected_amount = if fast { 7 } else { 6 };
        assert_eq!(
            out.self_write,
            Some(FluidState::Flowing {
                kind: FluidKind::Lava,
                amount: expected_amount,
            })
        );
    }
}

#[test]
fn lava_drains_when_source_removed_and_falling_lava_spreads_on_landing() {
    let mut drain = TestWorld::new(AIR);
    drain.floor(-2, 2, -2, 2, 0);
    drain.set([1, 1, 0], flowing_lava(6));
    drain.set([2, 1, 0], flowing_lava(4));
    let out1 = tick_fluid_cell(&mut drain, [1, 1, 0], false);
    assert_eq!(
        out1.self_write,
        Some(FluidState::Flowing {
            kind: FluidKind::Lava,
            amount: 2,
        })
    );
    assert!(out1.requeue_self);
    drain.apply_step([1, 1, 0], out1);
    let out2 = tick_fluid_cell(&mut drain, [2, 1, 0], false);
    assert_eq!(out2.self_write, Some(FluidState::Empty));
    drain.apply_step([2, 1, 0], out2);
    let out3 = tick_fluid_cell(&mut drain, [1, 1, 0], false);
    assert_eq!(out3.self_write, Some(FluidState::Empty));

    let mut land = TestWorld::new(AIR);
    land.floor(-2, 2, -2, 2, 0);
    land.set([0, 2, 0], LAVA_SOURCE);
    land.set([0, 1, 0], flowing_lava(7));
    let out_land = tick_fluid_cell(&mut land, [0, 1, 0], false);
    assert_eq!(out_land.spread_writes().len(), 4);
    for write in out_land.spread_writes() {
        assert_eq!(
            write.action,
            FluidTargetAction::SetFluid(FluidState::Flowing {
                kind: FluidKind::Lava,
                amount: 6,
            })
        );
    }
}

#[test]
fn lava_flowing_down_onto_water_emits_solidify_stone_and_keeps_lava() {
    for water_below in [WATER_SOURCE, flowing_water(5)] {
        let mut w = TestWorld::new(AIR);
        w.floor(-2, 2, -2, 2, 0);
        w.set([0, 1, 0], water_below);
        w.set([0, 2, 0], LAVA_SOURCE);
        let out = tick_fluid_cell(&mut w, [0, 2, 0], false);
        assert_eq!(out.self_write, None);
        assert_eq!(out.spread_writes().len(), 1);
        assert_eq!(out.spread_writes()[0].pos, [0, 1, 0]);
        assert_eq!(
            out.spread_writes()[0].action,
            FluidTargetAction::SolidifyStone
        );
    }

    let mut wide = TestWorld::new(AIR);
    wide.set([0, 1, 0], WATER_SOURCE);
    wide.set([0, 2, 0], LAVA_SOURCE);
    wide.set([1, 2, 0], LAVA_SOURCE);
    wide.set([-1, 2, 0], LAVA_SOURCE);
    wide.set([0, 2, 1], LAVA_SOURCE);
    let out_wide = tick_fluid_cell(&mut wide, [0, 2, 0], false);
    assert!(out_wide.spread_writes().contains(&FluidTargetWrite {
        pos: [0, 1, 0],
        action: FluidTargetAction::SolidifyStone,
    }));
    assert!(
        out_wide
            .spread_writes()
            .iter()
            .any(|wr| wr.pos == [0, 2, -1])
    );

    let mut reverse = TestWorld::new(AIR);
    reverse.set([0, 1, 0], LAVA_SOURCE);
    reverse.set([0, 2, 0], WATER_SOURCE);
    let out_rev = tick_fluid_cell(&mut reverse, [0, 2, 0], false);
    assert!(out_rev.spread_writes().iter().all(|wr| wr.pos != [0, 1, 0]));
}

fn ref_slope_distance<W: FluidWorld + ?Sized>(
    world: &mut W,
    kind: FluidKind,
    cfg: FluidConfig,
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
        if !can_maybe_pass_through(kind, state, dir, test_state) {
            continue;
        }
        if is_hole_at(world, kind, test_pos, test_state, ov) {
            return pass;
        }
        if pass < cfg.slope_find_distance {
            let distance = ref_slope_distance(
                world,
                kind,
                cfg,
                test_pos,
                pass + 1,
                dir.opposite(),
                test_state,
                ov,
            );
            lowest = lowest.min(distance);
        }
    }
    lowest
}

fn ref_tick_fluid_cell<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    fast_lava: bool,
) -> FluidStepOutput {
    let mut out = FluidStepOutput::default();
    let mut origin_info = world.block_info(pos);
    let Some(kind) = origin_info.fluid_kind() else {
        return out;
    };
    let cfg = FluidConfig::for_fluid(kind, fast_lava);
    let mut fluid = effective_fluid(world, pos, origin_info, None);
    if fluid.is_empty() {
        return out;
    }
    if !fluid.is_source() {
        let new_fluid = new_liquid(world, kind, cfg, pos, origin_info, None);
        if new_fluid.is_empty() {
            out.self_write = Some(FluidState::Empty);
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
        fluid,
    });
    let spread_sides = |w: &mut W, o: &mut FluidStepOutput| {
        let neighbour = if fluid.is_falling() || fluid.is_source() {
            7
        } else {
            i32::from(fluid.amount()) - cfg.drop_off
        };
        if neighbour <= 0 {
            return;
        }
        let mut lowest = 1000;
        let mut chosen = [FluidTargetWrite {
            pos: [0; 3],
            action: FluidTargetAction::SetFluid(FluidState::Empty),
        }; 4];
        let mut chosen_len = 0_usize;
        for dir in FluidDirection::HORIZONTAL {
            let Some(test_pos) = rel(pos, dir) else {
                continue;
            };
            let test_state = info_at(w, test_pos, ov);
            if !can_maybe_pass_through(kind, origin_info, dir, test_state) {
                continue;
            }
            let new_fluid = new_liquid(w, kind, cfg, test_pos, test_state, ov);
            let distance = if is_hole_at(w, kind, test_pos, test_state, ov) {
                0
            } else {
                ref_slope_distance(w, kind, cfg, test_pos, 1, dir.opposite(), test_state, ov)
            };
            if distance < lowest {
                chosen_len = 0;
            }
            if distance <= lowest {
                if can_be_replaced_with(kind, dir, test_state) {
                    chosen[chosen_len] = FluidTargetWrite {
                        pos: test_pos,
                        action: FluidTargetAction::SetFluid(new_fluid),
                    };
                    chosen_len += 1;
                }
                lowest = distance;
            }
        }
        for &write in &chosen[..chosen_len] {
            push_write(o, write.pos, write.action);
        }
    };
    if let Some(bpos) = rel(pos, FluidDirection::Down) {
        let binfo = info_at(world, bpos, ov);
        if kind == FluidKind::Lava
            && binfo.is_water()
            && can_pass_through_wall(FluidDirection::Down, origin_info, binfo)
        {
            push_write(&mut out, bpos, FluidTargetAction::SolidifyStone);
            if source_neighbour_count(world, kind, pos, ov) >= 3 {
                spread_sides(world, &mut out);
            }
            return out;
        }
        if can_maybe_pass_through(kind, origin_info, FluidDirection::Down, binfo) {
            let new_below = new_liquid(world, kind, cfg, bpos, binfo, ov);
            if can_be_replaced_with(kind, FluidDirection::Down, binfo) {
                push_write(&mut out, bpos, FluidTargetAction::SetFluid(new_below));
                if source_neighbour_count(world, kind, pos, ov) >= 3 {
                    spread_sides(world, &mut out);
                }
                return out;
            }
        }
        if fluid.is_source() || !is_fluid_hole(kind, origin_info, binfo) {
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
    for (mode, fast_lava) in [(0_u32, false), (1, false), (2, true)] {
        let (src, flow_fn): (FluidBlockInfo, fn(u8) -> FluidBlockInfo) = if mode == 0 {
            (WATER_SOURCE, flowing_water)
        } else {
            (LAVA_SOURCE, flowing_lava)
        };
        let other_src = if mode == 0 { LAVA_SOURCE } else { WATER_SOURCE };
        for case in 0..300_u32 {
            grid.cells.clear();
            let origin_roll = next_u64() % 10;
            let origin = match origin_roll {
                0..=3 => src,
                4..=8 => flow_fn((1 + (next_u64() % 7)) as u8),
                _ => AIR,
            };
            let hole_bias = (case % 4) as u64;
            for x in -5..=5 {
                for z in -5..=5 {
                    let floor_roll = next_u64() % 13;
                    let floor = if floor_roll < hole_bias {
                        AIR
                    } else if floor_roll == 11 {
                        src
                    } else if floor_roll == 12 {
                        other_src
                    } else {
                        SOLID
                    };
                    grid.set([x, 0, z], floor);
                    let mid = match next_u64() % 17 {
                        0..=7 => AIR,
                        8..=9 => SOLID,
                        10 => DOOR,
                        11 => src,
                        12 => other_src,
                        _ => flow_fn((1 + (next_u64() % 7)) as u8),
                    };
                    grid.set([x, 1, z], mid);
                    let top = match next_u64() % 10 {
                        0 => src,
                        1 => flow_fn(7),
                        _ => AIR,
                    };
                    grid.set([x, 2, z], top);
                }
            }
            grid.set([0, 1, 0], origin);
            let actual = tick_fluid_cell(&mut grid, [0, 1, 0], fast_lava);
            let expected = ref_tick_fluid_cell(&mut grid, [0, 1, 0], fast_lava);
            assert_eq!(actual, expected, "mismatch mode={mode} case={case}");
        }
    }
}
