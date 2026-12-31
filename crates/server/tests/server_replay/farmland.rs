use domain::{BlockPos, ChunkPos, Dimension, Weather};
use server::contracts::{
    ChunkKey, EnvironmentState, RuleEffect, RuleTunables, ServerLimits, TickBudget,
};
use server::core::world::ReadyChunk;
use server::rules::random_blocks;
use server::state::{AuthorityState, TickContext};
use storage::{Chunk, ContainerSnapshot, StorageKind};

const DIRT: u16 = 3;
const WATER_SOURCE: u16 = 27;
const FARMLAND_DRY: u16 = 35;
const FARMLAND_WET: u16 = 36;
const WHEAT_STAGE_0: u16 = 37;
const STONE: u16 = 2;

fn key() -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    }
}

fn chunk(cells: &[(BlockPos, u16)]) -> Chunk {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: vec![],
            packed: vec![],
        };
        24
    ];
    for (pos, block) in cells {
        let section = ((pos.y() + 64) / 16) as usize;
        if sections[section].kind == StorageKind::Single {
            sections[section] = ContainerSnapshot {
                kind: StorageKind::Direct,
                bits: 15,
                single: 0,
                palette: vec![],
                packed: vec![0; 1024],
            };
        }
        let index = (((pos.y() + 64) % 16) * 256 + (pos.z() & 15) * 16 + (pos.x() & 15)) as usize;
        sections[section].packed[index / 4] |= u64::from(*block) << ((index % 4) * 15);
    }
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        furnaces: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        chests: std::iter::repeat_with(|| Default::default())
            .take(16)
            .collect(),
    }
}

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap()
}

fn env(tick: u64, weather: Weather, season_offset: u32) -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: tick,
        world_time: 6_000,
        day_phase_offset: 0,
        season_offset,
        weather,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn sampled_pos(tick: u64, section: u8) -> BlockPos {
    let idx = random_blocks::sample_cells(7, tick, key(), section, 1).unwrap()[0];
    BlockPos::new(
        i32::from(idx & 15),
        -64 + i32::from(section) * 16 + i32::from(idx >> 8),
        i32::from((idx >> 4) & 15),
    )
}

fn run_one(cells: &[(BlockPos, u16)], environment: EnvironmentState, target: BlockPos) -> u16 {
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    ctx.preload_ready_chunk(ReadyChunk::try_new(key(), 1, 1, chunk(cells)).unwrap());
    ctx.stage(RuleEffect::Environment(environment)).unwrap();
    random_blocks::advance(&mut ctx, &[key()]).unwrap();
    ctx.read().block(Dimension::OVERWORLD, target).unwrap()
}

#[test]
fn farmland_hydrates_from_water_within_four_blocks_and_layer_above() {
    let (tick, pos) = (0..256)
        .find_map(|t| {
            let p = sampled_pos(t, 8);
            ((4..12).contains(&p.x()) && (4..12).contains(&p.z())).then_some((t, p))
        })
        .unwrap();
    let edge_water = BlockPos::new(pos.x() + 4, pos.y() + 1, pos.z() - 4);
    let far_water = BlockPos::new(pos.x() + 5, pos.y(), pos.z());
    assert_eq!(
        run_one(
            &[(pos, FARMLAND_DRY), (edge_water, WATER_SOURCE)],
            env(tick, Weather::Clear, 66_000),
            pos
        ),
        FARMLAND_WET
    );
    assert_eq!(
        run_one(
            &[(pos, FARMLAND_DRY), (far_water, WATER_SOURCE)],
            env(tick, Weather::Clear, 66_000),
            pos
        ),
        DIRT
    );
}

#[test]
fn farmland_hydrates_in_warm_rain_only_when_sky_exposed() {
    const WARM_SEASON_OFFSET: u32 = 66_000;
    const WINTER_SEASON_OFFSET: u32 = 216_000;
    let tick = 1;
    let pos = sampled_pos(tick, 8);
    let roof = BlockPos::new(pos.x(), pos.y() + 2, pos.z());
    assert_eq!(
        run_one(
            &[(pos, FARMLAND_DRY)],
            env(tick, Weather::Rain, WARM_SEASON_OFFSET),
            pos
        ),
        FARMLAND_WET
    );
    assert_eq!(
        run_one(
            &[(pos, FARMLAND_DRY), (roof, STONE)],
            env(tick, Weather::Rain, WARM_SEASON_OFFSET),
            pos
        ),
        DIRT
    );
    assert_eq!(
        run_one(
            &[(pos, FARMLAND_DRY)],
            env(tick, Weather::Rain, WINTER_SEASON_OFFSET),
            pos
        ),
        DIRT
    );
}

#[test]
fn wet_farmland_dries_first_then_bare_dry_reverts_while_crop_holds() {
    let tick = 1;
    let pos = sampled_pos(tick, 8);
    let above = BlockPos::new(pos.x(), pos.y() + 1, pos.z());
    assert_eq!(
        run_one(
            &[(pos, FARMLAND_WET)],
            env(tick, Weather::Clear, 66_000),
            pos
        ),
        FARMLAND_DRY
    );
    assert_eq!(
        run_one(
            &[(pos, FARMLAND_DRY)],
            env(tick, Weather::Clear, 66_000),
            pos
        ),
        DIRT
    );
    assert_eq!(
        run_one(
            &[(pos, FARMLAND_DRY), (above, WHEAT_STAGE_0)],
            env(tick, Weather::Clear, 66_000),
            pos
        ),
        FARMLAND_DRY
    );
}

#[test]
fn dry_biomes_never_hydrate_farmland_during_warm_rain() {
    const WARM_SEASON_OFFSET: u32 = 66_000;
    let tick = 1;
    let pos = sampled_pos(tick, 8);
    let run_biome = |biome: domain::BiomeId| {
        let mut c = chunk(&[(pos, FARMLAND_DRY)]);
        c.biomes = storage::uniform_biome_sections(biome.get());
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.preload_ready_chunk(ReadyChunk::try_new(key(), 1, 1, c).unwrap());
        ctx.stage(RuleEffect::Environment(env(
            tick,
            Weather::Rain,
            WARM_SEASON_OFFSET,
        )))
        .unwrap();
        random_blocks::advance(&mut ctx, &[key()]).unwrap();
        ctx.read().block(Dimension::OVERWORLD, pos).unwrap()
    };

    assert_eq!(run_biome(domain::BiomeId::PLAINS), FARMLAND_WET);
    assert_eq!(run_biome(domain::BiomeId::DESERT), DIRT);
    assert_eq!(run_biome(domain::BiomeId::DEPTHS), DIRT);
}
