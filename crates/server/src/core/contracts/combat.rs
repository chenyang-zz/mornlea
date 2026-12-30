use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MiningEntry {
    Active {
        target: BlockPos,
        observed_block: u16,
        tool_slot: HotbarSlot,
        tool: ItemStack,
        progress: f32,
        last_delta: f32,
        harvestable: bool,
        ticks: u32,
    },
    Cooldown {
        remaining: u8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MiningProgress {
    pub actor: ActorKey,
    pub dimension: Dimension,
    pub state: MiningEntry,
    pub last_tick: u64,
}

/// A tick-local internal melee choice. Saved chase UUIDs cannot substitute
/// for this exact process-local target session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostileMeleeAttack {
    attacker: HostileId,
    target: SessionKey,
}

impl HostileMeleeAttack {
    pub fn new(attacker: HostileId, target: SessionKey) -> Self {
        Self { attacker, target }
    }
    pub fn attacker(self) -> HostileId {
        self.attacker
    }
    pub fn target(self) -> SessionKey {
        self.target
    }
}

/// Immutable choices for one authority tick, bounded by the hostile population.
/// The producer resolves duplicate actions before construction; combat still
/// owns live identity, kind, dimension, cooldown and post-motion range checks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostileMeleeBatch {
    tick: u64,
    entries: Vec<HostileMeleeAttack>,
}

impl HostileMeleeBatch {
    pub fn try_new(tick: u64, entries: &[HostileMeleeAttack]) -> Result<Self, ServerError> {
        const LIMIT: usize = 64;
        if entries.len() > LIMIT {
            return Err(ServerError::Capacity {
                resource: Resource::RuleEffects,
                limit: LIMIT,
                observed: entries.len(),
            });
        }
        for (index, entry) in entries.iter().enumerate() {
            if entries[..index]
                .iter()
                .any(|prior| prior.attacker == entry.attacker)
            {
                return Err(ServerError::InvalidInput {
                    field: "hostile_melee",
                });
            }
        }
        let mut owned = entries.to_vec();
        owned.sort_unstable_by_key(|entry| entry.attacker());
        Ok(Self {
            tick,
            entries: owned,
        })
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn entries(&self) -> &[HostileMeleeAttack] {
        &self.entries
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DamageCause {
    Melee,
    Projectile,
    Fall,
    Drowning,
    Hunger,
    Fire,
    FallingBlock,
    Explosion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageIntent {
    pub source: ActorKey,
    pub target: ActorKey,
    pub dimension: Dimension,
    pub amount: u8,
    pub cause: DamageCause,
    pub projectile: Option<ProjectileId>,
    pub tick: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropSource {
    System {
        rule: SystemRule,
        tick: u64,
        target: BlockPos,
    },
    Mining {
        actor: ActorKey,
        target: BlockPos,
        tick: u64,
    },
    Death {
        actor: ActorKey,
        tick: u64,
    },
    Panel {
        session: SessionKey,
        sequence: u64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropBatch {
    pub source: DropSource,
    pub dimension: Dimension,
    pub origin: FiniteVec3,
    pub stacks: Vec<ItemStack>,
    pub pickup_delay: u8,
}

impl DropBatch {
    pub fn try_new(
        source: DropSource,
        dimension: Dimension,
        origin: FiniteVec3,
        stacks: Vec<ItemStack>,
        pickup_delay: u8,
    ) -> Result<Self, RuleReject> {
        if stacks.len() > MAX_DROP_STACKS || stacks.iter().any(|stack| !stack.is_valid()) {
            return Err(RuleReject::ResourceFull(Resource::RuleEffects));
        }
        Ok(Self {
            source,
            dimension,
            origin,
            stacks,
            pickup_delay,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropRecord {
    pub id: DropId,
    pub position: FiniteVec3,
    pub stack: ItemStack,
    pub pickup_delay: u8,
    pub age: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StuckProjectile {
    pub block: u16,
    pub cell: BlockPos,
    pub ticks: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileRecord {
    pub id: ProjectileId,
    pub owner: ActorKey,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
    pub kind: ProjectileKind,
    pub base_damage: f32,
    pub critical: bool,
    pub stuck: Option<Box<StuckProjectile>>,
    pub age: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FallingBlockRecord {
    pub id: FallingBlockId,
    pub dimension: Dimension,
    pub block_state: u16,
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
    pub age: u16,
    pub fall_distance: f32,
    pub hurt_per_distance: Option<f32>,
    pub hurt_max: f32,
    pub drop_item: bool,
    pub cancel_drop: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrimedTntRecord {
    pub id: PrimedTntId,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
    pub fuse: u16,
    pub power: f32,
    pub owner: Option<ActorKey>,
    pub on_ground: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SleepState {
    pub beds: Vec<(SessionKey, Dimension, BlockPos)>,
    pub day_phase_offset: u64,
    pub pending_offset: Option<u64>,
}

impl SleepState {
    pub fn try_new(
        beds: Vec<(SessionKey, Dimension, BlockPos)>,
        day_phase_offset: u64,
        pending_offset: Option<u64>,
    ) -> Result<Self, RuleReject> {
        if beds.len() > MAX_SLEEP_BEDS {
            return Err(RuleReject::ResourceFull(Resource::Players));
        }
        Ok(Self {
            beds,
            day_phase_offset,
            pending_offset,
        })
    }
}
