use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{ActorDetail, ActorId, ActorKind, ActorRecord};
use domain::ProjectileId;
use godot::classes::{BoxMesh, Node3D, StandardMaterial3D};
use godot::prelude::*;
use protocol::{PROJECTILE_KIND_ARROW, PROJECTILE_KIND_SHARD};

use super::interpolate::{
    SlotPool, SmoothPose, actor_dimension_i64, add_box_part, add_pivot, finite_pos, finite_vel,
    make_box_mesh, make_material,
};

pub(crate) const MAX_PROJECTILES: usize = 64;

const IDENTITY_QUAT: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const DEFAULT_FORWARD: [f32; 3] = [0.0, 0.0, -1.0];
const SERVER_TICK_HZ: f32 = 20.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProjectileArchetype {
    Shard,
    Arrow,
}

impl ProjectileArchetype {
    pub(crate) fn from_wire(code: u8) -> Self {
        match code {
            PROJECTILE_KIND_ARROW => Self::Arrow,
            PROJECTILE_KIND_SHARD => Self::Shard,
            _ => Self::Shard,
        }
    }
}

/// Computes a unit quaternion `[x, y, z, w]` aligning local `-Z` forward with `dir`.
/// Returns identity for zero, tiny, or non-finite directions, and remains pole-safe for vertical flight.
pub(crate) fn direction_to_quaternion(dir: [f32; 3]) -> [f32; 4] {
    if !dir.iter().all(|v| v.is_finite()) {
        return IDENTITY_QUAT;
    }
    let len_sq = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
    if len_sq < 1e-10 {
        return IDENTITY_QUAT;
    }
    let inv_len = 1.0 / len_sq.sqrt();
    let dx = dir[0] * inv_len;
    let dy = dir[1] * inv_len;
    let dz = dir[2] * inv_len;
    let horiz = (dx * dx + dz * dz).sqrt();
    let pitch = dy.atan2(horiz);
    let yaw = if horiz > 1e-6 { (-dx).atan2(-dz) } else { 0.0 };
    let (sy, cy) = (yaw * 0.5).sin_cos();
    let (sp, cp) = (pitch * 0.5).sin_cos();
    [cy * sp, sy * cp, -sy * sp, cy * cp]
}

/// Rotates a 3D vector by unit quaternion `[x, y, z, w]`.
#[cfg(test)]
pub(crate) fn rotate_vec3_by_quat(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [qx, qy, qz, qw] = q;
    let [vx, vy, vz] = v;
    let tx = 2.0 * (qy * vz - qz * vy);
    let ty = 2.0 * (qz * vx - qx * vz);
    let tz = 2.0 * (qx * vy - qy * vx);
    [
        vx + qw * tx + (qy * tz - qz * ty),
        vy + qw * ty + (qz * tx - qx * tz),
        vz + qw * tz + (qx * ty - qy * tx),
    ]
}

