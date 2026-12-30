use std::collections::HashMap;

use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{ActorDetail, ActorId, ActorKind, ActorRecord};
use domain::FallingBlockId;
use domain::blocks::{
    BlockId, DripstoneThickness, HorizontalFacing, SAND, VerticalDirection, state_of,
};
use godot::classes::{BoxMesh, Material, MeshInstance3D, Node3D};
use godot::prelude::*;

use crate::terrain_lod::decode::block_tint_rgb;

use super::interpolate::{
    SlotPool, SmoothPose, actor_dimension_i64, add_pivot, finite_pos, finite_vel, make_box_mesh,
    make_material,
};

pub(crate) const MAX_FALLING_BLOCKS: usize = domain::MAX_RESIDENT_FALLING_BLOCKS;

const SERVER_TICK_HZ: f32 = 20.0;

// Server falling-block wire velocities are in blocks per 20 Hz tick, while
// SmoothPose::step integrates velocity against frame delta time in seconds.
fn velocity_blocks_per_sec(raw: Option<[f64; 3]>) -> Option<[f32; 3]> {
    let vel = finite_vel(raw)?;
    let scaled = [
        vel[0] * SERVER_TICK_HZ,
        vel[1] * SERVER_TICK_HZ,
        vel[2] * SERVER_TICK_HZ,
    ];
    scaled.iter().all(|c| c.is_finite()).then_some(scaled)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FallingBlockVisualSpec {
    pub box_size: [f32; 3],
    pub center_offset: [f32; 3],
    pub fallback_rgb: [f32; 3],
}

pub(crate) fn falling_block_visual_spec(block_state: u16) -> FallingBlockVisualSpec {
    let fallback_rgb = block_tint_rgb(block_state);
    let Some(state) = state_of(block_state) else {
        return FallingBlockVisualSpec {
            box_size: [0.98, 0.98, 0.98],
            center_offset: [0.0, 0.49, 0.0],
            fallback_rgb,
        };
    };
    let (box_size, center_offset) = match state.block() {
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => match state.facing() {
            Some(HorizontalFacing::North | HorizontalFacing::South) => {
                ([0.98, 0.98, 0.75], [0.0, 0.49, 0.0])
            }
            _ => ([0.75, 0.98, 0.98], [0.0, 0.49, 0.0]),
        },
        BlockId::DragonEgg => ([0.86, 0.98, 0.86], [0.0, 0.49, 0.0]),
        BlockId::PointedDripstone => {
            let (width, height, center_y) =
                match (state.dripstone_thickness(), state.vertical_direction()) {
                    (Some(DripstoneThickness::Tip), Some(VerticalDirection::Down)) => {
                        (0.375, 0.6875, 0.65625)
                    }
                    (Some(DripstoneThickness::Tip), _) => (0.375, 0.6875, 0.34375),
                    (Some(DripstoneThickness::TipMerge), _) => (0.375, 0.98, 0.49),
                    (Some(DripstoneThickness::Frustum), _) => (0.50, 0.98, 0.49),
                    (Some(DripstoneThickness::Middle), _) => (0.625, 0.98, 0.49),
                    (Some(DripstoneThickness::Base), _) => (0.75, 0.98, 0.49),
                    _ => (0.375, 0.98, 0.49),
                };
            ([width, height, width], [0.0, center_y, 0.0])
        }
        _ => ([0.98, 0.98, 0.98], [0.0, 0.49, 0.0]),
    };
    FallingBlockVisualSpec {
        box_size,
        center_offset,
        fallback_rgb,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FallingBlockEntry {
    pub id: FallingBlockId,
    pub dimension: i64,
    pub block_state: u16,
    pub pose: SmoothPose,
    pub last_authoritative_pos: [f32; 3],
}

pub(crate) struct FallingBlockPoolState {
    pool: SlotPool<FallingBlockId, FallingBlockEntry>,
}

impl Default for FallingBlockPoolState {
    fn default() -> Self {
        Self {
            pool: SlotPool::new(MAX_FALLING_BLOCKS),
        }
    }
}

impl FallingBlockPoolState {
    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.pool.active_count()
    }

    #[cfg(test)]
    pub(crate) fn get(&self, id: FallingBlockId) -> Option<(usize, &FallingBlockEntry)> {
        self.pool.get(&id)
    }

    pub(crate) fn pool(&self) -> &SlotPool<FallingBlockId, FallingBlockEntry> {
        &self.pool
    }

    pub(crate) fn clear(&mut self) {
        self.pool.clear();
    }

    pub(crate) fn apply_record(&mut self, record: &ActorRecord) -> Result<(), &'static str> {
        if record.kind() != ActorKind::FallingBlock {
            return Ok(());
        }
        let ActorId::FallingBlock(id) = *record.id() else {
            return Ok(());
        };
        if record.header().operation() == FamilyOperation::Remove {
            self.pool.remove(&id);
            return Ok(());
        }
        let Some(pos) = record.position().and_then(finite_pos) else {
            return Ok(());
        };
        let velocity = velocity_blocks_per_sec(record.velocity());
        let dimension = actor_dimension_i64(record.dimension());
        let incoming_block_state = match record.detail() {
            Some(ActorDetail::FallingBlock { block_state }) => Some(*block_state),
            _ => None,
        };
        let inserted = self.pool.upsert(
            id,
            || {
                let mut pose = SmoothPose::spawned(pos, 0.0, 0.0);
                if let Some(vel) = velocity {
                    pose.velocity = vel;
                }
                FallingBlockEntry {
                    id,
                    dimension,
                    block_state: incoming_block_state.unwrap_or(SAND),
                    pose,
                    last_authoritative_pos: pos,
                }
            },
            |entry| {
                entry.dimension = dimension;
                if let Some(block_state) = incoming_block_state {
                    entry.block_state = block_state;
                }
                let delta = [
                    pos[0] - entry.last_authoritative_pos[0],
                    pos[1] - entry.last_authoritative_pos[1],
                    pos[2] - entry.last_authoritative_pos[2],
                ];
                let effective_velocity = velocity.or_else(|| {
                    let len_sq = delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2];
                    (len_sq >= 1e-10).then_some([
                        delta[0] * SERVER_TICK_HZ,
                        delta[1] * SERVER_TICK_HZ,
                        delta[2] * SERVER_TICK_HZ,
                    ])
                });
                entry.last_authoritative_pos = pos;
                entry
                    .pose
                    .apply_target(pos, 0.0, 0.0, effective_velocity, false);
            },
        );
        if inserted.is_none() {
            return Err("the falling block updates exceed the pool capacity");
        }
        Ok(())
    }

    pub(crate) fn step(&mut self, dt: f32) {
        for (_, entry) in self.pool.iter_mut() {
            entry.pose.step(dt);
        }
    }
}

