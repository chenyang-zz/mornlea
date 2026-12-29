use super::*;
use crate::native::contracts::fluid::{
    FluidBlockInfo, FluidDirection, FluidKind, OCCLUDES_NONE, RawFluid,
};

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
const CATALYST: FluidBlockInfo = FluidBlockInfo {
    lava_catalyst: true,
    ..FluidBlockInfo::SEALED
};
const WATER_SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: false,
    can_waterlog: false,
    waterlogged_container: false,
    solid_support: false,
    raw_fluid: RawFluid::Source(FluidKind::Water),
    occludes_faces: OCCLUDES_NONE,
    lava_catalyst: false,
};
const WATER_FLOWING: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: true,
    can_waterlog: false,
    waterlogged_container: false,
    solid_support: false,
    raw_fluid: RawFluid::Flowing {
        kind: FluidKind::Water,
        amount: 5,
    },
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
const DRY_SLAB: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: false,
    can_waterlog: true,
    waterlogged_container: false,
    solid_support: false,
    raw_fluid: RawFluid::None,
    occludes_faces: FluidDirection::Down.bit(),
    lava_catalyst: false,
};

struct MockRescanWorld {
    center: [i32; 2],
    uniform: [Option<FluidBlockInfo>; 24],
    has_fluid: [Option<bool>; 24],
    neighbors: [Option<FluidBlockInfo>; 4],
    cells: std::collections::BTreeMap<(i32, i32, i32), FluidBlockInfo>,
}

impl MockRescanWorld {
    fn new(cx: i32, cz: i32) -> Self {
        Self {
            center: [cx, cz],
            uniform: [Some(SOLID); 24],
            has_fluid: [Some(false); 24],
            neighbors: [Some(SOLID); 4],
            cells: std::collections::BTreeMap::new(),
        }
    }
}

impl FluidRescanWorld for MockRescanWorld {
    fn section_uniform(&self, section: usize) -> Option<FluidBlockInfo> {
        self.uniform.get(section).copied().flatten()
    }

    fn section_has_fluid(&self, section: usize) -> Option<bool> {
        self.has_fluid.get(section).copied().flatten()
    }

    fn neighbor_section_uniform(
        &self,
        dx: i32,
        dz: i32,
        _section: usize,
    ) -> Option<FluidBlockInfo> {
        match (dx, dz) {
            (1, 0) => self.neighbors[0],
            (-1, 0) => self.neighbors[1],
            (0, 1) => self.neighbors[2],
            (0, -1) => self.neighbors[3],
            _ => Some(SOLID),
        }
    }

    fn cell_info(&self, lx: i32, y: i32, lz: i32) -> FluidBlockInfo {
        if !(0..384).contains(&y) {
            return SOLID;
        }
        if let Some(&info) = self.cells.get(&(lx, y, lz)) {
            return info;
        }
        if (0..16).contains(&lx) && (0..16).contains(&lz) {
            return self.uniform[y as usize / 16].unwrap_or(SOLID);
        }
        SOLID
    }

    fn world_pos(&self, lx: i32, y: i32, lz: i32) -> [i32; 3] {
        [self.center[0] * 16 + lx, y - 64, self.center[1] * 16 + lz]
    }
}

const FULL: RescanRange = RescanRange {
    x0: 0,
    x1: 15,
    z0: 0,
    z1: 15,
};

#[test]
fn uniform_and_no_fluid_sections_shortcut_at_cost_one() {
    let mut world = MockRescanWorld::new(0, 0);
    world.uniform[1] = Some(WATER_SOURCE);
    world.has_fluid[1] = Some(true);
    let mut out = Vec::new();
    assert_eq!(
        scan_rescan_section(&world, 0, FULL, |p| out.push(p)),
        Ok(RescanSectionOutcome {
            spent: 1,
            emitted: 0
        })
    );
    assert_eq!(
        scan_rescan_section(&world, 1, FULL, |p| out.push(p)),
        Ok(RescanSectionOutcome {
            spent: 1,
            emitted: 0
        })
    );

    world.uniform[2] = None;
    world.has_fluid[2] = Some(false);
    assert_eq!(
        scan_rescan_section(&world, 2, FULL, |p| out.push(p)),
        Ok(RescanSectionOutcome {
            spent: 1,
            emitted: 0
        })
    );
    assert!(out.is_empty());
}

