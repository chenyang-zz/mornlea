use super::*;
use engine::native::contracts::{
    CollisionCell, CollisionGrid, CollisionOp, CollisionRequest, MeshOp, MeshQuad, MeshScratch,
    MeshView,
};
use engine::native::{collision::NativeCollision, mesh::NativeMesh};

#[test]
fn mesh_registry_matches_world_optics_and_visibility_rules() {
    use domain::blocks::{
        AIR, Axis, BARRIER, BED_FOOT_SOUTH, BED_HEAD_EAST, BlockId, BlockState, ChestType,
        DOOR_LOWER_FIRST, DOOR_UPPER, DoorHalf, DoorHinge, FARMLAND_DRY, FARMLAND_WET, GLASS,
        GRASS, HorizontalFacing, LAVA_SOURCE, OAK_LOG, SAPLING, SNOW_BLOCK, SNOW_LAYER_1,
        SNOW_LAYER_4, STONE, TORCH_STANDING, TORCH_WALL_NEG_Z, WATER_LEVEL_7, WATER_SOURCE,
        WORKBENCH, block_id,
    };
    use engine::native::contracts::MeshModel;

    const WORDS_PER_ROW: usize = (BLOCK_ID_MAX as usize).div_ceil(64);
    assert_eq!(WORDS_PER_ROW, 3);

    let registry = mesh_registry().unwrap();
    assert_eq!(registry.entries().len(), usize::from(BLOCK_ID_MAX));
    assert_eq!(
        registry.visibility().len(),
        usize::from(BLOCK_ID_MAX) * WORDS_PER_ROW
    );
    assert_eq!((registry.air(), registry.barrier()), (AIR, BARRIER));
    assert_eq!(registry.entry(BLOCK_ID_MAX), None);
    assert_eq!(registry.entry(u16::MAX), None);

    for id in 0..BLOCK_ID_MAX {
        let entry = registry.entry(id).expect("dense entry");
        assert_eq!(entry.id, id);
        assert_eq!(entry.opaque, world::is_block_opaque(id), "opaque {id}");
        assert_eq!(entry.emission, world::block_emission(id), "emission {id}");
        assert_eq!(
            entry.light_attenuation,
            world::block_light_attenuation(id),
            "attenuation {id}"
        );
        let expected_fluid = match id {
            WATER_SOURCE..=WATER_LEVEL_7 => 14 - (id - WATER_SOURCE) as u8,
            LAVA_SOURCE => 14,
            _ => 0,
        };
        assert_eq!(entry.fluid_height, expected_fluid, "fluid {id}");
        let expected_top = match id {
            FARMLAND_DRY | FARMLAND_WET => 14,
            SNOW_LAYER_1..=SNOW_LAYER_4 => (id - SNOW_LAYER_1 + 1) as u8,
            _ => 0,
        };
        assert_eq!(entry.block_top_raw, expected_top, "top {id}");
    }

    assert_eq!(registry.entry(GRASS).unwrap().material, [3, 3, 1, 2, 3, 3]);
    assert_eq!(
        registry.entry(OAK_LOG).unwrap().material,
        [18, 18, 19, 19, 18, 18]
    );
    assert_eq!(
        registry
            .entry(BlockState::oak_log(Axis::X).id())
            .unwrap()
            .material,
        [19, 19, 18, 18, 18, 18]
    );
    assert_eq!(
        registry
            .entry(BlockState::oak_log(Axis::Z).id())
            .unwrap()
            .material,
        [18, 18, 18, 18, 19, 19]
    );
    for (facing, face_idx) in [
        (HorizontalFacing::West, 0usize),
        (HorizontalFacing::East, 1),
        (HorizontalFacing::North, 4),
        (HorizontalFacing::South, 5),
    ] {
        for lit in [false, true] {
            let entry = registry
                .entry(BlockState::furnace(facing, lit).id())
                .unwrap();
            let mut expected = [15; 6];
            expected[face_idx] = 8;
            assert_eq!(entry.material, expected, "furnace {facing:?} lit={lit}");
            assert_eq!(entry.emission, if lit { 13 } else { 0 });
        }
        for chest_type in ChestType::ALL {
            let entry = registry
                .entry(BlockState::chest(facing, chest_type).id())
                .unwrap();
            let mut expected = [20; 6];
            expected[face_idx] = 10;
            assert_eq!(entry.material, expected, "chest {facing:?} {chest_type:?}");
        }
    }
    assert_eq!(
        registry.entry(SNOW_BLOCK).unwrap().material,
        [26, 26, 26, 25, 26, 26]
    );
    assert_eq!(
        registry.entry(WORKBENCH).unwrap().material,
        [57, 57, 58, 56, 57, 57]
    );
    assert_eq!(
        registry.entry(BED_FOOT_SOUTH).unwrap().model,
        MeshModel::Bed
    );
    assert_eq!(
        registry.entry(BED_HEAD_EAST).unwrap().material,
        [20, 20, 20, 67, 20, 20]
    );
    assert_eq!(
        registry.entry(TORCH_STANDING).unwrap().model,
        MeshModel::StandingTorch
    );
    assert_eq!(
        registry.entry(TORCH_WALL_NEG_Z).unwrap().model,
        MeshModel::WallTorchNegZ
    );
    assert_eq!(registry.entry(SAPLING).unwrap().material, [164; 6]);
    let lava = registry.entry(LAVA_SOURCE).unwrap();
    assert_eq!(lava.emission, 15);
    assert_eq!(lava.fluid_height, 14);
    assert!(!lava.opaque);
    assert_eq!(lava.light_attenuation, 0);
    assert_eq!(lava.material, [181; 6]);
    assert_eq!(
        registry.entry(domain::blocks::DEEPSLATE).unwrap().material,
        [183, 183, 182, 182, 183, 183]
    );
    assert_eq!(
        registry
            .entry(domain::blocks::DEEPSLATE_DIAMOND_ORE)
            .unwrap()
            .material,
        [196; 6]
    );

    let vis = registry.visibility();
    let bit = |id: u16, adj: u16| -> bool {
        let row = usize::from(id) * WORDS_PER_ROW;
        let col = usize::from(adj);
        vis[row + (col >> 6)] & (1_u64 << (col & 63)) != 0
    };
    for id in 0..BLOCK_ID_MAX {
        for adj in 0..BLOCK_ID_MAX {
            let expected = match block_id(id).expect("registered") {
                BlockId::Air
                | BlockId::Wheat
                | BlockId::Potato
                | BlockId::Carrot
                | BlockId::ShortGrass
                | BlockId::Sapling => false,
                BlockId::Leaves
                | BlockId::Glass
                | BlockId::Water
                | BlockId::Torch
                | BlockId::SnowLayer => adj == AIR,
                BlockId::LavaSource => adj != LAVA_SOURCE && !world::is_block_opaque(adj),
                _ => !world::is_block_opaque(adj),
            };
            assert_eq!(bit(id, adj), expected, "vis ({id}, {adj})");
        }
    }
    for distance in 1..=7u8 {
        for persistent in [false, true] {
            let leaf = BlockState::leaves(distance, persistent).unwrap().id();
            assert_eq!(registry.entry(leaf).unwrap().material, [12; 6]);
            assert!(bit(leaf, AIR));
            assert!(!bit(leaf, GLASS));
            assert!(!bit(leaf, leaf));
        }
    }
    for facing in HorizontalFacing::ALL {
        for half in DoorHalf::ALL {
            for hinge in DoorHinge::ALL {
                for open in [false, true] {
                    let door = BlockState::door(facing, half, hinge, open).id();
                    assert_eq!(registry.entry(door).unwrap().material, [55; 6]);
                    assert!(bit(door, AIR));
                    assert!(bit(door, GLASS));
                    assert!(!bit(door, STONE));
                }
            }
        }
    }
    assert!(bit(DOOR_LOWER_FIRST, AIR));
    assert!(bit(DOOR_UPPER, GLASS));
    assert!(bit(DOOR_LOWER_FIRST, DOOR_UPPER));
    assert!(bit(LAVA_SOURCE, AIR));
    assert!(!bit(LAVA_SOURCE, LAVA_SOURCE));
    assert!(!bit(LAVA_SOURCE, STONE));
    assert!(bit(LAVA_SOURCE, WATER_SOURCE));
}

