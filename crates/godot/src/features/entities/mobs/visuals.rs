use godot::classes::{BoxMesh, MeshInstance3D, Node3D, StandardMaterial3D};
use godot::prelude::*;

use super::{HostileArchetype, MAX_HOSTILES, MAX_PASSIVES, MobPoolState};
use crate::features::entities::interpolate::{
    add_box_part, add_pivot, make_box_mesh, make_emissive_material, make_material,
};

struct HumanoidPalette {
    body: Gd<StandardMaterial3D>,
    limbs: Gd<StandardMaterial3D>,
    head: Gd<StandardMaterial3D>,
    eyes: Gd<StandardMaterial3D>,
    leg_mesh: Gd<BoxMesh>,
    torso_mesh: Gd<BoxMesh>,
    head_mesh: Gd<BoxMesh>,
    arm_mesh: Gd<BoxMesh>,
    eye_mesh: Gd<BoxMesh>,
    bow: Option<(Gd<BoxMesh>, Gd<StandardMaterial3D>)>,
}

struct HumanoidLayout {
    name: &'static str,
    leg_x: f32,
    leg_h: f32,
    torso_y: f32,
    head_y: f32,
    eye: [f32; 3],
    arm_x: f32,
    arm_y: f32,
    arm_drop: f32,
    arm_pitch: f32,
}

const NIGHTWALKER_LAYOUT: HumanoidLayout = HumanoidLayout {
    name: "Nightwalker",
    leg_x: 0.12,
    leg_h: 0.72,
    torso_y: 1.08,
    head_y: 1.695,
    eye: [0.12, 1.73, -0.255],
    arm_x: 0.34,
    arm_y: 1.36,
    arm_drop: 0.30,
    arm_pitch: 0.55,
};

const BONE_THROWER_LAYOUT: HumanoidLayout = HumanoidLayout {
    name: "BoneThrower",
    leg_x: 0.12,
    leg_h: 0.76,
    torso_y: 1.13,
    head_y: 1.745,
    eye: [0.11, 1.76, -0.245],
    arm_x: 0.28,
    arm_y: 1.42,
    arm_drop: 0.31,
    arm_pitch: 0.70,
};

struct MobSharedAssets {
    hit_flash: Gd<StandardMaterial3D>,
    nightwalker: HumanoidPalette,
    bone_thrower: HumanoidPalette,
    cow_hide: Gd<StandardMaterial3D>,
    cow_spot: Gd<StandardMaterial3D>,
    cow_horn: Gd<StandardMaterial3D>,
    cow_meshes: [Gd<BoxMesh>; 6],
}

impl MobSharedAssets {
    fn new() -> Self {
        let bone = make_material(0.84, 0.82, 0.76, 0.75);
        Self {
            hit_flash: make_emissive_material([0.96, 0.24, 0.20], [0.65, 0.08, 0.06], 1.2),
            nightwalker: HumanoidPalette {
                body: make_material(0.14, 0.16, 0.22, 0.85),
                limbs: make_material(0.10, 0.11, 0.16, 0.88),
                head: make_material(0.18, 0.21, 0.28, 0.82),
                eyes: make_emissive_material([0.96, 0.34, 0.16], [1.0, 0.30, 0.12], 1.8),
                leg_mesh: make_box_mesh(0.22, 0.72, 0.22),
                torso_mesh: make_box_mesh(0.48, 0.72, 0.26),
                head_mesh: make_box_mesh(0.50, 0.51, 0.50),
                arm_mesh: make_box_mesh(0.20, 0.68, 0.20),
                eye_mesh: make_box_mesh(0.10, 0.06, 0.02),
                bow: None,
            },
            bone_thrower: HumanoidPalette {
                body: make_material(0.62, 0.60, 0.56, 0.80),
                limbs: bone.clone(),
                head: bone,
                eyes: make_material(0.09, 0.09, 0.11, 0.90),
                leg_mesh: make_box_mesh(0.12, 0.76, 0.12),
                torso_mesh: make_box_mesh(0.42, 0.74, 0.20),
                head_mesh: make_box_mesh(0.48, 0.49, 0.48),
                arm_mesh: make_box_mesh(0.11, 0.70, 0.11),
                eye_mesh: make_box_mesh(0.09, 0.07, 0.02),
                bow: Some((
                    make_box_mesh(0.06, 0.56, 0.10),
                    make_material(0.44, 0.28, 0.14, 0.82),
                )),
            },
            cow_hide: make_material(0.36, 0.24, 0.16, 0.88),
            cow_spot: make_material(0.90, 0.88, 0.83, 0.86),
            cow_horn: make_material(0.76, 0.72, 0.66, 0.78),
            cow_meshes: [
                make_box_mesh(0.20, 0.48, 0.20),
                make_box_mesh(0.76, 0.68, 1.12),
                make_box_mesh(0.78, 0.34, 0.42),
                make_box_mesh(0.78, 0.24, 0.30),
                make_box_mesh(0.48, 0.48, 0.46),
                make_box_mesh(0.08, 0.16, 0.08),
            ],
        }
    }
}

