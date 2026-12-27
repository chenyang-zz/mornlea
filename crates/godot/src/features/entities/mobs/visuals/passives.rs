use godot::classes::{BoxMesh, Node3D, StandardMaterial3D};
use godot::prelude::*;

use super::super::PassiveArchetype;
use super::{FlashPart, apply_flash, push_part};
use crate::features::entities::interpolate::{add_pivot, make_box_mesh, make_material};

pub(super) struct PassiveAssets {
    cow_hide: Gd<StandardMaterial3D>,
    cow_spot: Gd<StandardMaterial3D>,
    cow_horn: Gd<StandardMaterial3D>,
    cow_meshes: [Gd<BoxMesh>; 6],
    chicken_white: Gd<StandardMaterial3D>,
    chicken_wing: Gd<StandardMaterial3D>,
    chicken_beak: Gd<StandardMaterial3D>,
    chicken_wattle: Gd<StandardMaterial3D>,
    chicken_eye: Gd<StandardMaterial3D>,
    chicken_meshes: [Gd<BoxMesh>; 8],
}

impl PassiveAssets {
    pub(super) fn new() -> Self {
        Self {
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
            chicken_white: make_material(0.95, 0.94, 0.91, 0.86),
            chicken_wing: make_material(0.88, 0.87, 0.83, 0.88),
            chicken_beak: make_material(0.92, 0.72, 0.22, 0.82),
            chicken_wattle: make_material(0.84, 0.22, 0.20, 0.84),
            chicken_eye: make_material(0.10, 0.10, 0.12, 0.90),
            chicken_meshes: [
                make_box_mesh(0.06, 0.24, 0.06),
                make_box_mesh(0.08, 0.03, 0.12),
                make_box_mesh(0.36, 0.30, 0.44),
                make_box_mesh(0.06, 0.22, 0.34),
                make_box_mesh(0.22, 0.28, 0.20),
                make_box_mesh(0.14, 0.08, 0.12),
                make_box_mesh(0.08, 0.10, 0.08),
                make_box_mesh(0.04, 0.04, 0.02),
            ],
        }
    }
}

struct CowRig {
    root: Gd<Node3D>,
    legs: [Gd<Node3D>; 4],
    parts: Vec<FlashPart>,
    flashing: bool,
}

impl CowRig {
    fn build(parent: &mut Node3D, a: &PassiveAssets) -> Self {
        let mut root = add_pivot(parent, "Cow", Vector3::ZERO);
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

    fn apply_anim(&mut self, swing: f32, flash: bool, flash_mat: &Gd<StandardMaterial3D>) {
        self.legs[0].set_rotation(Vector3::new(swing, 0.0, 0.0));
        self.legs[3].set_rotation(Vector3::new(swing, 0.0, 0.0));
        self.legs[1].set_rotation(Vector3::new(-swing, 0.0, 0.0));
        self.legs[2].set_rotation(Vector3::new(-swing, 0.0, 0.0));
        apply_flash(&mut self.parts, &mut self.flashing, flash, flash_mat);
    }
}

struct ChickenRig {
    root: Gd<Node3D>,
    legs: [Gd<Node3D>; 2],
    parts: Vec<FlashPart>,
    flashing: bool,
}

impl ChickenRig {
    fn build(parent: &mut Node3D, a: &PassiveAssets) -> Self {
        let mut root = add_pivot(parent, "Chicken", Vector3::ZERO);
        let mut parts = Vec::with_capacity(8);
        let legs = [("LeftLeg", -0.09), ("RightLeg", 0.09)].map(|(name, lx)| {
            let mut pivot = add_pivot(&mut root, name, Vector3::new(lx, 0.24, 0.02));
            push_part(
                &mut pivot,
                "Leg",
                &a.chicken_meshes[0],
                &a.chicken_beak,
                [0.0, -0.12, 0.0],
                Some(&mut parts),
            );
            push_part(
                &mut pivot,
                "Foot",
                &a.chicken_meshes[1],
                &a.chicken_beak,
                [0.0, -0.225, -0.02],
                Some(&mut parts),
            );
            pivot
        });
        let body_parts = [
            ("Body", 2, &a.chicken_white, [0.0, 0.37, 0.02], true),
            ("LeftWing", 3, &a.chicken_wing, [-0.21, 0.39, 0.02], true),
            ("RightWing", 3, &a.chicken_wing, [0.21, 0.39, 0.02], true),
            ("Head", 4, &a.chicken_white, [0.0, 0.56, -0.22], true),
            ("Beak", 5, &a.chicken_beak, [0.0, 0.55, -0.37], false),
            ("Wattle", 6, &a.chicken_wattle, [0.0, 0.46, -0.35], false),
        ];
        for (name, mesh_idx, mat, pos, flashable) in body_parts {
            let sink = if flashable { Some(&mut parts) } else { None };
            push_part(&mut root, name, &a.chicken_meshes[mesh_idx], mat, pos, sink);
        }
        for (name, ex) in [("LeftEye", -0.07), ("RightEye", 0.07)] {
            push_part(
                &mut root,
                name,
                &a.chicken_meshes[7],
                &a.chicken_eye,
                [ex, 0.61, -0.325],
                None,
            );
        }
        Self {
            root,
            legs,
            parts,
            flashing: false,
        }
    }

    fn apply_anim(&mut self, swing: f32, flash: bool, flash_mat: &Gd<StandardMaterial3D>) {
        self.legs[0].set_rotation(Vector3::new(swing, 0.0, 0.0));
        self.legs[1].set_rotation(Vector3::new(-swing, 0.0, 0.0));
        apply_flash(&mut self.parts, &mut self.flashing, flash, flash_mat);
    }
}

pub(super) struct PassiveSlotNode {
    pub(super) root: Gd<Node3D>,
    cow: Option<CowRig>,
    chicken: Option<ChickenRig>,
}

impl PassiveSlotNode {
    pub(super) fn new(parent: &mut Node3D, slot: usize) -> Self {
        Self {
            root: add_pivot(parent, &format!("Passive{slot}"), Vector3::ZERO),
            cow: None,
            chicken: None,
        }
    }

    pub(super) fn sync_archetype(
        &mut self,
        archetype: PassiveArchetype,
        swing: f32,
        flash: bool,
        assets: &PassiveAssets,
        flash_mat: &Gd<StandardMaterial3D>,
    ) {
        match archetype {
            PassiveArchetype::Cow => {
                if let Some(chicken) = self.chicken.as_mut() {
                    chicken.root.set_visible(false);
                }
                let cow = self
                    .cow
                    .get_or_insert_with(|| CowRig::build(&mut self.root, assets));
                cow.root.set_visible(true);
                cow.apply_anim(swing, flash, flash_mat);
            }
            PassiveArchetype::Chicken => {
                if let Some(cow) = self.cow.as_mut() {
                    cow.root.set_visible(false);
                }
                let chicken = self
                    .chicken
                    .get_or_insert_with(|| ChickenRig::build(&mut self.root, assets));
                chicken.root.set_visible(true);
                chicken.apply_anim(swing, flash, flash_mat);
            }
        }
    }
}