#[test]
fn collision_shapes_preserve_loaded_empty_and_registered_bounds() {
    use domain::blocks::{BlockState, DoorHalf, DoorHinge, HorizontalFacing};

    assert_eq!(
        block_collision_box(BLOCK_ID_MAX),
        Err(ClientError::InvalidInput)
    );
    assert_eq!(
        block_collision_box(u16::MAX),
        Err(ClientError::InvalidInput)
    );
    for id in [0, 27, 34, 37, 44, 46, 61, 71, 75, 84, 85, 88, 89, 90] {
        assert_eq!(block_collision_box(id).unwrap(), None, "id {id}");
    }
    for id in [1, 2, 19, 26] {
        assert_eq!(block_collision_box(id).unwrap(), Some(CollisionBox::UNIT));
    }
    for (ids, height) in [
        (&[35, 36][..], 15.0 / 16.0),
        (&[76, 77, 78, 79, 80, 81, 82, 83][..], 9.0 / 16.0),
    ] {
        for &id in ids {
            assert_eq!(
                block_collision_box(id).unwrap(),
                Some(CollisionBox::new([0.0; 3], [1.0, height, 1.0]))
            );
        }
    }
    for facing in HorizontalFacing::ALL {
        for half in DoorHalf::ALL {
            for hinge in DoorHinge::ALL {
                for open in [false, true] {
                    let id = BlockState::door(facing, half, hinge, open).id();
                    let dir = if !open {
                        facing
                    } else {
                        match hinge {
                            DoorHinge::Left => facing.counter_clockwise(),
                            DoorHinge::Right => facing.clockwise(),
                        }
                    };
                    let (minimum, maximum) = match dir {
                        HorizontalFacing::South => ([0.0, 0.0, 13.0 / 16.0], [1.0; 3]),
                        HorizontalFacing::West => ([0.0; 3], [3.0 / 16.0, 1.0, 1.0]),
                        HorizontalFacing::North => ([0.0; 3], [1.0, 1.0, 3.0 / 16.0]),
                        HorizontalFacing::East => ([13.0 / 16.0, 0.0, 0.0], [1.0; 3]),
                    };
                    assert_eq!(
                        block_collision_box(id).unwrap(),
                        Some(CollisionBox::new(minimum, maximum)),
                        "door {id} facing={facing:?} half={half:?} hinge={hinge:?} open={open}"
                    );
                }
            }
        }
    }
}

