use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{ActorDetail, ActorId, ActorKind, ActorRecord};
use domain::PrimedTntId;
use godot::classes::{BoxMesh, Material, MeshInstance3D, Node3D};
use godot::prelude::*;

use super::interpolate::{
    SERVER_TICK_HZ, SlotPool, SmoothPose, actor_dimension_i64, add_pivot, finite_pos,
    make_box_mesh, make_emissive_material, make_material, tick_velocity_blocks_per_sec,
};

pub(crate) const MAX_PRIMED_TNT: usize = domain::MAX_RESIDENT_PRIMED_TNT;

const DEFAULT_FUSE_TICKS: u16 = 80;
const SWELL_FUSE_TICKS: u16 = 10;
const PRIMED_TNT_BOX_SIDE: f32 = 0.98;
const PRIMED_TNT_CENTER_Y: f32 = 0.49;

pub(crate) fn primed_tnt_flash_active(fuse: u16) -> bool {
    (fuse / 5).is_multiple_of(2)
}

pub(crate) fn primed_tnt_swell_scale(fuse: u16) -> f32 {
    if fuse >= SWELL_FUSE_TICKS {
        return 1.0;
    }
    let progress = f32::from(SWELL_FUSE_TICKS - fuse) / f32::from(SWELL_FUSE_TICKS);
    1.0 + progress * progress * 0.3
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PrimedTntEntry {
    pub id: PrimedTntId,
    pub dimension: i64,
    pub fuse: u16,
    pub pose: SmoothPose,
    pub last_authoritative_pos: [f32; 3],
}

pub(crate) struct PrimedTntPoolState {
    pool: SlotPool<PrimedTntId, PrimedTntEntry>,
}

impl Default for PrimedTntPoolState {
    fn default() -> Self {
        Self {
            pool: SlotPool::new(MAX_PRIMED_TNT),
        }
    }
}

impl PrimedTntPoolState {
    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.pool.active_count()
    }

    #[cfg(test)]
    pub(crate) fn get(&self, id: PrimedTntId) -> Option<(usize, &PrimedTntEntry)> {
        self.pool.get(&id)
    }

    pub(crate) fn pool(&self) -> &SlotPool<PrimedTntId, PrimedTntEntry> {
        &self.pool
    }

    pub(crate) fn clear(&mut self) {
        self.pool.clear();
    }

    pub(crate) fn apply_record(&mut self, record: &ActorRecord) -> Result<(), &'static str> {
        if record.kind() != ActorKind::PrimedTnt {
            return Ok(());
        }
        let ActorId::PrimedTnt(id) = *record.id() else {
            return Ok(());
        };
        if record.header().operation() == FamilyOperation::Remove {
            self.pool.remove(&id);
            return Ok(());
        }
        let Some(pos) = record.position().and_then(finite_pos) else {
            return Ok(());
        };
        let velocity = tick_velocity_blocks_per_sec(record.velocity());
        let dimension = actor_dimension_i64(record.dimension());
        let incoming_fuse = match record.detail() {
            Some(ActorDetail::PrimedTnt { fuse }) => Some(*fuse),
            _ => None,
        };
        let inserted = self.pool.upsert(
            id,
            || {
                let mut pose = SmoothPose::spawned(pos, 0.0, 0.0);
                if let Some(vel) = velocity {
                    pose.velocity = vel;
                }
                PrimedTntEntry {
                    id,
                    dimension,
                    fuse: incoming_fuse.unwrap_or(DEFAULT_FUSE_TICKS),
                    pose,
                    last_authoritative_pos: pos,
                }
            },
            |entry| {
                entry.dimension = dimension;
                if let Some(fuse) = incoming_fuse {
                    entry.fuse = fuse;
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
            return Err("the primed TNT updates exceed the pool capacity");
        }
        Ok(())
    }

    pub(crate) fn step(&mut self, dt: f32) {
        for (_, entry) in self.pool.iter_mut() {
            entry.pose.step(dt);
        }
    }
}

struct PrimedTntSlotNode {
    mesh: Gd<MeshInstance3D>,
    flashing: bool,
}

pub(crate) struct PrimedTntVisuals {
    root: Gd<Node3D>,
    box_mesh: Gd<BoxMesh>,
    tnt_material: Gd<Material>,
    flash_material: Gd<Material>,
    slots: Vec<Option<PrimedTntSlotNode>>,
}

impl PrimedTntVisuals {
    pub(crate) fn new(parent: &mut Node3D) -> Self {
        let root = add_pivot(parent, "PrimedTnts", Vector3::ZERO);
        let box_mesh = make_box_mesh(
            PRIMED_TNT_BOX_SIDE,
            PRIMED_TNT_BOX_SIDE,
            PRIMED_TNT_BOX_SIDE,
        );
        let tnt_material = make_material(0.84, 0.22, 0.18, 0.78);
        let flash_material = make_emissive_material([0.98, 0.98, 0.98], [0.95, 0.95, 0.95], 1.4);
        let mut slots = Vec::with_capacity(MAX_PRIMED_TNT);
        slots.resize_with(MAX_PRIMED_TNT, || None);
        Self {
            root,
            box_mesh,
            tnt_material,
            flash_material,
            slots,
        }
    }

    pub(crate) fn hide_all(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            slot.mesh.set_visible(false);
        }
    }

    pub(crate) fn sync(&mut self, state: &PrimedTntPoolState, viewer_dimension: Option<i64>) {
        for slot_idx in 0..MAX_PRIMED_TNT {
            match state.pool().get_slot(slot_idx) {
                Some(entry) if viewer_dimension.is_none_or(|d| d == entry.dimension) => {
                    let want_flash = primed_tnt_flash_active(entry.fuse);
                    let scale = primed_tnt_swell_scale(entry.fuse);
                    let node = self.slots[slot_idx].get_or_insert_with(|| {
                        let mut mesh = MeshInstance3D::new_alloc();
                        let name = format!("PrimedTnt{slot_idx}");
                        mesh.set_name(&name);
                        mesh.set_mesh(&self.box_mesh);
                        mesh.set_material_override(&self.tnt_material);
                        self.root.add_child(&mesh);
                        PrimedTntSlotNode {
                            mesh,
                            flashing: false,
                        }
                    });
                    if node.flashing != want_flash {
                        let mat = if want_flash {
                            &self.flash_material
                        } else {
                            &self.tnt_material
                        };
                        node.mesh.set_material_override(mat);
                        node.flashing = want_flash;
                    }
                    let pos = entry.pose.current_pos;
                    node.mesh.set_position(Vector3::new(
                        pos[0],
                        pos[1] + PRIMED_TNT_CENTER_Y,
                        pos[2],
                    ));
                    node.mesh.set_scale(Vector3::splat(scale));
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
