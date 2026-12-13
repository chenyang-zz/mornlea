//! Far-LOD tile selection contract cases.

use std::sync::Arc;

use client_core::contracts::{ClientLimits, PreparationPort, SessionEpoch};
use client_core::preparation::lod::{
    self, LodSelection, SelectionReport, static_charge_bytes, tile_from_chunk,
};
use client_core::preparation::{
    InvalidationReport, LodConfig, LodStep, PreparationJob, PreparationPayload, PreparationResult,
    PreparationTicket, PreparedResourceKey, RejectedPreparation, TerrainKey, TilePos,
};
use domain::{ChunkPos, Dimension};
use engine::native::contracts::world::WorldgenParams;

use crate::preparation_port::fixture_params;
use crate::support::PreparationFaucet;

fn far_config(
    enabled: bool,
    view_distance: u8,
    far_multiplier: u8,
    bytes_per_frame: u32,
) -> LodConfig {
    LodConfig::try_new(
        enabled,
        view_distance,
        far_multiplier,
        LodStep::Four,
        bytes_per_frame,
    )
    .expect("checked lod config")
}

fn cheb(tile: TilePos, center: TilePos) -> i64 {
    let dx = i64::from(tile.x()) - i64::from(center.x());
    let dz = i64::from(tile.z()) - i64::from(center.z());
    dx.abs().max(dz.abs())
}

struct RecordingPort {
    inner: PreparationFaucet,
    submitted_tiles: Vec<TilePos>,
    submitted_keys: Vec<PreparedResourceKey>,
    drained: Vec<PreparedResourceKey>,
}

impl RecordingPort {
    fn new(limits: ClientLimits) -> Self {
        Self {
            inner: PreparationFaucet::new(limits),
            submitted_tiles: Vec::new(),
            submitted_keys: Vec::new(),
            drained: Vec::new(),
        }
    }
}

impl PreparationPort for RecordingPort {
    fn try_submit(
        &mut self,
        job: PreparationJob,
    ) -> Result<PreparationTicket, RejectedPreparation> {
        let key = *job.key();
        let tile = match job.payload() {
            PreparationPayload::Far(far) => TilePos::new(far.tile()[0], far.tile()[1]),
            _ => panic!("a far selection submitted a near job"),
        };
        let outcome = self.inner.try_submit(job);
        if outcome.is_ok() {
            self.submitted_tiles.push(tile);
            self.submitted_keys.push(key);
        }
        outcome
    }

    fn poll_ready(&mut self) -> Option<PreparationResult> {
        let result = self.inner.poll_ready()?;
        self.drained.push(*result.key());
        Some(result)
    }

    fn invalidate(&mut self, epoch: SessionEpoch) -> InvalidationReport {
        self.inner.invalidate(epoch)
    }
}

struct Harness {
    port: RecordingPort,
    params: Arc<WorldgenParams>,
    selection: LodSelection,
}

impl Harness {
    fn new(epoch_value: u64, generation: u64, config: LodConfig) -> Self {
        let epoch = SessionEpoch::try_new(epoch_value).expect("epoch");
        Self {
            port: RecordingPort::new(ClientLimits::try_new().expect("frozen limits")),
            params: fixture_params(),
            selection: LodSelection::new(epoch, Dimension::OVERWORLD, config, generation),
        }
    }

    fn frame(&mut self) -> SelectionReport {
        self.port.submitted_tiles.clear();
        self.selection
            .dispatch_frame(&mut self.port, &self.params)
            .expect("checked selection frame")
    }
}

