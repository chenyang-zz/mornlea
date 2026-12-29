use super::padded::PaddedGrid;
use super::table::GreedyTable;
use crate::light::{LIGHT_SIDE, LIGHT_VOLUME};
use crate::native::contracts::{
    KernelError, MeshModel, MeshOp, MeshQuad, MeshRegistry, MeshRegistryEntry, MeshScratch,
    MeshView, SubBox,
};
use crate::native::mesh::{NativeMesh, mesh_scene};
use crate::quad::{FULL_FLUID_HEIGHT, Face};

const AIR: u16 = 0;
const BARRIER: u16 = 1;
const STONE: u16 = 2;
const WATER_SRC: u16 = 3;
const WATER_FLOW: u16 = 4;
const LAVA: u16 = 5;
const WL_SLAB: u16 = 6;
const WL_LEAVES: u16 = 7;
const TORCH: u16 = 8;

const STONE_MAT: u16 = 10;
const WATER_MAT: u16 = 20;
const LAVA_MAT: u16 = 21;
const SLAB_MAT: u16 = 22;
const LEAVES_MAT: u16 = 23;
const TORCH_MAT: u16 = 24;

fn cell_idx(x: i32, y: i32, z: i32) -> usize {
    let shifted = |v: i32| v + 16;
    let sec = (((shifted(x) >> 4) * 3 + (shifted(y) >> 4)) * 3 + (shifted(z) >> 4)) as usize;
    let off = ((shifted(y) & 15) << 8) | ((shifted(z) & 15) << 4) | (shifted(x) & 15);
    sec * 4096 + off as usize
}

fn light_idx(x: i32, y: i32, z: i32) -> usize {
    (((x + 16) as usize * LIGHT_SIDE + (y + 16) as usize) * LIGHT_SIDE) + (z + 16) as usize
}

fn vis_words(count: usize, pairs: &[(usize, usize)]) -> Vec<u64> {
    let wpr = count.div_ceil(64);
    let mut words = vec![0_u64; count * wpr];
    for &(r, c) in pairs {
        words[r * wpr + c / 64] |= 1_u64 << (c % 64);
    }
    words
}

fn base_entries() -> Vec<MeshRegistryEntry> {
    vec![
        MeshRegistryEntry {
            id: AIR,
            opaque: false,
            emission: 0,
            material: [0; 6],
            fluid_height: 0,
            light_attenuation: 0,
            block_top_raw: 0,
            model: MeshModel::Default,
        },
        MeshRegistryEntry {
            id: BARRIER,
            opaque: true,
            emission: 0,
            material: [1; 6],
            fluid_height: 0,
            light_attenuation: 0,
            block_top_raw: 0,
            model: MeshModel::Default,
        },
        MeshRegistryEntry {
            id: STONE,
            opaque: true,
            emission: 0,
            material: [STONE_MAT; 6],
            fluid_height: 0,
            light_attenuation: 0,
            block_top_raw: 0,
            model: MeshModel::Default,
        },
        MeshRegistryEntry {
            id: WATER_SRC,
            opaque: false,
            emission: 0,
            material: [WATER_MAT; 6],
            fluid_height: 14,
            light_attenuation: 1,
            block_top_raw: 0,
            model: MeshModel::Default,
        },
        MeshRegistryEntry {
            id: WATER_FLOW,
            opaque: false,
            emission: 0,
            material: [WATER_MAT; 6],
            fluid_height: 10,
            light_attenuation: 1,
            block_top_raw: 0,
            model: MeshModel::Default,
        },
        MeshRegistryEntry {
            id: LAVA,
            opaque: false,
            emission: 15,
            material: [LAVA_MAT; 6],
            fluid_height: 14,
            light_attenuation: 0,
            block_top_raw: 0,
            model: MeshModel::Default,
        },
        MeshRegistryEntry {
            id: WL_SLAB,
            opaque: false,
            emission: 0,
            material: [SLAB_MAT; 6],
            fluid_height: 14,
            light_attenuation: 1,
            block_top_raw: 0,
            model: MeshModel::SubBoxes,
        },
        MeshRegistryEntry {
            id: WL_LEAVES,
            opaque: false,
            emission: 0,
            material: [LEAVES_MAT; 6],
            fluid_height: 14,
            light_attenuation: 1,
            block_top_raw: 0,
            model: MeshModel::Default,
        },
        MeshRegistryEntry {
            id: TORCH,
            opaque: false,
            emission: 14,
            material: [TORCH_MAT; 6],
            fluid_height: 0,
            light_attenuation: 0,
            block_top_raw: 0,
            model: MeshModel::StandingTorch,
        },
    ]
}

