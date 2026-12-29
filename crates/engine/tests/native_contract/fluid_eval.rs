use engine::native::contracts::fluid::{
    FluidBlockInfo, FluidDirection, FluidWorld, OCCLUDES_NONE, RawWater, WaterState,
};
use engine::native::fluid_eval::tick_fluid_cell;
use std::collections::BTreeMap;

const AIR: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: true,
    can_waterlog: false,
    solid_support: false,
    raw_water: RawWater::None,
    occludes_faces: OCCLUDES_NONE,
};
const SOLID: FluidBlockInfo = FluidBlockInfo::SEALED;
const SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: false,
    can_waterlog: false,
    solid_support: false,
    raw_water: RawWater::Source,
    occludes_faces: OCCLUDES_NONE,
};

struct MapWorld(BTreeMap<[i32; 3], FluidBlockInfo>);

impl FluidWorld for MapWorld {
    fn block_info(&mut self, pos: [i32; 3]) -> FluidBlockInfo {
        self.0.get(&pos).copied().unwrap_or(AIR)
    }
}

#[test]
fn native_tick_fluid_cell_handles_vertical_priority_and_overflow_safe_coords() {
    let mut world = MapWorld(BTreeMap::new());
    world.0.insert([0, 10, 0], SOURCE);
    world.0.insert([1, 10, 0], SOLID);
    world.0.insert([-1, 10, 0], SOLID);
    world.0.insert([0, 10, 1], SOLID);
    world.0.insert([0, 10, -1], SOLID);
    let out = tick_fluid_cell(&mut world, [0, 10, 0]);
    assert_eq!(out.self_write, None);
    assert_eq!(out.spread_writes().len(), 1);
    assert_eq!(out.spread_writes()[0].pos, [0, 9, 0]);
    assert_eq!(out.spread_writes()[0].state, WaterState::Falling);

    let mut edge = MapWorld(BTreeMap::new());
    edge.0.insert([i32::MAX, i32::MIN, i32::MAX], SOURCE);
    let edge_out = tick_fluid_cell(&mut edge, [i32::MAX, i32::MIN, i32::MAX]);
    assert!(
        edge_out
            .spread_writes()
            .iter()
            .all(|w| w.pos != [i32::MIN, i32::MIN, i32::MAX])
    );

    // Directional occlusion on a waterlogged source blocks Down while allowing open horizontal sides.
    let mut slab_world = MapWorld(BTreeMap::new());
    slab_world.0.insert(
        [0, 10, 0],
        FluidBlockInfo {
            can_hold_water: false,
            can_waterlog: true,
            solid_support: false,
            raw_water: RawWater::Source,
            occludes_faces: FluidDirection::Down.bit(),
        },
    );
    let slab_out = tick_fluid_cell(&mut slab_world, [0, 10, 0]);
    assert_eq!(slab_out.self_write, None);
    assert!(slab_out.spread_writes().iter().all(|w| w.pos != [0, 9, 0]));
    assert_eq!(slab_out.spread_writes().len(), 4);
}
