use super::*;
use mornlea_server::core::companion_runner::TaskTimeoutMinutes;
use mornlea_server::runtime::tick_loop::TickStartup;

fn startup(
    updates: usize,
    rescans: usize,
) -> Result<TickStartup, mornlea_server::contracts::ServerError> {
    TickStartup::try_with_budget(
        TaskTimeoutMinutes::DEFAULT,
        4096,
        updates,
        rescans,
        65_536,
        65_536,
    )
}

fn configured_budget(rescans: usize) -> TickBudget {
    startup(65_536, rescans)
        .expect("configured budget")
        .budget()
}

#[test]
fn configured_limits_match_go_fluid_tunables() {
    let max = configured_budget(1_048_576);
    assert_eq!(max.fluid_updates_per_dimension(), 65_536);
    assert_eq!(max.fluid_rescan_target_per_dimension(), 1_048_576);

    assert!(TickBudget::try_new(4096, 513, 1, 64, 64).is_err());
    assert!(TickBudget::try_new(4096, 512, 65_537, 64, 64).is_err());
    assert!(startup(65_537, 1).is_err());
    assert!(startup(1, 1_048_577).is_err());
}

#[test]
fn reducer_accepts_the_checked_configured_budget() {
    let mut authority = authority();
    let publication = authority
        .advance_tick(configured_budget(1_048_576))
        .expect("configured budget reaches the reducer");
    assert_eq!(publication.tick, 0);
}

