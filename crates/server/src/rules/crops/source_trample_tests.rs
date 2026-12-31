use super::*;
use crate::core::contracts::{
    ChunkKey, EnvironmentState, FixtureState, RuleEffect, RuleTunables, ServerLimits, SleepState,
    TickBudget, WorkState,
};
use crate::core::state::AuthorityState;
use crate::core::world::ReadyChunk;
use domain::{ChunkPos, Season, Weather, WorldState, WorldStateParts};
use storage::{Chunk, ContainerSnapshot, StorageKind};
fn source_trample_world() -> WorldState {
    WorldState::try_new(WorldStateParts {
        world_time_ticks: 0,
        day_phase_offset: 0,
        weather: Weather::Clear,
        season: Season::Spring,
        season_progress: 0,
        temperature: 0,
    })
    .unwrap()
}
fn source_trample_authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}
fn source_trample_context(a: &mut AuthorityState) -> TickContext<'_> {
    let f = FixtureState {
        runtime: vec![],
        actors: vec![],
        chunks: vec![],
        inventories: vec![],
        containers: vec![],
        work: WorkState::default(),
        sleep: SleepState {
            beds: vec![],
            day_phase_offset: 0,
            pending_offset: None,
        },
        projectiles: vec![],
        drops: vec![],
        world: source_trample_world(),
    };
    let mut c = TickContext::from_fixture(a, &f, TickBudget::full());
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: vec![],
            packed: vec![]
        };
        24
    ];
    for (pos, block) in [
        (BlockPos::ORIGIN, 36),
        (BlockPos::new(0, 1, 0), 44),
        (BlockPos::new(5, 0, 0), 35),
    ] {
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
        sections[section].packed[index / 4] |= u64::from(block as u16) << ((index % 4) * 15);
    }
    c.preload_ready_chunk(
        ReadyChunk::try_new(
            ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(0, 0),
            },
            1,
            1,
            Chunk {
                sections,
                biomes: storage::uniform_biome_sections(0),
                drops: std::iter::repeat_with(Default::default).take(32).collect(),
                furnaces: std::iter::repeat_with(Default::default).take(32).collect(),
                chests: std::iter::repeat_with(Default::default).take(16).collect(),
            },
        )
        .unwrap(),
    );
    c.stage(RuleEffect::Environment(EnvironmentState {
        seed: 7,
        next_tick: 0,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }))
    .unwrap();
    c
}
fn source_trample_cell(pos: BlockPos) -> TrampleCandidate {
    TrampleCandidate {
        cell: FootprintCell {
            dimension: Dimension::OVERWORLD,
            pos,
        },
        fall_distance: 2.0,
    }
}
fn source_trample_snapshot(c: &TickContext<'_>) -> String {
    format!("{:?}", c.snapshot_state(source_trample_world()))
}
#[test]
fn source_trample_captured_cells_use_fresh_transactions() {
    let mut a = source_trample_authority();
    let mut c = source_trample_context(&mut a);
    assert!(c.read().actors().is_empty());
    assert!(
        c.read()
            .runtime(ActorKey::Player(
                crate::core::contracts::SessionKey::from_raw(1).unwrap()
            ))
            .is_none()
    );
    let cells = [
        source_trample_cell(BlockPos::ORIGIN),
        source_trample_cell(BlockPos::ORIGIN),
        source_trample_cell(BlockPos::new(5, 0, 0)),
    ];
    let before = cells;
    assert_eq!(
        settle_captured_tramples(&cells, &mut c).unwrap(),
        PhaseReport {
            examined: 3,
            applied: 2,
            carried: 0,
            rejected: 0
        }
    );
    for pos in [BlockPos::ORIGIN, BlockPos::new(5, 0, 0)] {
        assert_eq!(c.read().block(Dimension::OVERWORLD, pos), Some(3));
    }
    assert_eq!(
        c.read().block(Dimension::OVERWORLD, BlockPos::new(0, 1, 0)),
        Some(0)
    );
    let drops = c
        .read()
        .drops(ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        })
        .iter()
        .map(|d| d.stack.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        drops,
        vec![
            ItemStack {
                components: None,
                item: 35,
                count: 1,
                durability: 0
            },
            ItemStack {
                components: None,
                item: 34,
                count: 1,
                durability: 0
            }
        ]
    );
    assert_eq!(cells, before);
}
#[test]
fn source_trample_refusal_and_silent_skips() {
    let mut a = source_trample_authority();
    let c = source_trample_context(&mut a);
    let env = c.read().environment().unwrap().clone();
    let f = c.snapshot_state(source_trample_world());
    drop(c);
    let mut c = TickContext::from_fixture(&mut a, &f, TickBudget::full());
    let cells = [source_trample_cell(BlockPos::ORIGIN)];
    let before = source_trample_snapshot(&c);
    let error = ServerError::InvalidInput {
        field: "environment",
    };
    assert_eq!(settle_captured_tramples(&cells, &mut c), Err(error));
    assert_eq!(settle_captured_tramples(&[], &mut c), Err(error));
    assert_eq!(source_trample_snapshot(&c), before);
    c.stage(RuleEffect::Environment(env)).unwrap();
    let before = source_trample_snapshot(&c);
    let oversized = [cells[0]; SOURCE_TRAMPLE_CAPACITY + 1];
    assert_eq!(
        settle_captured_tramples(&oversized, &mut c),
        Err(ServerError::Capacity {
            resource: Resource::TrampleCells,
            limit: SOURCE_TRAMPLE_CAPACITY,
            observed: SOURCE_TRAMPLE_CAPACITY + 1,
        })
    );
    assert_eq!(source_trample_snapshot(&c), before);
    let quiet = [
        source_trample_cell(BlockPos::new(32, 0, 0)),
        source_trample_cell(BlockPos::new(2, 0, 0)),
    ];
    let copy = quiet;
    assert_eq!(
        settle_captured_tramples(&quiet, &mut c).unwrap(),
        PhaseReport {
            examined: 2,
            applied: 0,
            carried: 0,
            rejected: 0
        }
    );
    assert_eq!(source_trample_snapshot(&c), before);
    assert_eq!(quiet, copy);
    assert_eq!(cells, [source_trample_cell(BlockPos::ORIGIN)]);
}
