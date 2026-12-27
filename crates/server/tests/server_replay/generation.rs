use std::collections::BTreeSet;

use domain::{BlockPos, ChunkPos, Dimension};
use engine::native::contracts::world::{WorldgenOp, WorldgenParams};
use engine::native::worldgen::NativeWorldgen;
use serde_json::Value;
use server::contracts::{ChunkKey, EnvironmentState, RuleEffect, RuleTunables, ServerLimits};
use server::core::companion_runner::TaskTimeoutMinutes;
use server::core::generation::ChunkGenerator;
use server::core::world::ReadyChunk;
use server::rules::fluids::{self as fluid_provider, FluidSchedule};
use server::runtime::tick_loop::TickStartup;
use server::state::{AuthorityState, TickContext};
use sha2::{Digest, Sha256};
use storage::{ChestSlot, Chunk, DropSlot, FurnaceSlot, checked_section};

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../../testdata/runtime-migration/server/worldgen-seeding.json"
    ))
    .expect("Go fixture")
}

fn header(params: &WorldgenParams) -> Vec<u8> {
    let mut bytes = b"MGW1".to_vec();
    bytes.extend(3u32.to_le_bytes());
    bytes.extend(params.seed().to_le_bytes());
    bytes.extend((-64i32).to_le_bytes());
    bytes.extend(320i32.to_le_bytes());
    for id in params.materials().as_slice() {
        bytes.extend(id.to_le_bytes());
    }
    bytes.extend(params.perm());
    bytes
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|value| format!("{value:02x}")).collect()
}

#[test]
fn seed42_header_matches_go() {
    let generator = ChunkGenerator::try_new(42, false).expect("generator");
    let params = generator.parameters(Dimension::OVERWORLD);
    let data = fixture();
    let expected = data["headers"]
        .as_array()
        .expect("headers")
        .iter()
        .find(|row| {
            row["seed"].as_i64() == Some(42)
                && row["dimension"].as_u64() == Some(0)
                && row["fluid"].as_bool() == Some(false)
        })
        .expect("seed42 header");
    assert_eq!(
        hex(&header(params)),
        expected["header_hex"].as_str().expect("header")
    );
}

#[test]
fn all_seed_dimension_fluid_headers_match_go() {
    let data = fixture();
    let rows = data["headers"].as_array().expect("headers");
    assert_eq!(rows.len(), 24);
    for row in rows {
        let seed = row["seed"].as_i64().expect("seed");
        let dimension = Dimension::new(row["dimension"].as_u64().expect("dimension") as u8)
            .expect("checked dimension");
        let generator = ChunkGenerator::try_new(seed, row["fluid"].as_bool().expect("fluid"))
            .expect("generator");
        let params = generator.parameters(dimension);
        assert_eq!(
            hex(&header(params)),
            row["header_hex"].as_str().expect("header"),
            "seed {seed}, dimension {dimension:?}"
        );
        assert_eq!(&params.perm()[..256], &params.perm()[256..]);
        let mut counts = [0u16; 256];
        for byte in &params.perm()[..256] {
            counts[usize::from(*byte)] += 1;
        }
        assert_eq!(counts, [1; 256]);
    }
}

fn key(dimension: Dimension, x: i32, z: i32) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(x, z),
    }
}

fn dense_hash(dense: &[u16]) -> String {
    let mut digest = Sha256::new();
    for value in dense {
        digest.update(value.to_le_bytes());
    }
    hex(&digest.finalize())
}

fn logical_dense(chunk: &Chunk) -> Vec<u16> {
    assert_eq!(chunk.sections.len(), 24);
    let mut dense = Vec::with_capacity(98_304);
    for raw in &chunk.sections {
        let checked = checked_section(raw).expect("checked generated section");
        for index in 0..4096 {
            dense.push(checked.block_at(index).expect("cell"));
        }
    }
    dense
}

fn compact_hash(chunk: &Chunk) -> String {
    let mut digest = Sha256::new();
    for section in &chunk.sections {
        digest.update([section.kind as u8, section.bits]);
        digest.update(section.single.to_le_bytes());
        digest.update((section.palette.len() as u32).to_le_bytes());
        digest.update((section.packed.len() as u32).to_le_bytes());
        for value in &section.palette {
            digest.update(value.to_le_bytes());
        }
        for value in &section.packed {
            digest.update(value.to_le_bytes());
        }
    }
    hex(&digest.finalize())
}

