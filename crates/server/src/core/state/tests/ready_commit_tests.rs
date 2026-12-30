use super::super::world::{reset_tick_finishes, tick_finishes};
use super::*;
use domain::{BlockPos, ChunkPos, FiniteVec3};
use storage::{ContainerSnapshot, ItemStack, StorageKind};

fn key() -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    }
}

fn authority(revision: u64) -> AuthorityState {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap();
    let chunk = Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: Vec::new(),
                packed: Vec::new(),
            };
            24
        ],
        biomes: storage::uniform_biome_sections(0),
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    };
    let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
    ctx.preload_ready_chunk(ReadyChunk::try_new(key(), 7, revision, chunk).unwrap());
    let residents = ctx.resident_snapshot();
    drop(ctx);
    authority.commit_residents(residents);
    authority
}

fn write(
    ctx: &mut TickContext<'_>,
    pos: BlockPos,
    block: u16,
) -> Result<MutationOutcome, RuleReject> {
    let observed = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
    ctx.transaction().try_system(
        SystemRule::Support,
        vec![BlockWrite::try_new(observed, block).unwrap()],
    )
}

fn commit(mut ctx: TickContext<'_>) {
    ctx.commit_carried();
}

#[test]
fn resident_save_materializes_all_carried_block_writes() {
    let mut authority = authority(5);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    for x in [1, 2] {
        write(&mut ctx, BlockPos::new(x, 64, 1), 4).unwrap();
    }
    commit(ctx);
    let snapshots = authority.residents().ready_snapshot();
    let saved = &snapshots[0];
    let restored = ReadyChunk::try_new(saved.0, saved.1, saved.2, saved.3.clone()).unwrap();
    for x in [1, 2] {
        assert_eq!(restored.block(BlockPos::new(x, 64, 1)), Some(4));
    }
    assert_eq!(saved.2, 6);
}

#[test]
fn later_dirty_ticks_advance_once_and_noop_live_ticks_preserve_revision() {
    let mut authority = authority(5);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut ctx, BlockPos::new(1, 64, 1), 4).unwrap();
    write(&mut ctx, BlockPos::new(2, 64, 1), 4).unwrap();
    commit(ctx);
    authority.advance_tick(TickBudget::full()).unwrap();
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut ctx, BlockPos::new(3, 64, 1), 4).unwrap();
    commit(ctx);
    assert_eq!(authority.residents().ready_snapshot()[0].2, 7);
    let saved = &authority.residents().ready_snapshot()[0];
    let restored = ReadyChunk::try_new(saved.0, saved.1, saved.2, saved.3.clone()).unwrap();
    for x in [1, 2, 3] {
        assert_eq!(restored.block(BlockPos::new(x, 64, 1)), Some(4));
    }
    authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(authority.residents().ready_snapshot()[0].2, 7);
}

#[test]
fn ready_query_uses_pending_chunk_identity_and_refuses_sparse_coverage() {
    let mut authority = authority(5);
    let empty = authority.residents().ready_snapshot()[0].3.clone();
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    let missing = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(1, 0),
    };
    let other_dimension = ChunkKey {
        dimension: Dimension::DEPTHS,
        pos: key().pos,
    };
    assert_eq!(ctx.read().ready_chunk_revision(key()), Some(5));
    assert_eq!(ctx.read().ready_chunk_revision(other_dimension), None);
    ctx.preload_block(
        BlockObservation::try_new(missing, 1, 99, BlockPos::new(16, 64, 0), 4).unwrap(),
    );
    assert_eq!(ctx.read().ready_chunk_revision(missing), None);
    ctx.preload_ready_chunk(ReadyChunk::try_new(other_dimension, 7, 17, empty.clone()).unwrap());
    ctx.preload_ready_chunk(ReadyChunk::try_new(missing, 7, 23, empty).unwrap());
    write(&mut ctx, BlockPos::new(1, 64, 1), 0).unwrap();
    assert_eq!(ctx.read().ready_chunk_revision(key()), Some(5));
    write(&mut ctx, BlockPos::new(1, 64, 1), 4).unwrap();
    write(&mut ctx, BlockPos::new(2, 64, 1), 4).unwrap();
    assert_eq!(ctx.read().ready_chunk_revision(key()), Some(6));
    assert_eq!(ctx.read().ready_chunk_revision(other_dimension), Some(17));
    assert_eq!(ctx.read().ready_chunk_revision(missing), Some(23));
    assert_eq!(
        ctx.resident_snapshot().ready_snapshot(),
        ctx.resident_snapshot().ready_snapshot()
    );
    assert_eq!(ctx.read().ready_chunk_revision(key()), Some(6));
    commit(ctx);
    let ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    assert_eq!(ctx.read().ready_chunk_revision(key()), Some(6));
    assert_eq!(ctx.read().ready_chunk_revision(other_dimension), Some(17));
    assert_eq!(ctx.read().ready_chunk_revision(missing), Some(23));
}

#[test]
fn exhausted_chunk_revision_refuses_container_touch_before_publication() {
    let mut authority = authority(5);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut ctx, BlockPos::new(1, 64, 1), 11).unwrap();
    commit(ctx);
    let chunk = authority.residents().ready_snapshot()[0].3.clone();
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    ctx.preload_ready_chunk(ReadyChunk::try_new(key(), 7, u64::MAX, chunk).unwrap());
    let reference = ctx.container_chunks[&key()].references(key())[0];
    let before = ctx.read().container(reference).unwrap();
    let snapshot = ctx.resident_snapshot().ready_snapshot();
    assert_eq!(
        ctx.stage(RuleEffect::Container {
            before: before.clone(),
            after: before.clone()
        }),
        Err(RuleReject::StaleObservation)
    );
    assert_eq!(ctx.read().container(reference), Some(before));
    assert!(ctx.dirty_chunks.is_empty());
    assert_eq!(ctx.resident_snapshot().ready_snapshot(), snapshot);
    assert_eq!(ctx.read().ready_chunk_revision(key()), Some(u64::MAX));
}

