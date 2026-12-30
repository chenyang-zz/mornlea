use godot::classes::{BoxMesh, Material, Node3D};
use godot::prelude::*;

use super::{FlashPart, apply_flash, push_part};
use crate::features::entities::interpolate::{add_pivot, make_box_mesh, make_material};

pub(super) struct CreeperAssets {
    body: Gd<Material>,
    legs: Gd<Material>,
    head: Gd<Material>,
    face: Gd<Material>,
    head_mesh: Gd<BoxMesh>,
    torso_mesh: Gd<BoxMesh>,
    leg_mesh: Gd<BoxMesh>,
    eye_mesh: Gd<BoxMesh>,
    mouth_center_mesh: Gd<BoxMesh>,
    mouth_side_mesh: Gd<BoxMesh>,
}

impl CreeperAssets {
    pub(super) fn new() -> Self {
        Self {
            body: make_material(0.24, 0.62, 0.22, 0.84),
            legs: make_material(0.18, 0.48, 0.17, 0.86),
            head: make_material(0.29, 0.69, 0.26, 0.82),
            face: make_material(0.06, 0.08, 0.06, 0.92),
            head_mesh: make_box_mesh(0.50, 0.50, 0.50),
            torso_mesh: make_box_mesh(0.46, 0.76, 0.26),
            leg_mesh: make_box_mesh(0.20, 0.44, 0.20),
            eye_mesh: make_box_mesh(0.10, 0.10, 0.02),
            mouth_center_mesh: make_box_mesh(0.10, 0.14, 0.02),
            mouth_side_mesh: make_box_mesh(0.06, 0.12, 0.02),
        }
    }
}

pub(super) struct CreeperRig {
    pub(super) root: Gd<Node3D>,
    legs: [Gd<Node3D>; 4],
    parts: Vec<FlashPart>,
    flashing: bool,
}

impl CreeperRig {
    pub(super) fn build(parent: &mut Node3D, a: &CreeperAssets) -> Self {
        let mut root = add_pivot(parent, "Creeper", Vector3::ZERO);
        let mut parts = Vec::with_capacity(6);
        let coords = [
            ("FrontLeft", -0.12, -0.22),
            ("FrontRight", 0.12, -0.22),
            ("BackLeft", -0.12, 0.22),
            ("BackRight", 0.12, 0.22),
        ];
        let legs = coords.map(|(name, lx, lz)| {
            let mut pivot = add_pivot(&mut root, name, Vector3::new(lx, 0.44, lz));
            push_part(
                &mut pivot,
                "Mesh",
                &a.leg_mesh,
                &a.legs,
                [0.0, -0.22, 0.0],
                Some(&mut parts),
            );
            pivot
        });
        push_part(
            &mut root,
            "Torso",
            &a.torso_mesh,
            &a.body,
            [0.0, 0.82, 0.0],
            Some(&mut parts),
        );
        push_part(
            &mut root,
            "Head",
            &a.head_mesh,
            &a.head,
            [0.0, 1.45, 0.0],
            Some(&mut parts),
        );
        for (name, sign) in [("LeftEye", -1.0), ("RightEye", 1.0)] {
            push_part(
                &mut root,
                name,
                &a.eye_mesh,
                &a.face,
                [sign * 0.11, 1.51, -0.255],
                None,
            );
        }
        push_part(
            &mut root,
            "MouthCenter",
            &a.mouth_center_mesh,
            &a.face,
            [0.0, 1.41, -0.255],
            None,
        );
        for (name, sign) in [("MouthLeft", -1.0), ("MouthRight", 1.0)] {
            push_part(
                &mut root,
                name,
                &a.mouth_side_mesh,
                &a.face,
                [sign * 0.08, 1.35, -0.255],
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

    pub(super) fn apply_anim(&mut self, swing: f32, flash: bool, flash_mat: &Gd<Material>) {
        self.legs[0].set_rotation(Vector3::new(swing, 0.0, 0.0));
        self.legs[3].set_rotation(Vector3::new(swing, 0.0, 0.0));
        self.legs[1].set_rotation(Vector3::new(-swing, 0.0, 0.0));
        self.legs[2].set_rotation(Vector3::new(-swing, 0.0, 0.0));
        apply_flash(&mut self.parts, &mut self.flashing, flash, flash_mat);
    }
}
