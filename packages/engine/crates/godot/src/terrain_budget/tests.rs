use super::{
    CameraSection, DROP_BUDGET_SECTIONS, FIRST_EPOCH, FrameReport, RIDS_PER_SECTION,
    TerrainBudgetStage, UPLOAD_BUDGET_SECTIONS, VIEW_DISTANCE_CHUNKS, VIEW_RADIUS_SECTIONS,
};
use crate::abi;
use crate::mesh_worker::{MeshWorker, SectionId, Submit};
use crate::quad_decode::{
    self, CUTOUT_MATERIAL_LEAVES, PLANT_MATERIAL_SHORT_GRASS, TestQuad, WATER_MATERIAL,
};
use crate::terrain_resources::SECTION_SURFACE_CLASSES;
use crate::terrain_resources::render_script::{
    SCRIPT_CUTOUT, SCRIPT_OPAQUE, SCRIPT_SCENARIO, SCRIPT_WATER, ScriptEvent, ScriptedBackend,
};
use godot::prelude::*;
use std::thread;
use std::time::{Duration, Instant};

/// Generous but finite bound for every poll in this suite; a correct
/// stage settles in milliseconds, so hitting a deadline is a bug
/// report, not a race.
const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_STEP: Duration = Duration::from_millis(1);

fn stone_quad() -> u64 {
    TestQuad::default().pack()
}

fn leaves_quad() -> u64 {
    TestQuad {
        material: CUTOUT_MATERIAL_LEAVES,
        w: 2,
        h: 1,
        ..TestQuad::default()
    }
    .pack()
}

fn water_quad() -> u64 {
    TestQuad {
        material: WATER_MATERIAL,
        corners: [8, 9, 10, 11],
        ..TestQuad::default()
    }
    .pack()
}

fn grass_quad() -> u64 {
    TestQuad {
        face: 6,
        material: PLANT_MATERIAL_SHORT_GRASS,
        ..TestQuad::default()
    }
    .pack()
}

/// One overworld section identity at the given coordinates.
fn section_at(x: i32, y: i32, z: i32, revision: u64) -> SectionId {
    SectionId {
        dimension: 0,
        x,
        y,
        z,
        revision,
    }
}

fn camera_at(x: i32, z: i32) -> CameraSection {
    CameraSection { dimension: 0, x, z }
}

fn staged() -> (TerrainBudgetStage, ScriptedBackend) {
    let (renderer, script) = ScriptedBackend::scripted_renderer();
    let stage = TerrainBudgetStage::new(renderer).expect("stage starts");
    (stage, script)
}

/// Poll a structural predicate until it holds, with a finite
/// deadline and a named failure message — never a sleep-based race.
fn poll_until(probe: impl Fn() -> bool, what: &str) {
    let deadline = Instant::now() + TEST_TIMEOUT;
    while !probe() {
        assert!(
            Instant::now() < deadline,
            "terrain_budget timed out waiting for {what}"
        );
        thread::sleep(POLL_STEP);
    }
}

/// Submit `packed` sections and wait until the worker published
/// every result, so the next `frame` observes a deterministically
/// full completed queue.
fn submit_and_prepare(stage: &mut TerrainBudgetStage, sections: Vec<(SectionId, Vec<u64>)>) {
    let expected = sections.len();
    for (id, packed) in sections {
        assert!(
            matches!(stage.submit(id, packed), Submit::Queued),
            "section {} must queue",
            id.x
        );
    }
    poll_until(
        || stage.worker_facts().completed_jobs == expected,
        "the worker to publish every submitted section",
    );
}

/// Drive frames until no prepared result remains queued, and return
/// the per-frame reports. Each frame drains at most the upload
/// budget, so this converges in bounded frames for bounded test
/// batches.
fn drain_frames(stage: &mut TerrainBudgetStage, camera: CameraSection) -> Vec<FrameReport> {
    let mut reports = Vec::new();
    loop {
        let report = stage.frame(camera);
        let finished = report.drained_results < UPLOAD_BUDGET_SECTIONS;
        reports.push(report);
        if finished {
            return reports;
        }
    }
}

