//! Source login registration, exclusive scans, keyed Safe, retained trample/Snow capture and late action scalars.
use super::actor_placement::{RestoreCandidate, TRAMPLE_CELLS_PER_PLAYER};
use super::contracts::{
    ActorAux, ActorKey, ActorLifecycle, ActorRuntime, Resource, RuleEffect, ServerError, SessionKey,
};
use super::login_seed::{SeededPlayer, seed_player};
use super::pending_restore::{PendingRestore, RestoreKind};
use super::state::{AuthorityReadView, TickContext};
use crate::rules::crops::{SOURCE_SNOW_CAPACITY, SOURCE_TRAMPLE_CAPACITY};
use domain::{BlockPos, ChunkPos, Dimension, FiniteVec3, MotionState, MotionStateParts};
use std::collections::BTreeMap;
use storage::PlayerSave;

mod snow;
#[cfg(test)]
pub(crate) use snow::SETTLED_FOOTPRINTS;
#[cfg(test)]
pub(crate) use snow::SettledFootprint;
pub(crate) use snow::{capture_snow, settle_snow};
mod activation;
pub(crate) use activation::{advance, checkpoint_safe, recover, settle_deaths};

/// Exclusive live-session owner; scans are never cloned or reconstructed per tick.
#[derive(Default)]
pub(crate) struct SourcePlayerBook {
    pub(crate) entries: BTreeMap<SessionKey, SourcePlayerEntry>,
    tramples: SourceTrampleBatch,
    snow_pending: SourceSnowBatch,
}
/// Fixed copied coordinates survive actor reset and abandoned context loans.
/// Each live source player contributes at most one landing; inactive tail stays retained.
struct SourceTrampleBatch {
    cells: [crate::rules::crops::TrampleCandidate; SOURCE_TRAMPLE_CAPACITY],
    len: usize,
}
impl Default for SourceTrampleBatch {
    fn default() -> Self {
        Self {
            cells: [crate::rules::crops::TrampleCandidate {
                cell: crate::rules::crops::FootprintCell {
                    dimension: Dimension::OVERWORLD,
                    pos: BlockPos::ORIGIN,
                },
                fall_distance: 0.0,
            }; SOURCE_TRAMPLE_CAPACITY],
            len: 0,
        }
    }
}
impl SourceTrampleBatch {
    fn append(
        &mut self,
        dimension: Dimension,
        positions: &[BlockPos],
        fall_distance: f32,
    ) -> Result<(), ServerError> {
        // One landing covering more than the box footprint is a geometry fault.
        if positions.len() > TRAMPLE_CELLS_PER_PLAYER {
            return Err(ServerError::Internal {
                invariant: "source player trample cells",
            });
        }
        // Overflow counts cells beyond the fixed trample batch; refuse with the
        // typed cell-count capacity error and keep the prefix intact.
        let observed = self.len.saturating_add(positions.len());
        if observed > SOURCE_TRAMPLE_CAPACITY {
            return Err(ServerError::Capacity {
                resource: Resource::TrampleCells,
                limit: SOURCE_TRAMPLE_CAPACITY,
                observed,
            });
        }
        let len = observed;
        for (candidate, pos) in self.cells[self.len..len].iter_mut().zip(positions) {
            *candidate = crate::rules::crops::TrampleCandidate {
                cell: crate::rules::crops::FootprintCell {
                    dimension,
                    pos: *pos,
                },
                fall_distance,
            };
        }
        self.len = len;
        Ok(())
    }
}
impl SourcePlayerBook {
    #[cfg(test)]
    pub(crate) fn trample_test_snapshot(
        &self,
    ) -> (
        [crate::rules::crops::TrampleCandidate; SOURCE_TRAMPLE_CAPACITY],
        usize,
    ) {
        (self.tramples.cells, self.tramples.len)
    }
}
/// Inline travel and dimensionless cell memory belongs to one live player entry.
#[derive(Copy, Clone, Debug, PartialEq)]
struct SourceSnowTracker {
    travel: f32,
    cell: BlockPos,
    cell_valid: bool,
}
impl Default for SourceSnowTracker {
    fn default() -> Self {
        Self {
            travel: 0.,
            cell: BlockPos::ORIGIN,
            cell_valid: false,
        }
    }
}
impl SourceSnowTracker {
    fn preview(
        &self,
        before: [f32; 3],
        after: [f32; 3],
    ) -> Result<(Self, Option<BlockPos>), ServerError> {
        let mut next = *self;
        let dx = after[0] - before[0];
        let dz = after[2] - before[2];
        // Preserve source float squares and accumulation, with its widened square root.
        let distance = (f64::from(dx * dx + dz * dz).sqrt()) as f32;
        next.travel += distance;
        if next.travel < 0.6 {
            return Ok((next, None));
        }
        next.travel = 0.;
        let cell = super::actor_placement::snow_cell(after)?;
        if next.cell_valid && next.cell == cell {
            return Ok((next, None));
        }
        next.cell = cell;
        next.cell_valid = true;
        Ok((next, Some(cell)))
    }
}
/// Copied candidates retain original coordinates through reset and abandoned loans.
struct SourceSnowBatch {
    cells: [crate::rules::crops::FootprintCell; SOURCE_SNOW_CAPACITY],
    len: usize,
}
impl Default for SourceSnowBatch {
    fn default() -> Self {
        Self {
            cells: [crate::rules::crops::FootprintCell {
                dimension: Dimension::OVERWORLD,
                pos: BlockPos::ORIGIN,
            }; SOURCE_SNOW_CAPACITY],
            len: 0,
        }
    }
}
impl SourceSnowBatch {
    fn append(&mut self, dimension: Dimension, pos: BlockPos) -> Result<(), ServerError> {
        // One candidate per live player per tick; overflow is a typed refusal.
        if self.len >= SOURCE_SNOW_CAPACITY {
            return Err(ServerError::Capacity {
                resource: Resource::Players,
                limit: SOURCE_SNOW_CAPACITY,
                observed: self.len + 1,
            });
        }
        self.cells[self.len] = crate::rules::crops::FootprintCell { dimension, pos };
        self.len += 1;
        Ok(())
    }
}
impl SourcePlayerBook {
    #[cfg(test)]
    pub(crate) fn snow_test_snapshot(
        &self,
    ) -> (
        [crate::rules::crops::FootprintCell; SOURCE_SNOW_CAPACITY],
        usize,
    ) {
        (self.snow_pending.cells, self.snow_pending.len)
    }
    #[cfg(test)]
    pub(crate) fn snow_test_state(&self, session: SessionKey) -> Option<(f32, BlockPos, bool)> {
        self.entries
            .get(&session)
            .map(|e| (e.snow.travel, e.snow.cell, e.snow.cell_valid))
    }
    #[cfg(test)]
    pub(crate) fn snow_test_set_state(
        &mut self,
        session: SessionKey,
        travel: f32,
        cell: BlockPos,
        cell_valid: bool,
    ) {
        self.entries.get_mut(&session).unwrap().snow = SourceSnowTracker {
            travel,
            cell,
            cell_valid,
        };
    }
}

