use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{ActorDetail, ActorId, ActorKind, ActorRecord};
use domain::CompanionId;
use godot::classes::{BoxMesh, Node3D, StandardMaterial3D};
use godot::prelude::*;

use crate::features::format_player_uuid;

use super::interpolate::{
    SlotPool, SmoothPose, actor_dimension_i64, add_box_part, add_pivot, finite_angle, finite_pos,
    finite_vel, make_box_mesh, make_material,
};

pub(crate) const MAX_COMPANIONS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CompanionEntry {
    pub id: CompanionId,
    pub key: String,
    pub name: Option<String>,
    pub dimension: i64,
    pub pose: SmoothPose,
}

pub(crate) struct CompanionPoolState {
    pool: SlotPool<CompanionId, CompanionEntry>,
}

impl Default for CompanionPoolState {
    fn default() -> Self {
        Self {
            pool: SlotPool::new(MAX_COMPANIONS),
        }
    }
}

impl CompanionPoolState {
    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.pool.active_count()
    }

    #[cfg(test)]
    pub(crate) fn get(&self, id: CompanionId) -> Option<(usize, &CompanionEntry)> {
        self.pool.get(&id)
    }

    pub(crate) fn pool(&self) -> &SlotPool<CompanionId, CompanionEntry> {
        &self.pool
    }

    pub(crate) fn clear(&mut self) {
        self.pool.clear();
    }

    pub(crate) fn apply_record(&mut self, record: &ActorRecord) -> Option<CompanionEvent> {
        if record.kind() != ActorKind::Companion {
            return None;
        }
        let ActorId::Companion(id) = *record.id() else {
            return None;
        };
        if record.header().operation() == FamilyOperation::Remove {
            let (_, removed) = self.pool.remove(&id)?;
            return Some(CompanionEvent::Removed { key: removed.key });
        }
        let pos = record.position().and_then(finite_pos)?;
        let yaw = finite_angle(record.yaw());
        let pitch = finite_angle(record.pitch()).clamp(-1.2, 1.2);
        let vel = finite_vel(record.velocity());
        let dimension = actor_dimension_i64(record.dimension());
        let (incoming_name, reset) = match record.detail() {
            Some(ActorDetail::Companion { name, reset }) => (
                name.as_ref().map(|text| text.as_str().to_owned()),
                reset.unwrap_or(false),
            ),
            _ => (None, false),
        };
        let key = format_player_uuid(&id.bytes());
        let (slot, _) = self.pool.upsert(
            id,
            || CompanionEntry {
                id,
                key: key.clone(),
                name: incoming_name.clone(),
                dimension,
                pose: SmoothPose::spawned(pos, yaw, pitch),
            },
            |entry| {
                entry.dimension = dimension;
                if let Some(name) = incoming_name.clone() {
                    entry.name = Some(name);
                }
                entry.pose.apply_target(pos, yaw, pitch, vel, reset);
            },
        )?;
        let entry = self.pool.get_slot(slot)?;
        Some(CompanionEvent::Upserted {
            key: entry.key.clone(),
            name: entry.name.clone(),
            dimension: entry.dimension,
            pos: entry.pose.current_pos,
        })
    }

    pub(crate) fn step(&mut self, dt: f32) {
        for (_, entry) in self.pool.iter_mut() {
            entry.pose.step(dt);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CompanionEvent {
    Upserted {
        key: String,
        name: Option<String>,
        dimension: i64,
        pos: [f32; 3],
    },
    Removed {
        key: String,
    },
}

struct CompanionSharedAssets {
    tunic: Gd<StandardMaterial3D>,
    boots: Gd<StandardMaterial3D>,
    skin: Gd<StandardMaterial3D>,
    scarf: Gd<StandardMaterial3D>,
    hat: Gd<StandardMaterial3D>,
    hat_band: Gd<StandardMaterial3D>,
    eyes: Gd<StandardMaterial3D>,
    leg_mesh: Gd<BoxMesh>,
    torso_mesh: Gd<BoxMesh>,
    scarf_mesh: Gd<BoxMesh>,
    scarf_tail_mesh: Gd<BoxMesh>,
    head_mesh: Gd<BoxMesh>,
    eye_mesh: Gd<BoxMesh>,
    hat_brim_mesh: Gd<BoxMesh>,
    hat_crown_mesh: Gd<BoxMesh>,
    hat_band_mesh: Gd<BoxMesh>,
    arm_mesh: Gd<BoxMesh>,
}

impl CompanionSharedAssets {
    fn new() -> Self {
        Self {
            tunic: make_material(0.20, 0.56, 0.48, 0.80),
            boots: make_material(0.32, 0.25, 0.20, 0.86),
            skin: make_material(0.88, 0.74, 0.60, 0.78),
            scarf: make_material(0.88, 0.44, 0.18, 0.76),
            hat: make_material(0.38, 0.26, 0.16, 0.84),
            hat_band: make_material(0.92, 0.76, 0.28, 0.65),
            eyes: make_material(0.12, 0.14, 0.18, 0.60),
            leg_mesh: make_box_mesh(0.20, 0.68, 0.20),
            torso_mesh: make_box_mesh(0.46, 0.66, 0.24),
            scarf_mesh: make_box_mesh(0.52, 0.12, 0.30),
            scarf_tail_mesh: make_box_mesh(0.14, 0.30, 0.08),
            head_mesh: make_box_mesh(0.44, 0.44, 0.44),
            eye_mesh: make_box_mesh(0.07, 0.06, 0.02),
            hat_brim_mesh: make_box_mesh(0.66, 0.06, 0.66),
            hat_crown_mesh: make_box_mesh(0.46, 0.16, 0.46),
            hat_band_mesh: make_box_mesh(0.48, 0.05, 0.48),
            arm_mesh: make_box_mesh(0.17, 0.60, 0.17),
        }
    }
}

struct CompanionSlotNode {
    root: Gd<Node3D>,
    head: Gd<Node3D>,
    left_leg: Gd<Node3D>,
    right_leg: Gd<Node3D>,
    left_arm: Gd<Node3D>,
    right_arm: Gd<Node3D>,
}

impl CompanionSlotNode {
    fn build(parent: &mut Node3D, slot: usize, assets: &CompanionSharedAssets) -> Self {
        let name = format!("Companion{slot}");
        let mut root = add_pivot(parent, &name, Vector3::ZERO);
        let mut left_leg = add_pivot(&mut root, "LeftLeg", Vector3::new(-0.11, 0.68, 0.0));
        let _ = add_box_part(
            &mut left_leg,
            "Mesh",
            &assets.leg_mesh,
            &assets.boots,
            Vector3::new(0.0, -0.34, 0.0),
        );
        let mut right_leg = add_pivot(&mut root, "RightLeg", Vector3::new(0.11, 0.68, 0.0));
        let _ = add_box_part(
            &mut right_leg,
            "Mesh",
            &assets.leg_mesh,
            &assets.boots,
            Vector3::new(0.0, -0.34, 0.0),
        );
        let _ = add_box_part(
            &mut root,
            "Torso",
            &assets.torso_mesh,
            &assets.tunic,
            Vector3::new(0.0, 1.01, 0.0),
        );
        let _ = add_box_part(
            &mut root,
            "Scarf",
            &assets.scarf_mesh,
            &assets.scarf,
            Vector3::new(0.0, 1.32, 0.0),
        );
        let _ = add_box_part(
            &mut root,
            "ScarfTail",
            &assets.scarf_tail_mesh,
            &assets.scarf,
            Vector3::new(0.12, 1.16, 0.15),
        );
        let mut head = add_pivot(&mut root, "Head", Vector3::new(0.0, 1.38, 0.0));
        let _ = add_box_part(
            &mut head,
            "Skull",
            &assets.head_mesh,
            &assets.skin,
            Vector3::new(0.0, 0.22, 0.0),
        );
        let _ = add_box_part(
            &mut head,
            "LeftEye",
            &assets.eye_mesh,
            &assets.eyes,
            Vector3::new(-0.10, 0.24, -0.225),
        );
        let _ = add_box_part(
            &mut head,
            "RightEye",
            &assets.eye_mesh,
            &assets.eyes,
            Vector3::new(0.10, 0.24, -0.225),
        );
        let _ = add_box_part(
            &mut head,
            "HatBrim",
            &assets.hat_brim_mesh,
            &assets.hat,
            Vector3::new(0.0, 0.43, 0.0),
        );
        let _ = add_box_part(
            &mut head,
            "HatBand",
            &assets.hat_band_mesh,
            &assets.hat_band,
            Vector3::new(0.0, 0.48, 0.0),
        );
        let _ = add_box_part(
            &mut head,
            "HatCrown",
            &assets.hat_crown_mesh,
            &assets.hat,
            Vector3::new(0.0, 0.56, 0.0),
        );
        let mut left_arm = add_pivot(&mut root, "LeftArm", Vector3::new(-0.32, 1.28, 0.0));
        let _ = add_box_part(
            &mut left_arm,
            "Mesh",
            &assets.arm_mesh,
            &assets.tunic,
            Vector3::new(0.0, -0.28, 0.0),
        );
        let mut right_arm = add_pivot(&mut root, "RightArm", Vector3::new(0.32, 1.28, 0.0));
        let _ = add_box_part(
            &mut right_arm,
            "Mesh",
            &assets.arm_mesh,
            &assets.tunic,
            Vector3::new(0.0, -0.28, 0.0),
        );
        Self {
            root,
            head,
            left_leg,
            right_leg,
            left_arm,
            right_arm,
        }
    }
}

pub(crate) struct CompanionVisuals {
    root: Gd<Node3D>,
    assets: CompanionSharedAssets,
    slots: Vec<Option<CompanionSlotNode>>,
}

impl CompanionVisuals {
    pub(crate) fn new(parent: &mut Node3D) -> Self {
        let root = add_pivot(parent, "Companions", Vector3::ZERO);
        let mut slots = Vec::with_capacity(MAX_COMPANIONS);
        slots.resize_with(MAX_COMPANIONS, || None);
        Self {
            root,
            assets: CompanionSharedAssets::new(),
            slots,
        }
    }

    pub(crate) fn hide_all(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            slot.root.set_visible(false);
        }
    }

    pub(crate) fn sync(&mut self, state: &CompanionPoolState, viewer_dimension: Option<i64>) {
        for slot_idx in 0..MAX_COMPANIONS {
            match state.pool().get_slot(slot_idx) {
                Some(entry) if viewer_dimension.is_none_or(|d| d == entry.dimension) => {
                    let node = self.slots[slot_idx].get_or_insert_with(|| {
                        CompanionSlotNode::build(&mut self.root, slot_idx, &self.assets)
                    });
                    node.root.set_position(Vector3::new(
                        entry.pose.current_pos[0],
                        entry.pose.current_pos[1],
                        entry.pose.current_pos[2],
                    ));
                    node.root
                        .set_rotation(Vector3::new(0.0, entry.pose.current_yaw, 0.0));
                    node.head
                        .set_rotation(Vector3::new(entry.pose.current_pitch * 0.65, 0.0, 0.0));
                    let swing = entry.pose.limb_swing_angle();
                    node.left_leg.set_rotation(Vector3::new(swing, 0.0, 0.0));
                    node.right_leg.set_rotation(Vector3::new(-swing, 0.0, 0.0));
                    node.left_arm
                        .set_rotation(Vector3::new(-swing * 0.75, 0.0, 0.0));
                    node.right_arm
                        .set_rotation(Vector3::new(swing * 0.75, 0.0, 0.0));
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
