use super::records::camera_section_axis;
use super::test_records::{frame_record_with_camera, world_record};
use super::{BridgeTerrain, CameraSection, INGEST_DROP_LIMIT, TerrainInputs};
use crate::abi;
use crate::mesh_worker::SectionId;
use crate::quad_decode::TestQuad;
use crate::terrain_budget::TerrainBudgetStage;
use crate::terrain_resources::render_script::ScriptedBackend;
use std::thread;
use std::time::{Duration, Instant};

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_STEP: Duration = Duration::from_millis(1);

fn inputs() -> TerrainInputs {
    TerrainInputs {
        opaque: "res://test/opaque.tres".into(),
        cutout: "res://test/cutout.tres".into(),
        water: "res://test/water.tres".into(),
        scenario: "/root/TerrainNear".into(),
    }
}

fn section(x: i32, y: i32, z: i32, revision: u64) -> SectionId {
    SectionId {
        dimension: 0,
        x,
        y,
        z,
        revision,
    }
}

fn stone_quad() -> u64 {
    TestQuad::default().pack()
}

fn assembled() -> (BridgeTerrain, ScriptedBackend) {
    let (renderer, script) = ScriptedBackend::scripted_renderer();
    let stage = TerrainBudgetStage::new(renderer).expect("stage starts");
    (BridgeTerrain::assemble(stage, inputs()), script)
}

/// Drive one camera frame per poll until the live section count reaches
/// `expected`; the frame call is the only path that drains prepared
/// sections into the renderer.
fn settle_at(mut terrain: BridgeTerrain, expected: usize) -> BridgeTerrain {
    let frame = frame_record_with_camera(true, [8.0, -32.0, 8.0]);
    let deadline = Instant::now() + TEST_TIMEOUT;
    while terrain.facts().live_sections != expected {
        assert!(
            Instant::now() < deadline,
            "terrain_bridge timed out waiting for {expected} live sections"
        );
        let _ = terrain.frame(&frame);
        thread::sleep(POLL_STEP);
    }
    terrain
}

#[test]
fn terrain_bridge_runs_the_scenario_pipeline_without_stale_sections() {
    let (mut terrain, _script) = assembled();

    // Initial snapshot: one visible upsert plus a drop of an absent
    // section (the all-air mesh the producer legitimately publishes).
    let initial = world_record(1, 1, &[(section(0, 0, 0, 1), vec![stone_quad()])], &[]);
    let summary = terrain.ingest(&initial).expect("initial ingest");
    assert_eq!(summary.operations, 1);
    assert_eq!(summary.upserts_submitted, 1);
    terrain = settle_at(terrain, 1);
    let facts = terrain.facts();
    assert_eq!(facts.live_sections, 1);
    let summaries = terrain.section_summaries();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].coord.x, 0);
    assert_eq!(summaries[0].coord.y, 0);
    assert_eq!(summaries[0].coord.z, 0);
    assert_eq!(summaries[0].revision, 1);

    // Delta: a newer revision of the same section plus a new section.
    let delta = world_record(
        1,
        1,
        &[
            (section(0, 0, 0, 2), vec![stone_quad(), stone_quad()]),
            (section(0, 1, 0, 2), vec![stone_quad()]),
        ],
        &[],
    );
    terrain.ingest(&delta).expect("delta ingest");
    terrain = settle_at(terrain, 2);
    let summaries = terrain.section_summaries();
    assert_eq!(summaries.len(), 2);
    assert!(summaries.iter().all(|summary| summary.revision == 2));

    // The structural summary names every live section with its
    // revision, the surface the headless check asserts against.
    let json = terrain.summary_json();
    assert!(json.contains("\"revision\":2"));
    assert!(json.contains("\"live_sections\":2"));
    assert!(json.contains("\"epoch\":1"));

    // Forget: producer drops at newer revisions remove both sections,
    // and the empty structural summary proves no stale section remains.
    let forget = world_record(1, 1, &[], &[section(0, 0, 0, 3), section(0, 1, 0, 3)]);
    let summary = terrain.ingest(&forget).expect("forget ingest");
    assert_eq!(summary.drops_applied, 2);
    assert_eq!(terrain.facts().live_sections, 0);
    assert!(terrain.section_summaries().is_empty());
    assert!(terrain.summary_json().contains("\"sections\":[]"));

    // Reset (the close path) clears the state and bumps the epoch; a
    // fresh ingest repopulates from revision one because the reset RID
    // table holds nothing.
    terrain.reset();
    let facts = terrain.facts();
    assert_eq!(facts.live_sections, 0);
    assert_eq!(facts.resets, 1);
    assert_eq!(facts.epoch, 2);
    let reentry = world_record(1, 1, &[(section(0, 0, 0, 1), vec![stone_quad()])], &[]);
    terrain.ingest(&reentry).expect("re-entry ingest");
    terrain = settle_at(terrain, 1);
    let summaries = terrain.section_summaries();
    assert_eq!(summaries[0].revision, 1);
}

