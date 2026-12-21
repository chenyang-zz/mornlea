//! The C1 session seam: the confirmed mirror contract and the provider
//! module roots.
//!
//! This module owns the shared session types every session provider consumes.
//! The confirmed mirror is a checked, read-only-by-contract value: it
//! privately owns the epoch, revision, session phase and the separate world,
//! actor, inventory and world-UI confirmed stores. Only the mirror provider
//! commits a validated complete observation and increments the revision; the
//! checked-parts constructor below is the only creation path, so the staging
//! policy stays inside that owner and no projection can mutate confirmed
//! state.

pub mod io;
pub mod lifecycle;
pub mod login;
pub mod mirror;
mod world;
pub(crate) use world::MeshNeighborhood;

use std::collections::BTreeMap;

use domain::{BlockPos, ChatEvent, ChunkPos, ContainerRef, CraftingSize, Dimension};

use crate::contracts::{ClientError, ConfirmedRevision, SessionEpoch, SessionPhase};

/// The confirmed world store: the dimensions and chunk columns the mirror
/// currently holds, with their latest content revisions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldConfirmed {
    chunks: BTreeMap<(u8, i64, i64), u64>,
    content: BTreeMap<(u8, i64, i64), std::sync::Arc<world::ChunkContent>>,
    content_bytes: usize,
}

impl WorldConfirmed {
    pub fn try_new(chunks: BTreeMap<(u8, i64, i64), u64>) -> Result<Self, ClientError> {
        Ok(Self {
            chunks,
            content: BTreeMap::new(),
            content_bytes: 0,
        })
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    pub fn block_cursor(&self, dimension: Dimension) -> WorldBlockCursor<'_> {
        WorldBlockCursor {
            world: self,
            dimension: dimension.get(),
            cached: None,
        }
    }

    pub fn chunks(&self) -> &BTreeMap<(u8, i64, i64), u64> {
        &self.chunks
    }

    /// The checked constructor surface for staged world entries.
    pub fn with_chunk(mut self, dimension: Dimension, chunk: ChunkPos, revision: u64) -> Self {
        self.chunks.insert(
            (dimension.get(), i64::from(chunk.x()), i64::from(chunk.z())),
            revision,
        );
        self
    }

    /// The checked constructor surface for one confirmed chunk removal.
    pub fn remove_chunk(&mut self, dimension: Dimension, chunk: ChunkPos) {
        let key = (dimension.get(), i64::from(chunk.x()), i64::from(chunk.z()));
        self.chunks.remove(&key);
        if let Some(content) = self.content.remove(&key) {
            self.content_bytes -= content.bytes;
        }
    }
}

/// The confirmed actor store: the live typed identities per kind and their
/// resolved dimensions. A state or despawn packet without a dimension is
/// matched against exactly one live identity here; an orphan, ambiguous or
/// old-generation packet never enters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActorConfirmed {
    remote_players: Vec<(domain::PlayerId, Dimension)>,
    hostiles: Vec<(domain::HostileId, Dimension)>,
    passives: Vec<(domain::PassiveId, Dimension)>,
    projectiles: Vec<(domain::ProjectileId, Dimension)>,
    companions: Vec<(domain::CompanionId, Dimension)>,
    drops: Vec<domain::DropId>,
}

impl ActorConfirmed {
    pub fn try_new() -> Result<Self, ClientError> {
        Ok(Self::default())
    }

    pub fn remote_players(&self) -> &[(domain::PlayerId, Dimension)] {
        &self.remote_players
    }

    pub fn hostiles(&self) -> &[(domain::HostileId, Dimension)] {
        &self.hostiles
    }

    pub fn passives(&self) -> &[(domain::PassiveId, Dimension)] {
        &self.passives
    }

    pub fn projectiles(&self) -> &[(domain::ProjectileId, Dimension)] {
        &self.projectiles
    }

    pub fn companions(&self) -> &[(domain::CompanionId, Dimension)] {
        &self.companions
    }

    pub fn drops(&self) -> &[domain::DropId] {
        &self.drops
    }

    pub fn with_remote_player(mut self, id: domain::PlayerId, dimension: Dimension) -> Self {
        self.remote_players.push((id, dimension));
        self
    }

    pub fn with_hostile(mut self, id: domain::HostileId, dimension: Dimension) -> Self {
        self.hostiles.push((id, dimension));
        self
    }

    pub fn with_passive(mut self, id: domain::PassiveId, dimension: Dimension) -> Self {
        self.passives.push((id, dimension));
        self
    }

    pub fn with_projectile(mut self, id: domain::ProjectileId, dimension: Dimension) -> Self {
        self.projectiles.push((id, dimension));
        self
    }

    pub fn with_companion(mut self, id: domain::CompanionId, dimension: Dimension) -> Self {
        self.companions.push((id, dimension));
        self
    }

