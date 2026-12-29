use domain::blocks::{AIR, GLASS, LEAVES, LIGHT_BLOCK, STONE, TORCH_STANDING, WATER_SOURCE};
use domain::{BlockPos, ChunkPos, Dimension};
use storage::{Chunk, ContainerSnapshot, StorageKind};
use world::mob_rules::{block_emission, block_light_attenuation, is_block_opaque};

use super::*;
use crate::core::contracts::{
    BlockWrite, ChunkKey, RuleEffect, ServerLimits, SystemRule, TickBudget,
};
use crate::core::state::{AuthorityState, TickContext};
use crate::core::world::ReadyChunk;

fn test_authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 512, 64, 16, 16, 1_048_576).expect("limits"),
        12345,
    )
    .expect("authority")
}

fn empty_chunk() -> Chunk {
    Chunk {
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
    }
}

fn preload_chunks(
    ctx: &mut TickContext<'_>,
    dimension: Dimension,
    min_c: i32,
    max_c: i32,
    mut paint: impl FnMut(&mut ReadyChunk),
) {
    for cz in min_c..=max_c {
        for cx in min_c..=max_c {
            let key = ChunkKey {
                dimension,
                pos: ChunkPos::new(cx, cz),
            };
            let mut ready = ReadyChunk::try_new(key, 1, 1, empty_chunk()).expect("ready");
            paint(&mut ready);
            ctx.preload_ready_chunk(ready);
        }
    }
}

fn set_if_in_chunk(chunk: &mut ReadyChunk, pos: BlockPos, block: u16) {
    if pos.x() >> 4 == chunk.key.pos.x() && pos.z() >> 4 == chunk.key.pos.z() {
        chunk.set_block(pos, block);
        if block != AIR && pos.y() > chunk.height(pos.x(), pos.z()) {
            chunk.set_height(pos.x(), pos.z(), pos.y());
        }
    }
}

fn reference_block_light(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    center: BlockPos,
) -> u8 {
    let side = LIGHT_SIDE as i32;
    let base_x = center.x() - LIGHT_RADIUS;
    let base_y = center.y() - LIGHT_RADIUS;
    let base_z = center.z() - LIGHT_RADIUS;
    let idx = |rx: i32, ry: i32, rz: i32| ((rx * side + ry) * side + rz) as usize;
    let mut levels = vec![0u8; LIGHT_CELLS];

    for rx in 0..side {
        for ry in 0..side {
            for rz in 0..side {
                let pos = BlockPos::new(base_x + rx, base_y + ry, base_z + rz);
                if let Some(block) = view.block(dimension, pos) {
                    let emission = block_emission(block);
                    if emission > 0 {
                        levels[idx(rx, ry, rz)] = emission;
                    }
                }
            }
        }
    }
    for level in (1..=LIGHT_MAX_LEVEL).rev() {
        for index in 0..levels.len() {
            if levels[index] != level || level <= 1 {
                continue;
            }
            let rz = index as i32 % side;
            let ry = (index as i32 / side) % side;
            let rx = index as i32 / (side * side);
            for (dx, dy, dz) in [
                (-1, 0, 0),
                (1, 0, 0),
                (0, -1, 0),
                (0, 1, 0),
                (0, 0, -1),
                (0, 0, 1),
            ] {
                let (nx, ny, nz) = (rx + dx, ry + dy, rz + dz);
                if !(0..side).contains(&nx) || !(0..side).contains(&ny) || !(0..side).contains(&nz)
                {
                    continue;
                }
                let Some(block) = view.block(
                    dimension,
                    BlockPos::new(base_x + nx, base_y + ny, base_z + nz),
                ) else {
                    continue;
                };
                if is_block_opaque(block) {
                    continue;
                }
                let candidate = i32::from(level) - 1 - i32::from(block_light_attenuation(block));
                if candidate <= 0 {
                    continue;
                }
                let n = idx(nx, ny, nz);
                if levels[n] < candidate as u8 {
                    levels[n] = candidate as u8;
                }
            }
        }
    }
    levels[idx(LIGHT_RADIUS, LIGHT_RADIUS, LIGHT_RADIUS)]
}

