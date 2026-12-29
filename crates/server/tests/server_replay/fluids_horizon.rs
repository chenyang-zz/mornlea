use super::*;
use domain::PlayerId;
use protocol::{LoginStart, admit_login};
use server::contracts::TransportKind;
use server::rules::fluids::{self as provider, FluidSchedule};

const DIM: Dimension = Dimension::OVERWORLD;
const TORCH_STANDING: u16 = 71;
const DOOR_SOUTH_CLOSED: u16 = 62;
const DOOR_SOUTH_OPEN: u16 = 63;
const DOOR_UPPER: u16 = 70;
const SNOW_LAYER_1: u16 = 85;
const SNOW_LAYER_4: u16 = 88;
const ITEM_TORCH: u16 = 44;

fn build_floor(x0: i32, x1: i32, z0: i32, z1: i32, y: i32, cells: &mut Vec<(BlockPos, u16)>) {
    for x in x0..=x1 {
        for z in z0..=z1 {
            cells.push((BlockPos::new(x, y, z), STONE));
        }
    }
}

fn step_ticks(schedule: &mut FluidSchedule, ctx: &mut TickContext<'_>, count: u64) {
    for tick in 0..count {
        provider::update(schedule, ctx, tick, 5).unwrap();
    }
}

fn single_chunk_ctx<'a>(
    authority: &'a mut AuthorityState,
    cells: &[(BlockPos, u16)],
) -> TickContext<'a> {
    let mut ctx = TickContext::harness(authority, TickBudget::full());
    stage_environment(&mut ctx);
    ctx.preload_ready_chunk(ready_chunk(DIM, cells));
    ctx
}

fn preload_multi_chunks(ctx: &mut TickContext<'_>, cells: &[(BlockPos, u16)]) {
    let mut by_chunk: std::collections::BTreeMap<ChunkPos, Vec<(BlockPos, u16)>> =
        std::collections::BTreeMap::new();
    for &(pos, block) in cells {
        by_chunk
            .entry(ChunkPos::new(pos.x() >> 4, pos.z() >> 4))
            .or_default()
            .push((pos, block));
    }
    for (_, chunk_cells) in by_chunk {
        ctx.preload_ready_chunk(ready_chunk(DIM, &chunk_cells));
    }
}

#[test]
fn flat_floor_spreads_seven_blocks_manhattan_and_quiesces() {
    let mut cells = Vec::new();
    build_floor(-8, 8, -8, 8, 9, &mut cells);
    let source = BlockPos::new(0, 10, 0);
    cells.push((source, SOURCE));
    let mut authority = authority();
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    stage_environment(&mut ctx);
    preload_multi_chunks(&mut ctx, &cells);
    let mut schedule = FluidSchedule::new();
    schedule.enqueue_fluid(chunk_key(DIM, source), source, 0);
    step_ticks(&mut schedule, &mut ctx, 60);
    assert_eq!(schedule.pending_fluid(DIM), 0);
    for d in 1..=7 {
        assert_eq!(
            ctx.read().block(DIM, BlockPos::new(d, 10, 0)),
            Some(SOURCE + d as u16),
            "distance {d}"
        );
    }
    assert_eq!(ctx.read().block(DIM, BlockPos::new(8, 10, 0)), Some(AIR));
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(2, 10, 2)),
        Some(SOURCE + 4)
    );
}

