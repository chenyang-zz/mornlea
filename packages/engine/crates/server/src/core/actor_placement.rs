//! Bounded borrowed source geometry for restoration, Safe checkpoints, trample/Snow capture and spawn reads.
//! Actor lifecycle, subscriptions and scan cadence remain caller-owned.

use super::contracts::{ChunkKey, ServerError};
use super::state::AuthorityReadView;
use domain::{BlockPos, ChunkPos, Dimension};
use engine::native::contracts::collision::{Aabb, CollisionBox};

mod spawn;
pub use spawn::{scan_spawn_column, spawn_chunk_keys, spawn_columns};

/// Borrowed current world observations; no lifecycle or retained body ownership.
pub trait PlacementWorld {
    fn ready_revision(&self, key: ChunkKey) -> Option<u64>;
    fn block_at(&self, dimension: Dimension, pos: BlockPos) -> Option<u16>;
    /// A complete Ready column's exact current highest non-air cell, or -65 for air.
    /// Sparse observations and revision equality cannot establish this certificate.
    fn ready_column_height(&self, _dimension: Dimension, _x: i32, _z: i32) -> Option<i32> {
        None
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RestoreCandidate {
    pub dimension: Dimension,
    pub position: [f32; 3],
    pub require_support: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestoreCheck {
    pub valid: bool,
    pub ready: bool,
    pub on_ground: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodySpace {
    pub free: bool,
    pub ready: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupportContact {
    pub complete: bool,
    pub any: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SpawnColumn {
    pub x: i32,
    pub z: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnTier {
    Dry,
    EyeDry,
    Submerged,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnSite {
    pub position: [f32; 3],
    pub tier: SpawnTier,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnSpawn {
    pub ready: bool,
    pub site: Option<SpawnSite>,
}

impl PlacementWorld for AuthorityReadView<'_> {
    fn ready_revision(&self, key: ChunkKey) -> Option<u64> {
        self.ready_chunk_revision(key)
    }
    fn block_at(&self, dimension: Dimension, pos: BlockPos) -> Option<u16> {
        // Only placement reads normalize source out-of-height air, before readiness.
        if !(-64..320).contains(&pos.y()) {
            return Some(0);
        }
        self.observation(dimension, pos).map(|v| v.block)
    }
    fn ready_column_height(&self, dimension: Dimension, x: i32, z: i32) -> Option<i32> {
        self.highest_non_air(dimension, x, z)
    }
}

/// Horizontal retention precedes pose validation, so Y is deliberately ignored.
pub fn candidate_chunks(candidate: RestoreCandidate) -> Result<Vec<ChunkKey>, ServerError> {
    let x = span(
        candidate.position[0] - HALF_WIDTH,
        candidate.position[0] + HALF_WIDTH,
        2,
    )?;
    let z = span(
        candidate.position[2] - HALF_WIDTH,
        candidate.position[2] + HALF_WIDTH,
        2,
    )?;
    let mut keys = Vec::with_capacity(4);
    for x in x.lower..=x.upper {
        for z in z.lower..=z.upper {
            keys.push(ChunkKey {
                dimension: candidate.dimension,
                pos: ChunkPos::new((x as i32) >> 4, (z as i32) >> 4),
            });
        }
    }
    keys.sort_unstable();
    keys.dedup();
    Ok(keys)
}

/// Readiness covers the whole footprint before collision can select a refusal.
pub fn validate_restore(
    world: &impl PlacementWorld,
    candidate: RestoreCandidate,
) -> Result<RestoreCheck, ServerError> {
    let ordinary_invalid = RestoreCheck {
        valid: false,
        ready: true,
        on_ground: false,
    };
    let Ok(shape) = geometry(candidate.position) else {
        return Ok(ordinary_invalid);
    };
    if shape.bounds.minimum[1] < -64.0 || shape.bounds.maximum[1] > 320.0 {
        return Ok(ordinary_invalid);
    }
    for key in candidate_chunks(candidate)? {
        if world.ready_revision(key).is_none() {
            return Ok(RestoreCheck {
                valid: false,
                ready: false,
                on_ground: false,
            });
        }
    }
    let space = body_space(world, candidate.dimension, candidate.position)?;
    if !space.ready {
        return Ok(RestoreCheck {
            valid: false,
            ready: false,
            on_ground: false,
        });
    }
    let contact = support_contact(world, candidate.dimension, candidate.position)?;
    Ok(RestoreCheck {
        valid: space.free && (!candidate.require_support || contact.complete),
        ready: true,
        on_ground: contact.any,
    })
}

/// Unknown collision cells wait; loaded strict face contact remains free.
pub fn body_space(
    world: &impl PlacementWorld,
    dimension: Dimension,
    position: [f32; 3],
) -> Result<BodySpace, ServerError> {
    let shape = geometry(position)?;
    for y in shape.y.lower..=shape.y.upper {
        for x in shape.x.lower..=shape.x.upper {
            for z in shape.z.lower..=shape.z.upper {
                let Some(block) =
                    world.block_at(dimension, BlockPos::new(x as i32, y as i32, z as i32))
                else {
                    return Ok(BodySpace {
                        free: false,
                        ready: false,
                    });
                };
                if let Some(local) = world::block_collision_box(block, || {
                    world.block_at(dimension, BlockPos::new(x as i32, (y - 1) as i32, z as i32))
                }) && overlaps(shape.bounds, translated_box(local, x, y, z))
                {
                    return Ok(BodySpace {
                        free: false,
                        ready: true,
                    });
                }
            }
        }
    }
    Ok(BodySpace {
        free: true,
        ready: true,
    })
}

/// Complete support needs one covering box per cell, independently of any contact.
pub fn support_contact(
    world: &impl PlacementWorld,
    dimension: Dimension,
    position: [f32; 3],
) -> Result<SupportContact, ServerError> {
    let shape = geometry(position)?;
    let y = checked_floor(position[1] - GROUND_PROBE)? as i64;
    let mut contact = SupportContact {
        complete: true,
        any: false,
    };
    for x in shape.x.lower..=shape.x.upper {
        for z in shape.z.lower..=shape.z.upper {
            let mut supported = false;
            if let Some(block) =
                world.block_at(dimension, BlockPos::new(x as i32, y as i32, z as i32))
                && let Some(local) = world::block_collision_box(block, || {
                    world.block_at(dimension, BlockPos::new(x as i32, (y - 1) as i32, z as i32))
                })
            {
                let b = translated_box(local, x, y, z);
                if b.maximum[1] >= position[1] - GROUND_PROBE - EPSILON
                    && b.maximum[1] <= position[1] + EPSILON
                {
                    if horizontal_overlap(shape.bounds, b) {
                        contact.any = true;
                    }
                    if b.minimum[0] <= shape.bounds.minimum[0].max(x as f32)
                        && b.maximum[0] >= shape.bounds.maximum[0].min((x + 1) as f32)
                        && b.minimum[2] <= shape.bounds.minimum[2].max(z as f32)
                        && b.maximum[2] >= shape.bounds.maximum[2].min((z + 1) as f32)
                    {
                        supported = true;
                    }
                }
            }
            contact.complete &= supported;
        }
    }
    Ok(contact)
}

/// Safe writing checks source geometry independently of restore height eligibility.
/// Whole-footprint readiness precedes every cell read; complete support may be fluid-covered.
pub(crate) fn safe_location(
    world: &impl PlacementWorld,
    dimension: Dimension,
    position: [f32; 3],
) -> Result<bool, ServerError> {
    let shape = geometry(position)?;
    for x in shape.x.lower..=shape.x.upper {
        for z in shape.z.lower..=shape.z.upper {
            if world
                .ready_revision(ChunkKey {
                    dimension,
                    pos: ChunkPos::new((x as i32) >> 4, (z as i32) >> 4),
                })
                .is_none()
            {
                return Ok(false);
            }
        }
    }
    let space = body_space(world, dimension, position)?;
    let contact = support_contact(world, dimension, position)?;
    Ok(space.ready && space.free && contact.complete)
}

/// Support columns one player box can cover per horizontal axis. The box is
/// `2 * HALF_WIDTH` wide and half-open, so a width of at most one block
/// straddles at most two columns; `span` still refuses a wider result at
/// runtime.
const TRAMPLE_COLUMNS_PER_AXIS: i64 = 2;
/// Upper bound of support-layer cells one landing player can trample.
pub(crate) const TRAMPLE_CELLS_PER_PLAYER: usize =
    (TRAMPLE_COLUMNS_PER_AXIS * TRAMPLE_COLUMNS_PER_AXIS) as usize;
const _: () = assert!(HALF_WIDTH <= 0.5);

/// Copies source-f32 support-layer coverage without world reads or retained allocation.
/// Checked endpoints refuse before narrowing, including collapsed spans at the integer limits.
pub(crate) fn trample_cells(
    position: [f32; 3],
) -> Result<([BlockPos; TRAMPLE_CELLS_PER_PLAYER], usize), ServerError> {
    let y = checked_floor(position[1] - GROUND_PROBE)?;
    let x = span(
        position[0] - HALF_WIDTH,
        position[0] + HALF_WIDTH,
        TRAMPLE_COLUMNS_PER_AXIS,
    )?;
    let z = span(
        position[2] - HALF_WIDTH,
        position[2] + HALF_WIDTH,
        TRAMPLE_COLUMNS_PER_AXIS,
    )?;
    let mut cells = [BlockPos::ORIGIN; TRAMPLE_CELLS_PER_PLAYER];
    let mut len = 0;
    for x in x.lower..=x.upper {
        for z in z.lower..=z.upper {
            cells[len] = BlockPos::new(x as i32, y, z as i32);
            len += 1;
        }
    }
    Ok((cells, len))
}

/// Copies a checked source foot cell without support or world reads.
pub(crate) fn snow_cell(position: [f32; 3]) -> Result<BlockPos, ServerError> {
    Ok(BlockPos::new(
        checked_floor(position[0])?,
        checked_floor(position[1])?,
        checked_floor(position[2])?,
    ))
}

const HALF_WIDTH: f32 = 0.3;
const HEIGHT: f32 = 1.8;
const EPSILON: f32 = 1e-5;
const GROUND_PROBE: f32 = 1e-4;
const MAX_COLUMNS: usize = 16_641;

#[derive(Clone, Copy)]
struct Span {
    lower: i64,
    upper: i64,
}
struct Geometry {
    bounds: Aabb,
    x: Span,
    y: Span,
    z: Span,
}

fn invalid_geometry() -> ServerError {
    ServerError::InvalidInput {
        field: "actor_geometry",
    }
}

// Bounds round in source f32 order; only endpoint qualification uses f64.
fn bounds(position: [f32; 3]) -> Aabb {
    Aabb {
        minimum: [
            position[0] - HALF_WIDTH,
            position[1],
            position[2] - HALF_WIDTH,
        ],
        maximum: [
            position[0] + HALF_WIDTH,
            position[1] + HEIGHT,
            position[2] + HALF_WIDTH,
        ],
    }
}
fn span(minimum: f32, maximum: f32, limit: i64) -> Result<Span, ServerError> {
    let lower = f64::from(minimum).floor();
    let upper = f64::from(maximum).ceil() - 1.0;
    if !lower.is_finite()
        || !upper.is_finite()
        || lower < f64::from(i32::MIN)
        || lower > f64::from(i32::MAX)
        || upper < f64::from(i32::MIN)
        || upper > f64::from(i32::MAX)
    {
        return Err(invalid_geometry());
    }
    let result = Span {
        lower: lower as i64,
        upper: upper as i64,
    };
    if result.upper >= result.lower && result.upper - result.lower + 1 > limit {
        return Err(invalid_geometry());
    }
    Ok(result)
}
fn geometry(position: [f32; 3]) -> Result<Geometry, ServerError> {
    let bounds = bounds(position);
    Ok(Geometry {
        x: span(bounds.minimum[0], bounds.maximum[0], 2)?,
        y: span(bounds.minimum[1], bounds.maximum[1], 3)?,
        z: span(bounds.minimum[2], bounds.maximum[2], 2)?,
        bounds,
    })
}
fn checked_floor(value: f32) -> Result<i32, ServerError> {
    let value = f64::from(value).floor();
    if !value.is_finite() || value < f64::from(i32::MIN) || value > f64::from(i32::MAX) {
        return Err(invalid_geometry());
    }
    Ok(value as i32)
}
fn translated_box(local: CollisionBox, x: i64, y: i64, z: i64) -> Aabb {
    let offset = [x as f64, y as f64, z as f64];
    Aabb {
        minimum: std::array::from_fn(|axis| (local.minimum[axis] + offset[axis]) as f32),
        maximum: std::array::from_fn(|axis| (local.maximum[axis] + offset[axis]) as f32),
    }
}
fn horizontal_overlap(a: Aabb, b: Aabb) -> bool {
    a.minimum[0] < b.maximum[0]
        && a.maximum[0] > b.minimum[0]
        && a.minimum[2] < b.maximum[2]
        && a.maximum[2] > b.minimum[2]
}
fn overlaps(a: Aabb, b: Aabb) -> bool {
    horizontal_overlap(a, b) && a.minimum[1] < b.maximum[1] && a.maximum[1] > b.minimum[1]
}
fn is_fluid(block: Option<u16>) -> bool {
    block.is_some_and(|b| (27..=34).contains(&b))
}

#[cfg(test)]
mod tests;
