use std::collections::BTreeSet;

use domain::blocks::{
    AIR, BlockState, DIRT, DOOR_LOWER_SOUTH_CLOSED, DOOR_UPPER, FARMLAND_WET, OAK_LOG, STONE,
    TORCH_STANDING, WHEAT_MATURE,
};
use domain::items::{ITEM_DOOR, ITEM_TORCH, ITEM_WHEAT, ITEM_WHEAT_SEEDS};
use domain::{BlockPos, ChunkPos, Dimension, Weather};
use storage::{Chunk, ContainerSnapshot, StorageKind};

use super::*;
use crate::core::acquisition::AcquiredChunkEvent;
use crate::core::chunk_retirement::{
    ChunkRetirementPort, RejectedRetiredChunk, RetiredChunk, RetiredChunkId,
};
use crate::core::contracts::{
    ChunkKey, ChunkRequestId, Deadline, EnvironmentState, RecoveredChunk, RuleEffect, RuleTunables,
    SaveBudget, SaveCompletion, SaveMode, SaveTicket, ServerLimits,
};
use crate::core::state::AuthorityState;
use crate::core::step::set_dispatch_hook;
use crate::core::world::{PreparedChunk, ReadyChunk};

struct HookGuard;

impl HookGuard {
    fn install(hook: fn(&mut TickContext<'_>) -> Result<(), ServerError>) -> Self {
        set_dispatch_hook(Some(hook));
        Self
    }
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        set_dispatch_hook(None);
    }
}

struct RetirementDouble {
    held: Vec<RetiredChunk>,
    reject_next: bool,
}

impl RetirementDouble {
    fn accepting() -> Self {
        Self {
            held: Vec::new(),
            reject_next: false,
        }
    }

    fn rejecting() -> Self {
        Self {
            held: Vec::new(),
            reject_next: true,
        }
    }
}

impl ChunkRetirementPort for RetirementDouble {
    fn submit(&mut self, owner: RetiredChunk) -> Result<(), RejectedRetiredChunk> {
        if self.reject_next {
            return Err(RejectedRetiredChunk {
                error: ServerError::Disconnected,
                owner,
            });
        }
        self.held.push(owner);
        Ok(())
    }

    fn collect(&mut self, _: usize) -> Result<Vec<RetiredChunkId>, ServerError> {
        Ok(Vec::new())
    }

    fn occupied(&self) -> usize {
        self.held.len()
    }

    fn close(&mut self, _: Deadline) -> Result<(), ServerError> {
        Ok(())
    }
}

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

fn environment(tick: u64) -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: tick,
        world_time: 6000,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn support_call() -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::Support,
        actor: None,
        command: None,
        internal: None,
    }
}

fn chunk_key(dimension: Dimension, x: i32, z: i32) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(x, z),
    }
}

fn make_chunk(cells: &[(BlockPos, u16)]) -> Chunk {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: Vec::new(),
            packed: Vec::new(),
        };
        24
    ];
    for &(pos, block) in cells {
        let section = ((pos.y() + 64) / 16) as usize;
        if sections[section].kind == StorageKind::Single {
            sections[section] = ContainerSnapshot {
                kind: StorageKind::Direct,
                bits: 15,
                single: 0,
                palette: Vec::new(),
                packed: vec![0; 1024],
            };
        }
        let index = (((pos.y() + 64) % 16) * 256 + (pos.z() & 15) * 16 + (pos.x() & 15)) as usize;
        sections[section].packed[index / 4] |= u64::from(block) << ((index % 4) * 15);
    }
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    }
}

fn load_live_chunks(state: &mut AuthorityState, chunks: &[(ChunkKey, Chunk)], first_request: u64) {
    let wants: BTreeSet<ChunkKey> = chunks.iter().map(|(key, _)| *key).collect();
    state.replace_chunk_wants(wants).unwrap();
    for (idx, (key, body)) in chunks.iter().enumerate() {
        let reservation = state.reserve_chunk_load(*key).unwrap();
        let request = ChunkRequestId::try_new(first_request + idx as u64).unwrap();
        state.bind_chunk_load(reservation, request).unwrap();
        let prepared = PreparedChunk::try_new(
            *key,
            reservation.generation(),
            RecoveredChunk {
                chunk: body.clone(),
                revision: 1,
                persisted_revision: 1,
                needs_rewrite: false,
                recovered: false,
            },
        )
        .unwrap();
        state
            .offer_acquired(AcquiredChunkEvent::Load {
                key: *key,
                generation: reservation.generation(),
                request,
                result: Ok(Some(prepared)),
            })
            .unwrap();
    }
}

