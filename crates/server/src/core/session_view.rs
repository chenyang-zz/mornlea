use std::collections::{BTreeMap, BTreeSet};

use domain::{
    CompanionId, CraftingSize, DropId, FallingBlockId, HostileId, InventoryState, ItemDrop,
    PassiveId, PlayerId, PrimedTntId, ProjectileId,
};

use crate::contracts::{ChunkKey, SessionKey};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ChunkPublication {
    pub(crate) snapshot_sent: bool,
    pub(crate) last_revision: u64,
    pub(crate) resync_queued: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SessionView {
    pub(crate) wanted: BTreeSet<ChunkKey>,
    pub(crate) chunks: BTreeMap<ChunkKey, ChunkPublication>,
    pub(crate) visible_companions: BTreeSet<CompanionId>,
    pub(crate) visible_remotes: BTreeMap<PlayerId, SessionKey>,
    pub(crate) visible_hostiles: BTreeSet<HostileId>,
    pub(crate) visible_passives: BTreeSet<PassiveId>,
    pub(crate) visible_projectiles: BTreeSet<ProjectileId>,
    pub(crate) visible_falling_blocks: BTreeSet<FallingBlockId>,
    pub(crate) visible_primed_tnts: BTreeSet<PrimedTntId>,
    pub(crate) visible_drops: BTreeMap<DropId, ItemDrop>,
    pub(crate) last_inventory: Option<InventoryState>,
    pub(crate) last_crafting: Option<([storage::ItemStack; 9], CraftingSize)>,
}