#[test]
fn terrain_bridge_camera_derivation_matches_the_server_floor_rule() {
    let (mut terrain, _script) = assembled();
    // The authoritative rule is floor(position / 16) per horizontal
    // axis, floor toward negative infinity; the frame family's empty
    // record before the first step derives the origin column.
    let empty = terrain.frame(&[]).expect("empty frame derives");
    assert_eq!(
        empty.camera,
        CameraSection {
            dimension: 0,
            x: 0,
            z: 0
        }
    );
    let cases: [([f32; 3], i32, i32); 5] = [
        ([0.5, -32.0, 0.5], 0, 0),
        ([15.9, 0.0, -0.1], 0, -1),
        ([16.0, 0.0, -16.0], 1, -1),
        ([-0.5, 0.0, -17.5], -1, -2),
        ([1000.5, 65.0, -4096.0], 62, -256),
    ];
    for (position, want_x, want_z) in cases {
        let record = frame_record_with_camera(true, position);
        let driven = terrain.frame(&record).expect("camera frame derives");
        assert_eq!(
            driven.camera,
            CameraSection {
                dimension: 0,
                x: want_x,
                z: want_z
            },
            "position {position:?}"
        );
    }
    // The axis helper is the pinned server rule on its own.
    assert_eq!(camera_section_axis(0.0), 0);
    assert_eq!(camera_section_axis(-0.1), -1);
    assert_eq!(camera_section_axis(-16.0), -1);
    assert_eq!(camera_section_axis(-16.1), -2);
}

#[test]
fn terrain_bridge_rejects_malformed_world_and_frame_records() {
    let (mut terrain, _script) = assembled();
    // Wrong magic and layout are identity mismatches; shape violations
    // are input rejections. Nothing reaches the stage on any failure.
    let mut wrong_magic = world_record(1, 1, &[(section(0, 0, 0, 1), vec![stone_quad()])], &[]);
    wrong_magic[0..4].copy_from_slice(&abi::MAGIC_FRAME.to_le_bytes());
    assert_eq!(terrain.ingest(&wrong_magic), Err(abi::STATUS_ABI_MISMATCH));
    assert_eq!(
        terrain.ingest(&world_record(1, 1, &[], &[])),
        Err(abi::STATUS_INPUT_REJECTED)
    );
    assert_eq!(terrain.ingest(&[0u8; 16]), Err(abi::STATUS_INPUT_REJECTED));
    // A zero-quad upsert is a wire-grammar violation, not a drop in
    // disguise: the presentation contract requires at least one quad per
    // upsert, so the decode fails closed instead of re-routing it.
    assert_eq!(
        terrain.ingest(&world_record(
            1,
            1,
            &[(section(0, 0, 0, 1), Vec::new())],
            &[]
        )),
        Err(abi::STATUS_INPUT_REJECTED)
    );
    let frame = frame_record_with_camera(true, [0.0; 3]);
    assert_eq!(terrain.frame(&frame[..70]), Err(abi::STATUS_INPUT_REJECTED));
    let mut wrong_frame_magic = frame_record_with_camera(true, [0.0; 3]);
    wrong_frame_magic[0..4].copy_from_slice(&abi::MAGIC_WORLD.to_le_bytes());
    assert_eq!(
        terrain.frame(&wrong_frame_magic),
        Err(abi::STATUS_ABI_MISMATCH)
    );
    assert_eq!(terrain.facts().live_sections, 0);
    assert_eq!(terrain.facts().packed_input_bytes, 0);
}