fn write_stone_layers(
    ctx: &mut TickContext<'_>,
    dim: Dimension,
    y_start: i32,
    y_end: i32,
    air_pos: Option<BlockPos>,
) {
    for half_start in (y_start..y_end).step_by(8) {
        let half_end = (half_start + 8).min(y_end);
        let mut writes = Vec::with_capacity(((half_end - half_start) * 256) as usize);
        for y in half_start..half_end {
            for z in 0..16 {
                for x in 0..16 {
                    let pos = BlockPos::new(x, y, z);
                    let replacement = if air_pos == Some(pos) { AIR } else { DIRT };
                    let old = ctx.read().observation(dim, pos).unwrap();
                    writes.push(BlockWrite::try_new(old, replacement).unwrap());
                }
            }
        }
        ctx.transaction()
            .try_system(SystemRule::Support, writes)
            .unwrap();
    }
}

fn ack_all_dirty_saves(state: &mut AuthorityState, ticket_id: u64) {
    let snapshots = state.select(SaveMode::All, SaveBudget::default());
    let submitted: Vec<_> = snapshots
        .iter()
        .map(|snap| (snap.key.clone(), snap.revision))
        .collect();
    let ack = state.apply_completion(SaveCompletion {
        ticket: SaveTicket::try_from_raw(ticket_id).unwrap(),
        snapshots,
        submitted: submitted.clone(),
        committed: submitted,
        error: None,
    });
    assert!(ack.errors.is_empty());
}

fn multi_tick_overflow_hook(ctx: &mut TickContext<'_>) -> Result<(), ServerError> {
    let dim = Dimension::OVERWORLD;
    write_stone_layers(ctx, dim, 0, 16, Some(BlockPos::new(0, 15, 0)));
    write_stone_layers(ctx, dim, 20, 36, Some(BlockPos::new(0, 35, 0)));
    let tail_writes = vec![
        BlockWrite::try_new(
            ctx.read()
                .observation(dim, BlockPos::new(0, 40, 0))
                .unwrap(),
            AIR,
        )
        .unwrap(),
        BlockWrite::try_new(
            ctx.read()
                .observation(dim, BlockPos::new(2, 40, 0))
                .unwrap(),
            AIR,
        )
        .unwrap(),
        BlockWrite::try_new(
            ctx.read()
                .observation(dim, BlockPos::new(4, 40, 0))
                .unwrap(),
            DIRT,
        )
        .unwrap(),
    ];
    ctx.transaction()
        .try_system(SystemRule::Support, tail_writes)
        .unwrap();
    Ok(())
}

