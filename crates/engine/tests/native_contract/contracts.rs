use engine::native::contracts::*;

struct DoubleCollision;
impl CollisionOp for DoubleCollision {
    fn resolve(&self, _request: &CollisionRequest<'_>) -> Result<CollisionResult, KernelError> {
        Ok(CollisionResult {
            position: [0.0; 3],
            clipped: [false; 3],
            on_ground: true,
            used_step: false,
            hit_unknown: false,
        })
    }
}

struct DoubleMovementWorld;
impl CollisionWorld for DoubleMovementWorld {
    type Error = ();
    fn cell(&mut self, _cell: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error> {
        Ok(CellBoxes::Empty)
    }
}
impl MovementWorld for DoubleMovementWorld {
    fn fluid_cell(&mut self, _pos: [i32; 3]) -> Result<Option<FluidCellInfo>, Self::Error> {
        Ok(Some(FluidCellInfo::AIR))
    }
    fn is_thick_snow(&mut self, _pos: [i32; 3]) -> Result<bool, Self::Error> {
        Ok(false)
    }
}

struct DoubleRayWorld;
impl RayWorld for DoubleRayWorld {
    type Error = ();
    type Block = u16;
    fn block(&mut self, _cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
        Ok(0)
    }
    fn block_shape(
        &mut self,
        _block: Self::Block,
        _cell: [i32; 3],
        _mode: RayBlockMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(RayShape::Empty)
    }
    fn fluid_shape(
        &mut self,
        _block: Self::Block,
        _cell: [i32; 3],
        _mode: RayFluidMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(RayShape::Empty)
    }
}

struct DoubleWorldgen;
impl WorldgenOp for DoubleWorldgen {
    fn generate_chunk(
        &self,
        _params: &WorldgenParams,
        _chunk: [i32; 2],
        _dst: &mut [u16],
    ) -> Result<usize, KernelError> {
        Ok(98304)
    }

    fn generate_chunk_with_biomes(
        &self,
        _params: &WorldgenParams,
        _chunk: [i32; 2],
        _blocks: &mut [u16],
        _biomes: &mut [u8],
    ) -> Result<(usize, usize), KernelError> {
        Ok((98304, CHUNK_BIOME_VOLUME))
    }
}

struct DoubleProbe;
impl ProbeOp for DoubleProbe {
    fn probe(
        &self,
        _params: &WorldgenParams,
        _queries: &[ProbeQuery],
        _dst: &mut [ProbeValue],
    ) -> Result<usize, KernelError> {
        Ok(0)
    }
}

struct DoubleTree;
impl TreeOp for DoubleTree {
    fn tree_blocks(&self, _request: &TreeRequest) -> Result<TreeBlocks, KernelError> {
        TreeBlocks::from_parts(
            [TreeBlock {
                offset: [0; 3],
                block: 0,
            }; 128],
            0,
        )
    }