#[test]
fn unsealed_source_and_flowing_emit_in_world_coords() {
    let mut world = MockRescanWorld::new(-3, 2);
    world.uniform[2] = None;
    world.has_fluid[2] = Some(true);
    world.cells.insert((2, 33, 4), WATER_FLOWING);
    world.cells.insert((4, 34, 6), WATER_SOURCE);
    world.cells.insert((4, 33, 6), AIR);
    world.cells.insert((7, 35, 9), WATER_SOURCE);
    let mut out = Vec::new();
    let summary = scan_rescan_section(&world, 2, FULL, |p| out.push(p)).unwrap();
    assert_eq!(
        summary,
        RescanSectionOutcome {
            spent: 4096,
            emitted: 2
        }
    );
    assert_eq!(out, vec![[-46, -31, 36], [-44, -30, 38]]);
}

#[test]
fn sealed_lava_pool_shortcuts_while_water_or_catalyst_neighbors_wake_lava() {
    let mut sealed = MockRescanWorld::new(0, 0);
    sealed.uniform[1] = Some(LAVA_SOURCE);
    sealed.uniform[2] = Some(AIR);
    sealed.has_fluid[1] = Some(true);
    let mut out = Vec::new();
    assert_eq!(
        scan_rescan_section(&sealed, 1, FULL, |p| out.push(p)),
        Ok(RescanSectionOutcome {
            spent: 1,
            emitted: 0
        })
    );
    assert!(out.is_empty());

    let mut water_above = MockRescanWorld::new(0, 0);
    water_above.uniform[1] = Some(LAVA_SOURCE);
    water_above.uniform[2] = Some(WATER_SOURCE);
    water_above.has_fluid[1] = Some(true);
    let mut water_out = Vec::new();
    let summary = scan_rescan_section(&water_above, 1, FULL, |p| water_out.push(p)).unwrap();
    assert_eq!(summary.spent, 4096);
    assert_eq!(summary.emitted, 256);

    let mut mixed = MockRescanWorld::new(0, 0);
    mixed.uniform[2] = None;
    mixed.has_fluid[2] = Some(true);
    mixed.cells.insert((2, 34, 2), LAVA_SOURCE);
    mixed.cells.insert((2, 35, 2), AIR);
    mixed.cells.insert((5, 34, 5), LAVA_SOURCE);
    mixed.cells.insert((5, 35, 5), WATER_SOURCE);
    mixed.cells.insert((8, 34, 8), LAVA_SOURCE);
    mixed.cells.insert((8, 33, 8), CATALYST);
    mixed.cells.insert((11, 34, 11), LAVA_SOURCE);
    mixed.cells.insert((12, 34, 11), CATALYST);
    let mut woken = Vec::new();
    let mixed_summary = scan_rescan_section(&mixed, 2, FULL, |p| woken.push(p)).unwrap();
    assert_eq!(mixed_summary.spent, 4096);
    assert!(woken.contains(&[5, -30, 5]));
    assert!(woken.contains(&[8, -30, 8]));
    assert!(woken.contains(&[11, -30, 11]));
    assert!(!woken.contains(&[2, -30, 2]));
}

#[test]
fn invalid_section_or_range_is_rejected() {
    let world = MockRescanWorld::new(0, 0);
    assert_eq!(
        scan_rescan_section(&world, 24, FULL, |_| {}),
        Err(KernelError::InvalidInput)
    );
    assert_eq!(
        scan_rescan_section(
            &world,
            0,
            RescanRange {
                x0: 0,
                x1: 16,
                z0: 0,
                z1: 15
            },
            |_| {}
        ),
        Err(KernelError::InvalidInput)
    );
    assert_eq!(
        scan_rescan_section(
            &world,
            0,
            RescanRange {
                x0: 5,
                x1: 4,
                z0: 0,
                z1: 15
            },
            |_| {}
        ),
        Err(KernelError::InvalidInput)
    );
}