#[test]
fn multi_tick_advance_drains_over_8192_steps_across_three_ticks_and_idles_on_fourth() {
    let dim = Dimension::OVERWORLD;
    let key = chunk_key(dim, 0, 0);
    let mut cells = Vec::with_capacity(8205);
    for y in (0..16).chain(20..36) {
        for z in 0..16 {
            for x in 0..16 {
                cells.push((BlockPos::new(x, y, z), STONE));
            }
        }
    }
    let tick1_torch = BlockPos::new(0, 16, 0);
    let tick2_torch = BlockPos::new(0, 36, 0);
    let tail_torch = BlockPos::new(0, 41, 0);
    let tail_door_lower = BlockPos::new(2, 41, 0);
    let tail_door_upper = BlockPos::new(2, 42, 0);
    let tail_crop = BlockPos::new(4, 41, 0);
    cells.extend_from_slice(&[
        (tick1_torch, TORCH_STANDING),
        (tick2_torch, TORCH_STANDING),
        (BlockPos::new(0, 40, 0), STONE),
        (tail_torch, TORCH_STANDING),
        (BlockPos::new(2, 40, 0), STONE),
        (tail_door_lower, DOOR_LOWER_SOUTH_CLOSED),
        (tail_door_upper, DOOR_UPPER),
        (BlockPos::new(4, 40, 0), FARMLAND_WET),
        (tail_crop, WHEAT_MATURE),
    ]);

    let mut state = authority();
    state.enable_live_chunks().unwrap();
    load_live_chunks(&mut state, &[(key, make_chunk(&cells))], 1);
    state.advance_tick_full().unwrap();

    {
        let _hook = HookGuard::install(multi_tick_overflow_hook);
        state.advance_tick_full().unwrap();
    }
    {
        let settled = state.settled_read().unwrap();
        assert_eq!(settled.block(dim, tick1_torch), Some(AIR));
        assert_eq!(settled.block(dim, tick2_torch), Some(TORCH_STANDING));
        assert_eq!(settled.block(dim, tail_torch), Some(TORCH_STANDING));
        assert_eq!(
            settled.block(dim, tail_door_lower),
            Some(DOOR_LOWER_SOUTH_CLOSED)
        );
        assert_eq!(settled.block(dim, tail_door_upper), Some(DOOR_UPPER));
        assert_eq!(settled.block(dim, tail_crop), Some(WHEAT_MATURE));
        assert_eq!(
            settled
                .drops(key)
                .iter()
                .filter(|d| d.stack.item == ITEM_TORCH)
                .count(),
            1
        );
    }

    state.advance_tick_full().unwrap();
    {
        let settled = state.settled_read().unwrap();
        assert_eq!(settled.block(dim, tick2_torch), Some(AIR));
        assert_eq!(settled.block(dim, tail_torch), Some(TORCH_STANDING));
        assert_eq!(
            settled.block(dim, tail_door_lower),
            Some(DOOR_LOWER_SOUTH_CLOSED)
        );
        assert_eq!(settled.block(dim, tail_door_upper), Some(DOOR_UPPER));
        assert_eq!(settled.block(dim, tail_crop), Some(WHEAT_MATURE));
        assert_eq!(
            settled
                .drops(key)
                .iter()
                .filter(|d| d.stack.item == ITEM_TORCH)
                .count(),
            2
        );
    }

    state.advance_tick_full().unwrap();
    let snapshot_after_tick3 = state.residents().ready_snapshot();
    {
        let settled = state.settled_read().unwrap();
        assert_eq!(settled.block(dim, tail_torch), Some(AIR));
        assert_eq!(settled.block(dim, tail_door_lower), Some(AIR));
        assert_eq!(settled.block(dim, tail_door_upper), Some(AIR));
        assert_eq!(settled.block(dim, tail_crop), Some(AIR));
        let drops = settled.drops(key);
        assert_eq!(
            drops.iter().filter(|d| d.stack.item == ITEM_TORCH).count(),
            3
        );
        assert_eq!(
            drops.iter().filter(|d| d.stack.item == ITEM_DOOR).count(),
            1
        );
        assert!(drops.iter().any(|d| d.stack.item == ITEM_WHEAT));
        assert!(drops.iter().any(|d| d.stack.item == ITEM_WHEAT_SEEDS));
    }

    state.advance_tick_full().unwrap();
    assert_eq!(state.residents().ready_snapshot(), snapshot_after_tick3);
}

