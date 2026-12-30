use super::*;
use storage::ItemStack;

use crate::core::companion_chat::CompanionChatPhase;

const WINDOW: [u8; 3] = [33, 17, 33];
const WINDOW_X: usize = WINDOW[0] as usize;
const WINDOW_Y: usize = WINDOW[1] as usize;
const WINDOW_Z: usize = WINDOW[2] as usize;
const WINDOW_COLUMNS: usize = WINDOW_X * WINDOW_Z;
const RADIUS_XZ: i32 = (WINDOW_X as i32 - 1) / 2;
const RADIUS_Y: i32 = (WINDOW_Y as i32 - 1) / 2;
const WORLD_MIN_Y: i32 = domain::MIN_Y;
const WORLD_MAX_Y: i32 = domain::MAX_Y;
const EMPTY_COLUMN_HEIGHT: i32 = WORLD_MIN_Y - 1;
const MAX_EXPOSED_BLOCKS: usize = 256;

struct PlanningProjection {
    origin: BlockPos,
    ready_columns: Vec<u8>,
    heights: Vec<i16>,
    blocks: Vec<u16>,
    exposed: Vec<SnapshotBlock>,
    revisions: Vec<SnapshotChunkRevision>,
}

impl PlanningProjection {
    fn column_index(&self, x: i32, z: i32) -> Option<usize> {
        let dx = i64::from(x) - i64::from(self.origin.x());
        let dz = i64::from(z) - i64::from(self.origin.z());
        if !(0..WINDOW_X as i64).contains(&dx) || !(0..WINDOW_Z as i64).contains(&dz) {
            return None;
        }
        Some(dx as usize * WINDOW_Z + dz as usize)
    }

    fn column_ready(&self, column: usize) -> bool {
        self.ready_columns[column / 8] & (1 << (column % 8)) != 0
    }

    fn lookup(&self, pos: BlockPos) -> Option<u16> {
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&pos.y()) {
            return None;
        }
        let column = self.column_index(pos.x(), pos.z())?;
        let dy = i64::from(pos.y()) - i64::from(self.origin.y());
        if !(0..WINDOW_Y as i64).contains(&dy) || !self.column_ready(column) {
            return None;
        }
        let (dx, dz) = (column / WINDOW_Z, column % WINDOW_Z);
        Some(self.blocks[(dx * WINDOW_Y + dy as usize) * WINDOW_Z + dz])
    }

    fn has_air_neighbor(&self, pos: BlockPos) -> bool {
        let (x, y, z) = (pos.x(), pos.y(), pos.z());
        [
            (x - 1, y, z),
            (x + 1, y, z),
            (x, y - 1, z),
            (x, y + 1, z),
            (x, y, z - 1),
            (x, y, z + 1),
        ]
        .into_iter()
        .any(|(x, y, z)| {
            !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y)
                || self.lookup(BlockPos::new(x, y, z)) == Some(0)
        })
    }

    fn derive_exposed(&mut self) {
        let mut exposed = Vec::with_capacity(MAX_EXPOSED_BLOCKS);
        'scan: for dx in 0..WINDOW_X as i32 {
            for dy in 0..WINDOW_Y as i32 {
                for dz in 0..WINDOW_Z as i32 {
                    let pos = BlockPos::new(
                        self.origin.x() + dx,
                        self.origin.y() + dy,
                        self.origin.z() + dz,
                    );
                    let Some(block) = self.lookup(pos) else {
                        continue;
                    };
                    if block == 0 || !self.has_air_neighbor(pos) {
                        continue;
                    }
                    exposed.push(SnapshotBlock {
                        position: pos,
                        block_id: block,
                    });
                    if exposed.len() == MAX_EXPOSED_BLOCKS {
                        break 'scan;
                    }
                }
            }
        }
        self.exposed = exposed;
    }
}

struct PlanningCompanion<'a> {
    actor: &'a ActorRecord,
    inventory: [ItemStack; 36],
}

fn terrain_error() -> ServerError {
    ServerError::InvalidInput {
        field: "planning_terrain",
    }
}

/// Per-companion current-world refusal; discards only this companion's plan without failing the authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldChanged {
    /// The companion is not active, or its inventory is missing or invalid.
    CompanionUnavailable,
    /// The planning window cannot be read from settled authority: it lies
    /// past the coordinate range, or a ready cell, height, block, or chunk
    /// revision is unreadable.
    TerrainUnavailable,
}

fn world_changed_error(changed: WorldChanged) -> ServerError {
    match changed {
        WorldChanged::CompanionUnavailable => ServerError::InvalidInput {
            field: "planning_companion",
        },
        WorldChanged::TerrainUnavailable => terrain_error(),
    }
}

fn block_y_valid(pos: Option<BlockPos>) -> bool {
    pos.is_none_or(|pos| (WORLD_MIN_Y..WORLD_MAX_Y).contains(&pos.y()))
}

