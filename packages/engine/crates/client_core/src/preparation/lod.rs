//! Selects far terrain in a closed Chebyshev band of 4 × 4 chunk tiles.
//! The preparation port owns job storage and geometry.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use domain::{ChunkPos, Dimension};
use engine::native::contracts::world::WorldgenParams;

use super::{
    LodConfig, LodStep, OwnedLodRequest, PreparationJob, PreparationPayload, PreparedResourceKey,
    TerrainKey, TilePos,
};
use crate::contracts::{ClientError, PreparationPort, SessionEpoch};

/// Chunks per far-tile axis: one tile spans a fixed 4x4 chunk grid, so its
/// center conversion shifts by two bits.
const TILE_CHUNKS: u32 = 4;

/// Columns per tile axis; the fixed native far-tile shape.
const TILE_COLUMNS: u32 = 64;

/// The fixed 20-byte width of one far quad: x/z/y i32 + w/d u16 + face u8 +
/// material u16 + shade u8, the same width the accepted native shell
/// stream bills.
const QUAD_BYTES: u32 = 20;

/// The far-tile center of one chunk column: an arithmetic shift along the
/// tile grid, exact for negative chunk coordinates because it floors
/// toward negative infinity instead of truncating toward zero.
pub fn tile_from_chunk(chunk: ChunkPos) -> TilePos {
    TilePos::new(chunk.x() >> 2, chunk.z() >> 2)
}

/// First tile radius outside the near exclusion square.
pub fn near_tile_radius(view_distance: u8) -> u32 {
    u32::from(view_distance) / TILE_CHUNKS + 1
}

/// The band's outer Chebyshev radius `ceil(view_distance*far_multiplier/4)`:
/// rounding up keeps the fully fogged distance covered by uploaded tiles,
/// so a non-dividing configuration leaves no sky gap at the outer edge.
pub fn far_tile_radius(view_distance: u8, far_multiplier: u8) -> u32 {
    let chunks = u32::from(view_distance) * u32::from(far_multiplier);
    chunks.div_ceil(TILE_CHUNKS)
}

/// The static maximum byte charge of one far-tile build at `step`: the
/// worst-case quad count `3N^2+2N` over the `N = 64/step` window grid —
/// one top quad per window plus both skirt directions per boundary — times
/// the fixed quad byte width. The bound depends only on the fixed input
/// shape, never on terrain content, and the step-2 worst case is exactly
/// the native far scratch stage capacity `PreparedGeometry::MAX_LOD_QUADS`.
pub fn static_charge_bytes(step: LodStep) -> u32 {
    let windows = TILE_COLUMNS / u32::from(step.value());
    (3 * windows * windows + 2 * windows) * QUAD_BYTES
}

#[derive(Clone, Copy)]
struct TileRing {
    center: TilePos,
    inner: u32,
    outer: u32,
}

impl TileRing {
    fn distance(self, tile: TilePos) -> u32 {
        let dx = tile.x().abs_diff(self.center.x());
        let dz = tile.z().abs_diff(self.center.z());
        dx.max(dz)
    }

    fn contains(self, tile: TilePos) -> bool {
        (self.inner..=self.outer).contains(&self.distance(tile))
    }

    fn tiles(self) -> impl Iterator<Item = TilePos> {
        (self.inner as i32..=self.outer as i32).flat_map(move |radius| {
            (-radius..=radius).flat_map(move |dx| {
                let x = self.center.x().checked_add(dx);
                let on_vertical_edge = dx.abs() == radius;
                let z_stride = if on_vertical_edge {
                    1
                } else {
                    2 * radius as usize
                };
                (-radius..=radius)
                    .step_by(z_stride)
                    .filter_map(move |dz| Some(TilePos::new(x?, self.center.z().checked_add(dz)?)))
            })
        })
    }
}

/// Work admitted and results drained in one frame.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SelectionReport {
    dispatched: u32,
    accepted_results: u32,
    stale_released: u32,
    abandoned_released: u32,
    retained_pending: u32,
}

impl SelectionReport {
    /// Jobs the port admitted this frame.
    pub fn dispatched(&self) -> u32 {
        self.dispatched
    }

    /// Current-generation results retained this frame.
    pub fn accepted_results(&self) -> u32 {
        self.accepted_results
    }

    /// Old-epoch or old-generation results released this frame; each drains
    /// exactly once, so a repeated frame never counts them again.
    pub fn stale_released(&self) -> u32 {
        self.stale_released
    }

    /// Current-generation results for tiles the ring no longer tracks.
    pub fn abandoned_released(&self) -> u32 {
        self.abandoned_released
    }

    /// Tiles still pending after this frame.
    pub fn retained_pending(&self) -> u32 {
        self.retained_pending
    }
}