#[test]
fn preload_ready_chunk_prunes_only_replaced_chunk_pending_support() {
    let key_a = chunk_key(Dimension::OVERWORLD, 0, 0);
    let key_b = chunk_key(Dimension::OVERWORLD, 1, 0);
    let key_d = chunk_key(Dimension::DEPTHS, 0, 0);

    let mut cells_a = Vec::with_capacity(4098);
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                cells_a.push((BlockPos::new(x, y, z), STONE));
            }
        }
    }
    let base_a = BlockPos::new(0, 20, 0);
    let torch_a = BlockPos::new(0, 21, 0);
    cells_a.extend_from_slice(&[(base_a, STONE), (torch_a, TORCH_STANDING)]);

    let base_b = BlockPos::new(16, 20, 0);
    let torch_b = BlockPos::new(16, 21, 0);
    let cells_b = [(base_b, STONE), (torch_b, TORCH_STANDING)];

    let base_d = BlockPos::new(0, 20, 0);
    let torch_d = BlockPos::new(0, 21, 0);
    let cells_d = [(base_d, STONE), (torch_d, TORCH_STANDING)];

    let mut state = authority();
    {
        let mut ctx = TickContext::restage_full(&mut state);
        ctx.preload_ready_chunk(ReadyChunk::try_new(key_a, 1, 1, make_chunk(&cells_a)).unwrap());
        ctx.preload_ready_chunk(ReadyChunk::try_new(key_b, 1, 1, make_chunk(&cells_b)).unwrap());
        ctx.preload_ready_chunk(ReadyChunk::try_new(key_d, 1, 1, make_chunk(&cells_d)).unwrap());
        ctx.stage(RuleEffect::Environment(environment(1))).unwrap();

        write_stone_layers(&mut ctx, Dimension::OVERWORLD, 0, 16, None);
        for (dim, pos) in [
            (Dimension::OVERWORLD, base_a),
            (Dimension::OVERWORLD, base_b),
            (Dimension::DEPTHS, base_d),
        ] {
            let old = ctx.read().observation(dim, pos).unwrap();
            ctx.transaction()
                .try_system(
                    SystemRule::Support,
                    vec![BlockWrite::try_new(old, AIR).unwrap()],
                )
                .unwrap();
        }
        let report = run(&mut ctx, support_call()).unwrap();
        assert_eq!(report.examined, MAX_SUPPORT_STEPS);
        assert_eq!(report.carried, 3);

        ctx.preload_ready_chunk(
            ReadyChunk::try_new(
                key_a,
                2,
                1,
                make_chunk(&[(base_a, AIR), (torch_a, TORCH_STANDING)]),
            )
            .unwrap(),
        );
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }

    state.advance_tick_full().unwrap();
    let settled = state.settled_read().unwrap();
    assert_eq!(
        settled.block(Dimension::OVERWORLD, torch_a),
        Some(TORCH_STANDING)
    );
    assert_eq!(settled.block(Dimension::OVERWORLD, torch_b), Some(AIR));
    assert_eq!(settled.block(Dimension::DEPTHS, torch_d), Some(AIR));
}

fn retirement_overflow_hook(ctx: &mut TickContext<'_>) -> Result<(), ServerError> {
    write_stone_layers(ctx, Dimension::OVERWORLD, 0, 16, None);
    for (dim, pos) in [
        (Dimension::OVERWORLD, BlockPos::new(0, 20, 0)),
        (Dimension::OVERWORLD, BlockPos::new(16, 20, 0)),
        (Dimension::DEPTHS, BlockPos::new(0, 20, 0)),
    ] {
        let old = ctx.read().observation(dim, pos).unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(old, AIR).unwrap()],
            )
            .unwrap();
    }
    Ok(())
}

fn setup_retirement_overflow() -> AuthorityState {
    let key_a = chunk_key(Dimension::OVERWORLD, 0, 0);
    let key_b = chunk_key(Dimension::OVERWORLD, 1, 0);
    let key_d = chunk_key(Dimension::DEPTHS, 0, 0);

    let mut cells_a = Vec::with_capacity(4098);
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                cells_a.push((BlockPos::new(x, y, z), STONE));
            }
        }
    }
    cells_a.extend_from_slice(&[
        (BlockPos::new(0, 20, 0), STONE),
        (BlockPos::new(0, 21, 0), TORCH_STANDING),
    ]);
    let cells_b = [
        (BlockPos::new(16, 20, 0), STONE),
        (BlockPos::new(16, 21, 0), TORCH_STANDING),
    ];
    let cells_d = [
        (BlockPos::new(0, 20, 0), STONE),
        (BlockPos::new(0, 21, 0), TORCH_STANDING),
    ];

    let mut state = authority();
    state.enable_live_chunks().unwrap();
    load_live_chunks(
        &mut state,
        &[
            (key_a, make_chunk(&cells_a)),
            (key_b, make_chunk(&cells_b)),
            (key_d, make_chunk(&cells_d)),
        ],
        1,
    );
    state.advance_tick_full().unwrap();

    {
        let _hook = HookGuard::install(retirement_overflow_hook);
        state.advance_tick_full().unwrap();
    }
    ack_all_dirty_saves(&mut state, 1);
    state
        .replace_chunk_wants(BTreeSet::from([key_b, key_d]))
        .unwrap();
    state
}