#[test]
fn native_collision_lands_on_real_stone_bed_and_farmland() {
    use engine::native::contracts::Aabb;
    let to_cell = |id| {
        let mut boxes = [Aabb {
            minimum: [0.0; 3],
            maximum: [0.0; 3],
        }; 8];
        match block_collision_box(id).unwrap() {
            Some(b) => {
                boxes[0] = Aabb {
                    minimum: b.minimum.map(|v| v as f32),
                    maximum: b.maximum.map(|v| v as f32),
                };
                CollisionCell::try_new(true, boxes, 1).unwrap()
            }
            None => CollisionCell::try_new(true, boxes, 0).unwrap(),
        }
    };
    for (id, height) in [(2, 1.0), (35, 15.0 / 16.0), (76, 9.0 / 16.0)] {
        let mut cells = vec![to_cell(0); 6 * 6 * 6];
        cells[(2 * 6 + 2) * 6 + 2] = to_cell(id);
        let grid = CollisionGrid::try_new([-2, -2, -2], [6, 6, 6], &cells).unwrap();
        let result = NativeCollision
            .resolve(&CollisionRequest {
                position: [0.5, 2.0, 0.5],
                displacement: [0.0, -2.0, 0.0],
                began_grounded: false,
                step_height: 0.0,
                grid,
            })
            .unwrap();
        assert_eq!(result.position, [0.5, height, 0.5], "id {id}");
        assert!(result.on_ground);
        assert!(!result.hit_unknown);
    }
}