#[test]
fn slope_finding_flows_to_nearest_drop_within_four_blocks() {
    let mut cells = Vec::new();
    build_floor(0, 15, 0, 15, 9, &mut cells);
    let source = BlockPos::new(7, 10, 7);
    cells.push((source, SOURCE));
    cells.retain(|(pos, _)| *pos != BlockPos::new(10, 9, 7));
    let mut authority = authority();
    let mut ctx = single_chunk_ctx(&mut authority, &cells);
    let mut schedule = FluidSchedule::new();
    schedule.enqueue_fluid(chunk_key(DIM, source), source, 0);
    provider::update(&mut schedule, &mut ctx, 0, 5).unwrap();
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(8, 10, 7)),
        Some(LEVEL_1)
    );
    for other in [(6, 10, 7), (7, 10, 6), (7, 10, 8)] {
        assert_eq!(
            ctx.read()
                .block(DIM, BlockPos::new(other.0, other.1, other.2)),
            Some(AIR)
        );
    }

    let mut tie_cells = Vec::new();
    build_floor(0, 15, 0, 15, 9, &mut tie_cells);
    tie_cells.push((source, SOURCE));
    tie_cells.retain(|(pos, _)| *pos != BlockPos::new(9, 9, 7) && *pos != BlockPos::new(7, 9, 9));
    let mut tie_auth = self::authority();
    let mut tie_ctx = single_chunk_ctx(&mut tie_auth, &tie_cells);
    let mut tie_schedule = FluidSchedule::new();
    tie_schedule.enqueue_fluid(chunk_key(DIM, source), source, 0);
    provider::update(&mut tie_schedule, &mut tie_ctx, 0, 5).unwrap();
    assert_eq!(
        tie_ctx.read().block(DIM, BlockPos::new(8, 10, 7)),
        Some(LEVEL_1)
    );
    assert_eq!(
        tie_ctx.read().block(DIM, BlockPos::new(7, 10, 8)),
        Some(LEVEL_1)
    );
    assert_eq!(
        tie_ctx.read().block(DIM, BlockPos::new(6, 10, 7)),
        Some(AIR)
    );
    assert_eq!(
        tie_ctx.read().block(DIM, BlockPos::new(7, 10, 6)),
        Some(AIR)
    );
}

#[test]
fn waterfall_spreads_full_seven_on_landing_and_does_not_fan_mid_air() {
    let mut cells = Vec::new();
    build_floor(0, 15, 0, 15, 5, &mut cells);
    let source = BlockPos::new(2, 10, 7);
    cells.extend([
        (source, SOURCE),
        (BlockPos::new(1, 10, 7), STONE),
        (BlockPos::new(3, 10, 7), STONE),
        (BlockPos::new(2, 10, 6), STONE),
        (BlockPos::new(2, 10, 8), STONE),
    ]);
    let mut authority = authority();
    let mut ctx = single_chunk_ctx(&mut authority, &cells);
    let mut schedule = FluidSchedule::new();
    schedule.enqueue_fluid(chunk_key(DIM, source), source, 0);
    step_ticks(&mut schedule, &mut ctx, 100);
    assert_eq!(schedule.pending_fluid(DIM), 0);
    for y in 6..=9 {
        assert_eq!(ctx.read().block(DIM, BlockPos::new(2, y, 7)), Some(LEVEL_1));
    }
    assert_eq!(ctx.read().block(DIM, BlockPos::new(3, 8, 7)), Some(AIR));
    for d in 1..=7 {
        assert_eq!(
            ctx.read().block(DIM, BlockPos::new(2 + d, 6, 7)),
            Some(SOURCE + d as u16)
        );
    }
    assert_eq!(ctx.read().block(DIM, BlockPos::new(10, 6, 7)), Some(AIR));
}

#[test]
fn removing_source_drains_stream_gradually_to_air() {
    let mut cells = Vec::new();
    build_floor(0, 15, 0, 15, 9, &mut cells);
    let source = BlockPos::new(2, 10, 7);
    cells.push((source, SOURCE));
    let mut authority = authority();
    let mut ctx = single_chunk_ctx(&mut authority, &cells);
    let mut schedule = FluidSchedule::new();
    schedule.enqueue_fluid(chunk_key(DIM, source), source, 0);
    step_ticks(&mut schedule, &mut ctx, 60);
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(3, 10, 7)),
        Some(LEVEL_1)
    );
    let obs = ctx.read().observation(DIM, source).unwrap();
    let write = server::contracts::BlockWrite::try_new(obs, AIR).unwrap();
    ctx.transaction()
        .try_system(server::contracts::SystemRule::Fluid, vec![write])
        .unwrap();
    let first_flow = BlockPos::new(3, 10, 7);
    schedule.enqueue_fluid(chunk_key(DIM, first_flow), first_flow, 60);
    provider::update(&mut schedule, &mut ctx, 60, 5).unwrap();
    assert_eq!(ctx.read().block(DIM, first_flow), Some(SOURCE + 3));
    for tick in 61..200 {
        provider::update(&mut schedule, &mut ctx, tick, 5).unwrap();
    }
    assert_eq!(schedule.pending_fluid(DIM), 0);
    for d in 1..=7 {
        assert_eq!(
            ctx.read().block(DIM, BlockPos::new(2 + d, 10, 7)),
            Some(AIR)
        );
    }
}

