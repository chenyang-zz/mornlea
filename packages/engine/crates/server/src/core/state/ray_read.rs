use super::*;

#[derive(Clone, Copy)]
struct CachedChunk<'a> {
    key: ChunkKey,
    available: bool,
    ready: Option<&'a ReadyChunk>,
    staged: Option<&'a BTreeMap<(ChunkKey, BlockPos), BlockObservation>>,
}

/// Caches the most recently accessed chunk column while walking a ray so
/// adjacent cells avoid repeating chunk availability and `BTreeMap` lookups.
pub struct AuthorityRayReader<'a> {
    view: &'a AuthorityReadView<'a>,
    dimension: Dimension,
    cached: Option<CachedChunk<'a>>,
}

impl<'a> AuthorityRayReader<'a> {
    pub fn new(view: &'a AuthorityReadView<'a>, dimension: Dimension) -> Self {
        Self {
            view,
            dimension,
            cached: None,
        }
    }

    fn chunk(&mut self, pos: ChunkPos) -> CachedChunk<'a> {
        if let Some(cached) = self.cached
            && cached.key.pos == pos
        {
            return cached;
        }
        let key = ChunkKey {
            dimension: self.dimension,
            pos,
        };
        let available = self.view.available(key);
        let (ready, staged) = if available {
            let ready = self.view.ready.get(&key);
            let staged = if self.view.blocks.is_empty() {
                None
            } else {
                self.view.blocks.chunk(key)
            };
            (ready, staged)
        } else {
            (None, None)
        };
        let cached = CachedChunk {
            key,
            available,
            ready,
            staged,
        };
        self.cached = Some(cached);
        cached
    }

    fn untracked_observation(&mut self, pos: BlockPos) -> Option<BlockObservation> {
        if !(-64..320).contains(&pos.y()) {
            return None;
        }
        let cached = self.chunk(ChunkPos::new(pos.x() >> 4, pos.z() >> 4));
        if !cached.available {
            return None;
        }
        if let Some(staged) = cached.staged
            && let Some(observed) = staged.get(&(cached.key, pos))
        {
            return Some(*observed);
        }
        let chunk = cached.ready?;
        Some(BlockObservation {
            key: cached.key,
            generation: chunk.generation,
            revision: chunk.revision,
            pos,
            block: chunk.block(pos)?,
        })
    }

    pub fn observation(&mut self, pos: BlockPos) -> Option<BlockObservation> {
        let observed = self.untracked_observation(pos);
        if let Some(trace) = self.view.observation_trace
            && !trace.borrow_mut().record(self.dimension, pos, observed)
        {
            return None;
        }
        observed
    }

    pub fn block(&mut self, pos: BlockPos) -> Option<u16> {
        self.observation(pos).map(|observed| observed.block)
    }

    /// Reads a block only when its column is both available and backed by a
    /// `ReadyChunk`, matching chat target capture semantics.
    pub(crate) fn ready_block(&mut self, pos: BlockPos) -> Option<u16> {
        if !(-64..320).contains(&pos.y()) {
            return None;
        }
        let cached = self.chunk(ChunkPos::new(pos.x() >> 4, pos.z() >> 4));
        if !cached.available || cached.ready.is_none() {
            return None;
        }
        self.observation(pos).map(|observed| observed.block)
    }

    pub fn block_shape(
        &mut self,
        pos: BlockPos,
        block: u16,
        mode: engine::native::contracts::raycast::RayBlockMode,
    ) -> engine::native::contracts::raycast::RayShape {
        world::block_ray_shape(block, mode, || {
            self.block(BlockPos::new(pos.x(), pos.y().saturating_sub(1), pos.z()))
        })
    }

    pub fn fluid_shape(
        &mut self,
        pos: BlockPos,
        block: u16,
        mode: engine::native::contracts::raycast::RayFluidMode,
    ) -> engine::native::contracts::raycast::RayShape {
        world::fluid_ray_shape(block, mode, || {
            pos.y()
                .checked_add(1)
                .and_then(|y| self.block(BlockPos::new(pos.x(), y, pos.z())))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::contracts::{BlockWrite, SystemRule};
    use crate::core::generation::ChunkGenerator;
    use crate::core::interaction::target_block;
    use crate::core::world::ReadyChunk;
    use domain::mining::{DOOR_LOWER_FIRST, DOOR_UPPER};

    fn test_authority() -> AuthorityState {
        AuthorityState::try_new(
            ServerLimits::try_new(4, 512, 64, 16, 16, 1_048_576).unwrap(),
            12345,
        )
        .unwrap()
    }

    #[test]
    fn ray_reader_matches_view_across_chunks_overlays_sparse_doors_and_bounds() {
        let mut authority = test_authority();
        let mut ctx = TickContext::harness_full(&mut authority);
        let mut generator = ChunkGenerator::try_new(12345, true).unwrap();
        for cx in 0..=1 {
            let key = ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(cx, 0),
            };
            let chunk = generator.generate(key).unwrap();
            ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chunk).unwrap());
        }
        // Overlay an open door lower/upper pair and a closed door pair on ready chunk (0, 0).
        let open_low = BlockPos::new(15, 100, 3);
        let open_high = BlockPos::new(15, 101, 3);
        let closed_low = BlockPos::new(16, 100, 3);
        let closed_high = BlockPos::new(16, 101, 3);
        let writes = vec![
            BlockWrite::try_new(
                ctx.read()
                    .observation(Dimension::OVERWORLD, open_low)
                    .unwrap(),
                DOOR_LOWER_FIRST + 1,
            )
            .unwrap(),
            BlockWrite::try_new(
                ctx.read()
                    .observation(Dimension::OVERWORLD, open_high)
                    .unwrap(),
                DOOR_UPPER,
            )
            .unwrap(),
            BlockWrite::try_new(
                ctx.read()
                    .observation(Dimension::OVERWORLD, closed_low)
                    .unwrap(),
                DOOR_LOWER_FIRST,
            )
            .unwrap(),
            BlockWrite::try_new(
                ctx.read()
                    .observation(Dimension::OVERWORLD, closed_high)
                    .unwrap(),
                DOOR_UPPER,
            )
            .unwrap(),
        ];
        ctx.transaction()
            .try_system(SystemRule::Fluid, writes)
            .unwrap();

        // Sparse-only fixture cell in an unloaded chunk.
        let sparse_pos = BlockPos::new(-1, 80, 0);
        let sparse_key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(-1, 0),
        };
        ctx.preload_block(BlockObservation::try_new(sparse_key, 3, 5, sparse_pos, 2).unwrap());

        let view = ctx.read();
        let mut reader = AuthorityRayReader::new(&view, Dimension::OVERWORLD);
        for pos in [
            BlockPos::new(14, 100, 3),
            open_low,
            open_high,
            closed_low,
            closed_high,
            BlockPos::new(17, 100, 3),
            sparse_pos,
            BlockPos::new(-2, 80, 0),
            BlockPos::new(32, 80, 0),
            BlockPos::new(0, -65, 0),
            BlockPos::new(0, -64, 0),
            BlockPos::new(0, 320, 0),
        ] {
            let expected = view.observation(Dimension::OVERWORLD, pos);
            assert_eq!(reader.observation(pos), expected, "pos {pos:?}");
            assert_eq!(
                reader.block(pos),
                expected.map(|o| o.block),
                "block pos {pos:?}"
            );
            let ready_expected = if (-64..320).contains(&pos.y())
                && view.ready_chunk(ChunkKey {
                    dimension: Dimension::OVERWORLD,
                    pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
                }) {
                expected.map(|o| o.block)
            } else {
                None
            };
            assert_eq!(reader.ready_block(pos), ready_expected, "ready {pos:?}");
            if let Some(obs) = expected {
                assert_eq!(
                    !reader
                        .block_shape(
                            pos,
                            obs.block,
                            engine::native::contracts::raycast::RayBlockMode::Outline
                        )
                        .is_empty(),
                    target_block(&view, Dimension::OVERWORLD, pos, obs.block),
                    "target {pos:?}"
                );
            }
        }
        assert_eq!(
            reader.block_shape(
                open_high,
                DOOR_UPPER,
                engine::native::contracts::raycast::RayBlockMode::Outline
            ),
            reader.block_shape(
                open_low,
                DOOR_LOWER_FIRST + 1,
                engine::native::contracts::raycast::RayBlockMode::Outline
            )
        );
        assert_eq!(
            reader.block_shape(
                closed_high,
                DOOR_UPPER,
                engine::native::contracts::raycast::RayBlockMode::Outline
            ),
            reader.block_shape(
                closed_low,
                DOOR_LOWER_FIRST,
                engine::native::contracts::raycast::RayBlockMode::Outline
            )
        );
        // DOOR_UPPER at y = -64 saturates below to y = -64 without panicking.
        assert!(
            !reader
                .block_shape(
                    BlockPos::new(0, -64, 0),
                    DOOR_UPPER,
                    engine::native::contracts::raycast::RayBlockMode::Outline
                )
                .is_empty()
        );
    }

    #[test]
    fn ray_reader_records_identical_observation_trace_and_overflow() {
        let mut authority = test_authority();
        let mut ctx = TickContext::harness_full(&mut authority);
        let mut generator = ChunkGenerator::try_new(12345, true).unwrap();
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, generator.generate(key).unwrap()).unwrap(),
        );
        let base_view = ctx.read();
        let view_trace = RefCell::new(ObservationTrace::default());
        let reader_trace = RefCell::new(ObservationTrace::default());
        let traced_view = base_view.with_observation_trace(&view_trace);
        let traced_reader_view = base_view.with_observation_trace(&reader_trace);
        let mut reader = AuthorityRayReader::new(&traced_reader_view, Dimension::OVERWORLD);

        for i in 0..515 {
            let pos = BlockPos::new(i % 16, 64 + (i / 256), (i / 16) % 16);
            assert_eq!(
                reader.observation(pos),
                traced_view.observation(Dimension::OVERWORLD, pos)
            );
        }
        assert_eq!(reader_trace.borrow().overflow, view_trace.borrow().overflow);
        assert!(reader_trace.borrow().overflow);
        assert_eq!(reader_trace.borrow().cells, view_trace.borrow().cells);
    }
}