#[test]
fn no_near_overlap() {
    // View distance 8, multiplier 3: inner radius floor(8/4)+1 = 3, outer
    // radius ceil(8*3/4) = 6, band size 13*13 - 5*5 = 144 tiles.
    let config = far_config(true, 8, 3, 144 * static_charge_bytes(LodStep::Four));
    let mut harness = Harness::new(1, 7, config);
    let center = TilePos::new(0, 0);
    harness.selection.set_center(center);
    assert_eq!(harness.selection.pending_len(), 144, "exact band size");
    let outcome = harness.frame();
    assert_eq!(
        outcome.dispatched(),
        144,
        "a covering allowance dispatches the whole band"
    );
    assert_eq!(harness.selection.pending_len(), 0);

    let (inner, outer) = harness.selection.ring_bounds();
    assert_eq!(inner, 3, "inner radius floor(view_distance/4)+1");
    assert_eq!(
        outer, 6,
        "outer radius ceil(view_distance*far_multiplier/4)"
    );
    let mut expected = Vec::new();
    for x in -6..=6 {
        for z in -6..=6 {
            let tile = TilePos::new(x, z);
            if cheb(tile, center) >= 3 {
                expected.push(tile);
            }
        }
    }
    expected.sort_by_key(|&tile| (cheb(tile, center), tile.x(), tile.z()));
    assert_eq!(harness.port.submitted_tiles, expected);

    let near_key = TerrainKey::Section(
        client_core::preparation::SectionKey::try_new(ChunkPos::new(0, 0), 0).expect("section"),
    );
    for key in &harness.port.submitted_keys {
        assert!(
            !matches!(key.key(), TerrainKey::Section(_)),
            "a far tile is never published under a section identity"
        );
        assert_ne!(*key.key(), near_key);
        assert_eq!(key.generation(), 7, "seed/config generation");
        assert_eq!(key.content_revision(), 7, "procedural content revision");
    }
    let mut job_ids = harness
        .port
        .submitted_keys
        .iter()
        .map(|key| key.job_id().get())
        .collect::<Vec<_>>();
    job_ids.sort_unstable();
    let expected = (1u64..=144).collect::<Vec<_>>();
    assert_eq!(job_ids, expected, "nonzero job identities never repeat");
}

/// `lod::negative_tile_and_radius_edges`: arithmetic-shift tile centers are
/// exact for negative chunks, the closed band includes both radius edges,
/// and moving the center removes exactly the out-of-band tiles — including
/// the tile that crossed into the near mesh disk.
#[test]
fn negative_tile_and_radius_edges() {
    // Arithmetic-shift centers floor negative chunk coordinates onto the
    // tile grid; rounding division would lift them toward zero.
    assert_eq!(
        tile_from_chunk(ChunkPos::new(-1, -1)),
        TilePos::new(-1, -1),
        "chunk -1 floors into tile -1"
    );
    assert_eq!(tile_from_chunk(ChunkPos::new(-4, 3)), TilePos::new(-1, 0));
    assert_eq!(tile_from_chunk(ChunkPos::new(-5, -8)), TilePos::new(-2, -2));
    assert_eq!(tile_from_chunk(ChunkPos::new(7, 7)), TilePos::new(1, 1));
    assert_eq!(tile_from_chunk(ChunkPos::new(3, 3)), TilePos::new(0, 0));
    assert_eq!(
        tile_from_chunk(ChunkPos::new(i32::MIN, i32::MIN)),
        TilePos::new(-536_870_912, -536_870_912),
        "the extreme chunk column is exact"
    );
    for x in -17..=17 {
        let chunk = ChunkPos::new(x, -x);
        let tile = tile_from_chunk(chunk);
        assert_eq!(tile.x(), x.div_euclid(4), "floor semantics on x");
        assert_eq!(tile.z(), (-x).div_euclid(4), "floor semantics on z");
    }

    // Closed radius edges over checked configurations, including the
    // minimum legal geometry where the band collapses to a single radius.
    let edge_table = [
        ((2u8, 2u8), (1u32, 1u32)),
        ((2, 3), (1, 2)),
        ((8, 3), (3, 6)),
        ((9, 3), (3, 7)),
        ((5, 3), (2, 4)),
        ((63, 2), (16, 32)),
        ((64, 8), (17, 128)),
    ];
    for ((view, far), want) in edge_table {
        let bounds = (lod::near_tile_radius(view), lod::far_tile_radius(view, far));
        assert_eq!(bounds, want, "view {view} multiplier {far}");
    }

    // A negative center queues the exact negative band: the inner-edge and
    // outer-edge tiles are present, the near-disk center tile is not.
    let config = far_config(true, 2, 3, 24 * static_charge_bytes(LodStep::Four));
    let mut harness = Harness::new(1, 7, config);
    let center = tile_from_chunk(ChunkPos::new(-1, -1));
    harness.selection.set_center(center);
    assert_eq!(harness.selection.pending_len(), 24);
    let outcome = harness.frame();
    assert_eq!(outcome.dispatched(), 24);
    assert!(
        harness.port.submitted_tiles.contains(&TilePos::new(-2, -2)),
        "inner edge"
    );
    assert!(
        harness.port.submitted_tiles.contains(&TilePos::new(-3, -3)),
        "outer edge"
    );
    assert!(
        !harness.port.submitted_tiles.contains(&TilePos::new(-1, -1)),
        "the near-disk center tile is never queued"
    );
    for tile in &harness.port.submitted_tiles {
        let distance = cheb(*tile, center);
        assert!(
            (1..=2).contains(&distance),
            "tile {tile:?} stays inside the closed band"
        );
    }

    let before = harness.selection.in_flight_len();
    harness.selection.set_center(TilePos::new(-1, -3));
    let removed = before - harness.selection.in_flight_len();
    assert_eq!(removed, 11, "only the out-of-band rows drop");
    assert!(
        !harness.selection.tracks(TilePos::new(-1, -3)),
        "the near-entering tile is released"
    );
    assert!(
        harness.selection.tracks(TilePos::new(-3, -3)),
        "outer edge kept"
    );
    assert_eq!(
        harness.selection.in_flight_len(),
        13,
        "the surviving band is retained"
    );
    assert_eq!(
        harness.selection.pending_len(),
        11,
        "the newly entered rows requeue"
    );
}