fn waterlogged_registry() -> MeshRegistry {
    let entries = base_entries();
    let vis = vis_words(
        entries.len(),
        &[
            (STONE as usize, AIR as usize),
            (WATER_SRC as usize, AIR as usize),
            (WATER_FLOW as usize, AIR as usize),
            (LAVA as usize, AIR as usize),
            (WL_LEAVES as usize, AIR as usize),
            (WL_LEAVES as usize, WATER_SRC as usize),
            (WL_LEAVES as usize, WATER_FLOW as usize),
        ],
    );
    let boxes = [SubBox::new([0, 0, 0], [16, 8, 16])];
    let mut ranges = vec![(0u32, 0u8); entries.len()];
    ranges[WL_SLAB as usize] = (0, 1);
    MeshRegistry::try_new_with_boxes(&entries, &vis, &boxes, &ranges, AIR, BARRIER)
        .unwrap()
        .with_water_overlay(WATER_MAT, &[WL_SLAB, WL_LEAVES])
        .unwrap()
}

fn run_native_mesh(
    blocks: &[u16; LIGHT_VOLUME],
    heights_present: &[bool; 9],
    heights: &[[i16; 256]; 9],
    registry: &MeshRegistry,
) -> (Vec<MeshQuad>, MeshScratch) {
    let view = MeshView {
        blocks,
        heights_present,
        heights,
        section_origin_y: 0,
        registry,
    };
    let mut scratch = MeshScratch::try_new().unwrap();
    let mut dst = vec![MeshQuad::default(); 256];
    let count = NativeMesh.mesh(&view, &mut scratch, &mut dst).unwrap();
    dst.truncate(count);
    (dst, scratch)
}

#[test]
fn with_water_overlay_validates_entries_and_rejects_invalid_ids() {
    let entries = base_entries();
    let vis = vis_words(entries.len(), &[]);
    let boxes = [SubBox::new([0, 0, 0], [16, 8, 16])];
    let mut ranges = vec![(0u32, 0u8); entries.len()];
    ranges[WL_SLAB as usize] = (0, 1);
    let make =
        || MeshRegistry::try_new_with_boxes(&entries, &vis, &boxes, &ranges, AIR, BARRIER).unwrap();

    let empty = make().with_water_overlay(WATER_MAT, &[]).unwrap();
    assert_eq!(empty.water_overlay_material(), Some(WATER_MAT));
    assert!(!empty.is_waterlogged(WL_SLAB));

    let ok = make()
        .with_water_overlay(WATER_MAT, &[WL_SLAB, WL_LEAVES])
        .unwrap();
    assert_eq!(ok.water_overlay_material(), Some(WATER_MAT));
    assert!(ok.is_waterlogged(WL_SLAB));
    assert!(ok.is_waterlogged(WL_LEAVES));
    assert!(!ok.is_waterlogged(WATER_SRC));
    assert!(!ok.is_waterlogged(999));

    let invalid_cases: &[(&str, &[u16])] = &[
        ("unknown id", &[999]),
        ("air sentinel", &[AIR]),
        ("barrier sentinel", &[BARRIER]),
        ("opaque block", &[STONE]),
        ("non-fluid block", &[TORCH]),
        ("zero light attenuation (lava)", &[LAVA]),
        ("duplicate waterlogged id", &[WL_SLAB, WL_SLAB]),
    ];
    for &(label, ids) in invalid_cases {
        assert_eq!(
            make().with_water_overlay(WATER_MAT, ids).unwrap_err(),
            KernelError::InvalidRegistry,
            "case `{label}` must be rejected"
        );
    }

    // Also verify opaque entry with fluid_height=14 and light_attenuation=1 is rejected.
    let mut opaque_fluid = base_entries();
    opaque_fluid[STONE as usize].fluid_height = 14;
    opaque_fluid[STONE as usize].light_attenuation = 1;
    let reg = MeshRegistry::try_new_with_boxes(&opaque_fluid, &vis, &boxes, &ranges, AIR, BARRIER)
        .unwrap();
    assert_eq!(
        reg.with_water_overlay(WATER_MAT, &[STONE]).unwrap_err(),
        KernelError::InvalidRegistry
    );
}

