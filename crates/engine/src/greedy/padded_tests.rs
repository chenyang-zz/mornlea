use super::padded::PaddedGrid;
use super::table::GreedyTable;
use super::{MeshStage, mesh_typed};
use crate::light::{LIGHT_VOLUME, LightScratch};
use crate::native::contracts::{MeshModel, MeshQuad, MeshRegistry, MeshRegistryEntry, MeshView};
use crate::quad::Face;

const AIR: u16 = 0;
const BARRIER: u16 = 1;
const STONE: u16 = 2;
const SHORT_SLAB: u16 = 3;
const GLASS: u16 = 4;

fn entry(
    id: u16,
    opaque: bool,
    material: [u16; 6],
    fluid_height: u8,
    block_top_raw: u8,
    model: MeshModel,
) -> MeshRegistryEntry {
    MeshRegistryEntry {
        id,
        opaque,
        emission: 0,
        material,
        fluid_height,
        light_attenuation: 0,
        block_top_raw,
        model,
    }
}

fn vis_words(count: usize, pairs: &[(usize, usize)]) -> Vec<u64> {
    let wpr = count.div_ceil(64);
    let mut words = vec![0_u64; count * wpr];
    for &(r, c) in pairs {
        words[r * wpr + c / 64] |= 1_u64 << (c % 64);
    }
    words
}

fn idx(x: i32, y: i32, z: i32) -> usize {
    let cx = ((x + 16) >> 4) as usize;
    let cy = ((y + 16) >> 4) as usize;
    let cz = ((z + 16) >> 4) as usize;
    let lx = ((x + 16) & 15) as usize;
    let ly = ((y + 16) & 15) as usize;
    let lz = ((z + 16) & 15) as usize;
    ((cx * 3 + cy) * 3 + cz) * 4096 + ((ly << 8) | (lz << 4) | lx)
}

fn mesh(view: &MeshView<'_>) -> Vec<MeshQuad> {
    let mut levels = vec![0_u8; LIGHT_VOLUME];
    let mut queue = vec![0_u32; LIGHT_VOLUME];
    let mut stage_buf = vec![MeshQuad::default(); 40_960];
    let light = LightScratch::new(&mut levels, &mut queue);
    let mut stage = MeshStage::new(&mut stage_buf);
    mesh_typed(view, &light, &mut stage).unwrap();
    stage.output().to_vec()
}

fn empty_view<'a>(
    blocks: &'a [u16; 110_592],
    present: &'a [bool; 9],
    heights: &'a [[i16; 256]; 9],
    registry: &'a MeshRegistry,
) -> MeshView<'a> {
    MeshView {
        blocks,
        heights_present: present,
        heights,
        section_origin_y: 0,
        registry,
    }
}

#[test]
fn uniform_solid_section_skips_when_buried_and_emits_when_exposed() {
    let reg = MeshRegistry::try_new(
        &[
            entry(AIR, false, [0; 6], 0, 0, MeshModel::Default),
            entry(BARRIER, true, [1; 6], 0, 0, MeshModel::Default),
            entry(STONE, true, [2; 6], 0, 0, MeshModel::Default),
        ],
        &vis_words(3, &[(2, 0)]),
        AIR,
        BARRIER,
    )
    .unwrap();
    let table = GreedyTable::from_registry(&reg);
    let mut blocks = Box::new([STONE; 110_592]);
    let present = [false; 9];
    let heights = Box::new([[0_i16; 256]; 9]);

    let buried = empty_view(&blocks, &present, &heights, &reg);
    assert!(PaddedGrid::try_uniform_skip_typed(&buried, &table));
    assert!(mesh(&buried).is_empty());

    blocks[idx(0, 16, 0)] = AIR;
    let exposed = empty_view(&blocks, &present, &heights, &reg);
    assert!(!PaddedGrid::try_uniform_skip_typed(&exposed, &table));
    let quads = mesh(&exposed);
    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0].face(), Face::PosY as u8);
    assert_eq!((quads[0].x(), quads[0].y(), quads[0].z()), (0, 15, 0));
    assert_eq!((quads[0].w(), quads[0].h()), (1, 1));
}