#[test]
fn native_mesh_uses_real_stone_water_plant_snow_bed_and_lava() {
    use domain::blocks::LAVA_SOURCE;

    let registry = mesh_registry().unwrap();
    assert_eq!(registry.entries().len(), usize::from(BLOCK_ID_MAX));
    assert_eq!(registry.visibility().len(), usize::from(BLOCK_ID_MAX) * 3);
    assert_eq!((registry.air(), registry.barrier()), (0, 1));
    assert_eq!(registry.entries()[89].material, [164; 6]);
    assert_eq!(
        registry.entries()[usize::from(LAVA_SOURCE)].material,
        [181; 6]
    );
    let mut scratch = MeshScratch::try_new().unwrap();
    for (id, count) in [(2, 6), (27, 6), (84, 4), (85, 6), (76, 5), (LAVA_SOURCE, 6)] {
        let mut blocks = vec![0; 110592].into_boxed_slice();
        blocks[13 * 4096 + (8 * 16 + 8) * 16 + 8] = id;
        let blocks: &[u16; 110592] = blocks.as_ref().try_into().unwrap();
        let view = MeshView {
            blocks,
            heights_present: &[false; 9],
            heights: &[[0; 256]; 9],
            section_origin_y: 0,
            registry: &registry,
        };
        let mut output = [MeshQuad::default(); 64];
        let actual = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        assert_eq!(actual, count, "id {id}");
        assert!(output[..actual].iter().all(|q| if id == 2 {
            q.material() == 0
        } else {
            q.material() != 0
        }));
        if id == 84 {
            assert!(
                output[..actual]
                    .iter()
                    .all(|q| q.face() == 6 || q.face() == 7)
            );
        }
        if id == 85 {
            assert!(output[..actual].iter().any(|q| q.corners() == [1; 4]));
        }
        if id == 76 {
            assert!(output[..actual].iter().any(|q| q.corners() == [8; 4]));
        }
        if id == LAVA_SOURCE {
            assert!(
                output[..actual]
                    .iter()
                    .all(|q| q.material() == 181 && q.light() == 0x0e),
                "dark lava quads: {:?}",
                &output[..actual]
            );
            assert!(
                output[..actual]
                    .iter()
                    .any(|q| q.face() == 3 && q.corners() == [14; 4])
            );
            let mut sky_heights = [[-65_i16; 256]; 9];
            sky_heights[4][8 * 16 + 8] = 8;
            let sky_view = MeshView {
                blocks,
                heights_present: &[true; 9],
                heights: &sky_heights,
                section_origin_y: 0,
                registry: &registry,
            };
            let sky_actual = NativeMesh
                .mesh(&sky_view, &mut scratch, &mut output)
                .unwrap();
            assert_eq!(sky_actual, 6);
            for q in &output[..sky_actual] {
                assert_eq!(q.material(), 181);
                let expected = if q.face() == 2 { 0xee } else { 0xfe };
                assert_eq!(q.light(), expected, "open-sky lava quad {q:?}");
            }

            let mut stone_under = vec![0; 110592].into_boxed_slice();
            stone_under[13 * 4096 + (7 * 16 + 8) * 16 + 8] = 2;
            stone_under[13 * 4096 + (8 * 16 + 8) * 16 + 8] = LAVA_SOURCE;
            let stone_under: &[u16; 110592] = stone_under.as_ref().try_into().unwrap();
            for (heights_present, expected_top_light) in [([false; 9], 0x0f), ([true; 9], 0xef)] {
                let view = MeshView {
                    blocks: stone_under,
                    heights_present: &heights_present,
                    heights: &sky_heights,
                    section_origin_y: 0,
                    registry: &registry,
                };
                let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
                let top = output[..n]
                    .iter()
                    .find(|q| q.face() == 3 && q.x() == 8 && q.y() == 7 && q.z() == 8)
                    .expect("stone top face under lava");
                assert_eq!(top.light(), expected_top_light);
            }
        }
    }
}