#[test]
fn terrain_budget_pins_budgets_view_radius_and_rid_constants() {
    // Upload budget equals the replaced client's steady-state
    // per-frame mesh budget (Go `SteadyFrameMeshWorkMax` = 64).
    assert_eq!(UPLOAD_BUDGET_SECTIONS, 64);
    // The drop budget equals the upload budget in section count
    // while each drop costs only two RID frees.
    assert_eq!(DROP_BUDGET_SECTIONS, UPLOAD_BUDGET_SECTIONS);
    // The manifest's login-declared view distance (chunks) plus one
    // is the authoritative subscription radius; chunk X/Z equals
    // section X/Z so the radius is the same number in sections.
    assert_eq!(VIEW_DISTANCE_CHUNKS, 32);
    assert_eq!(VIEW_RADIUS_SECTIONS, 33);
    // Exactly two table-owned RIDs per section: mesh plus instance.
    assert_eq!(RIDS_PER_SECTION, 2);
    assert_eq!(FIRST_EPOCH, 1);
}

#[test]
fn terrain_budget_frame_applies_at_most_the_upload_budget_and_continues() {
    let (mut stage, _script) = staged();
    let camera = camera_at(0, 0);
    // More ready sections than the budget, all inside the view band:
    // a ten-by-ten cluster, every section within Chebyshev distance
    // ten of the camera.
    let sections: Vec<(SectionId, Vec<u64>)> = (0..100)
        .map(|index| {
            (
                section_at(index % 10, -1, index / 10, 1),
                vec![stone_quad()],
            )
        })
        .collect();
    submit_and_prepare(&mut stage, sections);

    // Frame one submits exactly the budget; the remainder stays
    // queued in FIFO order for the next frame.
    let first = stage.frame(camera);
    assert_eq!(first.uploads_applied, UPLOAD_BUDGET_SECTIONS);
    assert_eq!(first.drained_results, UPLOAD_BUDGET_SECTIONS);
    assert_eq!(first.uploads_failed, 0);
    assert_eq!(first.uploads_discarded, 0);
    assert_eq!(
        stage.worker_facts().completed_jobs,
        100 - UPLOAD_BUDGET_SECTIONS
    );
    let facts = stage.facts();
    assert_eq!(facts.live_sections, UPLOAD_BUDGET_SECTIONS);
    assert_eq!(facts.live_rids, UPLOAD_BUDGET_SECTIONS * RIDS_PER_SECTION);
    assert_eq!(facts.peak_sections, UPLOAD_BUDGET_SECTIONS);

    // Frame two continues and finishes the backlog; frame three
    // finds an empty queue.
    let second = stage.frame(camera);
    assert_eq!(second.uploads_applied, 100 - UPLOAD_BUDGET_SECTIONS);
    assert_eq!(stage.worker_facts().completed_jobs, 0);
    let third = stage.frame(camera);
    assert_eq!(third.drained_results, 0);
    assert_eq!(third.uploads_applied, 0);
    let facts = stage.facts();
    assert_eq!(facts.live_sections, 100);
    assert_eq!(facts.uploads_applied, 100);
    assert_eq!(facts.peak_sections, 100);
}