fn normalize_non_zero(vec: [f32; 3]) -> Option<[f32; 3]> {
    if !vec.iter().all(|v| v.is_finite()) {
        return None;
    }
    let len_sq = vec[0] * vec[0] + vec[1] * vec[1] + vec[2] * vec[2];
    if len_sq < 1e-10 {
        return None;
    }
    let inv = 1.0 / len_sq.sqrt();
    Some([vec[0] * inv, vec[1] * inv, vec[2] * inv])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ProjectileEntry {
    pub id: ProjectileId,
    pub dimension: i64,
    pub archetype: ProjectileArchetype,
    pub pose: SmoothPose,
    pub last_authoritative_pos: [f32; 3],
    pub direction: [f32; 3],
    pub orientation: [f32; 4],
}

pub(crate) struct ProjectilePoolState {
    pool: SlotPool<ProjectileId, ProjectileEntry>,
}

impl Default for ProjectilePoolState {
    fn default() -> Self {
        Self {
            pool: SlotPool::new(MAX_PROJECTILES),
        }
    }
}

impl ProjectilePoolState {
    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.pool.active_count()
    }

    #[cfg(test)]
    pub(crate) fn get(&self, id: ProjectileId) -> Option<(usize, &ProjectileEntry)> {
        self.pool.get(&id)
    }

    pub(crate) fn pool(&self) -> &SlotPool<ProjectileId, ProjectileEntry> {
        &self.pool
    }

    pub(crate) fn clear(&mut self) {
        self.pool.clear();
    }

    pub(crate) fn apply_record(&mut self, record: &ActorRecord) {
        if record.kind() != ActorKind::Projectile {
            return;
        }
        let ActorId::Projectile(id) = *record.id() else {
            return;
        };
        if record.header().operation() == FamilyOperation::Remove {
            self.pool.remove(&id);
            return;
        }
        let Some(pos) = record.position().and_then(finite_pos) else {
            return;
        };
        let velocity = finite_vel(record.velocity());
        let dimension = actor_dimension_i64(record.dimension());
        let incoming_archetype = match record.detail() {
            Some(ActorDetail::Projectile {
                archetype: Some(code),
            }) => Some(ProjectileArchetype::from_wire(*code)),
            _ => None,
        };
        self.pool.upsert(
            id,
            || {
                let direction = velocity
                    .and_then(normalize_non_zero)
                    .unwrap_or(DEFAULT_FORWARD);
                let orientation = direction_to_quaternion(direction);
                let mut pose = SmoothPose::spawned(pos, 0.0, 0.0);
                if let Some(vel) = velocity {
                    pose.velocity = vel;
                }
                ProjectileEntry {
                    id,
                    dimension,
                    archetype: incoming_archetype.unwrap_or(ProjectileArchetype::Shard),
                    pose,
                    last_authoritative_pos: pos,
                    direction,
                    orientation,
                }
            },
            |entry| {
                entry.dimension = dimension;
                if let Some(kind) = incoming_archetype {
                    entry.archetype = kind;
                }
                let delta = [
                    pos[0] - entry.last_authoritative_pos[0],
                    pos[1] - entry.last_authoritative_pos[1],
                    pos[2] - entry.last_authoritative_pos[2],
                ];
                let heading = velocity
                    .and_then(normalize_non_zero)
                    .or_else(|| normalize_non_zero(delta));
                if let Some(dir) = heading {
                    entry.direction = dir;
                    entry.orientation = direction_to_quaternion(dir);
                }
                let effective_velocity = velocity.or_else(|| {
                    normalize_non_zero(delta).map(|_| {
                        [
                            delta[0] * SERVER_TICK_HZ,
                            delta[1] * SERVER_TICK_HZ,
                            delta[2] * SERVER_TICK_HZ,
                        ]
                    })
                });
                entry.last_authoritative_pos = pos;
                entry
                    .pose
                    .apply_target(pos, 0.0, 0.0, effective_velocity, false);
            },
        );
    }

    pub(crate) fn step(&mut self, dt: f32) {
        for (_, entry) in self.pool.iter_mut() {
            entry.pose.step(dt);
        }
    }
}

struct ProjectileSharedAssets {
    shaft_mat: Gd<StandardMaterial3D>,
    tip_mat: Gd<StandardMaterial3D>,
    fletch_mat: Gd<StandardMaterial3D>,
    shard_core_mat: Gd<StandardMaterial3D>,
    shard_tip_mat: Gd<StandardMaterial3D>,
    shard_joint_mat: Gd<StandardMaterial3D>,
    arrow_shaft_mesh: Gd<BoxMesh>,
    arrow_tip_mesh: Gd<BoxMesh>,
    arrow_fletch_h_mesh: Gd<BoxMesh>,
    arrow_fletch_v_mesh: Gd<BoxMesh>,
    shard_core_mesh: Gd<BoxMesh>,
    shard_tip_mesh: Gd<BoxMesh>,
    shard_joint_mesh: Gd<BoxMesh>,
}

impl ProjectileSharedAssets {
    fn new() -> Self {
        Self {
            shaft_mat: make_material(0.55, 0.38, 0.22, 0.80),
            tip_mat: make_material(0.76, 0.79, 0.84, 0.45),
            fletch_mat: make_material(0.92, 0.90, 0.86, 0.82),
            shard_core_mat: make_material(0.88, 0.86, 0.80, 0.74),
            shard_tip_mat: make_material(0.95, 0.93, 0.88, 0.68),
            shard_joint_mat: make_material(0.75, 0.72, 0.66, 0.80),
            arrow_shaft_mesh: make_box_mesh(0.04, 0.04, 0.62),
            arrow_tip_mesh: make_box_mesh(0.08, 0.08, 0.12),
            arrow_fletch_h_mesh: make_box_mesh(0.16, 0.02, 0.16),
            arrow_fletch_v_mesh: make_box_mesh(0.02, 0.16, 0.16),
            shard_core_mesh: make_box_mesh(0.09, 0.09, 0.42),
            shard_tip_mesh: make_box_mesh(0.05, 0.05, 0.14),
            shard_joint_mesh: make_box_mesh(0.14, 0.10, 0.10),
        }
    }
}

