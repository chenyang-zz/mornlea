use super::*;
use crate::contracts::PreparationPort;
use crate::preparation::PreparedGeometry;
use crate::runtime_data::mesh_registry;
use domain::{
    BlockChange, BlockChanges, BlockChangesParts, BlockPos, ChunkSnapshot, ChunkSnapshotParts,
    PalettedSection,
};

fn limits(records: usize, bytes: usize) -> ClientLimits {
    let b = ClientLimits::try_new().unwrap();
    ClientLimits::try_new_with(
        b.queued_input_events(),
        b.inbound_observations(),
        b.inbound_bytes(),
        b.outbound_commands(),
        b.outbound_bytes(),
        b.prediction_journal(),
        b.message_work(),
        b.mesh_work(),
        records,
        bytes,
        b.family_records(),
        b.frame_bytes(),
    )
    .unwrap()
}

fn column(world: &mut WorldConfirmed, dimension: Dimension, chunk: ChunkPos, revision: u64) {
    world
        .apply_snapshot(
            &ChunkSnapshot::try_new(ChunkSnapshotParts {
                dimension,
                chunk,
                revision,
                sections: Box::new(std::array::from_fn(|_| PalettedSection::single(0).unwrap())),
                biomes: domain::uniform_biome_column(domain::BiomeId::PLAINS),
            })
            .unwrap(),
            &ClientLimits::try_new().unwrap(),
        )
        .unwrap();
}

fn write(world: &mut WorldConfirmed, chunk: ChunkPos, base: u64, y: i32, id: u16) {
    write_at(
        world,
        BlockPos::new(chunk.x() * 16 + 3, y, chunk.z() * 16 + 11),
        base,
        id,
    );
}

fn write_at(world: &mut WorldConfirmed, pos: BlockPos, base: u64, id: u16) {
    let chunk = ChunkPos::new(pos.x() >> 4, pos.z() >> 4);
    let changes = BlockChanges::try_new(BlockChangesParts {
        dimension: Dimension::OVERWORLD,
        chunk,
        base_revision: base,
        new_revision: base + 1,
        changes: vec![BlockChange::try_new(pos, id).unwrap()].into_boxed_slice(),
    })
    .unwrap();
    world
        .apply_changes(&changes, &ClientLimits::try_new().unwrap())
        .unwrap();
}

fn owners(limits: ClientLimits) -> (NearScheduler, PreparationQueue, TerrainPublisher) {
    (
        NearScheduler::new(SessionEpoch::try_new(1).unwrap(), limits),
        PreparationQueue::new(limits),
        TerrainPublisher::try_new().unwrap(),
    )
}

struct StageContext<'a> {
    world: &'a WorldConfirmed,
    epoch: SessionEpoch,
    limits: ClientLimits,
    budget: ClientWorkBudget,
    far_jobs: u16,
}

fn stage(
    context: StageContext<'_>,
    publisher: &mut TerrainPublisher,
    queue: &mut PreparationQueue,
    selection: &mut crate::preparation::lod::LodSelection,
) -> Result<crate::presentation::family_terrain::TerrainPublication, ClientError> {
    let StageContext {
        world,
        epoch,
        limits,
        budget,
        far_jobs,
    } = context;
    use crate::contracts::{ConfirmedRevision, SessionPhase};
    use crate::input::InputProjectionState;
    use crate::prediction::PlayerProjectionState;
    use crate::presentation::{
        AudioProjectionState, DiagnosticProjectionState, ErrorClassCounters,
        LifecycleProjectionState, MovementIntent, Pose, ProducerIdentity, ProjectionView,
        QueueCounters,
    };
    use crate::session::{ConfirmedMirror, ConfirmedMirrorParts};
    let revision = ConfirmedRevision::new(1);
    let mirror = ConfirmedMirror::try_new(ConfirmedMirrorParts {
        epoch,
        revision,
        phase: SessionPhase::Admitted,
        world: Some(world.clone()),
        actors: None,
        inventory: None,
        world_ui: None,
    })
    .unwrap();
    let input = InputProjectionState::try_new(1).unwrap();
    let player = PlayerProjectionState::try_new(crate::prediction::PlayerProjectionParts {
        epoch,
        revision,
        confirmed_pose: Pose::try_new([0.0; 3], 0.0, 0.0).unwrap(),
        predicted_pose: None,
        journal: Vec::new(),
        correction: None,
        look_ray: None,
        movement: MovementIntent::try_new(None, true).unwrap(),
    })
    .unwrap();
    let audio = AudioProjectionState::try_new().unwrap();
    let lifecycle = LifecycleProjectionState::try_new(1).unwrap();
    let diagnostics = DiagnosticProjectionState::try_new(
        ProducerIdentity::try_new([0; 20], [0; 32]).unwrap(),
        QueueCounters::try_new(0, 0, 0, 0, 0, 0, 0).unwrap(),
        ErrorClassCounters::try_new(0, 0, 0, 0, 0, 0).unwrap(),
    )
    .unwrap();
    let view = ProjectionView::try_new(crate::presentation::ProjectionViewParts {
        mirror: &mirror,
        observations: &[],
        input: &input,
        player: &player,
        audio: &audio,
        lifecycle: &lifecycle,
        diagnostics: &diagnostics,
        frame_epoch: epoch,
        frame_revision: revision,
        frame_index: 1,
        limits: &limits,
    })
    .unwrap();
    let params = crate::runtime_data::worldgen_params(
        42,
        domain::WorldPreset::Default,
        Dimension::OVERWORLD,
        true,
    )
    .unwrap();
    publisher.prepare_with_dispatch_limit(
        &view,
        queue,
        selection,
        crate::presentation::family_terrain::TerrainPrepareRequest {
            center: ChunkPos::new(0, 0),
            params: &params,
            budget,
            far_jobs,
        },
    )
}