#[test]
fn terrain_budget_applies_drops_before_uploads_within_a_frame() {
    let (mut stage, script) = staged();
    // Three sections live around camera A.
    let camera_a = camera_at(0, 0);
    let old: Vec<(SectionId, Vec<u64>)> = (0..3)
        .map(|index| (section_at(index, -1, 0, 1), vec![stone_quad()]))
        .collect();
    submit_and_prepare(&mut stage, old);
    drain_frames(&mut stage, camera_a);
    assert_eq!(stage.facts().live_sections, 3);

    // Move far enough that every held section is out of view while
    // three fresh sections are ready: one frame must both reclaim
    // and upload, and reclamation must run first.
    let camera_b = camera_at(VIEW_RADIUS_SECTIONS as i32 + 10, 0);
    let fresh: Vec<(SectionId, Vec<u64>)> = (0..3)
        .map(|index| (section_at(camera_b.x + index, -1, 0, 1), vec![stone_quad()]))
        .collect();
    submit_and_prepare(&mut stage, fresh);
    let events_before = script.events().len();
    let report = stage.frame(camera_b);

    assert_eq!(
        report.reclaimed_sections, 3,
        "the old sections leave the view band"
    );
    assert_eq!(
        report.uploads_applied, 3,
        "the fresh sections upload in the same frame"
    );
    assert_eq!(stage.facts().live_sections, 3);

    // The free events of the reclaimed sections strictly precede the
    // first new mesh allocation of the same frame: drop-priority-first.
    let tail = &script.events()[events_before..];
    let first_free = tail
        .iter()
        .position(|event| matches!(event, ScriptEvent::Freed { .. }))
        .expect("the frame frees the reclaimed sections");
    let last_free = tail
        .iter()
        .rposition(|event| matches!(event, ScriptEvent::Freed { .. }))
        .expect("the frame frees the reclaimed sections");
    let first_new_mesh = tail
        .iter()
        .position(|event| matches!(event, ScriptEvent::MeshCreated { .. }))
        .expect("the frame uploads the fresh sections");
    assert!(
        last_free < first_new_mesh,
        "every drop precedes every upload (first free at {first_free}, last free at {last_free}, first mesh at {first_new_mesh})"
    );
    assert_eq!(script.free_history().len(), 3 * RIDS_PER_SECTION);
}

#[test]
fn terrain_budget_reclaims_out_of_view_sections_under_the_drop_budget() {
    let (mut stage, script) = staged();
    // Camera A sees the whole batch: 120 bulk sections at distance
    // exactly on the boundary plus the two sections camera B keeps.
    let camera_a = camera_at(60, 0);
    let camera_b = camera_at(0, 0);
    let mut sections: Vec<(SectionId, Vec<u64>)> = Vec::new();
    // Bulk: x in 34..=93, z in 0..=1 — chebyshev at most 33 from
    // camera A (uploadable) and at least 34 from camera B (out of
    // view after the move). 120 > DROP_BUDGET, so reclamation needs
    // more than one frame.
    for x in 34..=93i32 {
        for z in 0..=1i32 {
            sections.push((section_at(x, -1, z, 1), vec![stone_quad()]));
        }
    }
    // Kept under camera B: one section exactly at the view radius
    // (the inclusive boundary) and one differing only in Y, which
    // the horizontal metric must ignore.
    sections.push((section_at(33, -1, 0, 1), vec![stone_quad()]));
    sections.push((section_at(30, 500, 0, 1), vec![stone_quad()]));
    submit_and_prepare(&mut stage, sections);
    drain_frames(&mut stage, camera_a);
    assert_eq!(stage.facts().live_sections, 122);

    // Frame one under camera B reclaims exactly the drop budget and
    // reports the pending remainder; frame two finishes the sweep.
    let first = stage.frame(camera_b);
    assert_eq!(first.reclaimed_sections, DROP_BUDGET_SECTIONS);
    assert!(first.reclamation_pending);
    assert_eq!(first.uploads_applied, 0);
    assert_eq!(stage.facts().live_sections, 122 - DROP_BUDGET_SECTIONS);

    let second = stage.frame(camera_b);
    assert_eq!(second.reclaimed_sections, 120 - DROP_BUDGET_SECTIONS);
    assert!(!second.reclamation_pending);
    let facts = stage.facts();
    // Exactly the boundary section and the far-Y section remain: the
    // inclusive radius keeps distance 33, and Y never participates.
    assert_eq!(facts.live_sections, 2);
    assert_eq!(facts.live_rids, 2 * RIDS_PER_SECTION);
    assert_eq!(facts.reclaimed_sections, 120);
    assert_eq!(facts.peak_sections, 122);
    assert_eq!(script.free_history().len(), 120 * RIDS_PER_SECTION);
    // Uploads follow the worker's FIFO, so the two survivors were
    // allocated last: exactly the boundary section's and the far-Y
    // section's mesh-plus-instance RIDs stay live.
    assert_eq!(script.live_ids(), vec![241, 242, 243, 244]);
}