#[test]
fn retire_unwanted_chunks_prunes_only_accepted_chunk_and_preserves_others_and_rejected() {
    let key_a = chunk_key(Dimension::OVERWORLD, 0, 0);
    let key_b = chunk_key(Dimension::OVERWORLD, 1, 0);
    let key_d = chunk_key(Dimension::DEPTHS, 0, 0);
    let torch_a = BlockPos::new(0, 21, 0);
    let torch_b = BlockPos::new(16, 21, 0);
    let torch_d = BlockPos::new(0, 21, 0);

    let mut rejected_state = setup_retirement_overflow();
    let mut rejecting_port = RetirementDouble::rejecting();
    let rejected = rejected_state
        .retire_unwanted_chunks(&mut rejecting_port, 1)
        .unwrap();
    assert_eq!(rejected.retired, 0);
    assert_eq!(rejected.first_error, Some(ServerError::Disconnected));
    rejected_state
        .replace_chunk_wants(BTreeSet::from([key_a, key_b, key_d]))
        .unwrap();
    rejected_state.advance_tick_full().unwrap();
    let settled = rejected_state.settled_read().unwrap();
    assert_eq!(settled.block(Dimension::OVERWORLD, torch_a), Some(AIR));
    assert_eq!(settled.block(Dimension::OVERWORLD, torch_b), Some(AIR));
    assert_eq!(settled.block(Dimension::DEPTHS, torch_d), Some(AIR));

    let mut accepted_state = setup_retirement_overflow();
    let mut accepting_port = RetirementDouble::accepting();
    let retired = accepted_state
        .retire_unwanted_chunks(&mut accepting_port, 1)
        .unwrap();
    assert_eq!(retired.retired, 1);
    assert_eq!(retired.first_error, None);

    accepted_state
        .replace_chunk_wants(BTreeSet::from([key_a, key_b, key_d]))
        .unwrap();
    let reservation = accepted_state.reserve_chunk_load(key_a).unwrap();
    let req = ChunkRequestId::try_new(99).unwrap();
    accepted_state.bind_chunk_load(reservation, req).unwrap();
    let reloaded = PreparedChunk::try_new(
        key_a,
        reservation.generation(),
        RecoveredChunk {
            chunk: make_chunk(&[(BlockPos::new(0, 20, 0), AIR), (torch_a, TORCH_STANDING)]),
            revision: 1,
            persisted_revision: 1,
            needs_rewrite: false,
            recovered: false,
        },
    )
    .unwrap();
    accepted_state
        .offer_acquired(AcquiredChunkEvent::Load {
            key: key_a,
            generation: reservation.generation(),
            request: req,
            result: Ok(Some(reloaded)),
        })
        .unwrap();
    accepted_state.advance_tick_full().unwrap();

    let settled = accepted_state.settled_read().unwrap();
    assert_eq!(
        settled.block(Dimension::OVERWORLD, torch_a),
        Some(TORCH_STANDING)
    );
    assert_eq!(settled.block(Dimension::OVERWORLD, torch_b), Some(AIR));
    assert_eq!(settled.block(Dimension::DEPTHS, torch_d), Some(AIR));
}