#[test]
fn real_near_publication_replacement_survives_failed_frame_and_retires_on_retry() {
    use crate::contracts::{ConfirmedRevision, FAMILY_TERRAIN, FamilyKey};
    use crate::preparation::{LodConfig, LodStep};
    use crate::presentation::frame::{FamilyFrame, FamilyRecords, PresentationFrame};
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let chunk = ChunkPos::new(-2, -6);
    let mut world = WorldConfirmed::default();
    for dx in -1..=1 {
        for dz in -1..=1 {
            column(
                &mut world,
                Dimension::OVERWORLD,
                ChunkPos::new(chunk.x() + dx, chunk.z() + dz),
                1,
            );
        }
    }
    write(&mut world, chunk, 1, -56, 2);
    let (mut scheduler, mut queue, mut publisher) = owners(limits);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    let mut selection = crate::preparation::lod::LodSelection::new(
        scheduler.epoch,
        Dimension::OVERWORLD,
        LodConfig::try_new(
            true,
            2,
            3,
            LodStep::Four,
            24 * super::super::lod::static_charge_bytes(LodStep::Four),
        )
        .unwrap(),
        1,
    );
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::OVERWORLD,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        1
    );
    let first = stage(
        StageContext {
            world: &world,
            epoch: scheduler.epoch,
            limits,
            budget: one,
            far_jobs: 0,
        },
        &mut publisher,
        &mut queue,
        &mut selection,
    )
    .unwrap();
    assert_eq!(first.processed_meshes(), 1);
    assert_eq!(queue.tickets_issued(), 1);
    assert_eq!(selection.in_flight_len(), 0);
    let old = *first.records()[0].resource().unwrap();
    assert!(
        matches!(queue.prepared_resource(&old).unwrap().as_ref(),PreparedGeometry::Near(quads) if quads.len()==6)
    );
    publisher.commit(&mut queue, first);
    column(
        &mut world,
        Dimension::OVERWORLD,
        ChunkPos::new(chunk.x() + 1, chunk.z()),
        2,
    );
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::OVERWORLD,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        1
    );
    let replacement = stage(
        StageContext {
            world: &world,
            epoch: scheduler.epoch,
            limits,
            budget: one,
            far_jobs: 0,
        },
        &mut publisher,
        &mut queue,
        &mut selection,
    )
    .unwrap();
    assert_eq!(replacement.processed_meshes(), 1);
    assert_eq!(replacement.records().len(), 2);
    let new = *replacement.records()[1].resource().unwrap();
    assert_eq!(new.content_revision(), old.content_revision());
    assert!(new.generation() > old.generation());
    let wrong_epoch = PresentationFrame::try_new(
        SessionEpoch::try_new(2).unwrap(),
        ConfirmedRevision::new(1),
        1,
        vec![
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_TERRAIN).unwrap(),
                FamilyRecords::Terrain(replacement.records().to_vec()),
            )
            .unwrap(),
        ],
    );
    assert_eq!(
        wrong_epoch.unwrap().validate(&limits),
        Err(ClientError::InvalidInput)
    );
    drop(replacement);
    assert_eq!(publisher.published_resources(), &[old]);
    assert!(queue.prepared_resource(&old).is_ok());
    let retry = stage(
        StageContext {
            world: &world,
            epoch: scheduler.epoch,
            limits,
            budget: ClientWorkBudget::try_new(0, 0).unwrap(),
            far_jobs: 0,
        },
        &mut publisher,
        &mut queue,
        &mut selection,
    )
    .unwrap();
    assert_eq!(retry.processed_meshes(), 0);
    assert_eq!(retry.records().len(), 2);
    publisher.commit(&mut queue, retry);
    assert_eq!(publisher.published_resources(), &[new]);
    assert!(queue.prepared_resource(&old).is_err());
    assert_eq!(queue.retained_resources(), 1);
}

#[test]
fn remaining_far_allowance_bounds_admissions_and_reports_only_actual_work() {
    use crate::preparation::{LodConfig, LodStep};
    let limits = ClientLimits::try_new().unwrap();
    let world = WorldConfirmed::default();
    let (scheduler, mut queue, mut publisher) = owners(limits);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    let mut selection = crate::preparation::lod::LodSelection::new(
        scheduler.epoch,
        Dimension::OVERWORLD,
        LodConfig::try_new(
            true,
            2,
            3,
            LodStep::Four,
            24 * super::super::lod::static_charge_bytes(LodStep::Four),
        )
        .unwrap(),
        1,
    );
    let empty = stage(
        StageContext {
            world: &world,
            epoch: scheduler.epoch,
            limits,
            budget: one,
            far_jobs: 1,
        },
        &mut publisher,
        &mut queue,
        &mut selection,
    )
    .unwrap();
    assert_eq!(empty.processed_meshes(), 0);
    assert_eq!(queue.tickets_issued(), 1);
    assert_eq!(queue.pending_jobs(), 1);
    publisher.commit(&mut queue, empty);
    let built = stage(
        StageContext {
            world: &world,
            epoch: scheduler.epoch,
            limits,
            budget: one,
            far_jobs: 0,
        },
        &mut publisher,
        &mut queue,
        &mut selection,
    )
    .unwrap();
    assert_eq!(built.processed_meshes(), 1);
    assert_eq!(queue.tickets_issued(), 1);
    assert_eq!(queue.pending_jobs(), 0);
    assert_eq!(built.records().len(), 1);
    publisher.commit(&mut queue, built);
}

#[test]
fn real_near_admission_builds_six_stone_quads_and_unchanged_rotation_has_no_new_ticket() {
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let chunk = ChunkPos::new(-2, -6);
    let mut world = WorldConfirmed::default();
    column(&mut world, Dimension::OVERWORLD, chunk, 1);
    for dx in -1..=1 {
        for dz in -1..=1 {
            if dx != 0 || dz != 0 {
                column(
                    &mut world,
                    Dimension::OVERWORLD,
                    ChunkPos::new(chunk.x() + dx, chunk.z() + dz),
                    1,
                );
            }
        }
    }
    write(&mut world, chunk, 1, -56, 2);
    let (mut scheduler, mut queue, mut publisher) = owners(limits);
    let budget = ClientWorkBudget::try_new(0, 216).unwrap();
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::OVERWORLD,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        216
    );
    assert_eq!(queue.work(budget), 216);
    let mut stone = None;
    while let Some(result) = queue.poll_ready() {
        if *result.key().key() == TerrainKey::Section(SectionKey::try_new(chunk, 0).unwrap()) {
            let geometry = result.outcome().as_ref().unwrap();
            assert!(matches!(geometry.as_ref(),PreparedGeometry::Near(quads) if quads.len()==6));
            stone = Some(*result.key());
        }
    }
    assert!(stone.is_some());
    assert_eq!(scheduler.metadata_count(), 216);
    let tickets = queue.tickets_issued();
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::OVERWORLD,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: ClientWorkBudget::try_new(0, 1).unwrap()
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        0
    );
    assert_eq!(queue.tickets_issued(), tickets);
    assert!(queue.owns_key(&stone.unwrap()));
}