impl AuthorityState {
    /// Builds the bounded planning snapshot for one companion's current task using `next_tick` as `source_tick`.
    pub fn companion_planning_snapshot(
        &self,
        companion: CompanionId,
    ) -> Result<PlanningSnapshot, ServerError> {
        let view = self.settled_read()?;
        let task =
            self.companion
                .chat
                .current_task(companion)
                .ok_or(ServerError::InvalidInput {
                    field: "planning_task",
                })?;
        let live = self
            .planning_companion(&view, companion)
            .map_err(world_changed_error)?;
        let projection =
            planning_projection(&view, live.actor, true).map_err(world_changed_error)?;
        let issuer = &task.issuer;
        if !block_y_valid(issuer.look_hit) {
            return Err(ServerError::InvalidInput {
                field: "planning_issuer",
            });
        }
        let task_status = match task.phase {
            CompanionChatPhase::Queued => SnapshotTaskStatusText::queued(),
            CompanionChatPhase::Planning => SnapshotTaskStatusText::planning(),
            CompanionChatPhase::Running => SnapshotTaskStatusText::running(),
        };
        let terrain = SnapshotTerrain::try_new(
            projection.origin,
            WINDOW,
            projection.ready_columns,
            projection.heights,
            projection.blocks,
        )?;
        PlanningSnapshot::try_new(PlanningSnapshotParts {
            source_tick: view.tick(),
            world_time_ticks: view.world_time(),
            instruction: task.command.clone(),
            issuer: SnapshotIssuer {
                player_id: issuer.player_id,
                position: issuer.position,
                look: issuer.look,
                look_hit: issuer.look_hit,
            },
            companion: SnapshotCompanion {
                companion_id: companion,
                position: live.actor.motion.position(),
                look: live.actor.look,
                task_status,
                inventory: live.inventory,
            },
            online_players: self.planning_players(&view),
            chunk_revisions: projection.revisions,
            exposed_blocks: projection.exposed,
            terrain,
        })
    }

    /// Rebuilds the companion's current-world view for plan install revalidation.
    ///
    /// Returns `Ok(Err(WorldChanged))` for per-companion changes and `Err` only for authority state errors.
    pub fn companion_current_world(
        &self,
        companion: CompanionId,
    ) -> Result<Result<CurrentWorld, WorldChanged>, ServerError> {
        let view = self.settled_read()?;
        let live = match self.planning_companion(&view, companion) {
            Ok(live) => live,
            Err(changed) => return Ok(Err(changed)),
        };
        let projection = match planning_projection(&view, live.actor, false) {
            Ok(projection) => projection,
            Err(changed) => return Ok(Err(changed)),
        };
        let low_y = projection.origin.y().max(WORLD_MIN_Y);
        let high_y = (projection.origin.y() + WINDOW_Y as i32 - 1).min(WORLD_MAX_Y - 1);
        let blocks = if low_y <= high_y {
            let y_start = (low_y - projection.origin.y()) as usize;
            let y_end = (high_y - projection.origin.y()) as usize;
            let ready_count: usize = projection
                .ready_columns
                .iter()
                .map(|byte| byte.count_ones() as usize)
                .sum();
            let mut entries = Vec::with_capacity(ready_count * (y_end - y_start + 1));
            for dx in 0..WINDOW_X {
                let x = projection.origin.x() + dx as i32;
                for dy in y_start..=y_end {
                    let y = projection.origin.y() + dy as i32;
                    let row_base = (dx * WINDOW_Y + dy) * WINDOW_Z;
                    for dz in 0..WINDOW_Z {
                        let column = dx * WINDOW_Z + dz;
                        if !projection.column_ready(column) {
                            continue;
                        }
                        let z = projection.origin.z() + dz as i32;
                        entries.push((BlockPos::new(x, y, z), projection.blocks[row_base + dz]));
                    }
                }
            }
            entries.into_iter().collect()
        } else {
            BTreeMap::new()
        };
        Ok(Ok(CurrentWorld {
            tick: view.tick(),
            blocks,
            chunk_revisions: projection
                .revisions
                .iter()
                .map(|revision| (revision.pos, revision.revision))
                .collect(),
            inventory: live.inventory,
            online_players: self
                .planning_players(&view)
                .into_iter()
                .map(|player| (player.player_id, player.position.get()))
                .collect(),
        }))
    }

