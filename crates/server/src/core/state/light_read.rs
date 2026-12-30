use super::*;

impl AuthorityReadView<'_> {
    /// Persistent skylight level (`0..=15`) at `pos`, or `0` when unavailable or
    /// in a skylight-free dimension.
    pub fn sky_light(&self, dimension: Dimension, pos: domain::BlockPos) -> u8 {
        if !self.available(block_key(dimension, pos)) {
            return 0;
        }
        self.light.sky_light(dimension, pos)
    }

    /// Persistent block-light level (`0..=15`) at `pos`, or `0` when unavailable.
    pub fn block_light(&self, dimension: Dimension, pos: domain::BlockPos) -> u8 {
        if !self.available(block_key(dimension, pos)) {
            return 0;
        }
        self.light.block_light(dimension, pos)
    }

    /// Reports whether `pos` has an unobstructed vertical line to open skylight.
    pub fn can_see_sky(&self, dimension: Dimension, pos: domain::BlockPos) -> bool {
        let key = block_key(dimension, pos);
        if !self.available(key) {
            return false;
        }
        if self.ready.contains_key(&key) {
            return self.light.can_see_sky(dimension, pos);
        }
        if !dimension.facts().skylight().has_skylight()
            || !(domain::MIN_Y..domain::MAX_Y).contains(&pos.y())
            || self.blocks.chunk(key).is_none()
        {
            return false;
        }
        (pos.y()..domain::MAX_Y).all(|y| {
            self.blocks
                .get(&(key, domain::BlockPos::new(pos.x(), y, pos.z())))
                .is_some_and(|obs| !world::blocks_direct_sky(obs.block))
        })
    }
}

impl TickContext<'_> {
    pub(super) fn flush_pending_light_edits(&mut self) {
        if self.pending_light_edits.is_empty() {
            return;
        }
        let edits = std::mem::take(&mut self.pending_light_edits);
        if edits.len() == 1 {
            let (dim, pos) = edits[0];
            self.light.on_blocks_changed(
                &self.ready,
                dim,
                &[pos],
                &mut self.authority.light_scratch,
            );
            return;
        }
        let first_dim = edits[0].0;
        if edits.iter().all(|(dim, _)| *dim == first_dim) {
            let positions: Vec<[i32; 3]> = edits.into_iter().map(|(_, pos)| pos).collect();
            self.light.on_blocks_changed(
                &self.ready,
                first_dim,
                &positions,
                &mut self.authority.light_scratch,
            );
            return;
        }
        let mut by_dim: BTreeMap<Dimension, Vec<[i32; 3]>> = BTreeMap::new();
        for (dim, pos) in edits {
            by_dim.entry(dim).or_default().push(pos);
        }
        for (dim, positions) in by_dim {
            self.light.on_blocks_changed(
                &self.ready,
                dim,
                &positions,
                &mut self.authority.light_scratch,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::blocks::{AIR, DIRT, SEA_LANTERN, STONE};
    use storage::{Chunk, ContainerSnapshot, StorageKind};

    #[test]
    fn compound_rollback_truncates_pending_light_edits_and_leaves_light_field_untouched() {
        let mut authority = AuthorityState::try_new(
            ServerLimits::try_new(8, 512, 64, 16, 16, 1_048_576).expect("limits"),
            12345,
        )
        .expect("authority");
        let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        };
        let empty = Chunk {
            sections: vec![
                ContainerSnapshot {
                    kind: StorageKind::Single,
                    bits: 0,
                    single: AIR,
                    palette: vec![],
                    packed: vec![],
                };
                24
            ],
            biomes: storage::uniform_biome_sections(0),
            drops: vec![Default::default(); 32],
            furnaces: vec![Default::default(); 32],
            chests: vec![Default::default(); 16],
        };
        let mut ready = ReadyChunk::try_new(key, 1, 1, empty).expect("ready");
        for x in 0..16 {
            for z in 0..16 {
                ready.set_block(BlockPos::new(x, 68, z), STONE);
                ready.set_height(x, z, 68);
            }
        }
        ctx.preload_ready_chunk(ready);

        let lamp_pos = BlockPos::new(8, 64, 8);
        let roof_pos = BlockPos::new(8, 68, 8);
        assert_eq!(ctx.read().block_light(Dimension::OVERWORLD, lamp_pos), 0);
        assert_eq!(ctx.read().sky_light(Dimension::OVERWORLD, lamp_pos), 0);
        assert!(!ctx.read().can_see_sky(Dimension::OVERWORLD, lamp_pos));

        let lamp_obs = ctx
            .read()
            .observation(Dimension::OVERWORLD, lamp_pos)
            .expect("lamp obs");
        let roof_obs = ctx
            .read()
            .observation(Dimension::OVERWORLD, roof_pos)
            .expect("roof obs");
        let compound = RuleEffect::Compound(vec![
            RuleEffect::Blocks(BlockTxn::system(
                SystemRule::Support,
                ctx.read().tick(),
                vec![
                    BlockWrite::try_new(lamp_obs, SEA_LANTERN).expect("lamp write"),
                    BlockWrite::try_new(roof_obs, AIR).expect("roof write"),
                ],
            )),
            RuleEffect::Projectile {
                before: None,
                after: None,
            },
        ]);
        assert_eq!(
            ctx.apply_effect(compound),
            Err(RuleReject::Wire(RejectReason::InvalidInput))
        );

        assert_eq!(ctx.read().block(Dimension::OVERWORLD, lamp_pos), Some(AIR));
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, roof_pos),
            Some(STONE)
        );
        assert_eq!(ctx.read().block_light(Dimension::OVERWORLD, lamp_pos), 0);
        assert_eq!(
            ctx.read()
                .block_light(Dimension::OVERWORLD, BlockPos::new(9, 64, 8)),
            0
        );
        assert_eq!(ctx.read().sky_light(Dimension::OVERWORLD, lamp_pos), 0);
        assert!(!ctx.read().can_see_sky(Dimension::OVERWORLD, lamp_pos));

        let roof_corner = ctx
            .read()
            .observation(Dimension::OVERWORLD, BlockPos::new(2, 68, 2))
            .expect("corner obs");
        ctx.apply_effect(RuleEffect::Blocks(BlockTxn::system(
            SystemRule::Support,
            ctx.read().tick(),
            vec![BlockWrite::try_new(roof_corner, DIRT).expect("dirt write")],
        )))
        .expect("valid write");
        assert_eq!(ctx.read().block_light(Dimension::OVERWORLD, lamp_pos), 0);
        assert_eq!(ctx.read().sky_light(Dimension::OVERWORLD, lamp_pos), 0);
    }
}