    pub fn with_drop(mut self, id: domain::DropId) -> Self {
        self.drops.push(id);
        self
    }
}

/// The confirmed inventory store: the current external container views and
/// crafting views with their local mirror attributions. These revisions are
/// client mirror attribution, not wire fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InventoryConfirmed {
    containers: BTreeMap<ContainerRef, ConfirmedRevision>,
    crafting: Vec<(CraftingSize, ConfirmedRevision)>,
}

impl InventoryConfirmed {
    pub fn try_new() -> Result<Self, ClientError> {
        Ok(Self::default())
    }

    pub fn container_revision(&self, reference: &ContainerRef) -> Option<ConfirmedRevision> {
        self.containers.get(reference).copied()
    }

    pub fn crafting_revision(&self, size: CraftingSize) -> Option<ConfirmedRevision> {
        self.crafting
            .iter()
            .find(|(staged, _)| *staged == size)
            .map(|(_, revision)| *revision)
    }

    pub fn container_count(&self) -> usize {
        self.containers.len()
    }

    pub fn containers(&self) -> impl Iterator<Item = (&ContainerRef, ConfirmedRevision)> {
        self.containers
            .iter()
            .map(|(reference, revision)| (reference, *revision))
    }

    /// The checked constructor surface for one staged container view.
    pub fn with_container_view(
        mut self,
        reference: ContainerRef,
        revision: ConfirmedRevision,
    ) -> Self {
        self.containers.insert(reference, revision);
        self
    }

    /// The checked constructor surface for one confirmed container removal:
    /// the accepted `ContainerClosed` observation removes the view, which is
    /// what permits a local close tombstone to retire.
    pub fn retire_container(&mut self, reference: &ContainerRef) {
        self.containers.remove(reference);
    }

    /// Replaces the sole current crafting attribution, including a change
    /// between personal and workbench grids that retires the previous token.
    pub fn with_crafting_view(mut self, size: CraftingSize, revision: ConfirmedRevision) -> Self {
        self.crafting.clear();
        self.crafting.push((size, revision));
        self
    }
}

/// The confirmed world-UI store: the accepted chat events in arrival order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldUiConfirmed {
    chat: Vec<ChatEvent>,
}

impl WorldUiConfirmed {
    pub fn try_new() -> Result<Self, ClientError> {
        Ok(Self::default())
    }

    pub fn chat(&self) -> &[ChatEvent] {
        &self.chat
    }

    pub fn with_chat(mut self, event: ChatEvent) -> Self {
        self.chat.push(event);
        self
    }
}

/// The validated-parts constructor input of one confirmed mirror.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmedMirrorParts {
    pub epoch: SessionEpoch,
    pub revision: ConfirmedRevision,
    pub phase: SessionPhase,
    pub world: Option<WorldConfirmed>,
    pub actors: Option<ActorConfirmed>,
    pub inventory: Option<InventoryConfirmed>,
    pub world_ui: Option<WorldUiConfirmed>,
}

impl ConfirmedMirrorParts {
    /// The pending-connection parts: a fresh epoch at revision zero with no
    /// confirmed stores.
    pub fn pending(epoch: SessionEpoch) -> Self {
        Self {
            epoch,
            revision: ConfirmedRevision::new(0),
            phase: SessionPhase::Disconnected,
            world: None,
            actors: None,
            inventory: None,
            world_ui: None,
        }
    }
}

/// The confirmed client mirror: one epoch and revision beside the separate
/// world, actor, inventory and world-UI confirmed values. Projections read
/// immutable borrows; no method here mutates anything, and only the mirror
/// provider turns a complete accepted observation into the next revision.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmedMirror {
    epoch: SessionEpoch,
    revision: ConfirmedRevision,
    phase: SessionPhase,
    world: WorldConfirmed,
    actors: ActorConfirmed,
    inventory: InventoryConfirmed,
    world_ui: WorldUiConfirmed,
}

impl ConfirmedMirror {
    /// Publishes a mirror from validated parts. The revision must agree with
    /// the phase: a pending connection is at revision zero, and only
    /// session, lifecycle, diagnostics and local input records may exist
    /// there, so a world store staged at revision zero is invalid.
    pub fn try_new(parts: ConfirmedMirrorParts) -> Result<Self, ClientError> {
        if parts.revision.get() == 0
            && parts
                .world
                .as_ref()
                .is_some_and(|world| world.chunk_count() > 0)
        {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            epoch: parts.epoch,
            revision: parts.revision,
            phase: parts.phase,
            world: parts.world.unwrap_or_default(),
            actors: parts.actors.unwrap_or_default(),
            inventory: parts.inventory.unwrap_or_default(),
            world_ui: parts.world_ui.unwrap_or_default(),
        })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn revision(&self) -> ConfirmedRevision {
        self.revision
    }

    pub fn phase(&self) -> &SessionPhase {
        &self.phase
    }

    pub fn world(&self) -> &WorldConfirmed {
        &self.world
    }