#[test]
fn waterlogged_sub_box_and_default_blocks_emit_dual_pass_quads() {
    let reg = waterlogged_registry();
    let mut blocks = Box::new([AIR; LIGHT_VOLUME]);
    blocks[cell_idx(4, 4, 4)] = WL_SLAB;
    blocks[cell_idx(10, 4, 4)] = WL_LEAVES;

    let (quads, _) = run_native_mesh(&blocks, &[false; 9], &[[0; 256]; 9], &reg);

    let slab_sub: Vec<_> = quads
        .iter()
        .filter(|q| (q.x(), q.y(), q.z()) == (4, 4, 4) && q.sub_bounds().is_some())
        .collect();
    let slab_water: Vec<_> = quads
        .iter()
        .filter(|q| {
            (q.x(), q.y(), q.z()) == (4, 4, 4)
                && q.sub_bounds().is_none()
                && q.material() == WATER_MAT
        })
        .collect();
    assert_eq!(slab_sub.len(), 6, "sub-box pass emits all 6 slab faces");
    assert_eq!(slab_water.len(), 6, "water overlay emits all 6 water faces");
    let slab_top = slab_water
        .iter()
        .find(|q| q.face() == Face::PosY as u8)
        .unwrap();
    assert_eq!(slab_top.corners(), [14; 4]);
    let slab_bottom = slab_water
        .iter()
        .find(|q| q.face() == Face::NegY as u8)
        .unwrap();
    assert_eq!(slab_bottom.corners(), [0; 4]);

    let leaves_cube: Vec<_> = quads
        .iter()
        .filter(|q| (q.x(), q.y(), q.z()) == (10, 4, 4) && q.material() == LEAVES_MAT)
        .collect();
    let leaves_water: Vec<_> = quads
        .iter()
        .filter(|q| (q.x(), q.y(), q.z()) == (10, 4, 4) && q.material() == WATER_MAT)
        .collect();
    assert_eq!(leaves_cube.len(), 6);
    assert!(
        leaves_cube.iter().all(|q| q.corners() == [0; 4]),
        "Default waterlogged block must render as un-deformed full cube"
    );
    assert_eq!(leaves_water.len(), 6);
    let leaves_water_top = leaves_water
        .iter()
        .find(|q| q.face() == Face::PosY as u8)
        .unwrap();
    assert_eq!(leaves_water_top.corners(), [14; 4]);
}

#[test]
fn waterlogged_uniform_section_is_not_skipped_by_uniform_fast_path() {
    let reg = waterlogged_registry();
    let table = GreedyTable::from_registry(&reg);
    let blocks = Box::new([WL_LEAVES; LIGHT_VOLUME]);
    let view = MeshView {
        blocks: &blocks,
        heights_present: &[false; 9],
        heights: &[[0; 256]; 9],
        section_origin_y: 0,
        registry: &reg,
    };
    assert!(!PaddedGrid::try_uniform_skip_typed(&view, &table));
}

#[test]
fn waterlogged_culls_against_water_interpolates_corners_and_draws_against_lava() {
    let reg = waterlogged_registry();
    let mut blocks = Box::new([AIR; LIGHT_VOLUME]);
    // Pair 1: waterlogged slab next to flowing water (fluid_height 10) -> culled + height 12 edge.
    blocks[cell_idx(4, 4, 4)] = WL_SLAB;
    blocks[cell_idx(5, 4, 4)] = WATER_FLOW;
    // Pair 2: waterlogged slab under pure water -> top culled, side top corners reach FULL_FLUID_HEIGHT.
    blocks[cell_idx(4, 8, 4)] = WL_SLAB;
    blocks[cell_idx(4, 9, 4)] = WATER_SRC;
    // Pair 3: waterlogged slab next to lava -> side water face still drawn.
    blocks[cell_idx(10, 4, 4)] = WL_SLAB;
    blocks[cell_idx(11, 4, 4)] = LAVA;

    let (quads, _) = run_native_mesh(&blocks, &[false; 9], &[[0; 256]; 9], &reg);

    // Pair 1: no internal water face between (4,4,4) PosX and (5,4,4) NegX.
    assert!(!quads.iter().any(|q| {
        (q.x(), q.y(), q.z()) == (4, 4, 4)
            && q.material() == WATER_MAT
            && q.face() == Face::PosX as u8
    }));
    assert!(!quads.iter().any(|q| {
        (q.x(), q.y(), q.z()) == (5, 4, 4)
            && q.material() == WATER_MAT
            && q.face() == Face::NegX as u8
    }));
    let wl_top = quads
        .iter()
        .find(|q| {
            (q.x(), q.y(), q.z()) == (4, 4, 4)
                && q.material() == WATER_MAT
                && q.face() == Face::PosY as u8
        })
        .unwrap();
    let flow_top = quads
        .iter()
        .find(|q| {
            (q.x(), q.y(), q.z()) == (5, 4, 4)
                && q.material() == WATER_MAT
                && q.face() == Face::PosY as u8
        })
        .unwrap();
    assert_eq!(wl_top.corners()[3], flow_top.corners()[0]);
    assert_eq!(wl_top.corners()[2], flow_top.corners()[1]);
    assert_eq!(wl_top.corners()[3], 12);

    // Pair 2: waterlogged under water has no PosY water face and full-height side corners.
    assert!(!quads.iter().any(|q| {
        (q.x(), q.y(), q.z()) == (4, 8, 4)
            && q.material() == WATER_MAT
            && q.face() == Face::PosY as u8
    }));
    let submerged_side = quads
        .iter()
        .find(|q| {
            (q.x(), q.y(), q.z()) == (4, 8, 4)
                && q.material() == WATER_MAT
                && q.face() == Face::NegX as u8
        })
        .unwrap();
    assert_eq!(
        submerged_side.corners(),
        [0, FULL_FLUID_HEIGHT, FULL_FLUID_HEIGHT, 0]
    );

    // Pair 3: waterlogged next to lava must still draw its PosX water overlay face.
    assert!(quads.iter().any(|q| {
        (q.x(), q.y(), q.z()) == (10, 4, 4)
            && q.material() == WATER_MAT
            && q.face() == Face::PosX as u8
    }));
}