#[test]
fn predicted_break_and_rollback_rebuild_only_touching_meshes() {
    let dim = Dimension::OVERWORLD;
    let left = ChunkPos::new(-1, -1);
    let right = ChunkPos::new(0, -1);
    let target = BlockPos::new(-1, -48, -5);
    let other = BlockPos::new(0, -48, -5);
    let mut world = WorldConfirmed::default();
    column(&mut world, dim, left, 1);
    column(&mut world, dim, right, 1);
    write_at(&mut world, target, 1, 2);
    write_at(&mut world, other, 1, 2);
    write_at(&mut world, BlockPos::new(-1, -49, -5), 2, 2);
    let (mut scheduler, mut queue, mut publisher) = owners(ClientLimits::try_new().unwrap());
    let registry = mesh_registry().unwrap();
    let budget = ClientWorkBudget::try_new(0, 48).unwrap();
    let mut build = |prediction, count| {
        assert_eq!(
            scheduler
                .dispatch(
                    NearDispatch {
                        world: &world,
                        dimension: dim,
                        center: left,
                        predicted_break: prediction,
                        registry: &registry,
                        budget
                    },
                    &mut publisher,
                    &mut queue
                )
                .unwrap(),
            count
        );
        queue.work(budget);
        let mut faces = BTreeMap::new();
        while let Some(result) = queue.poll_ready() {
            let TerrainKey::Section(section) = result.key().key() else {
                panic!()
            };
            let PreparedGeometry::Near(quads) = result.outcome().as_ref().unwrap().as_ref() else {
                panic!()
            };
            faces.insert((section.chunk(), section.section()), quads.len());
        }
        assert_eq!(faces.len(), count);
        faces
    };
    let original = build(None, 48);
    assert_eq!(original[&(left, 1)], 4);
    assert_eq!(original[&(right, 1)], 5);
    assert_eq!(original[&(left, 0)], 5);
    let hidden = build(Some(target), 4);
    assert_eq!(hidden[&(left, 1)], 0);
    assert_eq!(hidden[&(right, 1)], 6);
    assert_eq!(hidden[&(left, 0)], 6);
    assert_eq!(world.block_at(dim, target), Some(2));
    build(Some(target), 0);
    let swapped = build(Some(other), 4);
    assert_eq!(swapped[&(left, 1)], 5);
    assert_eq!(swapped[&(right, 1)], 0);
    let restored = build(None, 4);
    for (key, count) in restored {
        assert_eq!(count, original[&key]);
    }
    build(None, 0);
}

#[test]
fn correction_supersedes_pending_predicted_mesh_before_delivery() {
    let dim = Dimension::OVERWORLD;
    let chunk = ChunkPos::new(-1, -1);
    let pos = BlockPos::new(-5, 19, -5);
    let mut world = WorldConfirmed::default();
    column(&mut world, dim, chunk, 1);
    write_at(&mut world, pos, 1, 2);
    let (mut scheduler, mut queue, mut publisher) = owners(ClientLimits::try_new().unwrap());
    let registry = mesh_registry().unwrap();
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    for target in [Some(pos), None] {
        assert_eq!(
            scheduler
                .dispatch(
                    NearDispatch {
                        world: &world,
                        dimension: dim,
                        center: chunk,
                        predicted_break: target,
                        registry: &registry,
                        budget: one
                    },
                    &mut publisher,
                    &mut queue
                )
                .unwrap(),
            1
        );
    }
    queue.work(one);
    assert!(queue.poll_ready().is_none());
    queue.work(one);
    let restored = queue.poll_ready().unwrap();
    assert_eq!(
        *restored.key().key(),
        TerrainKey::Section(SectionKey::try_new(chunk, 5).unwrap())
    );
    assert!(
        matches!(restored.outcome().as_ref().unwrap().as_ref(), PreparedGeometry::Near(quads) if quads.len() == 6)
    );
}

#[test]
fn changed_neighbor_admits_new_generation_without_changing_center_revision() {
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let chunk = ChunkPos::new(-2, -6);
    let neighbor = ChunkPos::new(-1, -6);
    let mut world = WorldConfirmed::default();
    column(&mut world, Dimension::OVERWORLD, chunk, 1);
    column(&mut world, Dimension::OVERWORLD, neighbor, 1);
    let (mut scheduler, mut queue, mut publisher) = owners(limits);
    let budget = ClientWorkBudget::try_new(0, 1).unwrap();
    scheduler
        .dispatch(
            NearDispatch {
                world: &world,
                dimension: Dimension::OVERWORLD,
                center: chunk,
                predicted_break: None,
                registry: &registry,
                budget,
            },
            &mut publisher,
            &mut queue,
        )
        .unwrap();
    queue.work(budget);
    let first = queue.poll_ready().unwrap();
    column(&mut world, Dimension::OVERWORLD, neighbor, 2);
    scheduler
        .dispatch(
            NearDispatch {
                world: &world,
                dimension: Dimension::OVERWORLD,
                center: chunk,
                predicted_break: None,
                registry: &registry,
                budget,
            },
            &mut publisher,
            &mut queue,
        )
        .unwrap();
    queue.work(budget);
    let second = queue.poll_ready().unwrap();
    assert_eq!(
        second.key().content_revision(),
        first.key().content_revision()
    );
    assert!(second.key().generation() > first.key().generation());
    assert_ne!(second.key().job_id(), first.key().job_id());
    assert!(queue.prepared_resource(first.key()).is_ok());
}