    fn species_tree_blocks(
        &self,
        _request: &SpeciesTreeRequest,
    ) -> Result<SpeciesTreeBlocks, KernelError> {
        SpeciesTreeBlocks::from_parts(
            [TreeBlock {
                offset: [0; 3],
                block: 0,
            }; 256],
            0,
        )
    }
}

struct DoubleLod;
impl LodOp for DoubleLod {
    fn build(
        &self,
        _request: &LodRequest<'_>,
        _scratch: &mut LodScratch,
        _dst: &mut [LodQuad],
    ) -> Result<usize, KernelError> {
        Ok(0)
    }
}

struct DoubleFluidWorld;
impl FluidWorld for DoubleFluidWorld {
    fn block_info(&mut self, _pos: [i32; 3]) -> FluidBlockInfo {
        FluidBlockInfo::SEALED
    }
}

struct DoubleFluidRescanWorld;
impl FluidRescanWorld for DoubleFluidRescanWorld {
    fn section_uniform(&self, _section: usize) -> Option<FluidBlockInfo> {
        Some(FluidBlockInfo::SEALED)
    }
    fn section_has_fluid(&self, _section: usize) -> Option<bool> {
        Some(false)
    }
    fn neighbor_section_uniform(
        &self,
        _dx: i32,
        _dz: i32,
        _section: usize,
    ) -> Option<FluidBlockInfo> {
        Some(FluidBlockInfo::SEALED)
    }
    fn cell_info(&self, _lx: i32, _y: i32, _lz: i32) -> FluidBlockInfo {
        FluidBlockInfo::SEALED
    }
    fn world_pos(&self, lx: i32, y: i32, lz: i32) -> [i32; 3] {
        [lx, y - 64, lz]
    }
}

struct DoubleMesh;
impl MeshOp for DoubleMesh {
    fn mesh(
        &self,
        _view: &MeshView<'_>,
        _scratch: &mut MeshScratch,
        _dst: &mut [MeshQuad],
    ) -> Result<usize, KernelError> {
        Ok(0)
    }
}

struct DoublePathfind;
impl PathfindOp for DoublePathfind {
    fn find(
        &self,
        _grid: &PathGrid,
        _start: PathCell,
        _goal: PathCell,
        _scratch: &mut PathScratch,
    ) -> Result<PathResult, PathError> {
        Ok(PathResult::new(
            vec![].into_boxed_slice(),
            vec![].into_boxed_slice(),
            true,
        ))
    }
}

fn generic_eval_caller(world: &mut dyn FluidWorld, pos: [i32; 3]) -> FluidStepOutput {
    engine::native::fluid_eval::tick_fluid_cell(world, pos, false)
}

#[test]
fn contract_doubles_compile_and_dispatch() {
    let cells = vec![CollisionCell::default(); 4096];
    let grid = CollisionGrid::try_new([0, 0, 0], [16, 16, 16], &cells).unwrap();

    let _ = DoubleCollision.resolve(&CollisionRequest {
        position: [0.0; 3],
        displacement: [0.0; 3],
        began_grounded: true,
        step_height: 0.0,
        grid,
    });
    let _ = engine::native::physics::step_player_world(
        &mut DoubleMovementWorld,
        &PlayerMoveInput {
            state: PhysicsState {
                position: [0.0; 3],
                velocity: [0.0; 3],
                on_ground: true,
            },
            locomotion: MoveLocomotion::default(),
            move_x: 0,
            move_z: 0,
            jump: false,
            sprint_key: false,
            sneak_key: false,
            slow_item: false,
            yaw: 0.0,
            pitch: 0.0,
            hunger: 20,
            standing_eye_height: 1.62,
            fall_distance: 0.0,
            tuning: PhysicsTuning::HORIZON_DEFAULT,
        },
    );
    let _ = engine::native::raycast::clip_world(
        &mut DoubleRayWorld,
        [0.0; 3],
        [0.0, 1.0, 0.0],
        RayBlockMode::Outline,
        RayFluidMode::None,
        8,
    );
    let perm = [0u8; 512];
    let materials = Materials {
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
    };
    let params = WorldgenParams::try_new(0, materials, perm).unwrap();
    let _ = DoubleWorldgen.generate_chunk(&params, [0, 0], &mut [0; 98304]);
    let _ = DoubleProbe.probe(&params, &[], &mut []);
    let _ = DoubleTree.tree_blocks(&TreeRequest {
        seed: 0,
        root: [0; 3],
    });
    let _ = DoubleTree.species_tree_blocks(&SpeciesTreeRequest {
        seed: 0,
        root: [0; 3],
        species: TreeSpecies::Acacia,
        log_block: 11,
        leaves_block: 12,
    });
    let mut l_scratch = LodScratch::try_new().unwrap();
    let _ = DoubleLod.build(
        &LodRequest {
            params: &params,
            tile: [0, 0],
            step: LodStep::Two,
        },
        &mut l_scratch,
        &mut [],
    );
    let _ = engine::native::fluid_rescan::scan_rescan_section(
        &DoubleFluidRescanWorld,
        0,
        RescanRange {
            x0: 0,
            x1: 0,
            z0: 0,
            z1: 0,
        },
        |_| {},
    );
    let mut m_scratch = MeshScratch::try_new().unwrap();
    let blocks = Box::new([0u16; 110592]);
    let blocks_ref = Box::leak(blocks) as &[u16; 110592];
    let heights_present = Box::new([false; 9]);
    let heights_present_ref = Box::leak(heights_present) as &[bool; 9];
    let heights = Box::new([[0i16; 256]; 9]);
    let heights_ref = Box::leak(heights) as &[[i16; 256]; 9];
    let mesh_reg = MeshRegistry::try_new(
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
                emission: 0,
                material: [0; 6],
                fluid_height: 0,
                light_attenuation: 0,
                block_top_raw: 0,
                model: MeshModel::Default,
            },
        ],
        &[0, 0],
        0,
        1,
    )
    .unwrap();
    let view = MeshView {
        blocks: blocks_ref,
        heights_present: heights_present_ref,
        heights: heights_ref,
        section_origin_y: 0,
        registry: &mesh_reg,
    };
    let _ = DoubleMesh.mesh(&view, &mut m_scratch, &mut []);
    let mut p_scratch = PathScratch::try_with_capacity(100).unwrap();
    let _ = DoublePathfind.find(
        &PathGrid::try_new(
            PathCell { x: 0, y: 0, z: 0 },
            [1, 1, 1],
            vec![0].into_boxed_slice(),
            PathBlockTable::from_passable_ids(&[]).unwrap(),
            vec![],
        )
        .unwrap(),
        PathCell { x: 0, y: 0, z: 0 },
        PathCell { x: 0, y: 0, z: 0 },
        &mut p_scratch,
    );

    let mut fluid_world = DoubleFluidWorld;
    let out = generic_eval_caller(&mut fluid_world, [0, 0, 0]);
    assert!(out.spread_writes().is_empty());
    assert_eq!(out.self_write, None);
}