#[test]
fn configured_tick_merges_writes_across_native_batches_from_one_snapshot() {
    use mornlea_domain::PlayerId;
    use mornlea_protocol::{LoginStart, admit_login};
    use mornlea_server::contracts::TransportKind;

    let mut authority = authority();
    let player =
        PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let start = LoginStart::new(player, "Ada", 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    let session = authority
        .prepare(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap();
    authority.install(session, None).unwrap();
    authority.activate(session).unwrap();

    let dimension = Dimension::OVERWORLD;
    // A layer of sources keeps the 4,095 flowing cells below it stable.
    // In Y, Z, X order the source at (1, 16, 1) ends the first batch.
    let mut cells = Vec::new();
    for i in 0..4095 {
        cells.push((BlockPos::new(i % 16, i / 256 - 64, i / 16 % 16), LEVEL_1));
    }
    cells.push((BlockPos::new(15, -49, 15), STONE));
    for i in 0..256 {
        cells.push((BlockPos::new(i % 16, -48, i / 16), SOURCE));
    }
    let target = BlockPos::new(2, 16, 1);
    cells.extend([
        (BlockPos::new(1, 16, 1), SOURCE),
        (target, SOURCE + 3),
        (BlockPos::new(3, 16, 1), LEVEL_1),
        (BlockPos::new(4, 16, 1), SOURCE),
    ]);
    for x in 1..=4 {
        cells.push((BlockPos::new(x, 15, 1), STONE));
    }
    let mut ctx = TickContext::harness_full(&mut authority);
    ctx.preload_ready_chunk(ready_chunk(dimension, &cells));
    let residents = ctx.resident_snapshot();
    drop(ctx);
    authority.commit_residents(residents);

    let budget = startup(8192, 65_536).unwrap().budget();
    for _ in 0..RuleTunables::source_defaults().fluid_delay() {
        let tick = authority.advance_tick(budget).unwrap();
        assert!(tick.counters.fluid_by_dimension.is_empty());
    }
    assert_eq!(authority.fluid_schedule().pending_fluid(dimension), 4099);
    let tick = authority.advance_tick(budget).expect("both batches settle");
    assert_eq!(tick.counters.fluid_by_dimension, [(dimension, 4099)]);
    // The source beats the second batch's level-2 write. The target must
    // still spread from its original level 3 during this same tick.
    let ctx = TickContext::restage_full(&mut authority);
    assert_eq!(ctx.read().block(dimension, target), Some(LEVEL_1));
    assert_eq!(
        ctx.read().block(dimension, BlockPos::new(2, 16, 2)),
        Some(SOURCE + 4)
    );
}

#[test]
fn newly_active_chunk_scans_all_sections_once() {
    let mut authority = authority();
    let mut schedule = FluidSchedule::new();
    let key = chunk_key(Dimension::OVERWORLD, BlockPos::new(2, 4, 3));
    let scope = BTreeSet::from([key]);
    let mut ctx = TickContext::harness(&mut authority, configured_budget(1_048_576));
    stage_environment(&mut ctx);
    ctx.preload_ready_chunk(ready_chunk(
        key.dimension,
        &[
            (BlockPos::new(2, 4, 3), SOURCE),
            (BlockPos::new(2, 3, 3), AIR),
        ],
    ));

    let report = provider::rescan_active_chunks(&mut schedule, &mut ctx, &scope, 0, 5)
        .expect("whole chunk rescan");
    assert_eq!(
        report,
        PhaseReport {
            examined: 24,
            applied: 1,
            carried: 0,
            rejected: 0,
        }
    );
    assert_eq!(schedule.pending_rescans(), 0);
    assert_eq!(schedule.pending_fluid(Dimension::OVERWORLD), 1);
    assert_eq!(ctx.spent_rescan(Dimension::OVERWORLD), 4096 + 23);

    let report = provider::rescan_active_chunks(&mut schedule, &mut ctx, &scope, 1, 5)
        .expect("already active chunk");
    assert_eq!(report, zero_report());
    assert_eq!(schedule.pending_rescans(), 0);
}

#[test]
fn scope_exit_discards_carry_and_reentry_rescans_from_bottom() {
    let mut authority = authority();
    let mut schedule = FluidSchedule::new();
    let key = chunk_key(Dimension::OVERWORLD, BlockPos::new(2, 4, 3));
    let active = BTreeSet::from([key]);
    let mut ctx = TickContext::harness(&mut authority, configured_budget(0));
    stage_environment(&mut ctx);
    ctx.preload_ready_chunk(ready_chunk(
        key.dimension,
        &[(BlockPos::new(2, -64, 3), STONE)],
    ));

    let first = provider::rescan_active_chunks(&mut schedule, &mut ctx, &active, 0, 5)
        .expect("deferred whole chunk rescan");
    assert_eq!(first.examined, 0);
    assert_eq!(first.carried, 1);
    assert_eq!(schedule.pending_rescans(), 1);

    let empty = BTreeSet::new();
    let second =
        provider::rescan_active_chunks(&mut schedule, &mut ctx, &empty, 1, 5).expect("scope exit");
    assert_eq!(second, zero_report());
    assert_eq!(schedule.pending_rescans(), 0);

    let third = provider::rescan_active_chunks(&mut schedule, &mut ctx, &active, 2, 5)
        .expect("re-entry starts a new scan");
    assert_eq!(third.examined, 0);
    assert_eq!(third.carried, 1);
    assert_eq!(schedule.pending_rescans(), 1);
}

fn ready_edge_chunks(ctx: &mut TickContext<'_>, dimension: Dimension) {
    ctx.preload_ready_chunk(ready_chunk(dimension, &[(BlockPos::new(0, -64, 0), STONE)]));
    ctx.preload_ready_chunk(ready_chunk(
        dimension,
        &[
            (BlockPos::new(16, 4, 3), SOURCE),
            (BlockPos::new(16, 3, 3), AIR),
        ],
    ));
}

#[test]
fn tick_without_players_keeps_loaded_water_sealed() {
    let mut authority = authority();
    let dimension = Dimension::OVERWORLD;
    let source = BlockPos::new(16, 4, 3);
    let mut ctx = TickContext::harness_full(&mut authority);
    ready_edge_chunks(&mut ctx, dimension);
    let residents = ctx.resident_snapshot();
    drop(ctx);
    authority.commit_residents(residents);
    authority
        .fluid_schedule_mut()
        .enqueue_fluid(chunk_key(dimension, source), source, 0);

    let tick = authority.advance_tick(configured_budget(65_536)).unwrap();
    assert_eq!(tick.counters.fluid_by_dimension, [(dimension, 1)]);
    let ctx = TickContext::restage_full(&mut authority);
    assert_eq!(
        ctx.read().block(dimension, BlockPos::new(16, 3, 3)),
        Some(AIR)
    );
}

#[test]
fn whole_chunk_scan_reads_ready_neighbor_edges() {
    let mut authority = authority();
    let mut schedule = FluidSchedule::new();
    let dimension = Dimension::OVERWORLD;
    let center = ChunkKey {
        dimension,
        pos: ChunkPos::new(0, 0),
    };
    let scope = BTreeSet::from([center]);
    let mut ctx = TickContext::harness(&mut authority, configured_budget(1_048_576));
    stage_environment(&mut ctx);
    ready_edge_chunks(&mut ctx, dimension);

    let report = provider::rescan_active_chunks(&mut schedule, &mut ctx, &scope, 0, 5)
        .expect("chunk and edge scan");
    assert_eq!(report.examined, 48);
    assert_eq!(report.applied, 1);
    assert_eq!(report.carried, 0);
    assert_eq!(
        schedule.fluid_due(dimension, BlockPos::new(16, 4, 3)),
        Some(5)
    );
    assert_eq!(schedule.pending_fluid(dimension), 1);

    let source = BlockPos::new(16, 4, 3);
    let below = BlockPos::new(16, 3, 3);
    let inactive = provider::update(&mut schedule, &mut ctx, 5, 5).unwrap();
    assert_eq!(inactive.examined, 1);
    assert_eq!(inactive.applied, 0);
    assert_eq!(ctx.read().block(dimension, below), Some(AIR));

    let expanded = BTreeSet::from([center, chunk_key(dimension, source)]);
    provider::rescan_active_chunks(&mut schedule, &mut ctx, &expanded, 6, 5).unwrap();
    assert_eq!(schedule.fluid_due(dimension, source), Some(11));
    let active = provider::update(&mut schedule, &mut ctx, 11, 5).unwrap();
    assert_eq!(active.applied, 1);
    assert_eq!(ctx.read().block(dimension, below), Some(LEVEL_1));
}

#[test]
fn inactive_neighbor_neither_supports_active_water_nor_accepts_spread() {
    let mut authority = authority();
    let mut schedule = FluidSchedule::new();
    let dimension = Dimension::OVERWORLD;
    let flow = BlockPos::new(15, 4, 3);
    let source = BlockPos::new(15, 4, 8);
    let key = chunk_key(dimension, flow);
    let mut ctx = TickContext::harness(&mut authority, configured_budget(0));
    stage_environment(&mut ctx);
    ctx.preload_ready_chunk(ready_chunk(
        dimension,
        &[
            (flow, LEVEL_1),
            (source, SOURCE),
            (BlockPos::new(15, 3, 8), STONE),
        ],
    ));
    ctx.preload_ready_chunk(ready_chunk(dimension, &[(BlockPos::new(16, 4, 3), SOURCE)]));
    provider::rescan_active_chunks(&mut schedule, &mut ctx, &BTreeSet::from([key]), 0, 5).unwrap();
    for pos in [flow, source] {
        schedule.enqueue_fluid(key, pos, 0);
    }
    provider::update(&mut schedule, &mut ctx, 0, 5).unwrap();
    assert_eq!(ctx.read().block(dimension, flow), Some(AIR));
    assert_eq!(
        ctx.read().block(dimension, BlockPos::new(16, 4, 8)),
        Some(AIR)
    );
}

#[test]
fn wanted_but_unready_chunk_enters_scope_only_after_ready() {
    let mut authority = authority();
    let mut schedule = FluidSchedule::new();
    let dimension = Dimension::OVERWORLD;
    let key = ChunkKey {
        dimension,
        pos: ChunkPos::new(0, 0),
    };
    let scope = BTreeSet::from([key]);
    let mut waiting = TickContext::harness(&mut authority, configured_budget(1_048_576));
    stage_environment(&mut waiting);
    let pending = provider::rescan_active_chunks(&mut schedule, &mut waiting, &scope, 0, 5)
        .expect("wanted but not ready");
    assert_eq!(pending, zero_report());
    assert_eq!(schedule.pending_rescans(), 0);
    drop(waiting);

    let mut ready = TickContext::harness(&mut authority, configured_budget(1_048_576));
    stage_environment(&mut ready);
    ready.preload_ready_chunk(ready_chunk(
        dimension,
        &[
            (BlockPos::new(2, 4, 3), SOURCE),
            (BlockPos::new(2, 3, 3), AIR),
        ],
    ));
    let report = provider::rescan_active_chunks(&mut schedule, &mut ready, &scope, 1, 5)
        .expect("scope entry after Ready admission");
    assert_eq!(report.examined, 24);
    assert_eq!(report.applied, 1);
    assert_eq!(report.carried, 0);
    assert_eq!(schedule.pending_fluid(dimension), 1);
}

#[test]
fn edge_plane_carries_and_resumes_with_a_fresh_tick_budget() {
    let mut authority = authority();
    let mut schedule = FluidSchedule::new();
    let dimension = Dimension::OVERWORLD;
    let center = ChunkKey {
        dimension,
        pos: ChunkPos::new(0, 0),
    };
    let scope = BTreeSet::from([center]);
    let mut first_ctx = TickContext::harness(&mut authority, configured_budget(4119));
    stage_environment(&mut first_ctx);
    ready_edge_chunks(&mut first_ctx, dimension);

    let first = provider::rescan_active_chunks(&mut schedule, &mut first_ctx, &scope, 0, 5)
        .expect("center sections fill the target before the edge plane");
    assert_eq!(first.examined, 24);
    assert_eq!(first.applied, 0);
    assert_eq!(first.carried, 1);
    assert_eq!(schedule.pending_fluid(dimension), 0);
    drop(first_ctx);

    let mut next_ctx = TickContext::harness(&mut authority, configured_budget(4119));
    stage_environment(&mut next_ctx);
    ready_edge_chunks(&mut next_ctx, dimension);
    let next = provider::rescan_active_chunks(&mut schedule, &mut next_ctx, &scope, 1, 5)
        .expect("edge plane resumes on the next tick");
    assert_eq!(next.examined, 24);
    assert_eq!(next.applied, 1);
    assert_eq!(next.carried, 0);
    assert_eq!(schedule.pending_rescans(), 0);
    assert_eq!(
        schedule.fluid_due(dimension, BlockPos::new(16, 4, 3)),
        Some(6)
    );
}

#[test]
fn sealed_source_needs_no_update_until_a_neighbor_opens() {
    let mut authority = authority();
    let dimension = Dimension::OVERWORLD;
    let source = BlockPos::new(4, 4, 4);
    let scope = BTreeSet::from([chunk_key(dimension, source)]);
    let mut ctx = TickContext::harness(&mut authority, configured_budget(65536));
    stage_environment(&mut ctx);
    let source_with_floor = |floor| {
        ready_chunk(
            dimension,
            &[
                (source, SOURCE),
                (BlockPos::new(3, 4, 4), STONE),
                (BlockPos::new(5, 4, 4), STONE),
                (BlockPos::new(4, 4, 3), STONE),
                (BlockPos::new(4, 4, 5), STONE),
                (BlockPos::new(4, 3, 4), floor),
            ],
        )
    };
    ctx.preload_ready_chunk(source_with_floor(STONE));
    let mut schedule = FluidSchedule::new();
    provider::rescan_active_chunks(&mut schedule, &mut ctx, &scope, 0, 5).unwrap();
    assert_eq!(schedule.pending_fluid(dimension), 0);
    provider::rescan_active_chunks(&mut schedule, &mut ctx, &BTreeSet::new(), 1, 5).unwrap();
    ctx.preload_ready_chunk(source_with_floor(AIR));
    provider::rescan_active_chunks(&mut schedule, &mut ctx, &scope, 2, 5).unwrap();
    assert_eq!(schedule.pending_fluid(dimension), 1);
    assert_eq!(schedule.fluid_due(dimension, source), Some(7));
}