#[test]
fn terrain_budget_discards_drained_results_outside_the_view_or_undecodable() {
    let (mut stage, script) = staged();
    let camera = camera_at(0, 0);
    // Two sections inside the band, one beyond the radius, and one
    // whose payload decodes to an error word.
    let mut sections: Vec<(SectionId, Vec<u64>)> = vec![
        (section_at(0, -1, 0, 1), vec![stone_quad()]),
        (section_at(5, -1, 5, 1), vec![water_quad()]),
        (
            section_at(VIEW_RADIUS_SECTIONS as i32 + 1, -1, 0, 1),
            vec![stone_quad()],
        ),
    ];
    let invalid = vec![stone_quad(), stone_quad() | 1 << 63];
    sections.push((section_at(1, -1, 0, 1), invalid));
    submit_and_prepare(&mut stage, sections);

    let report = stage.frame(camera);
    assert_eq!(report.uploads_applied, 2);
    assert_eq!(report.uploads_discarded, 2);
    assert_eq!(report.uploads_failed, 0);
    // Only the two in-view sections reached the renderer.
    let mesh_creations = script
        .events()
        .iter()
        .filter(|event| matches!(event, ScriptEvent::MeshCreated { .. }))
        .count();
    assert_eq!(mesh_creations, 2);
    let facts = stage.facts();
    assert_eq!(facts.live_sections, 2);
    assert_eq!(facts.uploads_discarded, 2);
    // The error result contributed no expanded bytes; the two decoded
    // ones did (pinned by the metrics test).
    assert!(facts.expanded_output_bytes > 0);
}

#[test]
fn terrain_budget_renderer_failure_preserves_state_and_allows_same_revision_retry() {
    let (mut stage, script) = staged();
    let camera = camera_at(0, 0);
    let id = section_at(0, -1, 0, 1);
    submit_and_prepare(&mut stage, vec![(id, vec![stone_quad(), leaves_quad()])]);
    drain_frames(&mut stage, camera);
    assert_eq!(stage.facts().live_sections, 1);

    // The renderer refuses the replacement: the old section stays
    // intact, the failure is counted, and no revision bookkeeping
    // advances — proven by the same-revision retry below.
    script.fail_mesh_create();
    let replacement = section_at(0, -1, 0, 2);
    submit_and_prepare(&mut stage, vec![(replacement, vec![water_quad()])]);
    let report = stage.frame(camera);
    assert_eq!(report.uploads_failed, 1);
    assert_eq!(report.uploads_applied, 0);
    let facts = stage.facts();
    assert_eq!(facts.live_sections, 1);
    assert_eq!(facts.uploads_failed, 1);
    assert_eq!(facts.peak_sections, 1);

    // After backend recovery the producer resubmits the exact same
    // revision and the upsert succeeds — legal only because neither
    // the renderer nor the stage recorded the failed attempt.
    script.recover();
    submit_and_prepare(&mut stage, vec![(replacement, vec![water_quad()])]);
    let report = stage.frame(camera);
    assert_eq!(report.uploads_applied, 1);
    assert_eq!(stage.facts().live_sections, 1);
    // The replaced old section was freed exactly once.
    assert_eq!(script.free_history().len(), RIDS_PER_SECTION);
}

