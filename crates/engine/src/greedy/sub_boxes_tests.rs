use crate::native::contracts::{
    MeshModel, MeshOp, MeshQuad, MeshRegistry, MeshRegistryEntry, MeshScratch, MeshView, SubBox,
};
use crate::native::mesh::NativeMesh;

const BLOCKS: usize = 27 * 4096;

fn cell_idx(x: i32, y: i32, z: i32) -> usize {
    let shifted = |v: i32| v + 16;
    let sec = (((shifted(x) >> 4) * 3 + (shifted(y) >> 4)) * 3 + (shifted(z) >> 4)) as usize;
    let off = ((shifted(y) & 15) << 8) | ((shifted(z) & 15) << 4) | (shifted(x) & 15);
    sec * 4096 + off as usize
}

#[test]
fn sub_boxes_emit_bounds_cull_flush_opaque_and_propagate_block_light() {
    let entries = [
        MeshRegistryEntry {
            id: 0,
            opaque: false,
            emission: 0,
            material: [0; 6],
            fluid_height: 0,
            light_attenuation: 0,
            block_top_raw: 0,
            model: MeshModel::Default,
        },
        MeshRegistryEntry {
            id: 1,
            opaque: true,
            emission: 0,
            material: [1; 6],
            fluid_height: 0,
            light_attenuation: 0,
            block_top_raw: 0,
            model: MeshModel::Default,
        },
        MeshRegistryEntry {
            id: 2,
            opaque: false,
            emission: 14,
            material: [2; 6],
            fluid_height: 0,
            light_attenuation: 0,
            block_top_raw: 0,
            model: MeshModel::StandingTorch,
        },
        MeshRegistryEntry {
            id: 3,
            opaque: false,
            emission: 0,
            material: [10, 11, 12, 13, 14, 15],
            fluid_height: 0,
            light_attenuation: 0,
            block_top_raw: 0,
            model: MeshModel::SubBoxes,
        },
    ];
    let vis = vec![0u64; 4];
    let boxes = [
        SubBox::new([0, 0, 0], [16, 8, 16]),
        SubBox::new([0, 8, 8], [16, 16, 16]),
    ];
    let ranges = [(0u32, 0u8), (0, 0), (0, 0), (0, 2)];
    let reg = MeshRegistry::try_new_with_boxes(&entries, &vis, &boxes, &ranges, 0, 1).unwrap();

    assert!(MeshRegistry::try_new(&entries, &vis, 0, 1).is_err());

    let mut blocks = Box::new([0u16; BLOCKS]);
    blocks[cell_idx(4, 4, 4)] = 3;
    blocks[cell_idx(4, 3, 4)] = 1; // opaque floor directly under NegY flush face
    blocks[cell_idx(3, 4, 4)] = 2; // torch next to sub-box
    let view = MeshView {
        blocks: &blocks,
        heights_present: &[false; 9],
        heights: &[[0; 256]; 9],
        section_origin_y: 0,
        registry: &reg,
    };
    let mut scratch = MeshScratch::try_new().unwrap();
    let mut dst = vec![MeshQuad::default(); 64];
    let count = NativeMesh.mesh(&view, &mut scratch, &mut dst).unwrap();
    let quads = &dst[..count];
    let sub_quads: Vec<_> = quads.iter().filter(|q| q.sub_bounds().is_some()).collect();
    // 2 boxes * 6 faces = 12, minus 2 NegY flush faces culled by opaque floor at y=3
    assert_eq!(sub_quads.len(), 11);
    assert!(
        sub_quads
            .iter()
            .all(|q| q.face() != 2 || q.sub_bounds().unwrap()[4] != 0)
    );
    assert!(
        sub_quads.iter().any(|q| q.light() & 0x0f > 0),
        "block light from torch must illuminate sub-box cell"
    );
    let upper_neg_z = sub_quads
        .iter()
        .find(|q| q.face() == 4 && q.sub_bounds().unwrap()[4] == 8)
        .expect("interior NegZ step face must not be culled");
    assert_eq!(upper_neg_z.sub_bounds(), Some([0, 8, 16, 16, 8]));
    assert_eq!(upper_neg_z.material(), 14);
}
