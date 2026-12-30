use domain::PlayerPose;
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{BoxMesh, MeshInstance3D, Node, Node3D, StandardMaterial3D};
use godot::prelude::*;

use super::perspective::local_player_pose_layout;

const SKIN_COLOR: Color = Color::from_rgb(0.86, 0.70, 0.56);
const EYES_COLOR: Color = Color::from_rgb(0.14, 0.16, 0.22);
const TUNIC_COLOR: Color = Color::from_rgb(0.18, 0.58, 0.64);
const SLEEVE_COLOR: Color = Color::from_rgb(0.24, 0.62, 0.68);
const LEG_COLOR: Color = Color::from_rgb(0.22, 0.32, 0.56);

fn make_box_part(name: &str, size: Vector3, color: Color) -> Gd<MeshInstance3D> {
    let mut mesh = BoxMesh::new_gd();
    mesh.set_size(size);

    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(color);

    let mut instance = MeshInstance3D::new_alloc();
    instance.set_name(name);
    instance.set_mesh(&mesh);
    if let Some(sw_mat) =
        crate::terrain_resources::make_software_color_material(color, false, false, 0.00015)
    {
        instance.set_material_override(&sw_mat);
    } else {
        instance.set_material_override(&material);
    }
    instance.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    instance
}

#[derive(Default)]
pub(crate) struct LocalPlayerMeshNode {
    root: Option<Gd<Node3D>>,
    head: Option<Gd<Node3D>>,
    torso: Option<Gd<MeshInstance3D>>,
    left_arm: Option<Gd<MeshInstance3D>>,
    right_arm: Option<Gd<MeshInstance3D>>,
    left_leg: Option<Gd<MeshInstance3D>>,
    right_leg: Option<Gd<MeshInstance3D>>,
}

impl LocalPlayerMeshNode {
    pub(crate) fn ensure_mounted(&mut self, parent: &mut Node) {
        if self.root.is_some() {
            return;
        }
        let mut root = Node3D::new_alloc();
        root.set_name("LocalPlayerMesh");
        root.set_visible(false);

        let mut head_pivot = Node3D::new_alloc();
        head_pivot.set_name("HeadPivot");
        let head_box = make_box_part("Head", Vector3::new(0.46, 0.46, 0.46), SKIN_COLOR);
        let mut face = make_box_part("Eyes", Vector3::new(0.32, 0.09, 0.04), EYES_COLOR);
        face.set_position(Vector3::new(0.0, 0.04, -0.23));
        head_pivot.add_child(&head_box);
        head_pivot.add_child(&face);

        let torso = make_box_part("Torso", Vector3::new(0.46, 0.66, 0.24), TUNIC_COLOR);
        let left_arm = make_box_part("LeftArm", Vector3::new(0.20, 0.66, 0.20), SLEEVE_COLOR);
        let right_arm = make_box_part("RightArm", Vector3::new(0.20, 0.66, 0.20), SLEEVE_COLOR);
        let left_leg = make_box_part("LeftLeg", Vector3::new(0.22, 0.72, 0.22), LEG_COLOR);
        let right_leg = make_box_part("RightLeg", Vector3::new(0.22, 0.72, 0.22), LEG_COLOR);

        root.add_child(&head_pivot);
        root.add_child(&torso);
        root.add_child(&left_arm);
        root.add_child(&right_arm);
        root.add_child(&left_leg);
        root.add_child(&right_leg);
        parent.add_child(&root);

        self.root = Some(root);
        self.head = Some(head_pivot);
        self.torso = Some(torso);
        self.left_arm = Some(left_arm);
        self.right_arm = Some(right_arm);
        self.left_leg = Some(left_leg);
        self.right_leg = Some(right_leg);
    }

    pub(crate) fn update(
        &mut self,
        feet_pos: [f32; 3],
        yaw: f32,
        pitch: f32,
        pose: PlayerPose,
        visible: bool,
    ) {
        let Some(root) = self.root.as_mut() else {
            return;
        };
        if !visible || !feet_pos.iter().all(|v| v.is_finite()) || !yaw.is_finite() {
            root.set_visible(false);
            return;
        }
        let rig = local_player_pose_layout(pose, pitch);
        root.set_position(Vector3::new(
            feet_pos[0],
            feet_pos[1] + rig.root_y_offset,
            feet_pos[2],
        ));
        root.set_rotation(Vector3::new(rig.root_pitch, yaw, 0.0));
        if let Some(head) = self.head.as_mut() {
            head.set_position(Vector3::from_array(rig.head_offset));
            head.set_rotation(Vector3::new(rig.head_pitch, 0.0, 0.0));
        }
        if let Some(torso) = self.torso.as_mut() {
            torso.set_position(Vector3::from_array(rig.torso_offset));
            torso.set_rotation(Vector3::new(rig.torso_pitch, 0.0, 0.0));
        }
        if let Some(arm) = self.left_arm.as_mut() {
            arm.set_position(Vector3::new(-0.33, rig.arm_y, rig.arm_z));
        }
        if let Some(arm) = self.right_arm.as_mut() {
            arm.set_position(Vector3::new(0.33, rig.arm_y, rig.arm_z));
        }
        if let Some(leg) = self.left_leg.as_mut() {
            leg.set_position(Vector3::new(-0.11, rig.leg_y, 0.0));
        }
        if let Some(leg) = self.right_leg.as_mut() {
            leg.set_position(Vector3::new(0.11, rig.leg_y, 0.0));
        }
        root.set_visible(true);
    }

    pub(crate) fn hide(&mut self) {
        if let Some(root) = self.root.as_mut() {
            root.set_visible(false);
        }
    }

    pub(crate) fn teardown(&mut self) {
        if let Some(mut root) = self.root.take() {
            root.queue_free();
        }
        self.head = None;
        self.torso = None;
        self.left_arm = None;
        self.right_arm = None;
        self.left_leg = None;
        self.right_leg = None;
    }
}