#[test]
fn infinite_water_checks_solid_or_source_below() {
    let mut cells = Vec::new();
    let center = BlockPos::new(5, 10, 5);
    cells.push((BlockPos::new(4, 10, 5), SOURCE));
    cells.push((BlockPos::new(6, 10, 5), SOURCE));
    cells.push((BlockPos::new(4, 9, 5), STONE));
    cells.push((BlockPos::new(6, 9, 5), STONE));
    cells.push((center, LEVEL_2));
    cells.push((BlockPos::new(5, 9, 5), AIR));
    let mut air_auth = authority();
    let mut air_ctx = single_chunk_ctx(&mut air_auth, &cells);
    let mut air_sched = FluidSchedule::new();
    air_sched.enqueue_fluid(chunk_key(DIM, center), center, 0);
    provider::update(&mut air_sched, &mut air_ctx, 0, 5).unwrap();
    assert_ne!(air_ctx.read().block(DIM, center), Some(SOURCE));

    let mut solid_cells = cells.clone();
    solid_cells.push((BlockPos::new(5, 9, 5), STONE));
    let mut solid_auth = self::authority();
    let mut solid_ctx = single_chunk_ctx(&mut solid_auth, &solid_cells);
    let mut solid_sched = FluidSchedule::new();
    solid_sched.enqueue_fluid(chunk_key(DIM, center), center, 0);
    provider::update(&mut solid_sched, &mut solid_ctx, 0, 5).unwrap();
    assert_eq!(solid_ctx.read().block(DIM, center), Some(SOURCE));

    let mut src_cells = cells;
    src_cells.push((BlockPos::new(5, 9, 5), SOURCE));
    let mut src_auth = self::authority();
    let mut src_ctx = single_chunk_ctx(&mut src_auth, &src_cells);
    let mut src_sched = FluidSchedule::new();
    src_sched.enqueue_fluid(chunk_key(DIM, center), center, 0);
    provider::update(&mut src_sched, &mut src_ctx, 0, 5).unwrap();
    assert_eq!(src_ctx.read().block(DIM, center), Some(SOURCE));
}