struct FlashPart {
    mesh: Gd<MeshInstance3D>,
    base_material: Gd<StandardMaterial3D>,
}

fn push_part(
    parent: &mut Node3D,
    name: &str,
    mesh: &Gd<BoxMesh>,
    mat: &Gd<StandardMaterial3D>,
    pos: [f32; 3],
    parts: Option<&mut Vec<FlashPart>>,
) {
    let instance = add_box_part(
        parent,
        name,
        mesh,
        mat,
        Vector3::new(pos[0], pos[1], pos[2]),
    );
    if let Some(sink) = parts {
        sink.push(FlashPart {
            mesh: instance,
            base_material: mat.clone(),
        });
    }
}

fn apply_flash(
    parts: &mut [FlashPart],
    flashing: &mut bool,
    want_flash: bool,
    flash_mat: &Gd<StandardMaterial3D>,
) {
    if *flashing == want_flash {
        return;
    }
    *flashing = want_flash;
    for part in parts {
        let mat = if want_flash {
            flash_mat
        } else {
            &part.base_material
        };
        part.mesh.set_material_override(mat);
    }
}

struct HumanoidRig {
    root: Gd<Node3D>,
    limbs: [Gd<Node3D>; 4],
    arm_pitch: f32,
    parts: Vec<FlashPart>,
    flashing: bool,
}

impl HumanoidRig {
    fn build(parent: &mut Node3D, l: &HumanoidLayout, p: &HumanoidPalette) -> Self {
        let mut root = add_pivot(parent, l.name, Vector3::ZERO);
        let mut parts = Vec::with_capacity(6);
        let specs = [
            (
                "LeftLeg",
                [-l.leg_x, l.leg_h, 0.0],
                &p.leg_mesh,
                l.leg_h * 0.5,
            ),
            (
                "RightLeg",
                [l.leg_x, l.leg_h, 0.0],
                &p.leg_mesh,
                l.leg_h * 0.5,
            ),
            ("LeftArm", [-l.arm_x, l.arm_y, 0.0], &p.arm_mesh, l.arm_drop),
            ("RightArm", [l.arm_x, l.arm_y, 0.0], &p.arm_mesh, l.arm_drop),
        ];
        let mut limbs = specs.map(|(name, pos, mesh, drop)| {
            let mut pivot = add_pivot(&mut root, name, Vector3::new(pos[0], pos[1], pos[2]));
            push_part(
                &mut pivot,
                "Mesh",
                mesh,
                &p.limbs,
                [0.0, -drop, 0.0],
                Some(&mut parts),
            );
            pivot
        });
        if let Some((bow_mesh, bow_mat)) = &p.bow {
            push_part(
                &mut limbs[3],
                "Bow",
                bow_mesh,
                bow_mat,
                [0.0, -0.58, -0.14],
                None,
            );
        }
        push_part(
            &mut root,
            "Torso",
            &p.torso_mesh,
            &p.body,
            [0.0, l.torso_y, 0.0],
            Some(&mut parts),
        );
        push_part(
            &mut root,
            "Head",
            &p.head_mesh,
            &p.head,
            [0.0, l.head_y, 0.0],
            Some(&mut parts),
        );
        for (name, sign) in [("LeftEye", -1.0), ("RightEye", 1.0)] {
            push_part(
                &mut root,
                name,
                &p.eye_mesh,
                &p.eyes,
                [sign * l.eye[0], l.eye[1], l.eye[2]],
                None,
            );
        }
        Self {
            root,
            limbs,
            arm_pitch: l.arm_pitch,
            parts,
            flashing: false,
        }
    }