/// `lod::disabled_has_no_jobs`: an out-of-range configuration is a typed
/// rejection — never a silent clamp — and a disabled configuration selects
/// no jobs at all.
#[test]
fn disabled_has_no_jobs() {
    use client_core::contracts::ClientError;

    // Checked ranges: view distance 2..=64, far multiplier 2..=8, steps
    // {2,4,8}; every out-of-range value is a typed rejection.
    assert_eq!(
        LodConfig::try_new(true, 1, 3, LodStep::Four, 1024).unwrap_err(),
        ClientError::InvalidInput
    );
    assert_eq!(
        LodConfig::try_new(true, 65, 3, LodStep::Four, 1024).unwrap_err(),
        ClientError::InvalidInput
    );
    assert_eq!(
        LodConfig::try_new(true, 8, 1, LodStep::Four, 1024).unwrap_err(),
        ClientError::InvalidInput
    );
    assert_eq!(
        LodConfig::try_new(true, 8, 9, LodStep::Four, 1024).unwrap_err(),
        ClientError::InvalidInput
    );
    assert_eq!(LodStep::try_new(0).unwrap_err(), ClientError::InvalidInput);
    assert_eq!(LodStep::try_new(3).unwrap_err(), ClientError::InvalidInput);
    assert_eq!(LodStep::try_new(16).unwrap_err(), ClientError::InvalidInput);
    for view in [2u8, 64] {
        for far in [2u8, 8] {
            assert!(LodConfig::try_new(true, view, far, LodStep::Four, 1024).is_ok());
        }
    }
    for step in [2u8, 4, 8] {
        assert!(LodStep::try_new(step).is_ok());
    }

    // A disabled configuration selects nothing: no queued ring, no
    // submitted jobs, no tracked tiles.
    let disabled = far_config(false, 2, 3, 24 * static_charge_bytes(LodStep::Four));
    let mut harness = Harness::new(1, 7, disabled);
    harness.selection.set_center(TilePos::new(0, 0));
    assert_eq!(harness.selection.pending_len(), 0);
    let outcome = harness.frame();
    assert_eq!(outcome.dispatched(), 0, "disabled selects no jobs");
    assert!(
        harness.port.submitted_tiles.is_empty(),
        "nothing reaches the port"
    );
    assert_eq!(harness.selection.pending_len(), 0);

    // The same geometry enabled selects the whole band, so the empty
    // result above is the disabled branch and not an empty ring.
    let enabled = far_config(true, 2, 3, 24 * static_charge_bytes(LodStep::Four));
    let mut harness = Harness::new(1, 7, enabled);
    harness.selection.set_center(TilePos::new(0, 0));
    assert_eq!(harness.selection.pending_len(), 24);
    let outcome = harness.frame();
    assert_eq!(outcome.dispatched(), 24);
}