    pub fn actors(&self) -> &ActorConfirmed {
        &self.actors
    }

    pub fn inventory(&self) -> &InventoryConfirmed {
        &self.inventory
    }

    pub fn world_ui(&self) -> &WorldUiConfirmed {
        &self.world_ui
    }

    pub fn container_revision(&self, reference: &ContainerRef) -> Option<ConfirmedRevision> {
        self.inventory.container_revision(reference)
    }

    pub fn crafting_revision(&self, size: CraftingSize) -> Option<ConfirmedRevision> {
        self.inventory.crafting_revision(size)
    }
}

pub struct WorldBlockCursor<'a> {
    world: &'a WorldConfirmed,
    dimension: u8,
    cached: Option<(i64, i64, Option<&'a world::ChunkContent>)>,
}

impl<'a> WorldBlockCursor<'a> {
    fn column(&mut self, cx: i64, cz: i64) -> Option<&'a world::ChunkContent> {
        match self.cached {
            Some((cached_x, cached_z, content)) if cached_x == cx && cached_z == cz => content,
            _ => {
                let content = self
                    .world
                    .content
                    .get(&(self.dimension, cx, cz))
                    .map(std::sync::Arc::as_ref);
                self.cached = Some((cx, cz, content));
                content
            }
        }
    }

    /// Returns a loaded block, or `None` for missing columns and out-of-height cells.
    pub fn block_at(&mut self, position: BlockPos) -> Option<u16> {
        if !(protocol::MIN_Y..protocol::MAX_Y).contains(&position.y()) {
            return None;
        }
        let content = self.column(i64::from(position.x() >> 4), i64::from(position.z() >> 4))?;
        content.block_at(position)
    }

    /// Returns `true` only when the loaded section is uniformly non-colliding.
    pub fn section_is_empty(&mut self, chunk: [i32; 2], section_y: i32) -> bool {
        let Some(sy) = section_y
            .checked_add(4)
            .and_then(|s| usize::try_from(s).ok())
            .filter(|&s| s < 24)
        else {
            return false;
        };
        self.column(i64::from(chunk[0]), i64::from(chunk[1]))
            .is_some_and(|content| content.section_is_empty(sy))
    }

    /// Returns `true` when the loaded section contains any water block.
    pub fn section_has_fluid(&mut self, chunk: [i32; 2], section_y: i32) -> bool {
        let Some(sy) = section_y
            .checked_add(4)
            .and_then(|s| usize::try_from(s).ok())
            .filter(|&s| s < 24)
        else {
            return false;
        };
        self.column(i64::from(chunk[0]), i64::from(chunk[1]))
            .is_some_and(|content| content.section_has_fluid(sy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClientLimits;
    use domain::{ChunkSnapshot, ChunkSnapshotParts, PalettedSection, chunk_block_index};

    #[test]
    fn world_block_cursor_matches_direct_lookups_across_chunks_and_bounds() {
        let mut world = WorldConfirmed::default();
        let limits = ClientLimits::try_new().unwrap();
        for cx in 0..=1 {
            let mut sections =
                Box::new(std::array::from_fn(|_| PalettedSection::single(0).unwrap()));
            let mut words = vec![0u64; 1024];
            let block: u16 = if cx == 0 { 2 } else { 3 };
            let pos = BlockPos::new(cx * 16 + 15, 64, 3);
            let index = chunk_block_index(pos) as usize % 4096;
            words[index / 4] |= u64::from(block) << ((index % 4) * 15);
            sections[8] = PalettedSection::direct(words.into_boxed_slice()).unwrap();
            world
                .apply_snapshot(
                    &ChunkSnapshot::try_new(ChunkSnapshotParts {
                        dimension: Dimension::OVERWORLD,
                        chunk: ChunkPos::new(cx, 0),
                        revision: 1,
                        sections,
                    })
                    .unwrap(),
                    &limits,
                )
                .unwrap();
        }
        let mut cursor = world.block_cursor(Dimension::OVERWORLD);
        for pos in [
            BlockPos::new(15, 64, 3),
            BlockPos::new(14, 64, 3),
            BlockPos::new(31, 64, 3),
            BlockPos::new(16, 64, 3),
            BlockPos::new(-1, 64, 3),
            BlockPos::new(15, protocol::MIN_Y - 1, 3),
            BlockPos::new(15, protocol::MAX_Y, 3),
        ] {
            assert_eq!(
                cursor.block_at(pos),
                world.block_at(Dimension::OVERWORLD, pos),
                "pos {pos:?}"
            );
        }
        assert!(cursor.section_is_empty([0, 0], 0));
        assert!(!cursor.section_is_empty([0, 0], 4));
        assert!(!cursor.section_is_empty([9, 9], 0));
        assert!(!cursor.section_is_empty([0, 0], -5));
        assert!(!cursor.section_is_empty([0, 0], 20));
    }
}
