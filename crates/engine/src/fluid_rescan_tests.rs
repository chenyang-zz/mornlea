use super::*;
use crate::native::contracts::fluid::{FluidBlockInfo, FluidDirection, OCCLUDES_NONE, RawWater};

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
const FLOWING: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: true,
    can_waterlog: false,
    solid_support: false,
    raw_water: RawWater::Flowing(5),
    occludes_faces: OCCLUDES_NONE,
};
const DRY_SLAB: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: false,
    can_waterlog: true,
    solid_support: false,
    raw_water: RawWater::None,
    occludes_faces: FluidDirection::Down.bit(),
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
    world.uniform[1] = Some(SOURCE);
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
    world.cells.insert((2, 33, 4), FLOWING);
    world.cells.insert((4, 34, 6), SOURCE);
    world.cells.insert((4, 33, 6), AIR);
    world.cells.insert((7, 35, 9), SOURCE);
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
        can_hold_water: false,
        can_waterlog: true,
        solid_support: false,
        raw_water: RawWater::Source,
        occludes_faces: FluidDirection::East.bit(),
    };
    let dry_occludes_east = FluidBlockInfo {
        can_hold_water: false,
        can_waterlog: true,
        solid_support: false,
        raw_water: RawWater::None,
        occludes_faces: FluidDirection::East.bit(),
    };

    // Air on occluded East face and neighbor's occluded East face on West side -> fixed point.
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

    // Open South face next to dry waterloggable target -> emitted.
    sealed.cells.insert((5, 34, 6), DRY_SLAB);
    let res = scan_rescan_section(&sealed, 2, FULL, |p| out.push(p)).unwrap();
    assert_eq!(res.emitted, 1);
    assert_eq!(out, vec![[5, -30, 5]]);

    // Open North face next to air -> emitted.
    out.clear();
    sealed.cells.remove(&(5, 34, 6));
    sealed.cells.insert((5, 34, 4), AIR);
    let res = scan_rescan_section(&sealed, 2, FULL, |p| out.push(p)).unwrap();
    assert_eq!(res.emitted, 1);
    assert_eq!(out, vec![[5, -30, 5]]);

    // Uniform source section adjacent to uniform dry waterloggable section does not shortcut.
    let mut border = MockRescanWorld::new(0, 0);
    border.uniform[1] = Some(SOURCE);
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
}