#[test]
fn terrain_bridge_bounds_producer_drops_and_replays_the_remainder() {
    let (mut terrain, _script) = assembled();
    // One batch with more drops than the per-call bound: exactly the
    // bound applies, the remainder defers, and the counts stay
    // decodable through the typed ingest summary.
    let drops: Vec<SectionId> = (0..(INGEST_DROP_LIMIT + 10) as i32)
        .map(|index| section(index, 0, 0, 1))
        .collect();
    let batch = world_record(1, 1, &[], &drops);
    let summary = terrain.ingest(&batch).expect("drop batch ingests");
    assert_eq!(summary.operations, drops.len());
    assert_eq!(summary.drops_applied, INGEST_DROP_LIMIT);
    assert_eq!(summary.drops_deferred, 10);
    assert_eq!(summary.deferred_pending, 10);

    // A newer upsert for one DEFERRED coordinate (x=65 landed past the
    // first call's bound) supersedes that queued drop, and the same
    // ingest's replay phase drains the nine surviving drops.
    let supersede = world_record(1, 1, &[(section(65, 0, 0, 5), vec![stone_quad()])], &[]);
    let replayed = terrain
        .ingest(&supersede)
        .expect("superseding batch ingests");
    assert_eq!(replayed.drops_replayed, 9);
    assert_eq!(replayed.upserts_submitted, 1);
    assert_eq!(replayed.deferred_pending, 0);
    // A later empty batch (the steady no-batch outcome) is a no-op.
    let idle = terrain.ingest(&[]).expect("empty batch ingests");
    assert_eq!(idle.operations, 0);
    assert_eq!(terrain.facts().live_sections, 0);
}

#[test]
fn terrain_bridge_camera_dimension_follows_the_ingested_batch() {
    let (mut terrain, _script) = assembled();
    // The frame family carries no dimension; the newest batch's
    // dimension decides, which keeps cross-dimension sections out of
    // the camera's reclamation sweep.
    let record = frame_record_with_camera(true, [0.0, 0.0, 0.0]);
    let driven = terrain.frame(&record).expect("frame derives");
    assert_eq!(driven.camera.dimension, 0);
    let depths_id = SectionId {
        dimension: 1,
        ..section(0, 0, 0, 1)
    };
    let depths_batch = world_record(1, 1, &[(depths_id, vec![stone_quad()])], &[]);
    terrain.ingest(&depths_batch).expect("depths batch ingests");
    let driven = terrain.frame(&record).expect("frame derives");
    assert_eq!(driven.camera.dimension, 1);
}

mod rust {
    use super::*;
    use crate::abi::boundary::CoreTokenValue;
    use crate::mesh_worker::MeshWorker;
    use ::client_core::{
        ClientError, ConfirmedRevision, FamilyFrame, FamilyOperation, FamilyRecords, LightSummary,
        PreparedGeometry, PreparedResourceKey, PresentationFrame, RecordHeader, SectionKey,
        SessionEpoch, SessionPhase, SessionRecord, TerrainKey, TerrainMaterial, TerrainRecord,
        TerrainVisibility,
    };
    use domain::{ChunkPos, Dimension};
    use std::sync::{Arc, mpsc};

    fn owner() -> CoreTokenValue {
        CoreTokenValue::new(1, 1).unwrap()
    }

    fn header(operation: FamilyOperation) -> RecordHeader {
        RecordHeader::try_new(
            SessionEpoch::try_new(1).unwrap(),
            ConfirmedRevision::new(1),
            None,
            operation,
        )
        .unwrap()
    }