fn assert_depths_invariants(dense: &[u16]) {
    use domain::blocks::{AIR, BEDROCK, COAL_ORE, IRON_ORE, STONE};
    assert_eq!(dense.len(), 98_304);
    for lz in 0..16 {
        for lx in 0..16 {
            assert_eq!(dense[lz * 16 + lx], BEDROCK);
            for y in 127..320 {
                assert_eq!(dense[(y + 64) * 256 + lz * 16 + lx], BEDROCK);
            }
        }
    }
    let mut air = 0usize;
    let mut stone = 0usize;
    for &b in dense {
        assert!(
            matches!(b, AIR | STONE | BEDROCK | COAL_ORE | IRON_ORE),
            "unexpected depths block {b}"
        );
        air += usize::from(b == AIR);
        stone += usize::from(b == STONE);
    }
    assert!(air > 0 && stone > 0, "air={air} stone={stone}");
}

fn assert_overworld_invariants(dense: &[u16], fluid_enabled: bool) {
    use domain::blocks::{AIR, BEDROCK, BLOCK_ID_MAX, LAVA_SOURCE, STONE, WATER_SOURCE};
    assert_eq!(dense.len(), 98_304);
    for lz in 0..16 {
        for lx in 0..16 {
            assert_eq!(dense[lz * 16 + lx], BEDROCK);
        }
    }
    let mut underground_air = 0usize;
    let mut stone = 0usize;
    let mut deep_lava = 0usize;
    for y in -63..=40 {
        let layer = (y + 64) as usize * 256;
        for &b in &dense[layer..layer + 256] {
            if b == AIR {
                underground_air += 1;
            } else if b == STONE {
                stone += 1;
            } else if b == LAVA_SOURCE && y <= -55 {
                deep_lava += 1;
            }
        }
    }
    for &b in dense {
        assert!(b < BLOCK_ID_MAX, "unregistered overworld block {b}");
        if !fluid_enabled {
            assert_ne!(b, WATER_SOURCE, "dry overworld must not contain water");
            assert_ne!(b, LAVA_SOURCE, "dry overworld must not contain lava");
        }
    }
    assert!(
        stone > 0 && (underground_air > 0 || deep_lava > 0),
        "expected carved overworld underground: air={underground_air} stone={stone} lava={deep_lava}"
    );
}

#[test]
fn dense_and_compact_chunks_match_go_and_reuse_output() {
    let data = fixture();
    let rows = data["chunks"].as_array().expect("chunks");
    assert_eq!(rows.len(), 12);
    let mut native_dense = vec![0; 98_304];
    for row in rows {
        let seed = row["seed"].as_i64().expect("seed");
        let dimension = Dimension::new(row["dimension"].as_u64().expect("dimension") as u8)
            .expect("checked dimension");
        let x = row["position"][0].as_i64().expect("x") as i32;
        let z = row["position"][1].as_i64().expect("z") as i32;
        let fluid = row["fluid"].as_bool().expect("fluid");
        let mut generator = ChunkGenerator::try_new(seed, fluid).expect("generator");
        assert_eq!(
            NativeWorldgen
                .generate_chunk(generator.parameters(dimension), [x, z], &mut native_dense)
                .expect("native generation"),
            98_304
        );
        let chunk = generator
            .generate(key(dimension, x, z))
            .expect("compact generation");
        let dense = logical_dense(&chunk);
        assert_eq!(dense, native_dense);
        assert_eq!(
            compact_hash(&chunk),
            compact_hash(
                &generator
                    .generate(key(dimension, x, z))
                    .expect("repeat compact")
            )
        );
        if dimension == Dimension::OVERWORLD {
            assert_overworld_invariants(&dense, fluid);
            assert_ne!(
                dense_hash(&dense),
                row["dense_sha256"]
                    .as_str()
                    .expect("legacy solid overworld digest")
            );
        } else {
            assert_depths_invariants(&dense);
            assert_ne!(
                dense_hash(&dense),
                row["dense_sha256"].as_str().expect("legacy depths digest")
            );
        }
        assert_eq!(chunk.drops, vec![DropSlot::default(); 32]);
        assert_eq!(chunk.furnaces, vec![FurnaceSlot::default(); 32]);
        assert_eq!(chunk.chests, vec![ChestSlot::default(); 16]);
        assert_eq!(
            generator.generate(key(dimension, x, z)).expect("repeat"),
            chunk
        );
        let other = if dimension == Dimension::OVERWORLD {
            Dimension::DEPTHS
        } else {
            Dimension::OVERWORLD
        };
        generator
            .generate(key(other, x, z))
            .expect("alternate dimension");
        assert_eq!(
            generator
                .generate(key(dimension, x, z))
                .expect("after alternate"),
            chunk
        );
    }
}