#[test]
fn exhausted_chunk_revision_refuses_changed_effects_and_admits_equal_writes() {
    let mut authority = authority(u64::MAX);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    let pos = BlockPos::new(1, 64, 1);
    let before = ctx.resident_snapshot().ready_snapshot();
    write(&mut ctx, pos, 0).unwrap();
    assert_eq!(write(&mut ctx, pos, 4), Err(RuleReject::StaleObservation));
    let drops = DropBatch::try_new(
        DropSource::System {
            rule: SystemRule::Support,
            tick: ctx.read().tick(),
            target: pos,
        },
        Dimension::OVERWORLD,
        FiniteVec3::try_new([1.5, 64.5, 1.5]).unwrap(),
        vec![ItemStack {
            components: None,
            item: 2,
            count: 1,
            durability: 0,
        }],
        5,
    )
    .unwrap();
    assert_eq!(
        ctx.transaction()
            .try_system_with_drops(SystemRule::Support, Vec::new(), drops),
        Err(RuleReject::StaleObservation)
    );
    assert_eq!(ctx.read().ready_chunk_revision(key()), Some(u64::MAX));
    assert_eq!(ctx.resident_snapshot().ready_snapshot(), before);
    assert!(ctx.dirty_chunks.is_empty());
}

#[test]
fn defensive_compound_rollback_restores_chunk_dirty_identity() {
    let mut authority = authority(5);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    let pos = BlockPos::new(1, 64, 1);
    let observed = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
    let compound = RuleEffect::Compound(vec![
        RuleEffect::Sleep(SleepState::try_new(Vec::new(), 23, None).unwrap()),
        RuleEffect::Blocks(BlockTxn::system(
            SystemRule::Support,
            ctx.read().tick(),
            vec![BlockWrite::try_new(observed, 4).unwrap()],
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
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, pos), Some(0));
    assert_eq!(ctx.read().ready_chunk_revision(key()), Some(5));
    assert!(ctx.changed_blocks().is_empty());
    assert!(ctx.dirty_chunks.is_empty());
    let captured =
        ctx.ready[&key()].capture(ctx.drops.get(&key()), ctx.container_chunks.get(&key()));
    assert!(
        captured
            .materialize()
            .chunk
            .sections
            .iter()
            .all(|section| section.single == 0)
    );
    assert!(!ctx.sleep_record_touched);
    assert_eq!(ctx.sleep_record.day_phase_offset, 0);
    reset_tick_finishes();
    commit(ctx);
    assert_eq!(tick_finishes(), 0);
}

#[test]
fn container_and_drop_work_share_revision_and_clear_committed_dirty_flags() {
    let mut authority = authority(5);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    write(&mut ctx, BlockPos::new(1, 64, 1), 11).unwrap();
    let before = ctx.container_chunks[&key()]
        .record(key(), ctx.container_chunks[&key()].references(key())[0])
        .unwrap();
    let mut after = before.clone();
    let ContainerSlots::Chest(items) = &mut after.slots else {
        panic!("expected chest")
    };
    items[0] = ItemStack {
        components: None,
        item: 2,
        count: 3,
        durability: 0,
    };
    ctx.stage(RuleEffect::Container { before, after }).unwrap();
    let pos = BlockPos::new(2, 64, 1);
    let drops = DropBatch::try_new(
        DropSource::System {
            rule: SystemRule::Support,
            tick: ctx.read().tick(),
            target: pos,
        },
        Dimension::OVERWORLD,
        FiniteVec3::try_new([2.5, 64.5, 1.5]).unwrap(),
        vec![ItemStack {
            components: None,
            item: 2,
            count: 1,
            durability: 0,
        }],
        5,
    )
    .unwrap();
    let rejected = RuleEffect::Compound(vec![
        RuleEffect::Drops(drops.clone()),
        RuleEffect::Projectile {
            before: None,
            after: None,
        },
    ]);
    assert_eq!(
        ctx.stage(rejected),
        Err(RuleReject::Wire(RejectReason::InvalidInput))
    );
    assert!(ctx.read().drops(key()).is_empty());
    ctx.transaction()
        .try_system_with_drops(SystemRule::Support, Vec::new(), drops)
        .unwrap();
    assert_eq!(ctx.dirty_chunks, BTreeSet::from([key()]));
    reset_tick_finishes();
    commit(ctx);
    assert_eq!(tick_finishes(), 1);
    let residents = authority.residents();
    assert!(residents.dirty_chunks.is_empty());
    let saved = &residents.ready_snapshot()[0];
    assert_eq!(saved.2, 6);
    assert_eq!(saved.3.chests[0].items[0].count, 3);
    assert!(saved.3.drops[0].active);
    assert_eq!(saved.3.drops[0].stack.count, 1);
    assert!(!residents.drops[&key()].dirty);
    assert!(!residents.container_chunks[&key()].dirty);
    assert_eq!(
        residents
            .container_records()
            .values()
            .next()
            .unwrap()
            .revision,
        6
    );
    authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(authority.residents().ready_snapshot()[0].2, 6);
    let mut ctx = TickContext::for_tick(&mut authority, TickBudget::full());
    let before = ctx
        .read()
        .container(
            residents
                .container_records()
                .keys()
                .next()
                .copied()
                .unwrap(),
        )
        .unwrap()
        .clone();
    ctx.stage(RuleEffect::Container {
        before: before.clone(),
        after: before,
    })
    .unwrap();
    commit(ctx);
    assert_eq!(authority.residents().ready_snapshot()[0].2, 7);
}
