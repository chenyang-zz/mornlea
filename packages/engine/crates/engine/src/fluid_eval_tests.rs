use super::*;
use std::collections::BTreeMap;

const AIR: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: true,
    solid_support: false,
    raw_water: RawWater::None,
    occludes_wall: WallOcclusion::Empty,
};
const SOLID: FluidBlockInfo = FluidBlockInfo::SEALED;
const DOOR: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: false,
    solid_support: true,
    raw_water: RawWater::None,
    occludes_wall: WallOcclusion::Partial,
};
const SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: false,
    solid_support: false,
    raw_water: RawWater::Source,
    occludes_wall: WallOcclusion::Empty,
};

fn flowing(amount: u8) -> FluidBlockInfo {
    FluidBlockInfo {
        can_hold_water: true,
        solid_support: false,
        raw_water: RawWater::Flowing(amount),
        occludes_wall: WallOcclusion::Empty,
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