#[test]
fn native_mesh_lights_stone_under_a_torch_water_and_lit_furnace() {
    use domain::blocks::{BlockState, HorizontalFacing};

    let registry = mesh_registry().unwrap();
    let mut blocks = Box::new([0_u16; 110592]);
    let mut heights = [[-65_i16; 256]; 9];
    let cell = |x: usize, y: usize, z: usize| 13 * 4096 + y * 256 + z * 16 + x;
    let mut scratch = MeshScratch::try_new().unwrap();
    let mut output = [MeshQuad::default(); 128];
    for x in [7, 8] {
        blocks[cell(x, 0, 8)] = 2;
        heights[4][8 * 16 + x] = 1;
    }
    blocks[cell(7, 1, 8)] = 71;
    for water in 27..=34 {
        blocks[cell(8, 1, 8)] = water;
        let view = MeshView {
            blocks: &blocks,
            heights_present: &[true; 9],
            heights: &heights,
            section_origin_y: 0,
            registry: &registry,
        };
        let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        let floor_light = |x| {
            output[..n]
                .iter()
                .find(|q| q.face() == 3 && q.y() == 0 && q.z() == 8 && q.x() == x)
                .expect("stone top face")
                .light()
        };
        assert_eq!(floor_light(7), 0xfe, "direct sun and torch emission");
        assert_eq!(floor_light(8), 0xed, "water id {water}");
    }

    let mut dark = Box::new([0_u16; 110592]);
    dark[cell(8, 0, 9)] = 2;
    for (lit, expected_light) in [(false, 0x00_u8), (true, 0x0c_u8)] {
        dark[cell(8, 1, 8)] = BlockState::furnace(HorizontalFacing::South, lit).id();
        let view = MeshView {
            blocks: &dark,
            heights_present: &[false; 9],
            heights: &[[0; 256]; 9],
            section_origin_y: 0,
            registry: &registry,
        };
        let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        let front = output[..n]
            .iter()
            .find(|q| q.face() == 5 && q.x() == 8 && q.y() == 1 && q.z() == 8)
            .expect("furnace south face");
        assert_eq!(front.material(), 8);
        let adj_floor = output[..n]
            .iter()
            .find(|q| q.face() == 3 && q.x() == 8 && q.y() == 0 && q.z() == 9)
            .expect("adjacent stone top");
        assert_eq!(adj_floor.light(), expected_light, "furnace lit={lit}");
    }
}