    fn apply_anim(&mut self, swing: f32, flash: bool, flash_mat: &Gd<StandardMaterial3D>) {
        self.limbs[0].set_rotation(Vector3::new(swing, 0.0, 0.0));
        self.limbs[1].set_rotation(Vector3::new(-swing, 0.0, 0.0));
        self.limbs[2].set_rotation(Vector3::new(self.arm_pitch - swing * 0.5, 0.0, 0.0));
        self.limbs[3].set_rotation(Vector3::new(self.arm_pitch + swing * 0.35, 0.0, 0.0));
        apply_flash(&mut self.parts, &mut self.flashing, flash, flash_mat);
    }
}

struct HostileSlotNode {
    root: Gd<Node3D>,
    nightwalker: Option<HumanoidRig>,
    bone_thrower: Option<HumanoidRig>,
}

struct CattleSlotNode {
    root: Gd<Node3D>,
    legs: [Gd<Node3D>; 4],
    parts: Vec<FlashPart>,
    flashing: bool,
}

impl CattleSlotNode {
    fn build(parent: &mut Node3D, slot: usize, a: &MobSharedAssets) -> Self {
        let mut root = add_pivot(parent, &format!("Passive{slot}"), Vector3::ZERO);
        let mut parts = Vec::with_capacity(8);
        let coords = [
            ("FrontLeft", -0.26, -0.40),
            ("FrontRight", 0.26, -0.40),
            ("BackLeft", -0.26, 0.40),
            ("BackRight", 0.26, 0.40),
        ];
        let legs = coords.map(|(name, lx, lz)| {
            let mut pivot = add_pivot(&mut root, name, Vector3::new(lx, 0.48, lz));
            push_part(
                &mut pivot,
                "Mesh",
                &a.cow_meshes[0],
                &a.cow_hide,
                [0.0, -0.24, 0.0],
                Some(&mut parts),
            );
            pivot
        });
        let body_parts = [
            ("Body", 1, &a.cow_hide, [0.0, 0.82, 0.0], true),
            ("SpotFront", 2, &a.cow_spot, [0.0, 0.90, -0.10], true),
            ("SpotBack", 3, &a.cow_spot, [0.0, 0.72, 0.30], true),
            ("Head", 4, &a.cow_hide, [0.0, 1.14, -0.68], true),
            ("LeftHorn", 5, &a.cow_horn, [-0.22, 1.34, -0.66], false),
            ("RightHorn", 5, &a.cow_horn, [0.22, 1.34, -0.66], false),
        ];
        for (name, mesh_idx, mat, pos, flashable) in body_parts {
            let sink = if flashable { Some(&mut parts) } else { None };
            push_part(&mut root, name, &a.cow_meshes[mesh_idx], mat, pos, sink);
        }
        Self {
            root,
            legs,
            parts,
            flashing: false,
        }
    }
}

pub(crate) struct MobVisuals {
    hostile_root: Gd<Node3D>,
    passive_root: Gd<Node3D>,
    assets: MobSharedAssets,
    hostile_slots: Vec<Option<HostileSlotNode>>,
    passive_slots: Vec<Option<CattleSlotNode>>,
}

impl MobVisuals {
    pub(crate) fn new(parent: &mut Node3D) -> Self {
        let mut hostile_slots = Vec::with_capacity(MAX_HOSTILES);
        hostile_slots.resize_with(MAX_HOSTILES, || None);
        let mut passive_slots = Vec::with_capacity(MAX_PASSIVES);
        passive_slots.resize_with(MAX_PASSIVES, || None);
        Self {
            hostile_root: add_pivot(parent, "Hostiles", Vector3::ZERO),
            passive_root: add_pivot(parent, "Passives", Vector3::ZERO),
            assets: MobSharedAssets::new(),
            hostile_slots,
            passive_slots,
        }
    }