struct FallingBlockSlotNode {
    mesh: Gd<MeshInstance3D>,
    last_block_state: u16,
}

pub(crate) struct FallingBlockVisuals {
    root: Gd<Node3D>,
    meshes: HashMap<u16, Gd<BoxMesh>>,
    materials: HashMap<u16, Gd<Material>>,
    slots: Vec<Option<FallingBlockSlotNode>>,
}

impl FallingBlockVisuals {
    pub(crate) fn new(parent: &mut Node3D) -> Self {
        let root = add_pivot(parent, "FallingBlocks", Vector3::ZERO);
        let mut slots = Vec::with_capacity(MAX_FALLING_BLOCKS);
        slots.resize_with(MAX_FALLING_BLOCKS, || None);
        Self {
            root,
            meshes: HashMap::new(),
            materials: HashMap::new(),
            slots,
        }
    }

    pub(crate) fn hide_all(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            slot.mesh.set_visible(false);
        }
    }

    fn mesh_and_material(&mut self, block_state: u16) -> (Gd<BoxMesh>, Gd<Material>) {
        let spec = falling_block_visual_spec(block_state);
        let size = spec.box_size;
        let rgb = spec.fallback_rgb;
        let mesh = self
            .meshes
            .entry(block_state)
            .or_insert_with(|| make_box_mesh(size[0], size[1], size[2]))
            .clone();
        let material = self
            .materials
            .entry(block_state)
            .or_insert_with(|| make_material(rgb[0], rgb[1], rgb[2], 0.78))
            .clone();
        (mesh, material)
    }

    pub(crate) fn sync(&mut self, state: &FallingBlockPoolState, viewer_dimension: Option<i64>) {
        for slot_idx in 0..MAX_FALLING_BLOCKS {
            match state.pool().get_slot(slot_idx) {
                Some(entry) if viewer_dimension.is_none_or(|d| d == entry.dimension) => {
                    let offset = falling_block_visual_spec(entry.block_state).center_offset;
                    let needs_assets = self.slots[slot_idx]
                        .as_ref()
                        .is_none_or(|node| node.last_block_state != entry.block_state);
                    let assets = needs_assets.then(|| self.mesh_and_material(entry.block_state));
                    let node = self.slots[slot_idx].get_or_insert_with(|| {
                        let mut mesh = MeshInstance3D::new_alloc();
                        let name = format!("FallingBlock{slot_idx}");
                        mesh.set_name(&name);
                        self.root.add_child(&mesh);
                        FallingBlockSlotNode {
                            mesh,
                            last_block_state: u16::MAX,
                        }
                    });
                    if let Some((box_mesh, material)) = assets {
                        node.mesh.set_mesh(&box_mesh);
                        node.mesh.set_material_override(&material);
                        node.last_block_state = entry.block_state;
                    }
                    let pos = entry.pose.current_pos;
                    node.mesh.set_position(Vector3::new(
                        pos[0] + offset[0],
                        pos[1] + offset[1],
                        pos[2] + offset[2],
                    ));
                    node.mesh.set_visible(true);
                }
                _ => {
                    if let Some(node) = self.slots[slot_idx].as_mut() {
                        node.mesh.set_visible(false);
                    }
                }
            }
        }
    }
}