#[test]
fn waterlogged_blocks_stop_direct_sky_and_attenuate_light_by_one() {
    let reg = waterlogged_registry();
    let mut blocks = Box::new([STONE; LIGHT_VOLUME]);
    // Open vertical shaft at (8, y, 8) from y = 1..=31 so sky enters only from straight above.
    for y in 1..32 {
        blocks[cell_idx(8, y, 8)] = AIR;
    }
    blocks[cell_idx(8, 8, 8)] = WL_SLAB;
    blocks[cell_idx(8, 4, 8)] = WL_LEAVES;

    let mut heights = [[32_i16; 256]; 9];
    heights[4][(8 << 4) | 8] = 8;
    let present = [true; 9];

    let (_, native_scratch) = run_native_mesh(&blocks, &present, &heights, &reg);
    let view = MeshView {
        blocks: &blocks,
        heights_present: &present,
        heights: &heights,
        section_origin_y: 0,
        registry: &reg,
    };
    let mut scene_scratch = MeshScratch::try_new().unwrap();
    mesh_scene(&view, &mut scene_scratch, None).unwrap();

    for scratch in [&native_scratch, &scene_scratch] {
        // Direct sun above WL_SLAB is 15; inside WL_SLAB drops to 14; below drops to 13, 12, 11.
        assert_eq!(scratch.levels[light_idx(8, 9, 8)] >> 4, 15);
        assert_eq!(scratch.levels[light_idx(8, 8, 8)] >> 4, 14);
        assert_eq!(scratch.levels[light_idx(8, 7, 8)] >> 4, 13);
        assert_eq!(scratch.levels[light_idx(8, 4, 8)] >> 4, 10);
        assert_eq!(scratch.levels[light_idx(8, 3, 8)] >> 4, 9);
    }

    // Block light from torch passes through both waterlogged SubBoxes and Default blocks.
    let mut dark = Box::new([STONE; LIGHT_VOLUME]);
    dark[cell_idx(7, 4, 8)] = TORCH;
    dark[cell_idx(8, 4, 8)] = WL_SLAB;
    dark[cell_idx(9, 4, 8)] = WL_LEAVES;
    dark[cell_idx(10, 4, 8)] = AIR;
    let (_, block_native) = run_native_mesh(&dark, &[false; 9], &[[0; 256]; 9], &reg);
    let dark_view = MeshView {
        blocks: &dark,
        heights_present: &[false; 9],
        heights: &[[0; 256]; 9],
        section_origin_y: 0,
        registry: &reg,
    };
    let mut block_scene = MeshScratch::try_new().unwrap();
    mesh_scene(&dark_view, &mut block_scene, None).unwrap();
    for scratch in [&block_native, &block_scene] {
        assert_eq!(scratch.levels[light_idx(7, 4, 8)] & 0x0f, 14);
        assert_eq!(scratch.levels[light_idx(8, 4, 8)] & 0x0f, 13);
        assert_eq!(scratch.levels[light_idx(9, 4, 8)] & 0x0f, 12);
        assert_eq!(scratch.levels[light_idx(10, 4, 8)] & 0x0f, 11);
    }
}
