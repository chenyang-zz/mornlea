use engine::native::contracts::KernelError;
use engine::native::contracts::fluid::{
    FluidBlockInfo, FluidKind, FluidRescanWorld, OCCLUDES_NONE, RawFluid, RescanRange,
    RescanSectionOutcome,
};
use engine::native::fluid_rescan::scan_rescan_section;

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
const SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: false,
    can_waterlog: false,
    waterlogged_container: false,
    solid_support: false,
    raw_fluid: RawFluid::Source(FluidKind::Water),
    occludes_faces: OCCLUDES_NONE,
    lava_catalyst: false,
};

struct EdgeWorld {
    open_east: bool,
}

impl FluidRescanWorld for EdgeWorld {
    fn section_uniform(&self, section: usize) -> Option<FluidBlockInfo> {
        if section == 4 {
            Some(SOURCE)
        } else {
            Some(SOLID)
        }
    }

    fn section_has_fluid(&self, section: usize) -> Option<bool> {
        Some(section == 4)
    }

    fn neighbor_section_uniform(
        &self,
        dx: i32,
        _dz: i32,
        _section: usize,
    ) -> Option<FluidBlockInfo> {
        if self.open_east && dx == 1 {
            Some(AIR)
        } else {
            Some(SOLID)
        }
    }

    fn cell_info(&self, lx: i32, y: i32, _lz: i32) -> FluidBlockInfo {
        if lx == 16 && self.open_east {
            AIR
        } else if y / 16 == 4 && (0..16).contains(&lx) {
            SOURCE
        } else {
            SOLID
        }
    }

    fn world_pos(&self, lx: i32, y: i32, lz: i32) -> [i32; 3] {
        [lx, y - 64, lz]
    }
}

#[test]
fn native_scan_rescan_section_respects_range_and_seal_state() {
    let range = RescanRange {
        x0: 15,
        x1: 15,
        z0: 0,
        z1: 15,
    };
    let mut sealed_out = Vec::new();
    assert_eq!(
        scan_rescan_section(&EdgeWorld { open_east: false }, 4, range, |p| {
            sealed_out.push(p)
        }),
        Ok(RescanSectionOutcome {
            spent: 1,
            emitted: 0
        })
    );
    assert!(sealed_out.is_empty());

    let mut open_out = Vec::new();
    assert_eq!(
        scan_rescan_section(&EdgeWorld { open_east: true }, 4, range, |p| open_out
            .push(p)),
        Ok(RescanSectionOutcome {
            spent: 256,
            emitted: 256
        })
    );
    assert_eq!(open_out.len(), 256);
    assert_eq!(
        scan_rescan_section(
            &EdgeWorld { open_east: true },
            24,
            range,
            |_| unreachable!()
        ),
        Err(KernelError::InvalidInput)
    );
}