    pub(crate) fn hide_all(&mut self) {
        for slot in self.hostile_slots.iter_mut().flatten() {
            slot.root.set_visible(false);
        }
        for slot in self.passive_slots.iter_mut().flatten() {
            slot.root.set_visible(false);
        }
    }

    pub(crate) fn sync(&mut self, state: &MobPoolState, viewer_dimension: Option<i64>) {
        self.sync_hostiles(state, viewer_dimension);
        self.sync_passives(state, viewer_dimension);
    }

    fn sync_hostiles(&mut self, state: &MobPoolState, viewer_dimension: Option<i64>) {
        for slot_idx in 0..MAX_HOSTILES {
            let Some(entry) = state
                .hostiles()
                .get_slot(slot_idx)
                .filter(|e| viewer_dimension.is_none_or(|d| d == e.dimension))
            else {
                if let Some(node) = self.hostile_slots[slot_idx].as_mut() {
                    node.root.set_visible(false);
                }
                continue;
            };
            let node = self.hostile_slots[slot_idx].get_or_insert_with(|| HostileSlotNode {
                root: add_pivot(
                    &mut self.hostile_root,
                    &format!("Hostile{slot_idx}"),
                    Vector3::ZERO,
                ),
                nightwalker: None,
                bone_thrower: None,
            });
            let p = entry.pose.current_pos;
            node.root.set_position(Vector3::new(p[0], p[1], p[2]));
            node.root
                .set_rotation(Vector3::new(0.0, entry.pose.current_yaw, 0.0));
            let swing = entry.pose.limb_swing_angle();
            let flash = entry.pose.hit_flash_active();
            match entry.archetype {
                HostileArchetype::Nightwalker => {
                    if let Some(bt) = node.bone_thrower.as_mut() {
                        bt.root.set_visible(false);
                    }
                    let nw = node.nightwalker.get_or_insert_with(|| {
                        HumanoidRig::build(
                            &mut node.root,
                            &NIGHTWALKER_LAYOUT,
                            &self.assets.nightwalker,
                        )
                    });
                    nw.root.set_visible(true);
                    nw.apply_anim(swing, flash, &self.assets.hit_flash);
                }
                HostileArchetype::BoneThrower => {
                    if let Some(nw) = node.nightwalker.as_mut() {
                        nw.root.set_visible(false);
                    }
                    let bt = node.bone_thrower.get_or_insert_with(|| {
                        HumanoidRig::build(
                            &mut node.root,
                            &BONE_THROWER_LAYOUT,
                            &self.assets.bone_thrower,
                        )
                    });
                    bt.root.set_visible(true);
                    bt.apply_anim(swing, flash, &self.assets.hit_flash);
                }
            }
            node.root.set_visible(true);
        }
    }

    fn sync_passives(&mut self, state: &MobPoolState, viewer_dimension: Option<i64>) {
        for slot_idx in 0..MAX_PASSIVES {
            let Some(entry) = state
                .passives()
                .get_slot(slot_idx)
                .filter(|e| viewer_dimension.is_none_or(|d| d == e.dimension))
            else {
                if let Some(node) = self.passive_slots[slot_idx].as_mut() {
                    node.root.set_visible(false);
                }
                continue;
            };
            let node = self.passive_slots[slot_idx].get_or_insert_with(|| {
                CattleSlotNode::build(&mut self.passive_root, slot_idx, &self.assets)
            });
            let p = entry.pose.current_pos;
            node.root.set_position(Vector3::new(p[0], p[1], p[2]));
            node.root
                .set_rotation(Vector3::new(0.0, entry.pose.current_yaw, 0.0));
            let swing = entry.pose.limb_swing_angle();
            node.legs[0].set_rotation(Vector3::new(swing, 0.0, 0.0));
            node.legs[3].set_rotation(Vector3::new(swing, 0.0, 0.0));
            node.legs[1].set_rotation(Vector3::new(-swing, 0.0, 0.0));
            node.legs[2].set_rotation(Vector3::new(-swing, 0.0, 0.0));
            apply_flash(
                &mut node.parts,
                &mut node.flashing,
                entry.pose.hit_flash_active(),
                &self.assets.hit_flash,
            );
            node.root.set_visible(true);
        }
    }
}
