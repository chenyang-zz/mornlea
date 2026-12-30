use super::*;

impl AuthorityReadView<'_> {
    pub(crate) fn fill_block_box_y_fast(
        &self,
        dimension: Dimension,
        origin: [i32; 3],
        size: [u32; 3],
        out_of_world: Option<u16>,
        dst: &mut [u16],
    ) {
        let size_x = size[0] as usize;
        let size_y = size[1] as usize;
        let size_z = size[2] as usize;
        debug_assert_eq!(dst.len(), size_x * size_y * size_z);
        if size_x == 0 || size_y == 0 || size_z == 0 {
            return;
        }
        if self.observation_trace.is_some() {
            for lx in 0..size[0] as i32 {
                for lz in 0..size[2] as i32 {
                    let col = (lx as usize * size_z + lz as usize) * size_y;
                    for ly in 0..size[1] as i32 {
                        let pos =
                            domain::BlockPos::new(origin[0] + lx, origin[1] + ly, origin[2] + lz);
                        if !(-64..320).contains(&pos.y()) {
                            if let Some(block) = out_of_world {
                                dst[col + ly as usize] = block;
                            }
                        } else if let Some(observed) = self.observation(dimension, pos) {
                            dst[col + ly as usize] = observed.block;
                        }
                    }
                }
            }
            return;
        }
        let box_x_lo = i64::from(origin[0]);
        let box_x_hi = box_x_lo + i64::from(size[0]);
        let box_y_lo = i64::from(origin[1]);
        let box_y_hi = box_y_lo + i64::from(size[1]);
        let box_z_lo = i64::from(origin[2]);
        let box_z_hi = box_z_lo + i64::from(size[2]);
        if let Some(block) = out_of_world
            && (box_y_lo < -64 || box_y_hi > 320)
        {
            let below_end = ((-64 - box_y_lo).clamp(0, i64::from(size[1]))) as usize;
            let above_start = ((320 - box_y_lo).clamp(0, i64::from(size[1]))) as usize;
            for col_idx in 0..(size_x * size_z) {
                let col = col_idx * size_y;
                if below_end > 0 {
                    dst[col..col + below_end].fill(block);
                }
                if above_start < size_y {
                    dst[col + above_start..col + size_y].fill(block);
                }
            }
        }
        let wy_lo = box_y_lo.max(-64);
        let wy_hi = box_y_hi.min(320);
        if wy_lo >= wy_hi {
            return;
        }
        let cx_lo = (box_x_lo >> 4) as i32;
        let cx_hi = ((box_x_hi - 1) >> 4) as i32;
        let cz_lo = (box_z_lo >> 4) as i32;
        let cz_hi = ((box_z_hi - 1) >> 4) as i32;
        for cz in cz_lo..=cz_hi {
            let wz_lo = box_z_lo.max(i64::from(cz) * 16);
            let wz_hi = box_z_hi.min(i64::from(cz) * 16 + 16);
            for cx in cx_lo..=cx_hi {
                let key = ChunkKey {
                    dimension,
                    pos: domain::ChunkPos::new(cx, cz),
                };
                if !self.available(key) {
                    continue;
                }
                let wx_lo = box_x_lo.max(i64::from(cx) * 16);
                let wx_hi = box_x_hi.min(i64::from(cx) * 16 + 16);
                if let Some(chunk) = self.ready.get(&key) {
                    chunk.fill_box_y_fast(
                        origin,
                        size,
                        wx_lo..wx_hi,
                        wy_lo..wy_hi,
                        wz_lo..wz_hi,
                        dst,
                    );
                }
                if let Some(staged) = self.blocks.chunk(key) {
                    for (&(_, pos), observed) in staged {
                        let px = i64::from(pos.x());
                        let py = i64::from(pos.y());
                        let pz = i64::from(pos.z());
                        if px >= wx_lo
                            && px < wx_hi
                            && py >= wy_lo
                            && py < wy_hi
                            && pz >= wz_lo
                            && pz < wz_hi
                        {
                            let lx = (px - box_x_lo) as usize;
                            let ly = (py - box_y_lo) as usize;
                            let lz = (pz - box_z_lo) as usize;
                            dst[(lx * size_z + lz) * size_y + ly] = observed.block;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::generation::ChunkGenerator;
    use crate::core::world::ReadyChunk;
    use domain::{BlockPos, ChunkPos, Dimension};

    fn test_authority() -> AuthorityState {
        AuthorityState::try_new(
            ServerLimits::try_new(4, 512, 64, 16, 16, 1_048_576).unwrap(),
            12345,
        )
        .unwrap()
    }

    fn cell_by_cell_reference(
        view: &AuthorityReadView<'_>,
        dimension: Dimension,
        origin: [i32; 3],
        size: [u32; 3],
        out_of_world: Option<u16>,
    ) -> Vec<u16> {
        let cells = size[0] as usize * size[1] as usize * size[2] as usize;
        let mut expected = vec![u16::MAX; cells];
        for lx in 0..size[0] as i32 {
            for lz in 0..size[2] as i32 {
                let col = (lx as usize * size[2] as usize + lz as usize) * size[1] as usize;
                for ly in 0..size[1] as i32 {
                    let pos = BlockPos::new(origin[0] + lx, origin[1] + ly, origin[2] + lz);
                    if !(-64..320).contains(&pos.y()) {
                        if let Some(block) = out_of_world {
                            expected[col + ly as usize] = block;
                        }
                    } else if let Some(observed) = view.observation(dimension, pos) {
                        expected[col + ly as usize] = observed.block;
                    }
                }
            }
        }
        expected
    }

    #[test]
    fn chunk_grouped_box_fill_matches_cell_reads_across_chunks_pages_overlays_and_y_bounds() {
        let mut authority = test_authority();
        let mut generator = ChunkGenerator::try_new(
            domain::WorldGenSettings::with_defaults(12345),
            domain::ChunkPos::new(0, 0),
            true,
        )
        .unwrap();
        let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
        for cz in -1..=0 {
            for cx in -1..=0 {
                let key = ChunkKey {
                    dimension: Dimension::OVERWORLD,
                    pos: ChunkPos::new(cx, cz),
                };
                let chunk = generator.generate(key).unwrap();
                let mut ready = ReadyChunk::try_new(key, 1, 7, chunk).unwrap();
                if cx == 0 && cz == 0 {
                    ready.set_block(BlockPos::new(2, 64, 3), 84);
                    ready.set_block(BlockPos::new(1, -64, 1), 4);
                    ready.set_block(BlockPos::new(1, 319, 1), 2);
                }
                ctx.preload_ready_chunk(ready);
            }
        }
        let staged_pos = BlockPos::new(-1, 64, 0);
        let observed = ctx
            .read()
            .observation(Dimension::OVERWORLD, staged_pos)
            .unwrap();
        let txn = BlockTxn::system(
            SystemRule::Support,
            ctx.read().tick(),
            vec![BlockWrite::try_new(observed, 71).unwrap()],
        );
        ctx.stage(RuleEffect::Blocks(txn)).unwrap();

        let view = ctx.read();
        for (origin, size, out_of_world) in [
            ([-5, 60, -5], [10, 9, 10], Some(0)),
            ([-3, -67, -3], [6, 7, 6], Some(0)),
            ([-3, 316, -3], [6, 7, 6], Some(0)),
            ([-3, -67, -3], [6, 7, 6], None),
        ] {
            let expected =
                cell_by_cell_reference(&view, Dimension::OVERWORLD, origin, size, out_of_world);
            let mut got = vec![u16::MAX; expected.len()];
            view.fill_block_box_y_fast(Dimension::OVERWORLD, origin, size, out_of_world, &mut got);
            assert_eq!(got, expected, "origin={origin:?} size={size:?}");
        }

        let trace = RefCell::new(ObservationTrace::default());
        let traced = view.with_observation_trace(&trace);
        let mut traced_got = vec![u16::MAX; 2 * 3 * 2];
        traced.fill_block_box_y_fast(
            Dimension::OVERWORLD,
            [-1, 63, -1],
            [2, 3, 2],
            Some(0),
            &mut traced_got,
        );
        let expected_small = cell_by_cell_reference(
            &view,
            Dimension::OVERWORLD,
            [-1, 63, -1],
            [2, 3, 2],
            Some(0),
        );
        assert_eq!(traced_got, expected_small);
        assert_eq!(trace.borrow().cells.len(), 12);
    }

    #[test]
    fn shared_world_path_table_matches_all_registered_block_ids() {
        use domain::blocks::{
            AIR, BED_FOOT_SOUTH, BED_HEAD_EAST, BLOCK_ID_MAX, DoorHalf, FARMLAND_DRY, FARMLAND_WET,
            LAVA_SOURCE, TORCH_STANDING, TORCH_WALL_NEG_Z, WATER_LEVEL_7, WATER_SOURCE, state_of,
        };
        use engine::native::contracts::pathfind::PathType;

        let table = crate::core::actor_navigation::world_path_table();
        for id in 0u16..BLOCK_ID_MAX {
            let state = state_of(id).expect("registered state");
            let expected = if state.door_half() == Some(DoorHalf::Upper) {
                PathType::DoorUpper
            } else if id == AIR
                || domain::mining::is_plant(id)
                || domain::mining::is_snow_layer(id)
                || domain::mining::is_sign(id)
                || (TORCH_STANDING..=TORCH_WALL_NEG_Z).contains(&id)
            {
                PathType::Open
            } else if (WATER_SOURCE..=WATER_LEVEL_7).contains(&id) {
                PathType::Water
            } else if world::is_lava(id)
                || domain::mining::is_fire(id)
                || (domain::mining::is_campfire(id) && state.lit() == Some(true))
            {
                PathType::Lava
            } else if domain::mining::is_door(id) {
                if state.open() == Some(false) {
                    PathType::DoorWoodClosed
                } else {
                    let panel = world::block_collision_box(id).expect("open door collision box");
                    if panel.minimum[0] > 0.5 {
                        PathType::DoorOpenPosX
                    } else if panel.maximum[0] < 0.5 {
                        PathType::DoorOpenNegX
                    } else if panel.minimum[2] > 0.5 {
                        PathType::DoorOpenPosZ
                    } else if panel.maximum[2] < 0.5 {
                        PathType::DoorOpenNegZ
                    } else {
                        panic!("unexpected door panel bounds for block {id}: {panel:?}");
                    }
                }
            } else if state.block() == domain::blocks::BlockId::OakFenceGate
                && state.open() == Some(true)
            {
                PathType::DoorOpen
            } else {
                if (FARMLAND_DRY..=FARMLAND_WET).contains(&id) {
                    assert!(domain::mining::is_farmland(id));
                }
                if state.block().is_bed() || (BED_FOOT_SOUTH..=BED_HEAD_EAST).contains(&id) {
                    assert!(domain::mining::is_bed(id));
                }
                PathType::Blocked
            };
            assert_eq!(
                table.path_type(id),
                expected,
                "block id {id} PathType mismatch"
            );
        }
        assert_eq!(table.path_type(LAVA_SOURCE), PathType::Lava);
        assert_eq!(table.path_type(BLOCK_ID_MAX), PathType::Blocked);
        assert_eq!(table.path_type(u16::MAX), PathType::Blocked);
    }
}