    fn change(x: i32, operation: FamilyOperation) -> TerrainRecord {
        let header = header(operation);
        let dimension = Dimension::OVERWORLD;
        let key = TerrainKey::Section(SectionKey::try_new(ChunkPos::new(x, -2), 8).unwrap());
        let resource = (operation == FamilyOperation::Upsert).then(|| {
            PreparedResourceKey::try_new(header.epoch(), dimension, key, 1, 1, 1).unwrap()
        });
        TerrainRecord::try_new(
            header,
            dimension,
            key,
            1,
            1,
            TerrainMaterial::Opaque,
            TerrainVisibility::Near,
            LightSummary::try_new(15, 0).unwrap(),
            resource,
        )
        .unwrap()
    }

    fn frame(index: u64, changes: Vec<TerrainRecord>) -> PresentationFrame {
        publication(1, index, SessionPhase::Admitted, changes)
    }

    fn publication(
        epoch: u64,
        index: u64,
        phase: SessionPhase,
        changes: Vec<TerrainRecord>,
    ) -> PresentationFrame {
        let header = RecordHeader::try_new(
            SessionEpoch::try_new(epoch).unwrap(),
            ConfirmedRevision::new(1),
            None,
            FamilyOperation::Upsert,
        )
        .unwrap();
        let status = SessionRecord::try_new(header, phase, None, None).unwrap();
        let families = [
            FamilyRecords::Session(vec![status]),
            FamilyRecords::Terrain(changes),
        ]
        .into_iter()
        .map(|records| FamilyFrame::try_new(records.key(), records).unwrap())
        .collect();
        PresentationFrame::try_new(header.epoch(), header.revision(), index, families).unwrap()
    }

    fn mesh(_: &PreparedResourceKey) -> Result<Arc<PreparedGeometry>, ClientError> {
        Ok(Arc::new(PreparedGeometry::Near(vec![Default::default()])))
    }

    fn wait_for_upload(terrain: &mut BridgeTerrain, mut index: u64) -> u64 {
        let deadline = Instant::now() + TEST_TIMEOUT;
        while terrain.facts().live_sections == 0 {
            assert!(Instant::now() < deadline);
            thread::sleep(POLL_STEP);
            index += 1;
            let report = terrain
                .present(owner(), &frame(index, vec![]), mesh)
                .unwrap();
            assert_eq!(report.uploads.uploads_failed, 0);
        }
        index
    }

    #[test]
    fn empty_sections_do_not_defer_a_real_drop() {
        let (mut terrain, script) = assembled();
        let initial = frame(1, vec![change(1, FamilyOperation::Upsert)]);
        terrain.present(owner(), &initial, mesh).unwrap();
        let index = wait_for_upload(&mut terrain, 1);
        let empty = (-100..=1)
            .map(|x| change(x, FamilyOperation::Upsert))
            .collect();
        let report = terrain
            .present(owner(), &frame(index + 1, empty), |_| {
                Ok(Arc::new(PreparedGeometry::Near(Vec::new())))
            })
            .unwrap();
        assert_eq!(report.ingest.drops_applied, 1);
        assert_eq!(report.ingest.deferred_pending, 0);
        assert_eq!(report.live_sections, 0);
        assert!(script.live_ids().is_empty());
    }