#[test]
fn terrain_budget_reset_cancels_drains_clears_and_restarts_on_a_fresh_epoch() {
    let (mut stage, script) = staged();
    let camera = camera_at(0, 0);
    // Two sections fully prepared and live, plus one more batch
    // already submitted behind them.
    let first_batch: Vec<(SectionId, Vec<u64>)> = (0..2)
        .map(|index| (section_at(index, -1, 0, 1), vec![stone_quad()]))
        .collect();
    submit_and_prepare(&mut stage, first_batch);
    drain_frames(&mut stage, camera);
    assert_eq!(stage.facts().live_sections, 2);
    let peaks_before = {
        let facts = stage.facts();
        (facts.peak_sections, facts.peak_rids)
    };
    let second_batch: Vec<(SectionId, Vec<u64>)> = (2..5)
        .map(|index| (section_at(index, -1, 0, 1), vec![stone_quad()]))
        .collect();
    let second_batch_len = second_batch.len() as u64;
    submit_and_prepare(&mut stage, second_batch);
    let discards_before = stage.facts().uploads_discarded;
    let epoch_before = stage.facts().epoch;

    stage.reset();

    // The completed results of the retired epoch were drained and
    // discarded, the queued jobs were cancelled, and every held
    // section was freed.
    poll_until(
        || {
            let facts = stage.worker_facts();
            facts.completed_jobs == 0 && facts.pending_jobs == 0
        },
        "the reset worker to settle with empty queues",
    );
    let facts = stage.facts();
    assert_eq!(facts.live_sections, 0);
    assert_eq!(facts.live_rids, 0);
    assert_eq!(facts.uploads_discarded, discards_before + second_batch_len);
    assert_eq!(facts.resets, 1);
    assert_eq!(
        facts.epoch,
        epoch_before + 1,
        "epochs are strictly monotonic"
    );
    assert!(script.live_ids().is_empty());
    // Peaks survive reset by design: a high-water mark the reset
    // cleared would hide exactly the spike reset exists for.
    assert_eq!((facts.peak_sections, facts.peak_rids), peaks_before);

    // Subsequent frames work on the fresh epoch: a section the old
    // epoch already used re-uploads at the same revision because the
    // reset table holds nothing, and the frame reports it applied.
    let fresh: Vec<(SectionId, Vec<u64>)> = vec![
        (section_at(0, -1, 0, 1), vec![stone_quad()]),
        (section_at(1, -1, 0, 1), vec![leaves_quad()]),
    ];
    submit_and_prepare(&mut stage, fresh);
    let report = stage.frame(camera);
    assert_eq!(report.uploads_applied, 2);
    assert_eq!(report.uploads_discarded, 0);
    let facts = stage.facts();
    assert_eq!(facts.live_sections, 2);
    assert_eq!(facts.epoch, epoch_before + 1);
}

#[test]
fn terrain_budget_metrics_record_bytes_durations_and_peaks_honestly() {
    // A slowed decode worker makes prepare duration decidable: every
    // decode provably takes at least the sleep, so the recorded sum
    // must reach the number of sections times the sleep.
    const DECODE_FLOOR: Duration = Duration::from_millis(5);
    let (renderer, script) = ScriptedBackend::scripted_renderer();
    let worker = MeshWorker::with_decode(Box::new(move |packed: &[u64]| {
        thread::sleep(DECODE_FLOOR);
        quad_decode::decode_pilot_section(packed)
    }))
    .expect("slowed worker starts");
    let mut stage = TerrainBudgetStage::with_worker(worker, renderer);
    let camera = camera_at(0, 0);

    // One pure-opaque section and one cutout+water section.
    submit_and_prepare(
        &mut stage,
        vec![
            (section_at(0, -1, 0, 1), vec![stone_quad()]),
            (section_at(1, -1, 0, 1), vec![leaves_quad(), water_quad()]),
        ],
    );
    let report = stage.frame(camera);
    assert_eq!(report.uploads_applied, 2);

    let facts = stage.facts();
    // Packed input is counted at submit: three quads, eight bytes
    // each.
    assert_eq!(facts.packed_input_bytes, 3 * quad_decode::QUAD_BYTES as u64);
    // Expanded output is counted at drain: each quad expands to four
    // vertices and six indices in its surface class.
    let vertex_bytes = std::mem::size_of::<crate::quad_decode::ExpandedVertex>();
    // Six floats for position, UV and shade, plus four bytes for layer and light.
    assert!(
        vertex_bytes <= 28,
        "expanded vertex grew to {vertex_bytes} bytes"
    );
    let one_quad = 4 * vertex_bytes + 6 * std::mem::size_of::<u32>();
    assert_eq!(
        facts.expanded_output_bytes as usize,
        3 * one_quad,
        "three expanded quads across three surface classes"
    );
    // Prepare duration is the worker-side decode wall time: two
    // decodes, each at least the injected floor.
    assert!(facts.prepare_duration >= 2 * DECODE_FLOOR);
    // Upload duration is recorded (reclamation plus upserts), and
    // the recording is additive — it never decreases.
    assert!(facts.upload_duration >= Duration::ZERO);
    let recorded_upload = facts.upload_duration;
    // Peaks track the live maximum, and peak RIDs stay pinned at the
    // per-section RID cost.
    assert_eq!(facts.live_sections, 2);
    assert_eq!(facts.peak_sections, 2);
    assert_eq!(facts.peak_rids, 2 * RIDS_PER_SECTION);
    assert!(facts.peak_rids >= facts.live_rids);
    assert!(facts.peak_sections >= facts.live_sections);
    assert!(facts.peak_surfaces >= facts.live_surfaces);

    // A further frame adds no uploads and never lowers the recorded
    // totals.
    stage.frame(camera);
    let later = stage.facts();
    assert_eq!(later.uploads_applied, 2);
    assert!(later.upload_duration >= recorded_upload);
    assert_eq!(later.prepare_duration, facts.prepare_duration);
    assert_eq!(script.live_ids().len(), 2 * RIDS_PER_SECTION);
}

