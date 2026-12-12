use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FluidWork {
    pub key: ChunkKey,
    pub pos: BlockPos,
    pub due_tick: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RescanWork {
    pub key: ChunkKey,
    pub section_y: i32,
    pub next_cell: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FarmlandWork {
    pub key: ChunkKey,
    pub pos: BlockPos,
    pub due_tick: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkState {
    pub fluid: Vec<FluidWork>,
    pub rescans: Vec<RescanWork>,
    pub farmland: Vec<FarmlandWork>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkKind {
    Commands,
    FluidUpdates(Dimension),
    RescanCells(Dimension),
    FarmlandChecks,
    FarmlandReads,
    Effects,
    SnapshotChunks,
    SnapshotBytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockObservation {
    pub key: ChunkKey,
    pub generation: u64,
    pub revision: u64,
    pub pos: BlockPos,
    pub block: u16,
}

impl BlockObservation {
    pub fn try_new(
        key: ChunkKey,
        generation: u64,
        revision: u64,
        pos: BlockPos,
        block: u16,
    ) -> Result<Self, RuleReject> {
        if !registered_block(block) {
            return Err(RuleReject::Wire(RejectReason::InvalidBlock));
        }
        Ok(Self {
            key,
            generation,
            revision,
            pos,
            block,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockWrite {
    pub observed: BlockObservation,
    pub replacement: u16,
}

impl BlockWrite {
    pub fn try_new(observed: BlockObservation, replacement: u16) -> Result<Self, RuleReject> {
        if !registered_block(replacement) {
            return Err(RuleReject::Wire(RejectReason::InvalidBlock));
        }
        Ok(Self {
            observed,
            replacement,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SystemRule {
    Fluid,
    Farmland,
    RandomBlock,
    Support,
    Footprint,
    PassiveGraze(PassiveId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MutationProducer {
    Actor(ActorKey),
    System(SystemRule),
}

/// Opaque resolver preimages include read-only geometry, not just written cells.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MutationReadBasis {
    pub actor: ActorKey,
    pub dimension: Dimension,
    pub motion: MotionState,
    pub look: LookAngles,
    pub seed: i64,
    pub tunables: RuleTunables,
    pub cells: Vec<(Dimension, BlockPos, Option<BlockObservation>)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockTxn {
    pub(crate) producer: MutationProducer,
    pub(crate) tick: u64,
    pub(crate) read_basis: Option<MutationReadBasis>,
    pub(crate) writes: Vec<BlockWrite>,
    pub(crate) inventory: Option<InventoryPatch>,
    pub(crate) containers: Vec<CapturedContainer>,
    pub(crate) drops: Option<DropBatch>,
    pub(crate) mining: Option<MiningProgress>,
}

impl BlockTxn {
    pub(crate) fn system(producer: SystemRule, tick: u64, writes: Vec<BlockWrite>) -> Self {
        Self {
            producer: MutationProducer::System(producer),
            tick,
            read_basis: None,
            writes,
            inventory: None,
            containers: Vec::new(),
            drops: None,
            mining: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedPlacement {
    pub(crate) txn: BlockTxn,
}

impl ResolvedPlacement {
    pub(crate) fn into_txn(self) -> BlockTxn {
        self.txn
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMining {
    pub(crate) txn: BlockTxn,
}

impl ResolvedMining {
    pub(crate) fn into_txn(self) -> BlockTxn {
        self.txn
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MutationOutcome {
    pub changed: Vec<BlockObservation>,
    pub inventory_changed: bool,
    pub drops_created: usize,
}

// The variant payloads are the pinned S1 rule-effect record; each variant owns
// its complete effect so staging stays a single move with no allocation.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum RuleEffect {
    Actor(ActorRecord),
    Inventory(InventoryPatch),
    Container {
        before: ContainerRecord,
        after: ContainerRecord,
    },
    WorldContainer {
        dimension: Dimension,
        before: ContainerRecord,
        after: ContainerRecord,
    },
    Viewer {
        session: SessionKey,
        view: Option<ViewLease>,
    },
    Mining {
        actor: ActorKey,
        progress: Option<MiningProgress>,
    },
    Damage(DamageIntent),
    Drops(DropBatch),
    DropPatch {
        before: DropRecord,
        after: Option<DropRecord>,
    },
    Projectile {
        before: Option<ProjectileRecord>,
        after: Option<ProjectileRecord>,
    },
    Sleep(SleepState),
    Work(WorkState),
    World(WorldState),
    Blocks(BlockTxn),
    Compound(Vec<RuleEffect>),
    Runtime(ActorRuntime),
    Environment(EnvironmentState),
}