    #[test]
    fn loaded_section_retires_on_empty_replacement_and_session_end() {
        use FamilyOperation::{Remove, Upsert};
        let (mut terrain, script) = assembled();
        let initial = frame(1, vec![change(1, Upsert)]);
        terrain.present(owner(), &initial, mesh).unwrap();
        let index = wait_for_upload(&mut terrain, 1);
        let section = terrain.section_summaries()[0];
        assert_eq!(
            (section.coord.x, section.coord.y, section.coord.z),
            (1, 8, -2)
        );
        assert_eq!(section.surfaces, 1);
        assert!(terrain.present(owner(), &initial, mesh).is_err());
        let wrong = CoreTokenValue::new(1, 2).unwrap();
        let replace = frame(index + 1, vec![change(1, Remove), change(1, Upsert)]);
        assert!(terrain.present(wrong, &replace, mesh).is_err());
        assert_eq!(script.live_ids().len(), 2);
        let empty = terrain
            .present(owner(), &replace, |_| {
                Ok(Arc::new(PreparedGeometry::Near(vec![])))
            })
            .unwrap();
        assert_eq!(empty.live_sections, 0);
        assert!(script.live_ids().is_empty());

        terrain
            .present(owner(), &frame(index + 2, vec![change(2, Upsert)]), mesh)
            .unwrap();
        let visible = wait_for_upload(&mut terrain, index + 2);
        let closing = publication(1, visible + 1, SessionPhase::Closing, vec![]);
        terrain.present(owner(), &closing, mesh).unwrap();
        assert!(script.live_ids().is_empty());
        assert_eq!(terrain.owner(), None);
    }

    #[test]
    fn login_after_reset_starts_with_no_visible_or_pending_sections() {
        let (mut terrain, script) = assembled();
        let initial = frame(1, vec![change(1, FamilyOperation::Upsert)]);
        terrain.present(owner(), &initial, mesh).unwrap();
        wait_for_upload(&mut terrain, 1);
        let next = publication(2, 0, SessionPhase::Connecting, vec![]);
        assert!(terrain.present(owner(), &next, mesh).is_err());
        assert_eq!(script.live_ids().len(), 2);

        terrain.reset();
        let login = terrain.present(owner(), &next, mesh).unwrap();
        assert_eq!((login.live_sections, login.pending_uploads), (0, 0));
        assert!(script.live_ids().is_empty());
        assert!(terrain.present(owner(), &initial, mesh).is_err());
        let next = publication(2, 1, SessionPhase::Handshaking, vec![]);
        assert_eq!(
            terrain.present(owner(), &next, mesh).unwrap().live_sections,
            0
        );
    }

    #[test]
    fn forget_fences_a_decode_already_in_flight() {
        let (send, receive) = mpsc::channel();
        let worker = MeshWorker::with_decode(Box::new(move |packed| {
            receive.recv_timeout(TEST_TIMEOUT).unwrap();
            crate::quad_decode::decode_pilot_section(packed)
        }))
        .unwrap();
        let (renderer, script) = ScriptedBackend::scripted_renderer();
        let stage = TerrainBudgetStage::with_worker(worker, renderer);
        let mut terrain = BridgeTerrain::assemble(stage, inputs());
        let upsert = frame(1, vec![change(1, FamilyOperation::Upsert)]);
        let forget = frame(2, vec![change(1, FamilyOperation::Remove)]);
        let first = terrain.present(owner(), &upsert, mesh).unwrap();
        assert_eq!(first.pending_uploads, 1);
        terrain.present(owner(), &forget, mesh).unwrap();
        send.send(()).unwrap();
        let deadline = Instant::now() + TEST_TIMEOUT;
        while terrain.stage.worker_facts().completed_jobs == 0 {
            assert!(Instant::now() < deadline);
            thread::sleep(POLL_STEP);
        }
        let final_frame = terrain.present(owner(), &frame(3, vec![]), mesh).unwrap();
        assert_eq!(final_frame.uploads.uploads_discarded, 1);
        assert_eq!(final_frame.live_sections, 0);
        assert!(script.allocated().is_empty());
    }

    #[test]
    fn missing_prepared_resource_rejects_the_whole_change_set() {
        let (mut terrain, _) = assembled();
        let changes = frame(
            1,
            vec![
                change(0, FamilyOperation::Upsert),
                change(1, FamilyOperation::Upsert),
            ],
        );
        let result = terrain.present(owner(), &changes, |key| match key.key() {
            TerrainKey::Section(section) if section.chunk().x() == 0 => mesh(key),
            _ => Err(ClientError::InvalidInput),
        });
        assert!(matches!(result, Err(ClientError::InvalidInput)));
        assert_eq!(terrain.facts().packed_input_bytes, 0);
        assert_eq!(terrain.owner(), None);
    }
}