#[test]
fn invalid_support_calls_preserve_carried_work_and_dedup_across_ticks() {
    let dim = Dimension::OVERWORLD;
    let key = chunk_key(dim, 0, 0);
    let mut cells = Vec::with_capacity(4100);
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                cells.push((BlockPos::new(x, y, z), STONE));
            }
        }
    }
    let carried_base = BlockPos::new(0, 20, 0);
    let carried_torch = BlockPos::new(0, 21, 0);
    let extra_stone = BlockPos::new(4, 20, 0);
    cells.extend_from_slice(&[
        (carried_base, STONE),
        (carried_torch, TORCH_STANDING),
        (extra_stone, STONE),
    ]);

    let mut state = authority();
    {
        let mut ctx = TickContext::restage_full(&mut state);
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
        ctx.stage(RuleEffect::Environment(environment(1))).unwrap();
        write_stone_layers(&mut ctx, dim, 0, 16, None);
        let old = ctx.read().observation(dim, carried_base).unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(old, AIR).unwrap()],
            )
            .unwrap();
        let report = run(&mut ctx, support_call()).unwrap();
        assert_eq!(report.examined, MAX_SUPPORT_STEPS);
        assert_eq!(report.carried, 1);

        let mut residents = ctx.resident_snapshot();
        drop(ctx);
        residents.environment = None;
        state.commit_residents(residents);
    }

    {
        let mut ctx = TickContext::restage_full(&mut state);
        let wrong_phase = RuleCall {
            phase: RulePhase::RandomBlock,
            ..support_call()
        };
        assert_eq!(
            run(&mut ctx, wrong_phase),
            Err(ServerError::InvalidInput { field: "support" })
        );
        assert_eq!(
            run(&mut ctx, support_call()),
            Err(ServerError::InvalidInput {
                field: "environment"
            })
        );
        ctx.stage(RuleEffect::Environment(environment(2))).unwrap();

        let carried_obs = ctx.read().observation(dim, carried_base).unwrap();
        let extra_obs = ctx.read().observation(dim, extra_stone).unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![
                    BlockWrite::try_new(carried_obs, STONE).unwrap(),
                    BlockWrite::try_new(extra_obs, DIRT).unwrap(),
                ],
            )
            .unwrap();
        let restored_obs = ctx.read().observation(dim, carried_base).unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(restored_obs, AIR).unwrap()],
            )
            .unwrap();
        assert_eq!(ctx.changed_blocks().len(), 2);

        let report = run(&mut ctx, support_call()).unwrap();
        assert_eq!(report.examined, 3);
        assert_eq!(report.applied, 1);
        assert_eq!(report.carried, 0);
        assert_eq!(ctx.read().block(dim, carried_torch), Some(AIR));
    }
}

#[test]
fn support_queue_dedups_prunes_negative_coords_and_releases_on_drain() {
    let mut queue = SupportQueue::default();
    assert!(queue.is_empty());

    for x in 0..SMALL_QUEUE_LINEAR_LIMIT as i32 {
        queue.push(Dimension::OVERWORLD, BlockPos::new(x, 64, 0));
    }
    assert_eq!(queue.len(), SMALL_QUEUE_LINEAR_LIMIT);

    queue.push(Dimension::OVERWORLD, BlockPos::new(0, 64, 0));
    assert_eq!(queue.len(), SMALL_QUEUE_LINEAR_LIMIT);

    let promoted_pos = BlockPos::new(-1, 64, -1);
    queue.push(Dimension::OVERWORLD, promoted_pos);
    assert_eq!(queue.len(), SMALL_QUEUE_LINEAR_LIMIT + 1);

    queue.push(Dimension::OVERWORLD, promoted_pos);
    queue.push(Dimension::OVERWORLD, BlockPos::new(5, 64, 0));
    assert_eq!(queue.len(), SMALL_QUEUE_LINEAR_LIMIT + 1);

    let other_neg_chunk = BlockPos::new(-17, 64, -16);
    queue.push(Dimension::OVERWORLD, other_neg_chunk);
    queue.push(Dimension::OVERWORLD, BlockPos::new(-16, 64, -16));
    queue.push(Dimension::DEPTHS, promoted_pos);
    assert_eq!(queue.len(), SMALL_QUEUE_LINEAR_LIMIT + 4);

    queue.retain_not_chunk(chunk_key(Dimension::OVERWORLD, -1, -1));
    assert_eq!(queue.len(), SMALL_QUEUE_LINEAR_LIMIT + 2);

    let mut popped = Vec::with_capacity(queue.len());
    while let Some(entry) = queue.pop() {
        popped.push(entry);
    }
    assert!(queue.is_empty());
    assert_eq!(queue.queue.capacity(), 0);
    assert_eq!(popped.len(), SMALL_QUEUE_LINEAR_LIMIT + 2);
    assert_eq!(
        popped[0],
        SupportWork::Changed(Dimension::OVERWORLD, BlockPos::new(0, 64, 0))
    );
    assert_eq!(
        popped[SMALL_QUEUE_LINEAR_LIMIT],
        SupportWork::Changed(Dimension::OVERWORLD, other_neg_chunk)
    );
    assert_eq!(
        popped[SMALL_QUEUE_LINEAR_LIMIT + 1],
        SupportWork::Changed(Dimension::DEPTHS, promoted_pos)
    );

    for x in 0..(SMALL_QUEUE_LINEAR_LIMIT as i32 + 4) {
        queue.push(Dimension::OVERWORLD, BlockPos::new(x, 64, 0));
    }
    queue.retain_not_chunk(chunk_key(Dimension::OVERWORLD, 0, 0));
    assert_eq!(queue.len(), 20);
    queue.push(Dimension::OVERWORLD, BlockPos::new(16, 64, 0));
    assert_eq!(queue.len(), 20);
    queue.retain_not_chunk(chunk_key(Dimension::OVERWORLD, 1, 0));
    queue.retain_not_chunk(chunk_key(Dimension::OVERWORLD, 2, 0));
    assert!(queue.is_empty());
    assert_eq!(queue.queue.capacity(), 0);
}