#[test]
fn zero_budget_metadata_and_byte_caps_preserve_retry_source() {
    let registry = mesh_registry().unwrap();
    let chunk = ChunkPos::new(0, 0);
    let mut world = WorldConfirmed::default();
    column(&mut world, Dimension::OVERWORLD, chunk, 1);
    let (mut scheduler, mut queue, mut publisher) = owners(limits(1, 64 << 20));
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::OVERWORLD,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: ClientWorkBudget::try_new(0, 0).unwrap()
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        0
    );
    assert_eq!(queue.tickets_issued(), 0);
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::OVERWORLD,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        1
    );
    let next = scheduler.next_job_id;
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::OVERWORLD,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        0
    );
    assert_eq!(scheduler.next_job_id, next);
    assert_eq!(scheduler.metadata_count(), 1);
    queue.work(one);
    let first = queue.poll_ready().unwrap();
    queue.forget(first.key()).unwrap();
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::OVERWORLD,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        1
    );
    let (mut tiny, mut tiny_queue, mut tiny_publisher) = owners(limits(1, 1));
    assert_eq!(
        tiny.dispatch(
            NearDispatch {
                world: &world,
                dimension: Dimension::OVERWORLD,
                center: chunk,
                predicted_break: None,
                registry: &registry,
                budget: one
            },
            &mut tiny_publisher,
            &mut tiny_queue
        ),
        Err(ClientError::Capacity)
    );
    assert_eq!(tiny_queue.tickets_issued(), 0);
    assert_eq!(tiny.metadata_count(), 0);
    assert_eq!(tiny.next_job_id, 1);
}

#[test]
fn ordinary_metadata_skips_but_coordinate_and_job_id_overflow_reject_before_admission() {
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let mut world =
        WorldConfirmed::default().with_chunk(Dimension::OVERWORLD, ChunkPos::new(0, 0), 1);
    let chunk = ChunkPos::new(1, 0);
    column(&mut world, Dimension::OVERWORLD, chunk, 1);
    let (mut scheduler, mut queue, mut publisher) = owners(limits);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::OVERWORLD,
                    center: ChunkPos::new(0, 0),
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        1
    );
    queue.work(one);
    assert_eq!(
        *queue.poll_ready().unwrap().key().key(),
        TerrainKey::Section(SectionKey::try_new(chunk, 0).unwrap())
    );
    for extreme in [ChunkPos::new(i32::MAX, 0), ChunkPos::new(0, i32::MIN)] {
        let world = WorldConfirmed::default().with_chunk(Dimension::OVERWORLD, extreme, 1);
        let (mut scheduler, mut queue, mut publisher) = owners(limits);
        assert_eq!(
            scheduler.dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::OVERWORLD,
                    center: ChunkPos::new(0, 0),
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            ),
            Err(ClientError::InvalidInput)
        );
        assert_eq!(queue.tickets_issued(), 0);
        assert_eq!(queue.charge(), 0);
        assert_eq!(scheduler.metadata_count(), 0);
    }
    let (mut scheduler, mut queue, mut publisher) = owners(limits);
    scheduler.next_job_id = u64::MAX;
    assert_eq!(
        scheduler.dispatch(
            NearDispatch {
                world: &world,
                dimension: Dimension::OVERWORLD,
                center: ChunkPos::new(0, 0),
                predicted_break: None,
                registry: &registry,
                budget: one
            },
            &mut publisher,
            &mut queue
        ),
        Err(ClientError::Capacity)
    );
    assert_eq!(queue.tickets_issued(), 0);
    assert_eq!(queue.charge(), 0);
    assert_eq!(scheduler.next_job_id, u64::MAX);
}

#[test]
fn dimension_and_forget_prune_metadata_without_releasing_published_resources() {
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let chunk = ChunkPos::new(0, 0);
    let mut world = WorldConfirmed::default();
    column(&mut world, Dimension::OVERWORLD, chunk, 1);
    column(&mut world, Dimension::DEPTHS, chunk, 1);
    let (mut scheduler, mut queue, mut publisher) = owners(limits);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    scheduler
        .dispatch(
            NearDispatch {
                world: &world,
                dimension: Dimension::OVERWORLD,
                center: chunk,
                predicted_break: None,
                registry: &registry,
                budget: one,
            },
            &mut publisher,
            &mut queue,
        )
        .unwrap();
    let mut selection = crate::preparation::lod::LodSelection::new(
        scheduler.epoch,
        Dimension::OVERWORLD,
        crate::preparation::LodConfig::try_new(false, 2, 3, crate::preparation::LodStep::Four, 1)
            .unwrap(),
        1,
    );
    let first = stage(
        StageContext {
            world: &world,
            epoch: scheduler.epoch,
            limits,
            budget: one,
            far_jobs: 0,
        },
        &mut publisher,
        &mut queue,
        &mut selection,
    )
    .unwrap();
    let old = *first.records()[0].resource().unwrap();
    publisher.commit(&mut queue, first);
    assert_eq!(publisher.published_resources(), &[old]);
    scheduler
        .dispatch(
            NearDispatch {
                world: &world,
                dimension: Dimension::DEPTHS,
                center: chunk,
                predicted_break: None,
                registry: &registry,
                budget: one,
            },
            &mut publisher,
            &mut queue,
        )
        .unwrap();
    assert_eq!(scheduler.metadata_count(), 1);
    assert!(queue.prepared_resource(&old).is_ok());
    assert_eq!(publisher.published_resources(), &[old]);
    world.remove_chunk(Dimension::DEPTHS, chunk);
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::DEPTHS,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        0
    );
    assert_eq!(scheduler.metadata_count(), 0);
    assert!(queue.prepared_resource(&old).is_ok());
    assert_eq!(publisher.published_resources(), &[old]);
    column(&mut world, Dimension::DEPTHS, chunk, 1);
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: Dimension::DEPTHS,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        1
    );
}

#[test]
fn streaming_neighbor_edit_cancels_worker_before_draining_even_when_admissions_pause() {
    let mut world = WorldConfirmed::default();
    let chunk = ChunkPos::new(0, 0);
    let neighbor = ChunkPos::new(1, 0);
    let dim = Dimension::OVERWORLD;
    column(&mut world, dim, chunk, 1);
    column(&mut world, dim, neighbor, 1);
    write(&mut world, chunk, 1, -60, 2);
    let registry = mesh_registry().unwrap();
    let (mut scheduler, queue, mut publisher) = owners(ClientLimits::try_new().unwrap());
    let mut queue = queue.parallel_near(true);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        1
    );
    let key = scheduler.admitted.values().next().unwrap().key;
    assert_eq!(queue.work(one), 0);
    column(&mut world, dim, neighbor, 2);
    let pause = ClientWorkBudget::try_new(0, 0).unwrap();
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: pause
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        0
    );
    assert_eq!(scheduler.metadata_count(), 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while queue.pending_jobs() != 0 {
        assert!(std::time::Instant::now() < deadline);
        queue.work(one);
        std::thread::yield_now();
    }
    assert!(queue.poll_ready().is_none());
    assert!(!queue.owns_key(&key));
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget: one
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        1
    );
    assert!(scheduler.admitted.values().next().unwrap().key.generation() > key.generation());
}

