use engine::native::contracts::KernelError;
use engine::native::contracts::LodOp;
use engine::native::contracts::mesh::{MeshModel, MeshOp, MeshQuad};
use engine::native::contracts::world::{
    LodRequest, LodScratch, LodStep, Materials, WorldgenParams,
};
use engine::native::lod::NativeLod;
use engine::native::mesh::NativeMesh;

const STAGE_QUADS: usize = 3136;

fn worldgen_params() -> WorldgenParams {
    let mut perm = [0u8; 512];
    for (index, entry) in perm.iter_mut().enumerate() {
        *entry = (index & 255) as u8;
    }
    WorldgenParams::try_new(
        42,
        Materials {
            air: 0,
            stone: 1,
            dirt: 2,
            grass: 3,
            bedrock: 4,
            snow: 5,
            sand: 6,
            clay: 7,
            gravel: 8,
            iron_ore: 9,
            coal_ore: 10,
            oak_log: 11,
            leaves: 12,
            water: 13,
            short_grass: 14,
        },
        perm,
    )
    .unwrap()
}

struct MeshViewParts {
    blocks: Box<[u16; 110592]>,
    heights_present: Box<[bool; 9]>,
    heights: Box<[[i16; 256]; 9]>,
}

fn mesh_view_parts() -> MeshViewParts {
    let mut blocks = Box::new([0_u16; 110592]);
    blocks[13 * 4096 + 8 * 256 + 8 * 16 + 8] = 2;
    MeshViewParts {
        blocks,
        heights_present: Box::new([false; 9]),
        heights: Box::new([[0; 256]; 9]),
    }
}

#[test]
fn mesh_short_destination_reports_needed_and_keeps_canary() {
    use engine::native::contracts::mesh::{MeshRegistry, MeshRegistryEntry, MeshScratch, MeshView};

    let registry = MeshRegistry::try_new(
        &[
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
                material: [1; 6],
                emission: 0,
                fluid_height: 0,
                light_attenuation: 0,
                block_top_raw: 0,
                model: MeshModel::Default,
            },
            MeshRegistryEntry {
                id: 2,
                opaque: true,
                material: [10, 11, 12, 13, 14, 15],
                emission: 0,
                fluid_height: 0,
                light_attenuation: 0,
                block_top_raw: 0,
                model: MeshModel::Default,
            },
        ],
        &[0, 0, 1],
        0,
        1,
    )
    .unwrap();
    let MeshViewParts {
        blocks,
        heights_present,
        heights,
    } = mesh_view_parts();
    let view = MeshView {
        blocks: &blocks,
        heights_present: &heights_present,
        heights: &heights,
        section_origin_y: 0,
        registry: &registry,
    };
    let mut scratch = MeshScratch::try_new().unwrap();

    let mut probe = vec![MeshQuad::default(); STAGE_QUADS.max(40960)];
    let needed = NativeMesh.mesh(&view, &mut scratch, &mut probe).unwrap();
    assert!(needed > 0);

    let mut short = vec![MeshQuad::default(); needed - 1];
    short.clone_from_slice(&probe[..needed - 1]);
    let canary = short.clone();
    assert_eq!(
        NativeMesh.mesh(&view, &mut scratch, &mut short),
        Err(KernelError::OutputTooSmall {
            needed,
            available: needed - 1,
        })
    );
    assert_eq!(short, canary);
}

#[test]
fn lod_short_destination_reports_needed_and_keeps_canary() {
    use engine::native::contracts::world::LodQuad;

    let params = worldgen_params();
    let mut scratch = LodScratch::try_new().unwrap();
    let request = LodRequest {
        params: &params,
        tile: [-3, 2],
        step: LodStep::Four,
    };
    let mut probe = vec![LodQuad::default(); STAGE_QUADS];
    let needed = NativeLod.build(&request, &mut scratch, &mut probe).unwrap();
    assert!(needed > 0);

    let mut short = vec![LodQuad::default(); needed - 1];
    short.clone_from_slice(&probe[..needed - 1]);
    let canary = short.clone();
    assert_eq!(
        NativeLod.build(&request, &mut scratch, &mut short),
        Err(KernelError::OutputTooSmall {
            needed,
            available: needed - 1,
        })
    );
    assert_eq!(short, canary);
}