#[test]
fn shared_collision_constructors() {
    let cells = vec![CollisionCell::default(); 4096];
    let grid_ok = CollisionGrid::try_new([0, 0, 0], [16, 16, 16], &cells);
    assert!(grid_ok.is_ok());

    let grid_zero = CollisionGrid::try_new([0, 0, 0], [0, 16, 16], &cells);
    assert_eq!(grid_zero, Err(KernelError::InvalidInput));

    let cells_4097 = vec![CollisionCell::default(); 4097];
    let grid_too_many = CollisionGrid::try_new([0, 0, 0], [17, 16, 16], &cells_4097);
    assert_eq!(grid_too_many, Err(KernelError::InvalidInput));

    let grid_mismatch = CollisionGrid::try_new([0, 0, 0], [16, 16, 16], &cells[..4095]);
    assert_eq!(grid_mismatch, Err(KernelError::InvalidInput));

    let grid_overflow = CollisionGrid::try_new([i32::MAX, 0, 0], [2, 1, 1], &cells[..2]);
    assert_eq!(grid_overflow, Err(KernelError::InvalidInput));

    let mut bad_boxes = [Aabb {
        minimum: [0.0; 3],
        maximum: [1.0; 3],
    }; 8];
    bad_boxes[0].minimum[0] = f32::NAN;
    let cell_used_nan = CollisionCell::try_new(true, bad_boxes, 1);
    assert_eq!(cell_used_nan, Err(KernelError::InvalidInput));

    let mut unused_nan_boxes = [Aabb {
        minimum: [0.0; 3],
        maximum: [1.0; 3],
    }; 8];
    unused_nan_boxes[1].minimum[0] = f32::NAN;
    let cell_unused_nan = CollisionCell::try_new(true, unused_nan_boxes, 1);
    assert!(cell_unused_nan.is_ok());
}

#[test]
fn shared_world_params_constructor() {
    let materials = Materials {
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
    };
    let perm = [0u8; 512];
    let params = WorldgenParams::try_new(42, materials, perm);
    assert!(params.is_ok());
    let params = params.unwrap();
    assert_eq!(params.seed(), 42);
    assert_eq!(params.materials().air, 0);
    assert_eq!(params.perm(), &perm);

    let mut water_is_air_materials = materials;
    water_is_air_materials.water = water_is_air_materials.air;
    let params_water_air = WorldgenParams::try_new(42, water_is_air_materials, perm);
    assert!(params_water_air.is_ok());

    let mut bad_materials = materials;
    bad_materials.stone = bad_materials.dirt;
    let params_bad = WorldgenParams::try_new(42, bad_materials, perm);
    assert_eq!(params_bad, Err(KernelError::InvalidInput));
}