fn leaves(distance: u8) -> u16 {
    BlockState::leaves(distance, false).unwrap().id()
}

fn acquire_live_chunk(
    state: &mut AuthorityState,
    wants: &[ChunkKey],
    key: ChunkKey,
    body: Chunk,
    request_id: u64,
) {
    state
        .replace_chunk_wants(wants.iter().copied().collect())
        .unwrap();
    let reservation = state.reserve_chunk_load(key).unwrap();
    let request = ChunkRequestId::try_new(request_id).unwrap();
    state.bind_chunk_load(reservation, request).unwrap();
    let prepared = PreparedChunk::try_new(
        key,
        reservation.generation(),
        RecoveredChunk {
            chunk: body,
            revision: 1,
            persisted_revision: 1,
            needs_rewrite: false,
            recovered: false,
        },
    )
    .unwrap();
    state
        .offer_acquired(AcquiredChunkEvent::Load {
            key,
            generation: reservation.generation(),
            request,
            result: Ok(Some(prepared)),
        })
        .unwrap();
}

fn remove_block_in_tick(ctx: &mut TickContext<'_>, pos: BlockPos) -> Result<(), ServerError> {
    let old = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(old, AIR).unwrap()],
        )
        .unwrap();
    Ok(())
}

fn remove_boundary_trunk_hook(ctx: &mut TickContext<'_>) -> Result<(), ServerError> {
    remove_block_in_tick(ctx, BlockPos::new(14, 4, 8))
}

fn remove_corner_trunk_hook(ctx: &mut TickContext<'_>) -> Result<(), ServerError> {
    remove_block_in_tick(ctx, BlockPos::new(14, 4, 15))
}

#[test]
fn deferred_boundary_leaf_settles_and_cascades_when_neighbor_chunk_loads() {
    let dim = Dimension::OVERWORLD;
    let key_0_0 = chunk_key(dim, 0, 0);
    let key_1_0 = chunk_key(dim, 1, 0);
    let trunk = BlockPos::new(14, 4, 8);
    let leaf_a = BlockPos::new(15, 4, 8);
    let leaf_b = BlockPos::new(15, 5, 8);
    let leaf_c = BlockPos::new(14, 5, 8);

    let mut state = authority();
    state.enable_live_chunks().unwrap();
    load_live_chunks(
        &mut state,
        &[(
            key_0_0,
            make_chunk(&[
                (trunk, OAK_LOG),
                (leaf_a, leaves(1)),
                (leaf_b, leaves(2)),
                (leaf_c, leaves(3)),
            ]),
        )],
        1,
    );
    state.advance_tick_full().unwrap();

    {
        let _hook = HookGuard::install(remove_boundary_trunk_hook);
        state.advance_tick_full().unwrap();
    }
    {
        let settled = state.settled_read().unwrap();
        assert_eq!(settled.block(dim, trunk), Some(AIR));
        assert_eq!(settled.block(dim, leaf_a), Some(leaves(1)));
    }

    acquire_live_chunk(&mut state, &[key_0_0, key_1_0], key_1_0, make_chunk(&[]), 2);
    state.advance_tick_full().unwrap();

    let settled = state.settled_read().unwrap();
    assert_eq!(settled.block(dim, leaf_a), Some(leaves(7)));
    assert_eq!(settled.block(dim, leaf_b), Some(leaves(7)));
    assert_eq!(settled.block(dim, leaf_c), Some(leaves(7)));
}