/// Tile selection for one epoch, dimension and seed generation.
/// The ring determines membership. Pending tiles follow distance, x, then z order.
pub struct LodSelection {
    epoch: SessionEpoch,
    dimension: Dimension,
    config: LodConfig,
    generation: u64,
    next_job_id: u64,
    ring: Option<TileRing>,
    pending: VecDeque<TilePos>,
    in_flight: HashMap<TilePos, u64>,
    retained: HashMap<TilePos, u64>,
}

impl LodSelection {
    pub fn new(
        epoch: SessionEpoch,
        dimension: Dimension,
        config: LodConfig,
        seed_generation: u64,
    ) -> Self {
        Self {
            epoch,
            dimension,
            config,
            generation: seed_generation,
            next_job_id: 1,
            ring: None,
            pending: VecDeque::new(),
            in_flight: HashMap::new(),
            retained: HashMap::new(),
        }
    }

    /// The closed Chebyshev ring bounds of the checked configuration.
    pub fn ring_bounds(&self) -> (u32, u32) {
        (
            near_tile_radius(self.config.view_distance()),
            far_tile_radius(self.config.view_distance(), self.config.far_multiplier()),
        )
    }

    /// The selection's epoch.
    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    /// The selection's dimension.
    pub fn dimension(&self) -> Dimension {
        self.dimension
    }

    /// The checked configuration.
    pub fn config(&self) -> &LodConfig {
        &self.config
    }

    /// The current checked seed/config generation.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Tiles queued but not yet dispatched.
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Tiles dispatched and admitted by the port whose results have not
    /// arrived.
    pub fn in_flight_len(&self) -> usize {
        self.in_flight.len()
    }

    /// Tiles whose current-generation results are retained.
    pub fn retained_len(&self) -> usize {
        self.retained.len()
    }

    pub fn tracks(&self, tile: TilePos) -> bool {
        self.ring.is_some_and(|ring| ring.contains(tile))
    }

    pub(crate) fn inside_near_square(&self, tile: TilePos) -> bool {
        self.ring
            .is_some_and(|ring| ring.distance(tile) < ring.inner)
    }

    pub(crate) fn waiting_for_shell(&self, tile: TilePos) -> bool {
        self.tracks(tile)
            && !self.retained.contains_key(&tile)
            && self.config.bytes_per_frame() >= static_charge_bytes(self.config.step())
    }

    fn can_adopt_pending_shell(&self, tile: TilePos, id: u64) -> bool {
        id >= self.next_job_id && self.tracks(tile) && !self.retained.contains_key(&tile)
    }

    pub(crate) fn take_accepted(&mut self, tile: TilePos, key: &PreparedResourceKey) -> bool {
        if key.generation() != self.generation
            || self.retained.get(&tile) != Some(&key.job_id().get())
        {
            return false;
        }
        if self.inside_near_square(tile) {
            self.retained.remove(&tile);
        }
        true
    }

    fn next_key(&self, tile: TilePos) -> Result<PreparedResourceKey, ClientError> {
        PreparedResourceKey::try_new(
            self.epoch,
            self.dimension,
            TerrainKey::LodTile(tile),
            self.generation,
            self.generation,
            self.next_job_id,
        )
    }

    pub(crate) fn cutout_key(&mut self, tile: TilePos) -> Result<PreparedResourceKey, ClientError> {
        let key = self.next_key(tile)?;
        self.next_job_id = self
            .next_job_id
            .checked_add(1)
            .ok_or(ClientError::Capacity)?;
        Ok(key)
    }

    fn shell_job(
        &self,
        tile: TilePos,
        params: &Arc<WorldgenParams>,
    ) -> Result<PreparationJob, ClientError> {
        let request =
            OwnedLodRequest::try_new(Arc::clone(params), [tile.x(), tile.z()], self.config.step())?;
        PreparationJob::try_new(self.next_key(tile)?, PreparationPayload::Far(request))
    }

    pub(crate) fn replace_waiting(
        &mut self,
        tile: TilePos,
        params: &Arc<WorldgenParams>,
        stage: impl FnOnce(PreparationJob) -> Result<(), ClientError>,
    ) -> Result<PreparedResourceKey, ClientError> {
        let index = self
            .pending
            .iter()
            .position(|&pending| pending == tile)
            .ok_or(ClientError::Internal)?;
        let job = self.shell_job(tile, params)?;
        let key = *job.key();
        let next = self
            .next_job_id
            .checked_add(1)
            .ok_or(ClientError::Capacity)?;
        stage(job)?;
        self.next_job_id = next;
        self.pending.remove(index);
        self.retained.insert(tile, key.job_id().get());
        Ok(key)
    }

