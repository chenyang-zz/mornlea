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