pub(crate) struct SourcePlayerEntry {
    pub(crate) restore: PendingRestore,
    pub(crate) ever_spawned: bool,
    snow: SourceSnowTracker,
}
pub(crate) struct PreparedSourcePlayer {
    pub(crate) seeded: SeededPlayer,
    pub(crate) runtime: ActorRuntime,
    pub(crate) entry: SourcePlayerEntry,
}

/// Prepares every player owner before the handoff mutates any authority collection.
pub(crate) fn prepare(
    session: SessionKey,
    save: &PlayerSave,
    loaded_current: bool,
    spawn_dimension: Dimension,
    anchor: ChunkPos,
    radius: u8,
    view: &AuthorityReadView<'_>,
) -> Result<PreparedSourcePlayer, ServerError> {
    let mut seeded = seed_player(session, save)?;
    seeded.actor.lifecycle = ActorLifecycle::Pending;
    seeded.actor.dimension = spawn_dimension;
    seeded.actor.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([
            (anchor.x() as f32) * 16.0 + 0.5,
            321.0,
            (anchor.z() as f32) * 16.0 + 0.5,
        ])
        .map_err(|_| ServerError::InvalidInput { field: "position" })?,
        velocity: FiniteVec3::try_new([0.0; 3])
            .map_err(|_| ServerError::InvalidInput { field: "velocity" })?,
        on_ground: false,
    });
    // Missing canonical pose belongs to storage defaults and is never a restore candidate.
    let mut candidates = Vec::new();
    if loaded_current {
        candidates.push(candidate(&save.current, false)?);
    }
    if let Some(safe) = &save.safe {
        candidates.push(candidate(safe, true)?);
    }
    // Shared initialization preserves hunger and all transient defaults; only bed rounding differs.
    let mut runtime = crate::rules::player_survival::merged_runtime(view, &seeded.actor)?;
    // Source registration establishes the subscription independently of loaded geometry.
    runtime.has_view = true;
    runtime.aux = ActorAux::Player {
        respawn: source_bed(save),
        workbench: None,
    };
    Ok(PreparedSourcePlayer {
        seeded,
        runtime,
        entry: SourcePlayerEntry {
            restore: PendingRestore::try_new(
                RestoreKind::Player,
                spawn_dimension,
                anchor,
                radius,
                candidates,
            )?,
            ever_spawned: false,
            snow: SourceSnowTracker::default(),
        },
    })
}
fn candidate(
    location: &storage::PlayerLocation,
    require_support: bool,
) -> Result<RestoreCandidate, ServerError> {
    let dimension = Dimension::new(
        u8::try_from(location.dimension)
            .map_err(|_| ServerError::InvalidInput { field: "dimension" })?,
    )
    .map_err(|_| ServerError::InvalidInput { field: "dimension" })?;
    Ok(RestoreCandidate {
        dimension,
        position: location.position,
        require_support,
    })
}
fn source_bed(save: &PlayerSave) -> Option<(Dimension, BlockPos)> {
    if !save.respawn_present {
        return None;
    }
    let dimension = Dimension::new(u8::try_from(save.respawn_dimension).ok()?).ok()?;
    let [x, y, z] = save.respawn_position;
    Some((
        dimension,
        BlockPos::new(round_block(x)?, round_block(y)?, round_block(z)?),
    ))
}
fn round_block(value: f32) -> Option<i32> {
    let value = f64::from(value).round();
    // Check in the wider representation before any narrowing conversion.
    if !value.is_finite() || !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value) {
        return None;
    }
    Some(value as i32)
}