#[test]
fn seeded_world_inputs_preserve_dimension_fluid_and_water_identity() {
    for (dimension, expected) in [
        (
            Dimension::OVERWORLD,
            "4d475731030000002a00000000000000c0ffffff400100000000020003000400050019000f0018001000080007001100130000005400cabe96547767ae059c8957483d42f88f7287596fb0c4c36e270a254bcc39b68ee5944452d8fdf532fa9d4793147a8dd3047ca6cd2886c10151497bbde4b5ac0d4a6a03c53eec3f192b178280e9691363643b7de3f31b9091462aef9222b79e3006c92965c2d9f0fe2c62d4d15c4d8c9bad404eee7e5612832ed01eb23c45760e3708b8eb5b79f918cfdd00a56875a716f7f45dbc31ea8aa415f69802df41e7e8b16c1fa9db2d84231ac0d24c7fb9dadc9a5511506174bae181c8d6a86d3ac6fb8b2085b33307385ae26ba1bf2426a37371af78950c36edf18821bbced70fdec7a2532f66f2d50997fc434f1ce6e0abaa70a01d5835b49f5effcb600b3499105fcabe96547767ae059c8957483d42f88f7287596fb0c4c36e270a254bcc39b68ee5944452d8fdf532fa9d4793147a8dd3047ca6cd2886c10151497bbde4b5ac0d4a6a03c53eec3f192b178280e9691363643b7de3f31b9091462aef9222b79e3006c92965c2d9f0fe2c62d4d15c4d8c9bad404eee7e5612832ed01eb23c45760e3708b8eb5b79f918cfdd00a56875a716f7f45dbc31ea8aa415f69802df41e7e8b16c1fa9db2d84231ac0d24c7fb9dadc9a5511506174bae181c8d6a86d3ac6fb8b2085b33307385ae26ba1bf2426a37371af78950c36edf18821bbced70fdec7a2532f66f2d50997fc434f1ce6e0abaa70a01d5835b49f5effcb600b3499105f",
        ),
        (
            Dimension::DEPTHS,
            "4d475731030000003f7c4a7fb979379ec0ffffff400100000000020003000400050019000f00180010000800070011001300000054004f76481a3f6f9b290367f630c74da7057e59baaf1880c3bd3aacbeff024039757860ad5dcb9d1f9e1e08318f2dc1b7d5dedc94717cc5f3814557680a2fa232d28daaf0386a5a0fed365ec26e9cb398d6dae0f73766fdfe6133d7b2432e9fb6d0a10c26043e094955f88306b9d9442751998b419a2ba98a4ef472e35fe2c63d9170a4cf86f5e1d8017d56e728bfb42c1393a34685105b52128cf9e9f2a684f1a5c8ca6382e56447cedb530777b019e6d4fbb8ab627935226d166987ebeffa96eabca8d39790237b501d20fc920bb13b006bb58874cd1cdd650ecc7a6c1454e4c034581b89c4ec0de8ee157f4a4bdfc9215c11ae8e73bb2442254c95d1172a3ca04f76481a3f6f9b290367f630c74da7057e59baaf1880c3bd3aacbeff024039757860ad5dcb9d1f9e1e08318f2dc1b7d5dedc94717cc5f3814557680a2fa232d28daaf0386a5a0fed365ec26e9cb398d6dae0f73766fdfe6133d7b2432e9fb6d0a10c26043e094955f88306b9d9442751998b419a2ba98a4ef472e35fe2c63d9170a4cf86f5e1d8017d56e728bfb42c1393a34685105b52128cf9e9f2a684f1a5c8ca6382e56447cedb530777b019e6d4fbb8ab627935226d166987ebeffa96eabca8d39790237b501d20fc920bb13b006bb58874cd1cdd650ecc7a6c1454e4c034581b89c4ec0de8ee157f4a4bdfc9215c11ae8e73bb2442254c95d1172a3ca0",
        ),
    ] {
        let params = worldgen_params(42, dimension, false).unwrap();
        let mut bytes = b"MGW1".to_vec();
        bytes.extend(3u32.to_le_bytes());
        bytes.extend(params.seed().to_le_bytes());
        bytes.extend((-64i32).to_le_bytes());
        bytes.extend(320i32.to_le_bytes());
        for id in params.materials().as_slice() {
            bytes.extend(id.to_le_bytes());
        }
        bytes.extend(params.perm());
        let actual: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(actual, expected);
        assert_eq!(
            worldgen_params(42, dimension, true)
                .unwrap()
                .materials()
                .water,
            27
        );
    }
    for id in 0..=BLOCK_ID_MAX {
        assert_eq!(world::is_water(id), (27..=34).contains(&id));
        assert_eq!(world::is_lava(id), id == domain::blocks::LAVA_SOURCE);
    }
    assert!(!world::is_water(u16::MAX));
    assert!(Dimension::new(2).is_err());
}
