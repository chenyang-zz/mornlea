use super::*;

/// Checked task-status text: at most 96 bytes and no Unicode controls.
/// The empty string is valid.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnapshotTaskStatusText(String);

impl SnapshotTaskStatusText {
    pub fn try_new(text: impl Into<String>) -> Result<Self, ServerError> {
        let text = text.into();
        checked_text(&text, 0, 96, true)?;
        Ok(Self(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn queued() -> Self {
        Self("待执行".to_owned())
    }
    pub fn planning() -> Self {
        Self("规划中".to_owned())
    }
    pub fn validating() -> Self {
        Self("校验中".to_owned())
    }
    pub fn running() -> Self {
        Self("执行中".to_owned())
    }
    pub fn completed() -> Self {
        Self("已完成".to_owned())
    }
    pub fn failed() -> Self {
        Self("失败".to_owned())
    }
    pub fn timed_out() -> Self {
        Self("已超时".to_owned())
    }
    pub fn stopped() -> Self {
        Self("已停止".to_owned())
    }
    pub fn idle() -> Self {
        Self("空闲".to_owned())
    }

    pub fn from_durable_state(state: Option<u8>) -> Self {
        match state {
            Some(storage::COMPANION_TASK_QUEUED) => Self::queued(),
            Some(storage::COMPANION_TASK_PLANNING) => Self::planning(),
            Some(storage::COMPANION_TASK_VALIDATING) => Self::validating(),
            Some(storage::COMPANION_TASK_RUNNING) => Self::running(),
            Some(storage::COMPANION_TASK_COMPLETED) => Self::completed(),
            Some(storage::COMPANION_TASK_FAILED) => Self::failed(),
            Some(storage::COMPANION_TASK_TIMED_OUT) => Self::timed_out(),
            Some(storage::COMPANION_TASK_STOPPED) => Self::stopped(),
            _ => Self::idle(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotIssuer {
    pub player_id: PlayerId,
    pub position: FiniteVec3,
    pub look: LookAngles,
    pub look_hit: Option<BlockPos>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotCompanion {
    pub companion_id: CompanionId,
    pub position: FiniteVec3,
    pub look: LookAngles,
    pub task_status: SnapshotTaskStatusText,
    pub inventory: [ItemStack; 36],
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotPlayer {
    pub player_id: PlayerId,
    pub position: FiniteVec3,
    pub look: LookAngles,
    pub look_hit: Option<BlockPos>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnapshotChunkRevision {
    pub pos: ChunkPos,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnapshotBlock {
    pub position: BlockPos,
    pub block_id: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotTerrain {
    pub origin: BlockPos,
    pub dimensions: [u8; 3],
    pub ready_columns: Vec<u8>,
    pub heights: Vec<i16>,
    pub blocks: Vec<u16>,
}

impl SnapshotTerrain {
    pub fn try_new(
        origin: BlockPos,
        dimensions: [u8; 3],
        ready_columns: Vec<u8>,
        heights: Vec<i16>,
        blocks: Vec<u16>,
    ) -> Result<Self, ServerError> {
        if dimensions != [TERRAIN_X, TERRAIN_Y, TERRAIN_Z]
            || ready_columns.len() != TERRAIN_READY_COLUMNS
            || heights.len() != TERRAIN_HEIGHTS
            || blocks.len() != TERRAIN_BLOCKS
        {
            return Err(ServerError::InvalidInput { field: "terrain" });
        }
        Ok(Self {
            origin,
            dimensions,
            ready_columns,
            heights,
            blocks,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanningSnapshot {
    source_tick: u64,
    pub world_time_ticks: u64,
    pub instruction: CommandText,
    pub issuer: SnapshotIssuer,
    pub companion: SnapshotCompanion,
    pub online_players: Vec<SnapshotPlayer>,
    pub chunk_revisions: Vec<SnapshotChunkRevision>,
    pub exposed_blocks: Vec<SnapshotBlock>,
    pub terrain: SnapshotTerrain,
}

impl PlanningSnapshot {
    // The snapshot sections mirror the frozen Agent MCP snapshot payload; each
    // position names one bounded section of the same record.
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        source_tick: u64,
        world_time_ticks: u64,
        instruction: CommandText,
        issuer: SnapshotIssuer,
        companion: SnapshotCompanion,
        online_players: Vec<SnapshotPlayer>,
        chunk_revisions: Vec<SnapshotChunkRevision>,
        exposed_blocks: Vec<SnapshotBlock>,
        terrain: SnapshotTerrain,
    ) -> Result<Self, ServerError> {
        if online_players.len() > MAX_PLAYERS as usize || chunk_revisions.len() > 9 {
            return Err(ServerError::InvalidInput { field: "snapshot" });
        }
        Ok(Self {
            source_tick,
            world_time_ticks,
            instruction,
            issuer,
            companion,
            online_players,
            chunk_revisions,
            exposed_blocks,
            terrain,
        })
    }

    /// Correlation kept off the HTTP and MCP documents.
    pub fn source_tick(&self) -> u64 {
        self.source_tick
    }
}

/// Current-world projection the tick side rebuilds for outcome install.
///
/// The Agent host never reads authority state directly; the authority builds
/// this bounded view at the tick boundary and plan install revalidates the
/// arriving plan against it, the way the Go authority rebuilds the plan
/// snapshot before accepting a planner outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct CurrentWorld {
    /// Authority tick the view was taken at.
    pub tick: u64,
    /// Dense current blocks for the planned region; absence means the cell
    /// is not ready, so lookup fails closed.
    pub blocks: BTreeMap<BlockPos, u16>,
    /// Current revision per planned chunk; a missing entry fails closed.
    pub chunk_revisions: BTreeMap<ChunkPos, u64>,
    /// Companion inventory, all 36 slots.
    pub inventory: [ItemStack; 36],
    /// Online players by id with their current positions.
    pub online_players: BTreeMap<PlayerId, [f32; 3]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotRegistration {
    pub id: SnapshotId,
    pub digest: [u8; 32],
    pub capability: Vec<u8>,
    pub mcp_endpoint: String,
}

impl SnapshotRegistration {
    pub fn try_new(
        id: SnapshotId,
        digest: [u8; 32],
        capability: Vec<u8>,
        mcp_endpoint: String,
    ) -> Result<Self, ServerError> {
        if capability.len() != 32 {
            return Err(ServerError::InvalidInput {
                field: "capability",
            });
        }
        checked_text(&mcp_endpoint, 1, 256, true)?;
        Ok(Self {
            id,
            digest,
            capability,
            mcp_endpoint,
        })
    }
}

pub trait SnapshotPort {
    fn register(
        &mut self,
        namespace: NamespaceId,
        companion: CompanionId,
        generation: u64,
        snapshot: PlanningSnapshot,
        deadline: Deadline,
    ) -> Result<SnapshotRegistration, ServerError>;
    fn complete(&mut self, id: SnapshotId) -> Result<(), ServerError>;
    fn cancel(&mut self, id: SnapshotId) -> Result<(), ServerError>;
    fn close(&mut self) -> Result<(), ServerError>;
}