#[test]
fn streaming_skips_known_air_until_a_block_appears() {
    let dim = Dimension::OVERWORLD;
    let chunk = ChunkPos::new(-1, 0);
    let mut world = WorldConfirmed::default();
    column(&mut world, dim, chunk, 1);
    let registry = mesh_registry().unwrap();
    let (mut scheduler, queue, mut publisher) = owners(ClientLimits::try_new().unwrap());
    let mut queue = queue.parallel_near(true);
    let budget = ClientWorkBudget::try_new(0, 32).unwrap();
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        0
    );
    assert_eq!(queue.tickets_issued(), 0);
    write(&mut world, chunk, 1, 73, 2);
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        1
    );
    assert_eq!(queue.pending_jobs(), 1);
}

#[test]
fn near_material_and_light_follow_predicted_breaks_and_neighbor_replacement() {
    use crate::preparation::{LodConfig, LodStep};
    use crate::presentation::TerrainMaterial::{Cutout, Opaque, Water};

    let dim = Dimension::OVERWORLD;
    let center = ChunkPos::new(0, 0);
    let neighbor = ChunkPos::new(1, 0);
    let torch = BlockPos::new(7, 20, 7);
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    let publish = |world: &WorldConfirmed, prediction| {
        let (mut scheduler, mut queue, mut publisher) = owners(limits);
        scheduler
            .dispatch(
                NearDispatch {
                    world,
                    dimension: dim,
                    center,
                    predicted_break: prediction,
                    registry: &registry,
                    budget: one,
                },
                &mut publisher,
                &mut queue,
            )
            .unwrap();
        let mut selection = crate::preparation::lod::LodSelection::new(
            scheduler.epoch,
            dim,
            LodConfig::try_new(false, 2, 3, LodStep::Four, 4 << 20).unwrap(),
            1,
        );
        let frame = stage(
            StageContext {
                world,
                epoch: scheduler.epoch,
                limits,
                budget: one,
                far_jobs: 0,
            },
            &mut publisher,
            &mut queue,
            &mut selection,
        )
        .unwrap();
        let [record] = frame.records() else {
            panic!("expected one near record")
        };
        assert_eq!(
            *record.key(),
            TerrainKey::Section(SectionKey::try_new(center, 5).unwrap())
        );
        (
            *record.material(),
            record.light().sky(),
            record.light().block(),
        )
    };

    let mut world = WorldConfirmed::default();
    column(&mut world, dim, center, 1);
    write_at(&mut world, BlockPos::new(7, 19, 7), 1, 2);
    write_at(&mut world, torch, 2, 71);
    assert_eq!(publish(&world, None), (Cutout, 15, 14));
    assert_eq!(publish(&world, Some(torch)), (Opaque, 15, 0));
    assert_eq!(publish(&world, None), (Cutout, 15, 14));

    column(&mut world, dim, neighbor, 1);
    write(&mut world, neighbor, 1, 20, 27);
    assert_eq!(publish(&world, None), (Water, 15, 14));
    world.remove_chunk(dim, neighbor);
    column(&mut world, dim, neighbor, 2);
    assert_eq!(publish(&world, None), (Cutout, 15, 14));
    write_at(&mut world, torch, 3, 0);
    assert_eq!(publish(&world, None), (Opaque, 15, 0));
}

#[test]
fn far_coverage_waits_for_every_surface_section_of_a_confirmed_column() {
    use crate::preparation::{LodConfig, LodStep, TilePos, lod::LodSelection};
    use engine::native::contracts::LodFace;
    let limits = ClientLimits::try_new().unwrap();
    let dimension = Dimension::OVERWORLD;
    let registry = mesh_registry().unwrap();
    let chunk = ChunkPos::new(-1, -1);
    let mut world = WorldConfirmed::default();
    column(&mut world, dimension, chunk, 1);
    write(&mut world, chunk, 1, -56, 2);
    write_at(&mut world, BlockPos::new(-10, 64, -10), 2, 2);
    let (mut scheduler, mut queue, mut publisher) = owners(limits);
    let config = LodConfig::try_new(true, 2, 2, LodStep::Four, u32::MAX).unwrap();
    let mut selection = LodSelection::new(scheduler.epoch, dimension, config, 1);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    let all = ClientWorkBudget::try_new(0, 32).unwrap();
    for step in [0u8, 1, 2] {
        if step > 0 {
            assert_eq!(
                scheduler
                    .dispatch(
                        NearDispatch {
                            world: &world,
                            dimension,
                            center: chunk,
                            predicted_break: None,
                            registry: &registry,
                            budget: one
                        },
                        &mut publisher,
                        &mut queue
                    )
                    .unwrap(),
                1
            );
        }
        let proposal = stage(
            StageContext {
                world: &world,
                epoch: scheduler.epoch,
                limits,
                budget: all,
                far_jobs: 8,
            },
            &mut publisher,
            &mut queue,
            &mut selection,
        )
        .unwrap();
        publisher.commit(&mut queue, proposal);
        if step == 0 {
            continue;
        }
        let tile = publisher
            .published_resources()
            .iter()
            .find(|k| *k.key() == TerrainKey::LodTile(TilePos::new(-1, -1)))
            .unwrap();
        let geometry = queue.prepared_resource(tile).unwrap();
        let PreparedGeometry::Far(quads) = geometry.as_ref() else {
            panic!("expected far shell")
        };
        let tops = quads.iter().filter(|q| q.face() == LodFace::Top);
        let mut overlap = 0;
        for q in tops {
            for x in q.x()..q.x() + i32::from(q.w()) {
                for z in q.z()..q.z() + i32::from(q.d()) {
                    if x >= -16 && z >= -16 {
                        overlap += 1;
                    }
                }
            }
        }
        assert_eq!(overlap, if step == 2 { 0 } else { 256 });
    }
}