#[test]
fn non_opaque_culling_registry_emits_face_against_opaque_neighbor() {
    let reg = MeshRegistry::try_new(
        &[
            entry(AIR, false, [0; 6], 0, 0, MeshModel::Default),
            entry(BARRIER, true, [1; 6], 0, 0, MeshModel::Default),
            entry(STONE, true, [2; 6], 0, 0, MeshModel::Default),
            entry(GLASS, false, [4; 6], 0, 0, MeshModel::Default),
        ],
        &vis_words(4, &[(3, 2)]),
        AIR,
        BARRIER,
    )
    .unwrap();
    let table = GreedyTable::from_registry(&reg);
    assert!(!table.opaque_culls_all);

    let mut blocks = Box::new([AIR; 110_592]);
    blocks[idx(5, 5, 5)] = GLASS;
    blocks[idx(6, 5, 5)] = STONE;
    let present = [false; 9];
    let heights = Box::new([[0_i16; 256]; 9]);
    let quads = mesh(&empty_view(&blocks, &present, &heights, &reg));
    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0].face(), Face::PosX as u8);
    assert_eq!(quads[0].material(), 4);
}

#[test]
fn unknown_block_ids_in_center_and_halo_do_not_panic_or_occlude() {
    let reg = MeshRegistry::try_new(
        &[
            entry(AIR, false, [0; 6], 0, 0, MeshModel::Default),
            entry(BARRIER, true, [1; 6], 0, 0, MeshModel::Default),
            entry(STONE, true, [2; 6], 0, 0, MeshModel::Default),
        ],
        &vis_words(3, &[(2, 0)]),
        AIR,
        BARRIER,
    )
    .unwrap();
    let mut blocks = Box::new([AIR; 110_592]);
    blocks[idx(0, 0, 0)] = STONE;
    blocks[idx(1, 0, 0)] = 9999;
    blocks[idx(-1, 0, 0)] = 8888;
    blocks[idx(0, 1, 0)] = 7777;
    let present = [false; 9];
    let heights = Box::new([[0_i16; 256]; 9]);
    let quads = mesh(&empty_view(&blocks, &present, &heights, &reg));
    assert_eq!(quads.len(), 3);
    assert!(quads.iter().all(|q| q.ao() == 0xff));
}

#[test]
fn non_mergeable_short_block_does_not_merge_with_matching_plain_block() {
    let reg = MeshRegistry::try_new(
        &[
            entry(AIR, false, [0; 6], 0, 0, MeshModel::Default),
            entry(BARRIER, true, [1; 6], 0, 0, MeshModel::Default),
            entry(STONE, true, [10; 6], 0, 0, MeshModel::Default),
            entry(SHORT_SLAB, false, [10; 6], 0, 14, MeshModel::Default),
        ],
        &vis_words(4, &[(2, 0), (3, 0)]),
        AIR,
        BARRIER,
    )
    .unwrap();
    let mut blocks = Box::new([AIR; 110_592]);
    blocks[idx(4, 4, 4)] = STONE;
    blocks[idx(4, 4, 5)] = SHORT_SLAB;
    let present = [false; 9];
    let heights = Box::new([[0_i16; 256]; 9]);
    let quads = mesh(&empty_view(&blocks, &present, &heights, &reg));
    let top_quads: Vec<_> = quads
        .iter()
        .filter(|q| q.face() == Face::PosY as u8)
        .collect();
    assert_eq!(top_quads.len(), 2);
    assert!(top_quads.iter().all(|q| q.w() == 1 && q.h() == 1));
    assert!(top_quads.iter().any(|q| q.corners() == [0; 4]));
    assert!(top_quads.iter().any(|q| q.corners() == [14; 4]));
}