    pub(crate) fn cancel_replacement(&mut self, tile: TilePos) {
        if self.retained.remove(&tile).is_some() {
            self.rebuild_pending();
        }
    }

    /// Retire tiles outside the new band before publication inspects any results.
    pub fn set_center(&mut self, center: TilePos) {
        self.set_frame_center(center, &[]);
    }

    pub(crate) fn set_frame_center(&mut self, center: TilePos, published: &[PreparedResourceKey]) {
        if !self.config.enabled() || self.ring.is_some_and(|ring| ring.center == center) {
            return;
        }
        let (inner, outer) = self.ring_bounds();
        let ring = TileRing {
            center,
            inner,
            outer,
        };
        let previous = self.ring.replace(ring);
        self.in_flight.retain(|&tile, _| {
            ring.contains(tile)
                || ring.distance(tile) < inner
                    && previous.is_some_and(|old| old.distance(tile) < old.inner)
        });
        self.retained.retain(|&tile, _| ring.contains(tile));
        for key in published {
            if let TerrainKey::LodTile(tile) = *key.key()
                && key.epoch() == self.epoch
                && key.dimension() == self.dimension
                && key.generation() == self.generation
                && ring.contains(tile)
            {
                self.retained.entry(tile).or_insert(key.job_id().get());
            }
        }
        self.rebuild_pending();
    }

    fn rebuild_pending(&mut self) {
        self.pending.clear();
        if let Some(ring) = self.ring {
            self.pending.extend(ring.tiles().filter(|tile| {
                !self.in_flight.contains_key(tile) && !self.retained.contains_key(tile)
            }));
        }
    }

    /// Requeue all tiles without reusing any outstanding job identities.
    pub fn regenerate(&mut self, seed_generation: u64) {
        self.generation = seed_generation;
        self.in_flight.clear();
        self.retained.clear();
        self.rebuild_pending();
    }

    /// Drain ready work, then admit whole jobs within the byte allowance.
    /// A failed build returns to its position in distance order. A rejected
    /// submission stays at the front for the next frame.
    pub fn dispatch_frame<P: PreparationPort>(
        &mut self,
        port: &mut P,
        params: &Arc<WorldgenParams>,
    ) -> Result<SelectionReport, ClientError> {
        self.dispatch_with_boundaries(port, params, Vec::new())
    }

    pub(crate) fn dispatch_with_boundaries<P: PreparationPort>(
        &mut self,
        port: &mut P,
        params: &Arc<WorldgenParams>,
        boundaries: Vec<TilePos>,
    ) -> Result<SelectionReport, ClientError> {
        let mut report = SelectionReport::default();
        while let Some(result) = port.poll_ready() {
            let key = result.key();
            if key.epoch() != self.epoch || key.generation() != self.generation {
                report.stale_released += 1;
                continue;
            }
            let TerrainKey::LodTile(tile) = *key.key() else {
                report.abandoned_released += 1;
                continue;
            };
            if key.dimension() != self.dimension || key.content_revision() != self.generation {
                report.abandoned_released += 1;
                continue;
            }
            let id = key.job_id().get();
            match self.in_flight.get(&tile) {
                Some(&expected) if expected == id => {
                    self.in_flight.remove(&tile);
                }
                None if self.can_adopt_pending_shell(tile, id) => {
                    self.next_job_id = id.checked_add(1).ok_or(ClientError::Capacity)?;
                    self.pending.retain(|pending| *pending != tile);
                }
                _ => {
                    report.abandoned_released += 1;
                    continue;
                }
            }
            if let Err(error) = result.outcome() {
                self.rebuild_pending();
                return Err(*error);
            }
            self.retained.insert(tile, key.job_id().get());
            report.accepted_results += 1;
        }

        let allowance = self.config.bytes_per_frame() / static_charge_bytes(self.config.step());
        let mut boundaries = boundaries.into_iter();
        while report.dispatched < allowance {
            let boundary = boundaries.find(|tile| {
                !self.in_flight.contains_key(tile) && !self.retained.contains_key(tile)
            });
            let Some(tile) = boundary.or_else(|| self.pending.front().copied()) else {
                break;
            };
            let job = self.shell_job(tile, params)?;
            let key = *job.key();
            if port.try_submit(job).is_err() {
                break;
            }
            self.next_job_id = self
                .next_job_id
                .checked_add(1)
                .ok_or(ClientError::Capacity)?;
            if boundary.is_none() {
                self.pending.pop_front();
            }
            self.in_flight.insert(tile, key.job_id().get());
            report.dispatched += 1;
        }
        report.retained_pending = u32::try_from(self.pending.len()).unwrap_or(u32::MAX);
        Ok(report)
    }
}