#[test]
fn can_see_sky_prunes_via_heightmap_and_distinguishes_glass_leaves_water_and_staged_writes() {
    let mut authority = test_authority();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    preload_chunks(&mut ctx, Dimension::OVERWORLD, 0, 0, |chunk| {
        set_if_in_chunk(chunk, BlockPos::new(1, 64, 1), STONE);
        set_if_in_chunk(chunk, BlockPos::new(2, 70, 2), GLASS);
        set_if_in_chunk(chunk, BlockPos::new(3, 70, 3), LEAVES);
        set_if_in_chunk(chunk, BlockPos::new(4, 70, 4), WATER_SOURCE);
    });

    let view = ctx.read();
    assert!(can_see_sky(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(0, 64, 0)
    ));
    assert!(can_see_sky(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(1, 65, 1)
    ));
    assert!(!can_see_sky(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(1, 64, 1)
    ));
    assert!(!can_see_sky(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(1, 63, 1)
    ));
    assert!(can_see_sky(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(2, 65, 2)
    ));
    assert!(!can_see_sky(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(3, 65, 3)
    ));
    assert!(!can_see_sky(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(4, 65, 4)
    ));
    assert!(!can_see_sky(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(32, 65, 32)
    ));
    assert!(!can_see_sky(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(0, -65, 0)
    ));

    let roof = BlockPos::new(0, 72, 0);
    let obs = ctx
        .read()
        .observation(Dimension::OVERWORLD, roof)
        .expect("obs");
    let txn = crate::core::contracts::BlockTxn::system(
        SystemRule::Support,
        ctx.read().tick(),
        vec![BlockWrite::try_new(obs, STONE).expect("write")],
    );
    ctx.stage(RuleEffect::Blocks(txn)).expect("stage roof");
    assert!(!can_see_sky(
        &ctx.read(),
        Dimension::OVERWORLD,
        BlockPos::new(0, 64, 0)
    ));
    assert!(can_see_sky(
        &ctx.read(),
        Dimension::OVERWORLD,
        BlockPos::new(0, 73, 0)
    ));
}

#[test]
fn local_block_light_matches_reference_across_emitters_glass_water_walls_and_fast_path() {
    let mut authority = test_authority();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    let mut scratch = MobLightScratch::new();

    preload_chunks(&mut ctx, Dimension::OVERWORLD, -1, 1, |_| {});
    assert_eq!(
        local_block_light(
            &ctx.read(),
            Dimension::OVERWORLD,
            BlockPos::new(0, 64, 0),
            &mut scratch
        )
        .expect("empty light"),
        0
    );

    let mut authority = test_authority();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    preload_chunks(&mut ctx, Dimension::OVERWORLD, -1, 1, |chunk| {
        set_if_in_chunk(chunk, BlockPos::new(0, 64, 0), TORCH_STANDING);
        set_if_in_chunk(chunk, BlockPos::new(1, 64, 0), GLASS);
        set_if_in_chunk(chunk, BlockPos::new(-1, 64, 0), WATER_SOURCE);
        set_if_in_chunk(chunk, BlockPos::new(-2, 64, 0), WATER_SOURCE);
        for y in 62..=66 {
            for z in -2..=2 {
                set_if_in_chunk(chunk, BlockPos::new(0, y, 2), STONE);
                set_if_in_chunk(chunk, BlockPos::new(z, y, 2), STONE);
            }
        }
        set_if_in_chunk(chunk, BlockPos::new(14, 64, 14), LIGHT_BLOCK);
    });

    let view = ctx.read();
    let probes = [
        BlockPos::new(0, 64, 0),
        BlockPos::new(1, 64, 0),
        BlockPos::new(2, 64, 0),
        BlockPos::new(-1, 64, 0),
        BlockPos::new(-2, 64, 0),
        BlockPos::new(-3, 64, 0),
        BlockPos::new(0, 64, 2),
        BlockPos::new(0, 64, 3),
        BlockPos::new(14, 64, 14),
        BlockPos::new(0, 64, 14),
        BlockPos::new(10, 64, 14),
    ];
    for pos in probes {
        let got = local_block_light(&view, Dimension::OVERWORLD, pos, &mut scratch).expect("light");
        let want = reference_block_light(&view, Dimension::OVERWORLD, pos);
        assert_eq!(got, want, "parity mismatch at {pos:?}");
    }
    assert_eq!(
        local_block_light(
            &view,
            Dimension::OVERWORLD,
            BlockPos::new(0, 64, 0),
            &mut scratch
        )
        .unwrap(),
        14
    );
    assert_eq!(
        local_block_light(
            &view,
            Dimension::OVERWORLD,
            BlockPos::new(1, 64, 0),
            &mut scratch
        )
        .unwrap(),
        13
    );
    assert_eq!(
        local_block_light(
            &view,
            Dimension::OVERWORLD,
            BlockPos::new(-1, 64, 0),
            &mut scratch
        )
        .unwrap(),
        12
    );
    assert_eq!(
        local_block_light(
            &view,
            Dimension::OVERWORLD,
            BlockPos::new(14, 64, 14),
            &mut scratch
        )
        .unwrap(),
        15
    );
    assert_eq!(
        local_block_light(
            &view,
            Dimension::OVERWORLD,
            BlockPos::new(0, 64, 14),
            &mut scratch
        )
        .unwrap(),
        1
    );
    assert_eq!(
        local_block_light(
            &view,
            Dimension::OVERWORLD,
            BlockPos::new(0, 64, 2),
            &mut scratch
        )
        .unwrap(),
        0
    );
}