    fn planning_companion<'a>(
        &self,
        view: &AuthorityReadView<'a>,
        companion: CompanionId,
    ) -> Result<PlanningCompanion<'a>, WorldChanged> {
        let refused = WorldChanged::CompanionUnavailable;
        let key = ActorKey::Companion(companion);
        let actor = view
            .actor(key)
            .filter(|actor| actor.lifecycle == ActorLifecycle::Active)
            .ok_or(refused)?;
        let inventory = view.inventory(key).ok_or(refused)?.slots.clone();
        if !inventory.iter().all(ItemStack::is_valid) {
            return Err(refused);
        }
        Ok(PlanningCompanion { actor, inventory })
    }

    fn planning_players(&self, view: &AuthorityReadView<'_>) -> Vec<SnapshotPlayer> {
        let mut players: Vec<SnapshotPlayer> = view
            .online_players()
            .filter_map(|actor| {
                let ActorKey::Player(session) = actor.key else {
                    return None;
                };
                let record = self.sessions.get(&session)?;
                Some(SnapshotPlayer {
                    player_id: record.player_id,
                    position: actor.motion.position(),
                    look: actor.look,
                    look_hit: None,
                })
            })
            .collect();
        players.sort_by_key(|player| player.player_id.bytes());
        players.dedup_by_key(|player| player.player_id);
        players.truncate(MAX_PLAYERS as usize);
        players
    }
}

fn planning_projection(
    view: &AuthorityReadView<'_>,
    actor: &ActorRecord,
    include_exposed: bool,
) -> Result<PlanningProjection, WorldChanged> {
    let [x, y, z] = actor
        .motion
        .position()
        .get()
        .map(|axis| f64::from(axis).floor());
    let horizontal = f64::from(i32::MIN + RADIUS_XZ)..=f64::from(i32::MAX - RADIUS_XZ);
    let vertical = f64::from(i32::MIN + RADIUS_Y)..=f64::from(i32::MAX - RADIUS_Y);
    if !horizontal.contains(&x) || !vertical.contains(&y) || !horizontal.contains(&z) {
        return Err(WorldChanged::TerrainUnavailable);
    }
    let (center_x, center_y, center_z) = (x as i32, y as i32, z as i32);
    let dimension = actor.dimension;
    let mut projection = PlanningProjection {
        origin: BlockPos::new(
            center_x - RADIUS_XZ,
            center_y - RADIUS_Y,
            center_z - RADIUS_XZ,
        ),
        ready_columns: vec![0; WINDOW_COLUMNS.div_ceil(8)],
        heights: vec![EMPTY_COLUMN_HEIGHT as i16; WINDOW_COLUMNS],
        blocks: vec![0; WINDOW_COLUMNS * WINDOW_Y],
        exposed: Vec::new(),
        revisions: Vec::with_capacity(9),
    };
    let origin = projection.origin;
    let low_y = origin.y().max(WORLD_MIN_Y);
    let high_y = (origin.y() + WINDOW_Y as i32 - 1).min(WORLD_MAX_Y - 1);
    let (y_offset, y_len, box_blocks) = if low_y <= high_y {
        let y_len = (high_y - low_y + 1) as usize;
        let y_offset = (low_y - origin.y()) as usize;
        let mut buf = vec![u16::MAX; WINDOW_COLUMNS * y_len];
        view.fill_block_box_y_fast(
            dimension,
            [origin.x(), low_y, origin.z()],
            [WINDOW_X as u32, y_len as u32, WINDOW_Z as u32],
            None,
            &mut buf,
        );
        (y_offset, y_len, buf)
    } else {
        (0, 0, Vec::new())
    };
    for dx in 0..WINDOW_X {
        let x = origin.x() + dx as i32;
        for dz in 0..WINDOW_Z {
            let z = origin.z() + dz as i32;
            let key = ChunkKey {
                dimension,
                pos: ChunkPos::new(x >> 4, z >> 4),
            };
            if !view.ready_chunk(key) {
                continue;
            }
            let height = view
                .highest_non_air(dimension, x, z)
                .ok_or(WorldChanged::TerrainUnavailable)?;
            if height != EMPTY_COLUMN_HEIGHT && !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&height) {
                return Err(WorldChanged::TerrainUnavailable);
            }
            let column = dx * WINDOW_Z + dz;
            projection.ready_columns[column / 8] |= 1 << (column % 8);
            projection.heights[column] = height as i16;
            let col_base = column * y_len;
            for ly in 0..y_len {
                let block = box_blocks[col_base + ly];
                if block == u16::MAX || !domain::registered_block(block) {
                    return Err(WorldChanged::TerrainUnavailable);
                }
                let dy = y_offset + ly;
                projection.blocks[(dx * WINDOW_Y + dy) * WINDOW_Z + dz] = block;
            }
        }
    }
    if include_exposed {
        projection.derive_exposed();
    }
    let (center_chunk_x, center_chunk_z) = (center_x >> 4, center_z >> 4);
    for dx in -1..=1 {
        for dz in -1..=1 {
            let pos = ChunkPos::new(center_chunk_x + dx, center_chunk_z + dz);
            let key = ChunkKey { dimension, pos };
            if !view.ready_chunk(key) {
                continue;
            }
            let revision = view
                .ready_chunk_revision(key)
                .ok_or(WorldChanged::TerrainUnavailable)?;
            projection
                .revisions
                .push(SnapshotChunkRevision { pos, revision });
        }
    }
    Ok(projection)
}

#[cfg(test)]
#[path = "companion_planning_tests.rs"]
pub(crate) mod tests;