#[test]
fn seed42_nonorigin_chunks_match_golden_hashes() {
    let golden = include_str!("../testdata/golden_seed42.txt");
    let mut generator = ChunkGenerator::try_new(42, false).expect("generator");
    let mut actual_lines = Vec::new();
    for line in golden.lines() {
        let (position, _) = line.split_once(' ').expect("golden row");
        let (x, z) = position
            .strip_prefix("chunk(")
            .expect("chunk")
            .strip_suffix(')')
            .expect("coordinates")
            .split_once(',')
            .expect("coordinate pair");
        let chunk = generator
            .generate(key(
                Dimension::OVERWORLD,
                x.parse().expect("x"),
                z.parse().expect("z"),
            ))
            .expect("generation");
        actual_lines.push(format!("{position} {}", dense_hash(&logical_dense(&chunk))));
    }
    assert_eq!(actual_lines.len(), 4);
    assert_eq!(actual_lines.join("\n"), golden.trim_end());
}

#[test]
fn fluid_and_dimension_change_actual_fixture_terrain() {
    let data = fixture();
    let rows = data["chunks"].as_array().expect("chunks");
    let oracle = |dimension: u64| {
        rows.iter()
            .find(|row| {
                row["seed"].as_i64() == Some(42) && row["dimension"].as_u64() == Some(dimension)
            })
            .expect("seed42 oracle")["dense_sha256"]
            .as_str()
            .expect("digest")
    };
    let mut dry = ChunkGenerator::try_new(42, false).expect("dry generator");
    let mut wet = ChunkGenerator::try_new(42, true).expect("wet generator");
    let overworld_dense = logical_dense(
        &dry.generate(key(Dimension::OVERWORLD, 0, 0))
            .expect("overworld"),
    );
    let overworld = dense_hash(&overworld_dense);
    assert_overworld_invariants(&overworld_dense, false);
    assert_ne!(overworld, oracle(0));

    let depths_chunk = wet.generate(key(Dimension::DEPTHS, 0, 0)).expect("depths");
    let depths_dense = logical_dense(&depths_chunk);
    let depths = dense_hash(&depths_dense);
    assert_depths_invariants(&depths_dense);
    assert_ne!(depths, oracle(1));
    assert_ne!(overworld, depths);
    let dry_depths = dense_hash(&logical_dense(
        &dry.generate(key(Dimension::DEPTHS, 0, 0))
            .expect("dry depths"),
    ));
    assert_eq!(dry_depths, depths);
    let wet_overworld_dense = logical_dense(
        &wet.generate(key(Dimension::OVERWORLD, 0, 0))
            .expect("wet overworld"),
    );
    assert_overworld_invariants(&wet_overworld_dense, true);
    let wet_overworld = dense_hash(&wet_overworld_dense);
    assert_ne!(wet_overworld, overworld);
    assert_ne!(wet_overworld, oracle(0));
}