#[test]
fn deferred_corner_leaf_waits_for_all_missing_neighbor_chunks() {
    let dim = Dimension::OVERWORLD;
    let key_0_0 = chunk_key(dim, 0, 0);
    let key_1_0 = chunk_key(dim, 1, 0);
    let key_0_1 = chunk_key(dim, 0, 1);
    let trunk = BlockPos::new(14, 4, 15);
    let corner_leaf = BlockPos::new(15, 4, 15);

    let setup_after_east_load = || {
        let mut state = authority();
        state.enable_live_chunks().unwrap();
        load_live_chunks(
            &mut state,
            &[(
                key_0_0,
                make_chunk(&[(trunk, OAK_LOG), (corner_leaf, leaves(1))]),
            )],
            1,
        );
        state.advance_tick_full().unwrap();
        {
            let _hook = HookGuard::install(remove_corner_trunk_hook);
            state.advance_tick_full().unwrap();
        }
        acquire_live_chunk(&mut state, &[key_0_0, key_1_0], key_1_0, make_chunk(&[]), 2);
        state.advance_tick_full().unwrap();
        assert_eq!(
            state.settled_read().unwrap().block(dim, corner_leaf),
            Some(leaves(1))
        );
        state
    };

    let mut air_state = setup_after_east_load();
    acquire_live_chunk(
        &mut air_state,
        &[key_0_0, key_1_0, key_0_1],
        key_0_1,
        make_chunk(&[]),
        3,
    );
    air_state.advance_tick_full().unwrap();
    assert_eq!(
        air_state.settled_read().unwrap().block(dim, corner_leaf),
        Some(leaves(7))
    );

    let mut supported_state = setup_after_east_load();
    acquire_live_chunk(
        &mut supported_state,
        &[key_0_0, key_1_0, key_0_1],
        key_0_1,
        make_chunk(&[(BlockPos::new(15, 4, 16), OAK_LOG)]),
        3,
    );
    supported_state.advance_tick_full().unwrap();
    assert_eq!(
        supported_state
            .settled_read()
            .unwrap()
            .block(dim, corner_leaf),
        Some(leaves(1))
    );
}

#[test]
fn retiring_chunk_prunes_deferred_boundary_leaves() {
    let dim = Dimension::OVERWORLD;
    let key_0_0 = chunk_key(dim, 0, 0);
    let key_1_0 = chunk_key(dim, 1, 0);
    let trunk = BlockPos::new(14, 4, 8);
    let leaf = BlockPos::new(15, 4, 8);

    let mut state = authority();
    state.enable_live_chunks().unwrap();
    load_live_chunks(
        &mut state,
        &[(key_0_0, make_chunk(&[(trunk, OAK_LOG), (leaf, leaves(1))]))],
        1,
    );
    state.advance_tick_full().unwrap();

    {
        let _hook = HookGuard::install(remove_boundary_trunk_hook);
        state.advance_tick_full().unwrap();
    }
    assert_eq!(
        state.settled_read().unwrap().block(dim, leaf),
        Some(leaves(1))
    );

    ack_all_dirty_saves(&mut state, 1);
    state.replace_chunk_wants(BTreeSet::new()).unwrap();
    let mut port = RetirementDouble::accepting();
    let retired = state.retire_unwanted_chunks(&mut port, 1).unwrap();
    assert_eq!(retired.retired, 1);
    assert_eq!(retired.first_error, None);

    load_live_chunks(
        &mut state,
        &[
            (key_0_0, make_chunk(&[(trunk, AIR), (leaf, leaves(1))])),
            (key_1_0, make_chunk(&[])),
        ],
        10,
    );
    state.advance_tick_full().unwrap();

    assert_eq!(
        state.settled_read().unwrap().block(dim, leaf),
        Some(leaves(1))
    );
}
