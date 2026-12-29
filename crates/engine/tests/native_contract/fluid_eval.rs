use engine::native::contracts::fluid::{
    FluidBlockInfo, FluidDirection, FluidKind, FluidState, FluidTargetAction, FluidWorld,
    OCCLUDES_NONE, RawFluid,
};
use engine::native::fluid_eval::tick_fluid_cell;
use std::collections::BTreeMap;

const AIR: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: true,
    can_waterlog: false,
    waterlogged_container: false,
    solid_support: false,
    raw_fluid: RawFluid::None,
    occludes_faces: OCCLUDES_NONE,
    lava_catalyst: false,
};
const SOLID: FluidBlockInfo = FluidBlockInfo::SEALED;
const WATER_SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: false,
    can_waterlog: false,
    waterlogged_container: false,
    solid_support: false,
    raw_fluid: RawFluid::Source(FluidKind::Water),
    occludes_faces: OCCLUDES_NONE,
    lava_catalyst: false,
};
const LAVA_SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: false,
    can_waterlog: false,
    waterlogged_container: false,
    solid_support: false,
    raw_fluid: RawFluid::Source(FluidKind::Lava),
    occludes_faces: OCCLUDES_NONE,
    lava_catalyst: false,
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
    world.0.insert([0, 10, 0], WATER_SOURCE);
    world.0.insert([1, 10, 0], SOLID);
    world.0.insert([-1, 10, 0], SOLID);
    world.0.insert([0, 10, 1], SOLID);
    world.0.insert([0, 10, -1], SOLID);
    let out = tick_fluid_cell(&mut world, [0, 10, 0], false);
    assert_eq!(out.self_write, None);
    assert_eq!(out.spread_writes().len(), 1);
    assert_eq!(out.spread_writes()[0].pos, [0, 9, 0]);
    assert_eq!(
        out.spread_writes()[0].action,
        FluidTargetAction::SetFluid(FluidState::Falling(FluidKind::Water))
    );

    let mut lava_over_water = MapWorld(BTreeMap::new());
    lava_over_water.0.insert([0, 10, 0], LAVA_SOURCE);
    lava_over_water.0.insert([0, 9, 0], WATER_SOURCE);
    let stone_out = tick_fluid_cell(&mut lava_over_water, [0, 10, 0], false);
    assert_eq!(stone_out.spread_writes().len(), 1);
    assert_eq!(stone_out.spread_writes()[0].pos, [0, 9, 0]);
    assert_eq!(
        stone_out.spread_writes()[0].action,
        FluidTargetAction::SolidifyStone
    );

    let mut edge = MapWorld(BTreeMap::new());
    edge.0.insert([i32::MAX, i32::MIN, i32::MAX], WATER_SOURCE);
    let edge_out = tick_fluid_cell(&mut edge, [i32::MAX, i32::MIN, i32::MAX], false);
    assert!(
        edge_out
            .spread_writes()
            .iter()
            .all(|w| w.pos != [i32::MIN, i32::MIN, i32::MAX])
    );

    let mut slab_world = MapWorld(BTreeMap::new());
    let wl_slab = FluidBlockInfo {
        can_hold_fluid: false,
        can_waterlog: true,
        waterlogged_container: true,
        solid_support: false,
        raw_fluid: RawFluid::Source(FluidKind::Water),
        occludes_faces: FluidDirection::Down.bit(),
        lava_catalyst: false,
    };
    slab_world.0.insert([0, 10, 0], wl_slab);
    let slab_out = tick_fluid_cell(&mut slab_world, [0, 10, 0], false);
    assert_eq!(slab_out.self_write, None);
    assert!(slab_out.spread_writes().iter().all(|w| w.pos != [0, 9, 0]));
    assert_eq!(slab_out.spread_writes().len(), 4);

    let mut lava_over_wl = MapWorld(BTreeMap::new());
    lava_over_wl.0.insert([0, 10, 0], LAVA_SOURCE);
    lava_over_wl.0.insert([0, 9, 0], wl_slab);
    let lava_wl_out = tick_fluid_cell(&mut lava_over_wl, [0, 10, 0], false);
    assert!(
        lava_wl_out
            .spread_writes()
            .iter()
            .all(|w| w.pos != [0, 9, 0] && w.action != FluidTargetAction::SolidifyStone)
    );
}