#[test]
fn generated_overworld_cave_water_spring_flows_live_while_deep_lava_stays_intact() {
    use domain::blocks::{AIR, LAVA_SOURCE, WATER_SOURCE};

    let mut generator = ChunkGenerator::try_new(42, true).expect("wet generator");
    let mut chosen: Option<([i32; 2], BlockPos, BlockPos, Vec<BlockPos>)> = None;

    'search: for cz in -3..=3 {
        for cx in -3..=3 {
            let chunk = generator
                .generate(key(Dimension::OVERWORLD, cx, cz))
                .expect("chunk");
            let dense = logical_dense(&chunk);
            let at = |lx: i32, y: i32, lz: i32| dense[((y + 64) * 256 + lz * 16 + lx) as usize];

            let mut deep_lava = Vec::new();
            let mut spring: Option<(BlockPos, BlockPos)> = None;
            for y in -63..=50 {
                for lz in 1..15 {
                    for lx in 1..15 {
                        let b = at(lx, y, lz);
                        if y <= -55 && b == LAVA_SOURCE && deep_lava.len() < 32 {
                            deep_lava.push(BlockPos::new(cx * 16 + lx, y, cz * 16 + lz));
                        } else if spring.is_none() && (-28..=50).contains(&y) && b == WATER_SOURCE {
                            let is_solid =
                                |id: u16| id != AIR && id != WATER_SOURCE && id != LAVA_SOURCE;
                            if !is_solid(at(lx, y + 1, lz)) || !is_solid(at(lx, y - 1, lz)) {
                                continue;
                            }
                            let horiz = [(lx - 1, lz), (lx + 1, lz), (lx, lz - 1), (lx, lz + 1)];
                            let mut air_neighbor = None;
                            let mut solid_count = 0;
                            let mut air_count = 0;
                            for (nx, nz) in horiz {
                                let nb = at(nx, y, nz);
                                if nb == AIR {
                                    air_count += 1;
                                    air_neighbor = Some((nx, nz));
                                } else if is_solid(nb) {
                                    solid_count += 1;
                                }
                            }
                            if solid_count == 3
                                && air_count == 1
                                && let Some((ax, az)) = air_neighbor
                            {
                                spring = Some((
                                    BlockPos::new(cx * 16 + lx, y, cz * 16 + lz),
                                    BlockPos::new(cx * 16 + ax, y, cz * 16 + az),
                                ));
                            }
                        }
                    }
                }
            }
            if let Some((spring_pos, air_pos)) = spring
                && !deep_lava.is_empty()
            {
                chosen = Some(([cx, cz], spring_pos, air_pos, deep_lava));
                break 'search;
            }
        }
    }

    let ([cx, cz], spring_pos, air_pos, deep_lava) = chosen.expect(
        "expected generated Overworld chunk with both cave-wall water spring and deep lava",
    );

    let limits = ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits");
    let mut authority = AuthorityState::try_new(limits, 42).expect("authority");
    let budget = TickStartup::try_with_budget(TaskTimeoutMinutes::DEFAULT, 4096, 65_536, 1_048_576)
        .expect("budget")
        .budget();
    let mut schedule = FluidSchedule::new();
    let mut ctx = TickContext::harness(&mut authority, budget);
    ctx.stage(RuleEffect::Environment(EnvironmentState {
        seed: 42,
        next_tick: 0,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: domain::Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }))
    .expect("environment");

    let mut scope = BTreeSet::new();
    for (dx, dz) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
        let k = key(Dimension::OVERWORLD, cx + dx, cz + dz);
        let chunk = generator.generate(k).expect("neighbor chunk");
        ctx.preload_ready_chunk(ReadyChunk::try_new(k, 1, 1, chunk).expect("ready chunk"));
        scope.insert(k);
    }

    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, spring_pos),
        Some(WATER_SOURCE)
    );
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, air_pos), Some(AIR));

    let rescan = fluid_provider::rescan_active_chunks(&mut schedule, &mut ctx, &scope, 0, 5)
        .expect("rescan active overworld cave chunks");
    assert!(
        rescan.applied > 0,
        "rescan must schedule cave-wall water springs for live flow"
    );

    let mut flowed = false;
    for tick in 1..=20u64 {
        fluid_provider::update(&mut schedule, &mut ctx, tick, 5).expect("fluid update");
        if let Some(block) = ctx.read().block(Dimension::OVERWORLD, air_pos)
            && world::is_water(block)
            && block != WATER_SOURCE
        {
            flowed = true;
            break;
        }
    }
    assert!(
        flowed,
        "cave-wall water spring at {spring_pos:?} must flow into adjacent cave air {air_pos:?}, observed {:?}",
        ctx.read().block(Dimension::OVERWORLD, air_pos)
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, spring_pos),
        Some(WATER_SOURCE)
    );
    for lava_pos in deep_lava {
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, lava_pos),
            Some(LAVA_SOURCE),
            "deep lava at {lava_pos:?} must stay intact during water fluid ticks"
        );
    }
}