/// `lod::budget_plus_one_retained`: each dispatched job is precharged its
/// full static maximum before anything dispatches, so an allowance of N
/// charges plus one byte still retains job N+1 — never a partial dispatch.
#[test]
fn budget_plus_one_retained() {
    // The static maximum is the worst-case quad count 3N^2+2N over the
    // N = 64/step window grid times the 20-byte quad width; the step-2
    // worst case is exactly the native far scratch stage capacity.
    assert_eq!(static_charge_bytes(LodStep::Two), 62720);
    assert_eq!(static_charge_bytes(LodStep::Four), 16000);
    assert_eq!(static_charge_bytes(LodStep::Eight), 4160);
    assert_eq!(
        static_charge_bytes(LodStep::Two),
        u32::try_from(client_core::preparation::PreparedGeometry::MAX_LOD_QUADS * 20)
            .expect("bound")
    );

    // Two full charges plus one byte: exactly two jobs dispatch, in the
    // deterministic distance-then-x-then-z order, and the remainder is
    // retained pending.
    let config = far_config(true, 2, 3, 2 * static_charge_bytes(LodStep::Four) + 1);
    let mut harness = Harness::new(1, 7, config);
    let center = TilePos::new(0, 0);
    harness.selection.set_center(center);
    assert_eq!(harness.selection.pending_len(), 24);
    let outcome = harness.frame();
    assert_eq!(
        outcome.dispatched(),
        2,
        "budget plus one retains the third job"
    );
    assert_eq!(
        harness.port.submitted_tiles,
        vec![TilePos::new(-1, -1), TilePos::new(-1, 0)],
        "distance, then x, then z"
    );
    assert_eq!(harness.selection.pending_len(), 22, "the remainder is kept");
    assert_eq!(harness.selection.in_flight_len(), 2);

    // The next frame completes the in-flight pair and dispatches the next
    // two in the same total order.
    assert_eq!(harness.port.inner.advance(2), 2);
    let outcome = harness.frame();
    assert_eq!(outcome.accepted_results(), 2);
    assert_eq!(outcome.stale_released(), 0);
    assert_eq!(outcome.dispatched(), 2);
    assert_eq!(
        harness.port.submitted_tiles,
        vec![TilePos::new(-1, 1), TilePos::new(0, -1)],
        "the total order continues across frames"
    );

    // One charge plus one byte admits exactly one job; an allowance below
    // one full charge admits none — a job is never partially dispatched.
    let config = far_config(true, 2, 3, static_charge_bytes(LodStep::Four) + 1);
    let mut harness = Harness::new(1, 7, config);
    harness.selection.set_center(center);
    assert_eq!(harness.selection.pending_len(), 24);
    let outcome = harness.frame();
    assert_eq!(outcome.dispatched(), 1, "a single full charge fits");
    assert_eq!(harness.selection.pending_len(), 23);
    let config = far_config(true, 2, 3, static_charge_bytes(LodStep::Four) - 1);
    let mut harness = Harness::new(1, 7, config);
    harness.selection.set_center(center);
    assert_eq!(harness.selection.pending_len(), 24);
    let outcome = harness.frame();
    assert_eq!(outcome.dispatched(), 0, "no partial charge ever dispatches");
    assert_eq!(harness.selection.pending_len(), 24);
}