#[test]
fn full_arena_refreshes_the_surviving_neighbor_after_a_forget() {
    use crate::preparation::{LodConfig, LodStep, TilePos, lod::LodSelection};
    let dim = Dimension::OVERWORLD;
    let registry = mesh_registry().unwrap();
    let mut world = WorldConfirmed::default();
    let current = ChunkPos::new(0, 0);
    let forgotten = ChunkPos::new(-1, 0);
    for chunk in [current, forgotten] {
        column(&mut world, dim, chunk, 1);
        write_at(&mut world, BlockPos::new(chunk.x() * 16, 4, 8), 1, 2);
    }
    let limits = limits(2, ClientLimits::MAX_PREPARATION_BYTES);
    let (mut scheduler, queue, mut publisher) = owners(limits);
    let mut queue = queue.parallel_near(true);
    let config = LodConfig::try_new(
        true,
        2,
        2,
        LodStep::Four,
        super::super::lod::static_charge_bytes(LodStep::Four),
    )
    .unwrap();
    let mut selection = LodSelection::new(scheduler.epoch, dim, config, 1);
    let budget = ClientWorkBudget::try_new(0, 2).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut step =
        |world: &WorldConfirmed, publisher: &mut TerrainPublisher, queue: &mut PreparationQueue| {
            let near = scheduler
                .dispatch(
                    NearDispatch {
                        world,
                        dimension: dim,
                        center: current,
                        predicted_break: None,
                        registry: &registry,
                        budget,
                    },
                    publisher,
                    queue,
                )
                .unwrap();
            let proposal = stage(
                StageContext {
                    world,
                    epoch: scheduler.epoch,
                    limits,
                    budget,
                    far_jobs: 2 - near as u16,
                },
                publisher,
                queue,
                &mut selection,
            )
            .unwrap();
            assert!(proposal.processed_meshes() <= 2);
            assert!(queue.charge() <= limits.preparation_bytes());
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
            proposal
        };
    while publisher.published_resources().len() < 2 {
        let proposal = step(&world, &mut publisher, &mut queue);
        publisher.commit(&mut queue, proposal);
    }
    let old = *publisher
        .published_resources()
        .iter()
        .find(|k| matches!(k.key(), TerrainKey::Section(s) if s.chunk() == current))
        .unwrap();
    assert_eq!(queue.prepared_resource(&old).unwrap().quads(), 6);
    world.remove_chunk(dim, forgotten);
    let mut abandoned = false;
    for _ in 0..8 {
        let proposal = step(&world, &mut publisher, &mut queue);
        if !abandoned
            && proposal
                .records()
                .iter()
                .filter_map(|r| r.resource())
                .any(|key| key.key() == old.key())
        {
            drop(proposal);
            assert_eq!(queue.prepared_resource(&old).unwrap().quads(), 6);
            abandoned = true;
        } else {
            publisher.commit(&mut queue, proposal);
        }
        while queue.pending_jobs() != 0 {
            queue.work(budget);
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
    let keys = publisher.published_resources();
    assert!(
        keys.iter()
            .any(|k| *k.key() == TerrainKey::LodTile(TilePos::new(-1, 0)))
    );
    let refreshed = keys.iter().find(|k| k.key() == old.key()).unwrap();
    assert_eq!(queue.prepared_resource(refreshed).unwrap().quads(), 5);
    assert!(abandoned);
    assert!(queue.prepared_resource(&old).is_err());
    assert_eq!(queue.retained_resources(), 2);
    assert_eq!(publisher.summary_slots(), 1);
    let charge = queue.charge();
    assert_eq!(
        queue.invalidate(old.epoch()).bytes_released(),
        charge as u64
    );
}

#[test]
fn tight_refresh_budget_never_stalls_frame_publication() {
    use crate::preparation::{LodConfig, LodStep, lod::LodSelection, native, registry_allocation};
    use engine::native::contracts::MeshQuad;

    let dim = Dimension::OVERWORLD;
    let registry = mesh_registry().unwrap();
    let input = PAYLOAD_BYTES + registry_allocation(&registry);
    let output = 1 + PreparedGeometry::MAX_SECTION_QUADS * size_of::<MeshQuad>();
    let first_peak = input + native::NEAR_SCRATCH_BYTES + output;
    let published_bytes = 1 + 6 * size_of::<MeshQuad>();
    for (slots, spare) in [
        (2, 0),
        (1, 0),
        (1, published_bytes - 1),
        (1, published_bytes),
    ] {
        let limits = limits(slots, first_peak + spare);
        let (mut scheduler, queue, mut publisher) = owners(limits);
        let mut queue = queue.parallel_near(true);
        let config = LodConfig::try_new(false, 2, 2, LodStep::Four, 0).unwrap();
        let mut selection = LodSelection::new(scheduler.epoch, dim, config, 1);
        let budget = ClientWorkBudget::try_new(0, 1).unwrap();
        let mut world = WorldConfirmed::default();
        let neighbor = ChunkPos::new(1, 0);
        column(&mut world, dim, ChunkPos::new(0, 0), 1);
        column(&mut world, dim, neighbor, 1);
        write_at(&mut world, BlockPos::new(15, 4, 8), 1, 2);

        let mut step = |world: &WorldConfirmed,
                        publisher: &mut TerrainPublisher,
                        queue: &mut PreparationQueue| {
            let admitted = scheduler
                .dispatch(
                    NearDispatch {
                        world,
                        dimension: dim,
                        center: ChunkPos::new(0, 0),
                        predicted_break: None,
                        registry: &registry,
                        budget,
                    },
                    publisher,
                    queue,
                )
                .unwrap();
            let proposal = stage(
                StageContext {
                    world,
                    epoch: scheduler.epoch,
                    limits,
                    budget,
                    far_jobs: 0,
                },
                publisher,
                queue,
                &mut selection,
            )
            .expect("a deferred refresh must not fail the frame");
            assert_eq!(usize::from(proposal.processed_meshes()), admitted);
            publisher.commit(queue, proposal);
            assert!(queue.charge() <= limits.preparation_bytes());
            assert_eq!(publisher.summary_slots(), 1);
            let key = publisher.published_resources()[0];
            (key, queue.prepared_resource(&key).unwrap().quads())
        };

        let original = step(&world, &mut publisher, &mut queue);
        assert_eq!(original.1, 6);
        assert_eq!(queue.charge(), published_bytes);
        world.remove_chunk(dim, neighbor);
        for _ in 0..3 {
            let current = step(&world, &mut publisher, &mut queue);
            if spare < published_bytes {
                assert_eq!(current, original);
                assert_eq!(queue.tickets_issued(), 1);
                assert_eq!(queue.charge(), published_bytes);
            } else {
                assert_ne!(current.0, original.0);
                assert_eq!(current.1, 5);
                assert_eq!(queue.tickets_issued(), 2);
            }
        }
    }
}

#[test]
fn streaming_block_edit_keeps_untouched_and_replacing_sections_live_until_swap() {
    use crate::FamilyOperation;
    use crate::preparation::{LodConfig, LodStep, lod::LodSelection};
    use domain::blocks::{AIR, DIRT, GRASS};

    let dim = Dimension::OVERWORLD;
    let registry = mesh_registry().unwrap();
    let limits = ClientLimits::try_new().unwrap();
    let (mut scheduler, queue, mut publisher) = owners(limits);
    let mut queue = queue.parallel_near(true);
    let config = LodConfig::try_new(false, 2, 2, LodStep::Four, 0).unwrap();
    let mut selection = LodSelection::new(scheduler.epoch, dim, config, 1);
    let budget = ClientWorkBudget::try_new(0, 8).unwrap();

    let mut world = WorldConfirmed::default();
    let chunk = ChunkPos::new(0, 0);
    let neighbor = ChunkPos::new(1, 0);
    column(&mut world, dim, chunk, 1);
    column(&mut world, dim, neighbor, 1);
    let initial = BlockChanges::try_new(BlockChangesParts {
        dimension: dim,
        chunk,
        base_revision: 1,
        new_revision: 2,
        changes: vec![
            BlockChange::try_new(BlockPos::new(4, 68, 4), GRASS).unwrap(),
            BlockChange::try_new(BlockPos::new(8, 132, 8), GRASS).unwrap(),
        ]
        .into_boxed_slice(),
    })
    .unwrap();
    world.apply_changes(&initial, &limits).unwrap();
    write_at(&mut world, BlockPos::new(16, 68, 4), 1, GRASS);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while publisher.published_resources().len() < 3 {
        assert!(std::time::Instant::now() < deadline);
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget,
                },
                &mut publisher,
                &mut queue,
            )
            .unwrap();
        let proposal = stage(
            StageContext {
                world: &world,
                epoch: scheduler.epoch,
                limits,
                budget,
                far_jobs: 0,
            },
            &mut publisher,
            &mut queue,
            &mut selection,
        )
        .unwrap();
        publisher.commit(&mut queue, proposal);
        std::thread::yield_now();
    }
    let published_before = publisher.published_resources().to_vec();
    let sec8 = TerrainKey::Section(SectionKey::try_new(chunk, 8).unwrap());
    let sec12 = TerrainKey::Section(SectionKey::try_new(chunk, 12).unwrap());
    let nb8 = TerrainKey::Section(SectionKey::try_new(neighbor, 8).unwrap());
    let old_sec8 = *published_before.iter().find(|k| *k.key() == sec8).unwrap();
    let old_sec12 = *published_before.iter().find(|k| *k.key() == sec12).unwrap();
    let old_nb8 = *published_before.iter().find(|k| *k.key() == nb8).unwrap();

    write_at(&mut world, BlockPos::new(4, 68, 4), 2, DIRT);
    let admitted = scheduler
        .dispatch(
            NearDispatch {
                world: &world,
                dimension: dim,
                center: chunk,
                predicted_break: None,
                registry: &registry,
                budget,
            },
            &mut publisher,
            &mut queue,
        )
        .unwrap();
    assert_eq!(admitted, 1, "only the edited section should re-admit");
    let mut swapped = false;
    while !swapped {
        assert!(std::time::Instant::now() < deadline);
        let proposal = stage(
            StageContext {
                world: &world,
                epoch: scheduler.epoch,
                limits,
                budget,
                far_jobs: 0,
            },
            &mut publisher,
            &mut queue,
            &mut selection,
        )
        .unwrap();
        let removes_sec8 = proposal
            .records()
            .iter()
            .any(|r| *r.key() == sec8 && r.header().operation() == FamilyOperation::Remove);
        let upserts_sec8 = proposal
            .records()
            .iter()
            .any(|r| *r.key() == sec8 && r.header().operation() == FamilyOperation::Upsert);
        assert!(
            !removes_sec8 || upserts_sec8,
            "edited section must not blink out before replacement arrives"
        );
        swapped = upserts_sec8;
        publisher.commit(&mut queue, proposal);
        std::thread::yield_now();
    }
    let published_after = publisher.published_resources();
    assert!(
        published_after.contains(&old_sec12),
        "untouched section 12 stays live"
    );
    assert!(
        published_after.contains(&old_nb8),
        "neighbor section 8 stays live"
    );
    let new_sec8 = *published_after.iter().find(|k| *k.key() == sec8).unwrap();
    assert_ne!(new_sec8, old_sec8);
    assert_eq!(new_sec8.content_revision(), 3);

    write_at(&mut world, BlockPos::new(4, 68, 4), 3, AIR);
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center: chunk,
                    predicted_break: None,
                    registry: &registry,
                    budget
                },
                &mut publisher,
                &mut queue
            )
            .unwrap(),
        1
    );
    let proposal = stage(
        StageContext {
            world: &world,
            epoch: scheduler.epoch,
            limits,
            budget,
            far_jobs: 0,
        },
        &mut publisher,
        &mut queue,
        &mut selection,
    )
    .unwrap();
    assert!(
        proposal
            .records()
            .iter()
            .any(|r| *r.key() == sec8 && r.header().operation() == FamilyOperation::Remove)
    );
    publisher.commit(&mut queue, proposal);
    assert!(publisher.published_resources().contains(&old_sec12));
    assert!(
        !publisher
            .published_resources()
            .iter()
            .any(|k| *k.key() == sec8)
    );
}