/// A keyed registration check precedes borrowing one player's landing certificate.
pub(crate) fn capture_trample(
    book: &mut SourcePlayerBook,
    context: &TickContext<'_>,
    session: SessionKey,
) -> Result<(), ServerError> {
    if !book
        .entries
        .get(&session)
        .is_some_and(|entry| entry.ever_spawned)
    {
        return Ok(());
    }
    if let Some((dimension, positions, len)) = context.capture_source_player_trample(session)? {
        let fall_distance = context
            .landed_fall_distance(ActorKey::Player(session))
            .unwrap_or(0.0);
        book.tramples
            .append(dimension, &positions[..len], fall_distance)?;
    }
    Ok(())
}
/// Only successful fresh-cell settlement drains the prefix; missing environment retains it.
pub(crate) fn settle_tramples(
    book: &mut SourcePlayerBook,
    context: &mut TickContext<'_>,
) -> Result<crate::core::contracts::PhaseReport, ServerError> {
    if book.tramples.len > SOURCE_TRAMPLE_CAPACITY {
        return Err(ServerError::Capacity {
            resource: Resource::TrampleCells,
            limit: SOURCE_TRAMPLE_CAPACITY,
            observed: book.tramples.len,
        });
    }
    #[cfg(test)]
    SETTLED_FOOTPRINTS.with(|seen| {
        seen.borrow_mut().extend(
            book.tramples.cells[..book.tramples.len]
                .iter()
                .map(|candidate| (SettledFootprint::Trample, candidate.cell)),
        )
    });
    let report = crate::rules::crops::settle_captured_tramples(
        &book.tramples.cells[..book.tramples.len],
        context,
    )?;
    book.tramples.len = 0;
    Ok(report)
}

/// Sorted live registrations qualify late costs without moving any scan owner.
/// Earlier scalar acceptance survives a later refusal; receipts remain tick-local.
pub(crate) fn settle_action_costs(
    book: &SourcePlayerBook,
    context: &mut TickContext<'_>,
) -> Result<crate::core::contracts::PhaseReport, ServerError> {
    let mut report = crate::core::contracts::PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    for (session, entry) in &book.entries {
        if !entry.ever_spawned {
            continue;
        }
        let next = context.settle_source_player_action_costs(*session)?;
        report.examined += next.examined;
        report.applied += next.applied;
        report.carried += next.carried;
        report.rejected += next.rejected;
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