#[test]
fn local_sky_light_covers_open_sky_sealed_room_cave_mouth_and_canopies() {
    let mut scratch = MobLightScratch::new();

    let mut authority = test_authority();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    preload_chunks(&mut ctx, Dimension::OVERWORLD, -1, 1, |chunk| {
        for x in -15..=15 {
            for z in -15..=15 {
                set_if_in_chunk(chunk, BlockPos::new(x, 63, z), STONE);
                set_if_in_chunk(chunk, BlockPos::new(x, 68, z), GLASS);
            }
        }
    });
    assert_eq!(
        local_sky_light(
            &ctx.read(),
            Dimension::OVERWORLD,
            BlockPos::new(0, 64, 0),
            &mut scratch
        )
        .unwrap(),
        15
    );

    let mut authority = test_authority();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    preload_chunks(&mut ctx, Dimension::OVERWORLD, -1, 1, |chunk| {
        for x in -16..=15 {
            for z in -16..=15 {
                set_if_in_chunk(chunk, BlockPos::new(x, 68, z), STONE);
            }
        }
    });
    assert_eq!(
        local_sky_light(
            &ctx.read(),
            Dimension::OVERWORLD,
            BlockPos::new(0, 64, 0),
            &mut scratch
        )
        .unwrap(),
        0
    );

    let mut authority = test_authority();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    preload_chunks(&mut ctx, Dimension::OVERWORLD, -1, 1, |chunk| {
        for x in 0..=31 {
            for z in -16..=31 {
                set_if_in_chunk(chunk, BlockPos::new(x, 68, z), STONE);
            }
        }
    });
    let view = ctx.read();
    assert_eq!(
        local_sky_light(
            &view,
            Dimension::OVERWORLD,
            BlockPos::new(-1, 64, 0),
            &mut scratch
        )
        .unwrap(),
        15
    );
    for depth in 0..=14 {
        let got = local_sky_light(
            &view,
            Dimension::OVERWORLD,
            BlockPos::new(depth, 64, 0),
            &mut scratch,
        )
        .unwrap();
        assert_eq!(got, 14 - depth as u8, "cave depth {depth}");
    }

    let mut authority = test_authority();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    preload_chunks(&mut ctx, Dimension::OVERWORLD, -1, 1, |chunk| {
        for x in -16..=15 {
            for z in -16..=15 {
                set_if_in_chunk(chunk, BlockPos::new(x, 68, z), LEAVES);
            }
        }
    });
    let view = ctx.read();
    let in_leaves = local_sky_light(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(0, 68, 0),
        &mut scratch,
    )
    .unwrap();
    let under_leaves = local_sky_light(
        &view,
        Dimension::OVERWORLD,
        BlockPos::new(0, 67, 0),
        &mut scratch,
    )
    .unwrap();
    assert_eq!(in_leaves, 14);
    assert_eq!(under_leaves, 13);
    assert!(under_leaves < 15);

    assert_eq!(
        local_block_light(
            &view,
            Dimension::OVERWORLD,
            BlockPos::new(0, 67, 0),
            &mut scratch
        )
        .unwrap(),
        0
    );
}

#[test]
fn depths_open_column_has_no_skylight_or_sky_light() {
    let mut authority = test_authority();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    let mut scratch = MobLightScratch::new();
    for dimension in [Dimension::OVERWORLD, Dimension::DEPTHS] {
        preload_chunks(&mut ctx, dimension, 0, 0, |chunk| {
            set_if_in_chunk(chunk, BlockPos::new(1, 63, 1), STONE);
        });
    }
    let view = ctx.read();
    let open = BlockPos::new(1, 64, 1);
    assert!(can_see_sky(&view, Dimension::OVERWORLD, open));
    assert_eq!(
        local_sky_light(&view, Dimension::OVERWORLD, open, &mut scratch).unwrap(),
        15
    );
    assert!(!can_see_sky(&view, Dimension::DEPTHS, open));
    assert_eq!(
        local_sky_light(&view, Dimension::DEPTHS, open, &mut scratch).unwrap(),
        0
    );
}

#[test]
fn lava_source_and_flowing_emit_level_15_block_light_on_server() {
    let mut authority = test_authority();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    let mut scratch = MobLightScratch::new();
    preload_chunks(&mut ctx, Dimension::OVERWORLD, -1, 1, |chunk| {
        set_if_in_chunk(chunk, BlockPos::new(0, 64, 0), domain::blocks::LAVA_SOURCE);
        set_if_in_chunk(chunk, BlockPos::new(0, 84, 0), domain::blocks::LAVA_FALLING);
    });
    let view = ctx.read();
    for y in [64, 84] {
        assert_eq!(
            local_block_light(
                &view,
                Dimension::OVERWORLD,
                BlockPos::new(0, y, 0),
                &mut scratch
            )
            .unwrap(),
            15
        );
        assert_eq!(
            local_block_light(
                &view,
                Dimension::OVERWORLD,
                BlockPos::new(1, y, 0),
                &mut scratch
            )
            .unwrap(),
            14
        );
        assert_eq!(
            local_block_light(
                &view,
                Dimension::OVERWORLD,
                BlockPos::new(14, y, 0),
                &mut scratch
            )
            .unwrap(),
            1
        );
    }
}