struct ProjectileSlotNode {
    root: Gd<Node3D>,
    arrow: Option<Gd<Node3D>>,
    shard: Option<Gd<Node3D>>,
}

fn build_arrow_rig(parent: &mut Node3D, assets: &ProjectileSharedAssets) -> Gd<Node3D> {
    let mut rig = add_pivot(parent, "Arrow", Vector3::ZERO);
    let _ = add_box_part(
        &mut rig,
        "Shaft",
        &assets.arrow_shaft_mesh,
        &assets.shaft_mat,
        Vector3::ZERO,
    );
    let _ = add_box_part(
        &mut rig,
        "Tip",
        &assets.arrow_tip_mesh,
        &assets.tip_mat,
        Vector3::new(0.0, 0.0, -0.34),
    );
    let _ = add_box_part(
        &mut rig,
        "FletchH",
        &assets.arrow_fletch_h_mesh,
        &assets.fletch_mat,
        Vector3::new(0.0, 0.0, 0.26),
    );
    let _ = add_box_part(
        &mut rig,
        "FletchV",
        &assets.arrow_fletch_v_mesh,
        &assets.fletch_mat,
        Vector3::new(0.0, 0.0, 0.26),
    );
    rig
}

fn build_shard_rig(parent: &mut Node3D, assets: &ProjectileSharedAssets) -> Gd<Node3D> {
    let mut rig = add_pivot(parent, "Shard", Vector3::ZERO);
    let _ = add_box_part(
        &mut rig,
        "Core",
        &assets.shard_core_mesh,
        &assets.shard_core_mat,
        Vector3::ZERO,
    );
    let _ = add_box_part(
        &mut rig,
        "Tip",
        &assets.shard_tip_mesh,
        &assets.shard_tip_mat,
        Vector3::new(0.0, 0.0, -0.24),
    );
    let _ = add_box_part(
        &mut rig,
        "Joint",
        &assets.shard_joint_mesh,
        &assets.shard_joint_mat,
        Vector3::new(0.0, 0.0, 0.16),
    );
    rig
}

pub(crate) struct ProjectileVisuals {
    root: Gd<Node3D>,
    assets: ProjectileSharedAssets,
    slots: Vec<Option<ProjectileSlotNode>>,
}

impl ProjectileVisuals {
    pub(crate) fn new(parent: &mut Node3D) -> Self {
        let root = add_pivot(parent, "Projectiles", Vector3::ZERO);
        let mut slots = Vec::with_capacity(MAX_PROJECTILES);
        slots.resize_with(MAX_PROJECTILES, || None);
        Self {
            root,
            assets: ProjectileSharedAssets::new(),
            slots,
        }
    }

    pub(crate) fn hide_all(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            slot.root.set_visible(false);
        }
    }

    pub(crate) fn sync(&mut self, state: &ProjectilePoolState, viewer_dimension: Option<i64>) {
        for slot_idx in 0..MAX_PROJECTILES {
            match state.pool().get_slot(slot_idx) {
                Some(entry) if viewer_dimension.is_none_or(|d| d == entry.dimension) => {
                    let node = self.slots[slot_idx].get_or_insert_with(|| {
                        let name = format!("Projectile{slot_idx}");
                        let root = add_pivot(&mut self.root, &name, Vector3::ZERO);
                        ProjectileSlotNode {
                            root,
                            arrow: None,
                            shard: None,
                        }
                    });
                    node.root.set_position(Vector3::new(
                        entry.pose.current_pos[0],
                        entry.pose.current_pos[1],
                        entry.pose.current_pos[2],
                    ));
                    let q = entry.orientation;
                    node.root
                        .set_quaternion(Quaternion::new(q[0], q[1], q[2], q[3]));
                    match entry.archetype {
                        ProjectileArchetype::Arrow => {
                            if let Some(shard) = node.shard.as_mut() {
                                shard.set_visible(false);
                            }
                            let arrow = node.arrow.get_or_insert_with(|| {
                                build_arrow_rig(&mut node.root, &self.assets)
                            });
                            arrow.set_visible(true);
                        }
                        ProjectileArchetype::Shard => {
                            if let Some(arrow) = node.arrow.as_mut() {
                                arrow.set_visible(false);
                            }
                            let shard = node.shard.get_or_insert_with(|| {
                                build_shard_rig(&mut node.root, &self.assets)
                            });
                            shard.set_visible(true);
                        }
                    }
                    node.root.set_visible(true);
                }
                _ => {
                    if let Some(node) = self.slots[slot_idx].as_mut() {
                        node.root.set_visible(false);
                    }
                }
            }
        }
    }
}