#[test]
fn waterlogged_source_rescan_respects_directional_occlusion_and_waterlog_targets() {
    let wl_occludes_east = FluidBlockInfo {
        can_hold_fluid: false,
        can_waterlog: true,
        waterlogged_container: true,
        solid_support: false,
        raw_fluid: RawFluid::Source(FluidKind::Water),
        occludes_faces: FluidDirection::East.bit(),
        lava_catalyst: false,
    };
    let dry_occludes_east = FluidBlockInfo {
        can_hold_fluid: false,
        can_waterlog: true,
        waterlogged_container: false,
        solid_support: false,
        raw_fluid: RawFluid::None,
        occludes_faces: FluidDirection::East.bit(),
        lava_catalyst: false,
    };

    let mut sealed = MockRescanWorld::new(0, 0);
    sealed.uniform[2] = None;
    sealed.has_fluid[2] = Some(true);
    sealed.cells.insert((5, 34, 5), wl_occludes_east);
    sealed.cells.insert((6, 34, 5), AIR);
    sealed.cells.insert((4, 34, 5), dry_occludes_east);
    let mut out = Vec::new();
    let res = scan_rescan_section(&sealed, 2, FULL, |p| out.push(p)).unwrap();
    assert_eq!(res.emitted, 0);
    assert!(out.is_empty());

    sealed.cells.insert((5, 34, 6), DRY_SLAB);
    let res = scan_rescan_section(&sealed, 2, FULL, |p| out.push(p)).unwrap();
    assert_eq!(res.emitted, 1);
    assert_eq!(out, vec![[5, -30, 5]]);

    out.clear();
    sealed.cells.remove(&(5, 34, 6));
    sealed.cells.insert((5, 34, 4), AIR);
    let res = scan_rescan_section(&sealed, 2, FULL, |p| out.push(p)).unwrap();
    assert_eq!(res.emitted, 1);
    assert_eq!(out, vec![[5, -30, 5]]);

    let mut border = MockRescanWorld::new(0, 0);
    border.uniform[1] = Some(WATER_SOURCE);
    border.has_fluid[1] = Some(true);
    border.neighbors[0] = Some(DRY_SLAB);
    let mut border_out = Vec::new();
    let border_res = scan_rescan_section(
        &border,
        1,
        RescanRange {
            x0: 15,
            x1: 15,
            z0: 0,
            z1: 0,
        },
        |p| border_out.push(p),
    )
    .unwrap();
    assert_eq!(border_res.spent, 16);

    let mut lava_dry_border = MockRescanWorld::new(0, 0);
    lava_dry_border.uniform[1] = Some(LAVA_SOURCE);
    lava_dry_border.has_fluid[1] = Some(true);
    lava_dry_border.neighbors[0] = Some(DRY_SLAB);
    let mut lava_out = Vec::new();
    assert_eq!(
        scan_rescan_section(&lava_dry_border, 1, FULL, |p| lava_out.push(p)),
        Ok(RescanSectionOutcome {
            spent: 1,
            emitted: 0,
        })
    );

    let mut lava_next_wl = MockRescanWorld::new(0, 0);
    lava_next_wl.uniform[2] = None;
    lava_next_wl.has_fluid[2] = Some(true);
    lava_next_wl.cells.insert((6, 34, 5), LAVA_SOURCE);
    lava_next_wl.cells.insert((5, 34, 5), wl_occludes_east);
    let mut woken = Vec::new();
    let res = scan_rescan_section(&lava_next_wl, 2, FULL, |p| woken.push(p)).unwrap();
    assert_eq!(res.emitted, 1);
    assert_eq!(woken, vec![[6, -30, 5]]);
}