#[test]
fn closer_chunks_and_surface_sections_dispatch_before_distant_chunks_and_bedrock() {
    use domain::blocks::STONE;

    let dim = Dimension::OVERWORLD;
    let registry = mesh_registry().unwrap();
    let limits = ClientLimits::try_new().unwrap();
    let (mut scheduler, queue, mut publisher) = owners(limits);
    let mut queue = queue.parallel_near(true);
    let near = ChunkPos::new(0, 0);
    let far = ChunkPos::new(3, 0);
    let mut world = WorldConfirmed::default();
    for chunk in [far, near] {
        column(&mut world, dim, chunk, 1);
        let edits = BlockChanges::try_new(BlockChangesParts {
            dimension: dim,
            chunk,
            base_revision: 1,
            new_revision: 2,
            changes: vec![
                BlockChange::try_new(BlockPos::new(chunk.x() * 16 + 4, -60, 4), STONE).unwrap(),
                BlockChange::try_new(BlockPos::new(chunk.x() * 16 + 4, 20, 4), STONE).unwrap(),
                BlockChange::try_new(BlockPos::new(chunk.x() * 16 + 4, 68, 4), STONE).unwrap(),
            ]
            .into_boxed_slice(),
        })
        .unwrap();
        world.apply_changes(&edits, &limits).unwrap();
    }

    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    let mut order = Vec::new();
    for _ in 0..6 {
        let admitted = scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center: near,
                    predicted_break: None,
                    registry: &registry,
                    budget: one,
                },
                &mut publisher,
                &mut queue,
            )
            .unwrap();
        assert_eq!(admitted, 1);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while queue.pending_jobs() != 0 {
            assert!(std::time::Instant::now() < deadline);
            queue.work(one);
            std::thread::yield_now();
        }
        let result = queue.poll_ready().unwrap();
        let TerrainKey::Section(section) = *result.key().key() else {
            panic!("expected near section")
        };
        order.push((section.chunk(), section.section()));
    }
    assert_eq!(
        order,
        vec![
            (near, 8),
            (far, 8),
            (near, 5),
            (near, 0),
            (far, 5),
            (far, 0),
        ]
    );
    assert_eq!(
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center: near,
                    predicted_break: None,
                    registry: &registry,
                    budget: one,
                },
                &mut publisher,
                &mut queue,
            )
            .unwrap(),
        0
    );
}