#[test]
fn doors_block_water_while_torches_drop_and_snow_vanishes() {
    for door in [DOOR_SOUTH_CLOSED, DOOR_SOUTH_OPEN, DOOR_UPPER] {
        let mut cells = Vec::new();
        build_floor(0, 6, 0, 6, 9, &mut cells);
        let source = BlockPos::new(2, 10, 2);
        cells.extend([
            (source, SOURCE),
            (BlockPos::new(3, 10, 2), door),
            (BlockPos::new(1, 10, 2), STONE),
            (BlockPos::new(2, 10, 1), STONE),
            (BlockPos::new(2, 10, 3), STONE),
        ]);
        let mut auth = authority();
        let mut ctx = single_chunk_ctx(&mut auth, &cells);
        let mut sched = FluidSchedule::new();
        sched.enqueue_fluid(chunk_key(DIM, source), source, 0);
        provider::update(&mut sched, &mut ctx, 0, 5).unwrap();
        assert_eq!(
            ctx.read().block(DIM, BlockPos::new(3, 10, 2)),
            Some(door),
            "door {door}"
        );
    }

    let mut torch_cells = Vec::new();
    build_floor(0, 8, 0, 8, 9, &mut torch_cells);
    let source = BlockPos::new(2, 10, 2);
    let torch = BlockPos::new(3, 10, 2);
    let snow = BlockPos::new(1, 10, 2);
    let snow4 = BlockPos::new(2, 10, 1);
    torch_cells.extend([
        (source, SOURCE),
        (torch, TORCH_STANDING),
        (snow, SNOW_LAYER_1),
        (snow4, SNOW_LAYER_4),
        (BlockPos::new(2, 10, 3), STONE),
    ]);
    let mut auth = authority();
    let mut ctx = single_chunk_ctx(&mut auth, &torch_cells);
    let mut sched = FluidSchedule::new();
    sched.enqueue_fluid(chunk_key(DIM, source), source, 0);
    provider::update(&mut sched, &mut ctx, 0, 5).unwrap();
    assert_eq!(ctx.read().block(DIM, torch), Some(LEVEL_1));
    assert_eq!(ctx.read().block(DIM, snow), Some(LEVEL_1));
    assert_eq!(ctx.read().block(DIM, snow4), Some(LEVEL_1));
    let view = ctx.read();
    let drops = view.drops(chunk_key(DIM, torch));
    assert_eq!(drops.len(), 1);
    assert_eq!((drops[0].stack.item, drops[0].stack.count), (ITEM_TORCH, 1));

    let mut retry_auth = self::authority();
    let mut retry_ctx = single_chunk_ctx(&mut retry_auth, &torch_cells);
    for slot in 0..32 {
        retry_ctx.preload_drop(occupied_drop(slot, torch, 5, 64));
    }
    let mut retry_sched = FluidSchedule::new();
    retry_sched.enqueue_fluid(chunk_key(DIM, source), source, 0);
    provider::update(&mut retry_sched, &mut retry_ctx, 0, 5).unwrap();
    assert_eq!(retry_ctx.read().block(DIM, torch), Some(TORCH_STANDING));
    assert_eq!(retry_sched.fluid_due(DIM, source), Some(5));
}

#[test]
fn mining_dam_wall_wakes_sealed_water_after_fluid_delay() {
    let mut authority = authority();
    let player =
        PlayerId::try_from_bytes([2, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 2]).unwrap();
    let start = LoginStart::new(player, "Dam", 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    let session = authority
        .prepare(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap();
    authority.install(session, None).unwrap();
    authority.activate(session).unwrap();

    let mut cells = Vec::new();
    build_floor(0, 10, 0, 10, 9, &mut cells);
    let source = BlockPos::new(2, 10, 5);
    let wall = BlockPos::new(3, 10, 5);
    cells.extend([
        (source, SOURCE),
        (wall, 3),
        (BlockPos::new(1, 10, 5), STONE),
        (BlockPos::new(2, 10, 4), STONE),
        (BlockPos::new(2, 10, 6), STONE),
    ]);
    let mut ctx = TickContext::harness_full(&mut authority);
    ctx.preload_ready_chunk(ready_chunk(DIM, &cells));
    let residents = ctx.resident_snapshot();
    drop(ctx);
    authority.commit_residents(residents);

    let budget = TickBudget::full();
    authority.advance_tick(budget).unwrap();
    assert_eq!(authority.fluid_schedule().pending_fluid(DIM), 0);

    let mut ctx = TickContext::restage_full(&mut authority);
    let obs = ctx.read().observation(DIM, wall).unwrap();
    let write = server::contracts::BlockWrite::try_new(obs, AIR).unwrap();
    ctx.transaction()
        .try_system(server::contracts::SystemRule::Fluid, vec![write])
        .unwrap();
    let mut schedule = FluidSchedule::new();
    server::core::step::feed_fluid_schedule(
        &mut schedule,
        &ctx,
        1,
        RuleTunables::source_defaults().fluid_delay(),
    );
    let residents = ctx.resident_snapshot();
    drop(ctx);
    authority.commit_residents(residents);
    assert_eq!(schedule.fluid_due(DIM, source), Some(6));
    authority
        .fluid_schedule_mut()
        .enqueue_fluid(chunk_key(DIM, source), source, 6);
    for _ in 0..8 {
        authority.advance_tick(budget).unwrap();
    }
    let ctx = TickContext::restage_full(&mut authority);
    assert_eq!(ctx.read().block(DIM, wall), Some(LEVEL_1));
}