#[test]
fn terrain_budget_terrain_path_is_section_granular_never_block_granular() {
    let (mut stage, script) = staged();
    let camera = camera_at(0, 0);
    // A one-quad section and the maximal section: 24576 quads is the
    // mesher's worst case of six quads per block across all 4096
    // blocks of one section — the full block budget.
    let maximal = abi::MAX_SECTION_MESH_QUADS as usize;
    let sections: Vec<(SectionId, Vec<u64>)> = vec![
        (section_at(0, -1, 0, 1), vec![stone_quad()]),
        (section_at(1, -1, 0, 1), vec![stone_quad(); maximal]),
    ];
    submit_and_prepare(&mut stage, sections);
    drain_frames(&mut stage, camera);

    // Both sections cost exactly the same table-owned RID count: one
    // mesh plus one instance each. A one-Node-per-block design would
    // hold at least 4096 nodes for the full section; the whole-
    // section path holds two RIDs regardless of block count, and the
    // per-section surface count stays at the class bound.
    let facts = stage.facts();
    assert_eq!(facts.live_sections, 2);
    assert_eq!(facts.live_rids, 2 * RIDS_PER_SECTION);
    assert_eq!(facts.peak_rids, 2 * RIDS_PER_SECTION);
    assert!(facts.live_surfaces <= 2 * SECTION_SURFACE_CLASSES);
    let allocated = script.allocated();
    assert_eq!(
        allocated.len(),
        2 * RIDS_PER_SECTION,
        "RID cost per section is constant, independent of quad or block count"
    );
    // The maximal section really carried its blocks: 24576 quads
    // expanded, four vertices each, in one surface.
    let events = script.events();
    let maximal_surfaces = events
        .iter()
        .filter(|event| match event {
            ScriptEvent::SurfaceAdded { vertices, .. } => *vertices == maximal * 4,
            _ => false,
        })
        .count();
    assert_eq!(
        maximal_surfaces, 1,
        "the maximal section submitted one surface"
    );
}