#[test]
fn bit_extracted_ao_matches_asymmetric_occluders_on_all_axes() {
    let reg = MeshRegistry::try_new(
        &[
            entry(AIR, false, [0; 6], 0, 0, MeshModel::Default),
            entry(BARRIER, true, [1; 6], 0, 0, MeshModel::Default),
            entry(STONE, true, [2; 6], 0, 0, MeshModel::Default),
        ],
        &vis_words(3, &[(2, 0)]),
        AIR,
        BARRIER,
    )
    .unwrap();
    let table = GreedyTable::from_registry(&reg);
    let mut blocks = Box::new([AIR; 110_592]);
    blocks[idx(6, 7, 8)] = STONE;
    blocks[idx(6, 8, 9)] = STONE;
    blocks[idx(6, 7, 7)] = STONE;
    blocks[idx(8, 6, 7)] = STONE;
    blocks[idx(9, 6, 8)] = STONE;
    blocks[idx(7, 6, 7)] = STONE;
    blocks[idx(7, 8, 6)] = STONE;
    blocks[idx(8, 9, 6)] = STONE;
    blocks[idx(7, 7, 6)] = STONE;

    let present = [false; 9];
    let heights = Box::new([[0_i16; 256]; 9]);
    let grid = PaddedGrid::fill_typed(&empty_view(&blocks, &present, &heights, &reg), &table);
    assert_eq!(grid.ao_x(7, 9, 9), 0x2d);
    assert_eq!(grid.ao_y(9, 7, 9), 0x2d);
    assert_eq!(grid.ao_z(9, 9, 7), 0x2d);
}

#[test]
fn registry_above_128_entries_meshes_word_3_and_word_4_visibility_with_u16_rows() {
    let entries_146: Vec<MeshRegistryEntry> = (0..146u16)
        .map(|id| {
            entry(
                id,
                id != AIR,
                [id.saturating_add(300); 6],
                0,
                0,
                MeshModel::Default,
            )
        })
        .collect();
    let reg_146 = MeshRegistry::try_new(
        &entries_146,
        &vis_words(146, &[(145, 0), (144, 0)]),
        AIR,
        BARRIER,
    )
    .unwrap();
    let mut blocks = Box::new([AIR; 110_592]);
    blocks[idx(5, 5, 5)] = 145;
    blocks[idx(6, 5, 5)] = 144;
    let present = [false; 9];
    let heights = Box::new([[0_i16; 256]; 9]);
    let quads = mesh(&empty_view(&blocks, &present, &heights, &reg_146));
    let block_145_quads: Vec<_> = quads
        .iter()
        .filter(|q| (q.x(), q.y(), q.z()) == (5, 5, 5))
        .collect();
    assert_eq!(
        block_145_quads.len(),
        5,
        "block 145 must expose 5 air faces and hide the PosX face against opaque 144"
    );
    assert!(block_145_quads.iter().all(|q| q.material() == 445));
    assert!(!block_145_quads.iter().any(|q| q.face() == Face::PosX as u8));

    let entries_256: Vec<MeshRegistryEntry> = (0..256u16)
        .map(|id| {
            entry(
                id,
                id != AIR && id != 192,
                [id.saturating_add(300); 6],
                0,
                0,
                MeshModel::Default,
            )
        })
        .collect();
    let reg_256 = MeshRegistry::try_new(
        &entries_256,
        &vis_words(256, &[(255, 0), (255, 192)]),
        AIR,
        BARRIER,
    )
    .unwrap();
    let mut blocks = Box::new([AIR; 110_592]);
    blocks[idx(4, 4, 4)] = 255;
    blocks[idx(5, 4, 4)] = 192;
    blocks[idx(3, 4, 4)] = 254;
    blocks[idx(4, 5, 4)] = 9999;
    let quads = mesh(&empty_view(&blocks, &present, &heights, &reg_256));
    let block_255_quads: Vec<_> = quads
        .iter()
        .filter(|q| (q.x(), q.y(), q.z()) == (4, 4, 4))
        .collect();
    assert_eq!(
        block_255_quads.len(),
        4,
        "block 255 must expose PosX (to 192 in word 3) + 3 air faces, and hide NegX (opaque 254) and PosY (unknown 9999)"
    );
    assert!(block_255_quads.iter().any(|q| q.face() == Face::PosX as u8));
    assert!(!block_255_quads.iter().any(|q| q.face() == Face::NegX as u8));
    assert!(!block_255_quads.iter().any(|q| q.face() == Face::PosY as u8));
    assert!(block_255_quads.iter().all(|q| q.material() == 555));
}