#[test]
fn streaming_skips_enclosed_uniform_solid_until_exposed_and_retires_when_sealed() {
    use crate::preparation::{LodConfig, LodStep, lod::LodSelection};
    use domain::blocks::{AIR, STONE};

    let dim = Dimension::OVERWORLD;
    let registry = mesh_registry().unwrap();
    let limits = ClientLimits::try_new().unwrap();
    let (mut scheduler, queue, mut publisher) = owners(limits);
    let mut queue = queue.parallel_near(true);
    let config = LodConfig::try_new(false, 2, 2, LodStep::Four, 0).unwrap();
    let mut selection = LodSelection::new(scheduler.epoch, dim, config, 1);
    let center = ChunkPos::new(0, 0);
    let east = ChunkPos::new(1, 0);
    let mut world = WorldConfirmed::default();
    for dx in -1..=1 {
        for dz in -1..=1 {
            let chunk = ChunkPos::new(dx, dz);
            let sections = Box::new(std::array::from_fn(|si| {
                PalettedSection::single(if si <= 5 { STONE } else { AIR }).unwrap()
            }));
            world
                .apply_snapshot(
                    &ChunkSnapshot::try_new(ChunkSnapshotParts {
                        dimension: dim,
                        chunk,
                        revision: 1,
                        sections,
                        biomes: domain::uniform_biome_column(domain::BiomeId::PLAINS),
                    })
                    .unwrap(),
                    &limits,
                )
                .unwrap();
        }
    }

    let sec2 = SectionKey::try_new(center, 2).unwrap();
    assert!(world.enclosed_uniform_solid(dim, sec2, &registry));
    let budget = ClientWorkBudget::try_new(0, 32).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        assert!(std::time::Instant::now() < deadline);
        let admitted = scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center,
                    predicted_break: None,
                    registry: &registry,
                    budget,
                },
                &mut publisher,
                &mut queue,
            )
            .unwrap();
        let proposal = stage(
            StageContext {
                world: &world,
                epoch: scheduler.epoch,
                limits,
                budget,
                far_jobs: 0,
            },
            &mut publisher,
            &mut queue,
            &mut selection,
        )
        .unwrap();
        publisher.commit(&mut queue, proposal);
        if admitted == 0 && queue.pending_jobs() == 0 {
            break;
        }
        std::thread::yield_now();
    }
    assert!(
        !scheduler.admitted.contains_key(&sec2),
        "enclosed uniform solid section should be skipped before mesh_view allocation"
    );
    assert!(
        !publisher
            .published_resources()
            .iter()
            .any(|k| *k.key() == TerrainKey::Section(sec2))
    );

    let border_pos = BlockPos::new(16, -24, 4);
    assert_eq!(
        east,
        ChunkPos::new(border_pos.x() >> 4, border_pos.z() >> 4)
    );
    write_at(&mut world, border_pos, 1, AIR);
    assert!(!world.enclosed_uniform_solid(dim, sec2, &registry));
    loop {
        assert!(std::time::Instant::now() < deadline);
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center,
                    predicted_break: None,
                    registry: &registry,
                    budget,
                },
                &mut publisher,
                &mut queue,
            )
            .unwrap();
        let proposal = stage(
            StageContext {
                world: &world,
                epoch: scheduler.epoch,
                limits,
                budget,
                far_jobs: 0,
            },
            &mut publisher,
            &mut queue,
            &mut selection,
        )
        .unwrap();
        publisher.commit(&mut queue, proposal);
        if publisher
            .published_resources()
            .iter()
            .any(|k| *k.key() == TerrainKey::Section(sec2))
        {
            break;
        }
        std::thread::yield_now();
    }
    let exposed_key = *publisher
        .published_resources()
        .iter()
        .find(|k| *k.key() == TerrainKey::Section(sec2))
        .unwrap();
    assert_eq!(queue.prepared_resource(&exposed_key).unwrap().quads(), 1);

    write_at(&mut world, border_pos, 2, STONE);
    assert!(world.enclosed_uniform_solid(dim, sec2, &registry));
    loop {
        assert!(std::time::Instant::now() < deadline);
        scheduler
            .dispatch(
                NearDispatch {
                    world: &world,
                    dimension: dim,
                    center,
                    predicted_break: None,
                    registry: &registry,
                    budget,
                },
                &mut publisher,
                &mut queue,
            )
            .unwrap();
        let proposal = stage(
            StageContext {
                world: &world,
                epoch: scheduler.epoch,
                limits,
                budget,
                far_jobs: 0,
            },
            &mut publisher,
            &mut queue,
            &mut selection,
        )
        .unwrap();
        publisher.commit(&mut queue, proposal);
        if let Some(current_key) = publisher
            .published_resources()
            .iter()
            .find(|k| *k.key() == TerrainKey::Section(sec2))
            && *current_key != exposed_key
        {
            assert_eq!(queue.prepared_resource(current_key).unwrap().quads(), 0);
            break;
        }
        std::thread::yield_now();
    }
}