/// `lod::old_seed_or_epoch_is_stale`: results of an old seed/config
/// generation or an old epoch are released exactly once and never
/// retained; only the current generation's results are kept.
#[test]
fn old_seed_or_epoch_is_stale() {
    // An old seed/config generation: the whole band dispatches under
    // generation 7, the seed moves to 8, and every old result releases
    // exactly once while the band requeues and redispatches.
    let config = far_config(true, 2, 3, 24 * static_charge_bytes(LodStep::Four));
    let mut harness = Harness::new(1, 7, config);
    let center = TilePos::new(0, 0);
    harness.selection.set_center(center);
    assert_eq!(harness.selection.pending_len(), 24);
    let outcome = harness.frame();
    assert_eq!(outcome.dispatched(), 24);
    assert_eq!(harness.port.inner.advance(24), 24);
    harness.selection.regenerate(8);
    let outcome = harness.frame();
    assert_eq!(outcome.stale_released(), 24, "the old generation releases");
    assert_eq!(
        outcome.accepted_results(),
        0,
        "a stale result is never retained"
    );
    assert_eq!(harness.selection.retained_len(), 0);
    assert_eq!(
        harness.selection.pending_len(),
        0,
        "the whole band redispatched"
    );
    assert_eq!(
        harness.selection.in_flight_len(),
        24,
        "the new generation owns the band"
    );

    // The new generation's own results are retained, and the old ones
    // never release a second time.
    assert_eq!(harness.port.inner.advance(24), 24);
    let outcome = harness.frame();
    assert_eq!(
        outcome.accepted_results(),
        24,
        "current results are retained"
    );
    assert_eq!(outcome.stale_released(), 0);
    assert_eq!(harness.selection.retained_len(), 24);
    assert_eq!(
        harness.port.drained[0].generation(),
        7,
        "the drained stale identity is preserved"
    );
    let outcome = harness.frame();
    assert_eq!(outcome.stale_released(), 0, "no result releases twice");
    assert_eq!(outcome.accepted_results(), 0);

    // An old epoch: results submitted under epoch 1 are stale for the
    // epoch-2 selection that shares the port, and release exactly once.
    let mut harness = Harness::new(
        1,
        8,
        far_config(true, 2, 3, 24 * static_charge_bytes(LodStep::Four)),
    );
    harness.selection.set_center(center);
    assert_eq!(harness.selection.pending_len(), 24);
    assert_eq!(harness.frame().dispatched(), 24);
    assert_eq!(harness.port.inner.advance(24), 24);
    harness.selection = LodSelection::new(
        SessionEpoch::try_new(2).unwrap(),
        Dimension::OVERWORLD,
        *harness.selection.config(),
        harness.selection.generation(),
    );
    harness.selection.set_center(center);
    let outcome = harness.frame();
    assert_eq!(outcome.stale_released(), 24, "the old epoch releases");
    assert_eq!(outcome.accepted_results(), 0);
    assert_eq!(
        outcome.dispatched(),
        24,
        "the new epoch selects its own jobs"
    );
}

#[test]
fn moving_with_work_in_flight_reorders_only_the_missing_tiles() {
    let mut h = Harness::new(
        1,
        7,
        far_config(true, 2, 3, 3 * static_charge_bytes(LodStep::Four)),
    );
    let start = TilePos::new(0, 0);
    h.selection.set_center(start);
    assert_eq!(h.frame().dispatched(), 3);
    assert_eq!(h.port.inner.advance(3), 3);

    let next = TilePos::new(-1, 0);
    h.selection.set_center(next);
    let report = h.frame();
    assert_eq!(report.abandoned_released(), 1);
    assert_eq!(report.accepted_results(), 2);
    assert_eq!(report.retained_pending(), 19);
    assert_eq!(
        h.port.submitted_tiles,
        [
            TilePos::new(-2, -1),
            TilePos::new(-2, 0),
            TilePos::new(-2, 1)
        ]
    );
    assert_eq!(h.frame().abandoned_released(), 0);
    assert_eq!(
        h.port.submitted_tiles,
        [TilePos::new(0, -1), TilePos::new(0, 0), TilePos::new(0, 1)]
    );

    h.selection.regenerate(8);
    assert_eq!(h.frame().dispatched(), 3);
    assert_eq!(
        h.port.submitted_tiles,
        [
            TilePos::new(-2, -1),
            TilePos::new(-2, 0),
            TilePos::new(-2, 1)
        ]
    );
}

#[test]
fn returning_to_a_tile_does_not_transfer_an_old_completion_to_its_new_job() {
    let mut h = Harness::new(
        1,
        7,
        far_config(true, 2, 2, static_charge_bytes(LodStep::Four)),
    );
    let center = TilePos::new(0, 0);
    h.selection.set_center(center);
    assert_eq!(h.frame().dispatched(), 1);
    let first = h.port.submitted_keys[0];
    h.selection.set_center(TilePos::new(5, 5));
    h.selection.set_center(center);
    assert_eq!(h.frame().dispatched(), 1);
    let replacement = h.port.submitted_keys[1];
    assert_eq!(first.key(), replacement.key());
    assert_ne!(first.job_id(), replacement.job_id());

    assert_eq!(h.port.inner.advance(1), 1);
    let old = h.frame();
    assert_eq!(old.abandoned_released(), 1);
    assert_eq!(old.accepted_results(), 0);
    assert_eq!(h.port.inner.advance(1), 1);
    assert_eq!(h.frame().accepted_results(), 1);
    assert_eq!(h.port.drained, [first, replacement]);
}