#[test]
fn terrain_budget_smoke_pipeline_scripted_batch_visible_state() {
    let (mut stage, script) = staged();
    let camera = camera_at(0, 0);
    // A synthetic mixed batch: opaque, cutout, water, and plant
    // quads across three sections.
    let sections: Vec<(SectionId, Vec<u64>)> = vec![
        (section_at(0, -1, 0, 1), vec![stone_quad(), stone_quad()]),
        (section_at(1, -1, 0, 1), vec![leaves_quad(), water_quad()]),
        (section_at(0, -1, 1, 1), vec![grass_quad()]),
    ];
    submit_and_prepare(&mut stage, sections);
    let reports = drain_frames(&mut stage, camera);
    assert_eq!(
        reports
            .iter()
            .map(|report| report.uploads_applied)
            .sum::<usize>(),
        3
    );

    // Visible state: one mesh plus one instance per section, each
    // instance at its section world origin, every non-empty surface
    // class wired to its material RID.
    let facts = stage.facts();
    assert_eq!(facts.live_sections, 3);
    assert_eq!(facts.live_rids, 3 * RIDS_PER_SECTION);
    let events = script.events();
    let instances: Vec<&ScriptEvent> = events
        .iter()
        .filter(|event| matches!(event, ScriptEvent::InstanceCreated { .. }))
        .collect();
    assert_eq!(instances.len(), 3);
    let expected_origin = |x: i32, y: i32, z: i32| {
        Transform3D::new(
            Basis::IDENTITY,
            Vector3::new(
                (x as f32) * 16.0,
                (y as f32) * 16.0 - 64.0,
                (z as f32) * 16.0,
            ),
        )
    };
    let expected_origins = [
        expected_origin(0, -1, 0),
        expected_origin(1, -1, 0),
        expected_origin(0, -1, 1),
    ];
    for event in instances {
        let ScriptEvent::InstanceCreated {
            scenario, origin, ..
        } = event
        else {
            panic!("filtered for instances, got {event:?}")
        };
        assert_eq!(*scenario, SCRIPT_SCENARIO);
        assert!(
            expected_origins.contains(origin),
            "instance placed at a section world origin, got {origin:?}"
        );
    }
    let materials: Vec<Rid> = events
        .iter()
        .filter_map(|event| match event {
            ScriptEvent::SurfaceAdded { material, .. } => Some(*material),
            _ => None,
        })
        .collect();
    assert!(materials.contains(&SCRIPT_OPAQUE));
    assert!(materials.contains(&SCRIPT_CUTOUT));
    assert!(materials.contains(&SCRIPT_WATER));

    // The producer drop path runs through the stage with revision
    // discipline: a stale drop is refused without any renderer call,
    // a newer drop frees the section exactly once.
    let events_before = script.events().len();
    assert_eq!(
        stage.drop_section(section_at(0, -1, 0, 1)),
        Err(abi::STATUS_INPUT_REJECTED),
        "a zero revision is refused"
    );
    assert_eq!(script.events().len(), events_before);
    assert_eq!(stage.drop_section(section_at(0, -1, 0, 2)), Ok(()));
    let facts = stage.facts();
    assert_eq!(facts.live_sections, 2);
    assert_eq!(facts.producer_drops_applied, 1);
    assert_eq!(script.free_history().len(), RIDS_PER_SECTION);

    // Teardown frees everything the stage still holds.
    drop(stage);
    assert!(script.live_ids().is_empty());
}

#[test]
fn rust_uploads_yield_after_a_slow_section_and_resume_in_submit_order() {
    let (mut stage, script) = staged();
    let camera = camera_at(0, 0);
    let mut pacing = super::UploadPacing::default();
    let count = UPLOAD_BUDGET_SECTIONS + 8;
    let ids: Vec<_> = (0..count as i32)
        .map(|index| section_at(index % 10, 4, index / 10, 1))
        .collect();
    submit_and_prepare(
        &mut stage,
        ids.iter().map(|&id| (id, vec![stone_quad()])).collect(),
    );
    pacing.submitted(count);
    let mut seen = Vec::new();
    let slice = pacing.slice();
    let first = stage.frame_if(camera, Some(&mut pacing), |id| {
        seen.push(id);
        // All results are already ready. Exhaust the time slice deliberately
        // inside the first atomic upload, independently of worker scheduling.
        thread::sleep(slice + Duration::from_millis(1));
        true
    });
    assert_eq!(first.uploads_applied, 1);
    assert_eq!(stage.worker_facts().completed_jobs, count - 1);
    while seen.len() < count {
        let next = stage.frame_if(camera, Some(&mut pacing), |id| {
            seen.push(id);
            true
        });
        assert!((1..=UPLOAD_BUDGET_SECTIONS).contains(&next.uploads_applied));
    }
    assert_eq!(seen, ids);
    assert_eq!(stage.facts().live_sections, count);

    // Reclamation must continue on the next stationary frame even when there
    // are no uploads. After the sweep, the idle path does no renderer work.
    let away = camera_at(100, 100);
    let moved = stage.frame_if(away, Some(&mut pacing), |_| true);
    assert_eq!(moved.reclaimed_sections, DROP_BUDGET_SECTIONS);
    assert!(moved.reclamation_pending);
    let settled = stage.frame_if(away, Some(&mut pacing), |_| true);
    assert_eq!(settled.reclaimed_sections, count - DROP_BUDGET_SECTIONS);
    assert!(!settled.reclamation_pending);
    assert!(script.live_ids().is_empty());
    let charged = stage.facts().upload_duration;
    let idle = stage.frame_if(away, Some(&mut pacing), |_| true);
    assert_eq!(idle, FrameReport::default());
    assert_eq!(stage.facts().upload_duration, charged);
}
