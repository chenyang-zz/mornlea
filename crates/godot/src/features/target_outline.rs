use domain::BlockPos;
use godot::classes::base_material_3d::{ShadingMode, Transparency};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{
    ArrayMesh, Material, MeshInstance3D, Node, ShaderMaterial, StandardMaterial3D,
};
use godot::obj::EngineEnum;
use godot::prelude::*;

pub(crate) const OUTLINE_INFLATE: f32 = 0.004;
const OUTLINE_ALPHA: f32 = 0.45;
const OUTLINE_WARMUP_FRAMES: u8 = 2;

fn normalized_inflate(inflate: f32) -> f32 {
    if inflate.is_finite() && inflate >= 0.0 {
        inflate
    } else {
        OUTLINE_INFLATE
    }
}

fn box_edges(min: [f32; 3], max: [f32; 3], inflate: f32) -> [[f32; 3]; 24] {
    let inflate = normalized_inflate(inflate);
    let [x0, y0, z0] = [min[0] - inflate, min[1] - inflate, min[2] - inflate];
    let [x1, y1, z1] = [max[0] + inflate, max[1] + inflate, max[2] + inflate];
    [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y0, z0],
        [x1, y0, z1],
        [x1, y0, z1],
        [x0, y0, z1],
        [x0, y0, z1],
        [x0, y0, z0],
        [x0, y1, z0],
        [x1, y1, z0],
        [x1, y1, z0],
        [x1, y1, z1],
        [x1, y1, z1],
        [x0, y1, z1],
        [x0, y1, z1],
        [x0, y1, z0],
        [x0, y0, z0],
        [x0, y1, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y0, z1],
        [x0, y1, z1],
    ]
}

#[cfg(test)]
pub(crate) fn wireframe_line_vertices(inflate: f32) -> [[f32; 3]; 24] {
    box_edges([0.0; 3], [1.0; 3], inflate)
}

pub(crate) fn wireframe_vertices_for_boxes(boxes: &[[[f32; 3]; 2]], inflate: f32) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(boxes.len() * 24);
    for &[min, max] in boxes {
        out.extend_from_slice(&box_edges(min, max, inflate));
    }
    out
}

pub(crate) fn resolve_outline_target(
    admitted: bool,
    ui_blocked: bool,
    target: Option<(BlockPos, u16)>,
) -> Option<([f32; 3], u16)> {
    if !admitted || ui_blocked {
        return None;
    }
    let (pos, block_id) = target?;
    Some(([pos.x() as f32, pos.y() as f32, pos.z() as f32], block_id))
}

fn build_outline_mesh(boxes: &[[[f32; 3]; 2]]) -> Option<Gd<ArrayMesh>> {
    if boxes.is_empty() {
        return None;
    }
    let verts = wireframe_vertices_for_boxes(boxes, OUTLINE_INFLATE);
    let mut packed = PackedVector3Array::new();
    packed.resize(verts.len());
    for (slot, vertex) in packed.as_mut_slice().iter_mut().zip(verts) {
        *slot = Vector3::from_array(vertex);
    }

    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &Variant::from(packed));

    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::LINES, &arrays);
    Some(mesh)
}

fn build_outline_material() -> (Gd<Material>, Option<Gd<ShaderMaterial>>) {
    let color = Color::from_rgba(0.0, 0.0, 0.0, OUTLINE_ALPHA);
    if let Some(material) =
        crate::terrain_resources::make_software_color_material(color, true, false, 0.0006)
    {
        return (material.clone().upcast::<Material>(), Some(material));
    }
    let mut material = StandardMaterial3D::new_gd();
    material.set_shading_mode(ShadingMode::UNSHADED);
    material.set_transparency(Transparency::ALPHA);
    material.set_albedo(color);
    (material.upcast::<Material>(), None)
}

#[derive(Default)]
pub(crate) struct TargetOutlineNode {
    mesh_node: Option<Gd<MeshInstance3D>>,
    shader_material: Option<Gd<ShaderMaterial>>,
    warmup_frames: u8,
    alpha_live: bool,
    last_block_id: Option<u16>,
    has_mesh: bool,
}

impl TargetOutlineNode {
    pub(crate) fn ensure_mounted(&mut self, parent: &mut Node) {
        if self.mesh_node.is_some() {
            return;
        }
        let mesh = build_outline_mesh(&[[[0.0; 3], [1.0; 3]]]).expect("unit cube outline");
        let (material, shader_material) = build_outline_material();

        let mut instance = MeshInstance3D::new_alloc();
        instance.set_name("TargetOutline");
        instance.set_mesh(&mesh);
        instance.set_material_override(&material);
        instance.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        instance.set_visible(false);

        parent.add_child(&instance);
        self.mesh_node = Some(instance);
        self.warmup_frames = if shader_material.is_some() {
            OUTLINE_WARMUP_FRAMES
        } else {
            0
        };
        self.shader_material = shader_material;
        self.alpha_live = true;
        self.last_block_id = None;
        self.has_mesh = true;
    }

    fn set_alpha_live(&mut self, live: bool) {
        if self.alpha_live == live {
            return;
        }
        self.alpha_live = live;
        if let Some(material) = self.shader_material.as_mut() {
            let alpha = if live { OUTLINE_ALPHA } else { 0.0 };
            material.set_shader_parameter(
                "albedo_color",
                &Color::from_rgba(0.0, 0.0, 0.0, alpha).to_variant(),
            );
        }
    }

    pub(crate) fn update(
        &mut self,
        admitted: bool,
        ui_blocked: bool,
        target: Option<(BlockPos, u16)>,
        warmup_anchor: Option<Vector3>,
    ) {
        match resolve_outline_target(admitted, ui_blocked, target) {
            Some((origin, block_id)) => {
                self.warmup_frames = 0;
                self.set_alpha_live(true);
                let Some(node) = self.mesh_node.as_mut() else {
                    return;
                };
                if self.last_block_id != Some(block_id) {
                    let boxes = ::client::block_outline_boxes(block_id);
                    if let Some(mesh) = build_outline_mesh(&boxes) {
                        node.set_mesh(&mesh);
                        self.has_mesh = true;
                    } else {
                        self.has_mesh = false;
                    }
                    self.last_block_id = Some(block_id);
                }
                node.set_extra_cull_margin(0.0);
                if self.has_mesh {
                    node.set_position(Vector3::from_array(origin));
                    node.set_visible(true);
                } else {
                    node.set_visible(false);
                }
            }
            None if admitted && !ui_blocked && self.warmup_frames > 0 => {
                if let Some(anchor) = warmup_anchor {
                    // Render the wireframe at alpha=0 centered on the live camera for
                    // two admitted frames so software OpenGL compiles the line shader
                    // during join instead of stalling on the first block target.
                    self.warmup_frames -= 1;
                    self.set_alpha_live(false);
                    if let Some(node) = self.mesh_node.as_mut() {
                        node.set_extra_cull_margin(16_384.0);
                        node.set_position(anchor - Vector3::splat(0.5));
                        node.set_visible(true);
                    }
                } else {
                    self.hide();
                }
            }
            None => self.hide(),
        }
    }

    pub(crate) fn hide(&mut self) {
        if let Some(node) = self.mesh_node.as_mut() {
            node.set_extra_cull_margin(0.0);
            node.set_visible(false);
        }
    }

    pub(crate) fn teardown(&mut self) {
        if let Some(mut node) = self.mesh_node.take() {
            node.queue_free();
        }
        self.shader_material = None;
        self.warmup_frames = 0;
        self.alpha_live = true;
        self.last_block_id = None;
        self.has_mesh = false;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use domain::blocks::{
        AIR, BlockId, BlockState, Connect4, HorizontalFacing, SlabType, StairShape, VerticalHalf,
        WHITE_CARPET,
    };

    use super::*;

    fn quantize(v: [f32; 3]) -> [i32; 3] {
        [
            (v[0] * 10_000.0).round() as i32,
            (v[1] * 10_000.0).round() as i32,
            (v[2] * 10_000.0).round() as i32,
        ]
    }

    #[test]
    fn wireframe_has_twelve_unique_inflated_cube_edges() {
        let verts = wireframe_line_vertices(OUTLINE_INFLATE);
        assert_eq!(verts.len(), 24);
        let expected_len = 1.0 + 2.0 * OUTLINE_INFLATE;
        let mut edges = BTreeSet::new();
        for pair in verts.chunks_exact(2) {
            let a = pair[0];
            let b = pair[1];
            let dist =
                ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
            assert!(
                (dist - expected_len).abs() < 1e-5,
                "unexpected edge length {dist}"
            );
            let qa = quantize(a);
            let qb = quantize(b);
            let key = if qa < qb { (qa, qb) } else { (qb, qa) };
            assert!(edges.insert(key), "duplicate outline edge");
        }
        assert_eq!(edges.len(), 12);
    }

    #[test]
    fn wireframe_matches_single_and_multi_box_arch_outlines() {
        let slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
            .unwrap()
            .id();
        let slab_boxes = ::client::block_outline_boxes(slab);
        assert_eq!(slab_boxes.len(), 1);
        let slab_verts = wireframe_vertices_for_boxes(&slab_boxes, OUTLINE_INFLATE);
        assert_eq!(slab_verts.len(), 24);
        let max_y = slab_verts
            .iter()
            .map(|v| v[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((max_y - (0.5 + OUTLINE_INFLATE)).abs() < 1e-5);

        let carpet_boxes = ::client::block_outline_boxes(WHITE_CARPET);
        assert_eq!(carpet_boxes.len(), 1);
        let carpet_verts = wireframe_vertices_for_boxes(&carpet_boxes, OUTLINE_INFLATE);
        assert_eq!(carpet_verts.len(), 24);
        let carpet_max_y = carpet_verts
            .iter()
            .map(|v| v[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((carpet_max_y - (1.0 / 16.0 + OUTLINE_INFLATE)).abs() < 1e-5);

        let trapdoor =
            BlockState::trapdoor(HorizontalFacing::North, VerticalHalf::Bottom, false).id();
        let trapdoor_boxes = ::client::block_outline_boxes(trapdoor);
        assert_eq!(trapdoor_boxes.len(), 1);
        assert_eq!(
            wireframe_vertices_for_boxes(&trapdoor_boxes, OUTLINE_INFLATE).len(),
            24
        );

        let stairs = BlockState::stairs(
            BlockId::OakStairs,
            HorizontalFacing::North,
            VerticalHalf::Bottom,
            StairShape::Straight,
        )
        .unwrap()
        .id();
        let stair_boxes = ::client::block_outline_boxes(stairs);
        assert_eq!(stair_boxes.len(), 2);
        assert_eq!(
            wireframe_vertices_for_boxes(&stair_boxes, OUTLINE_INFLATE).len(),
            48
        );

        let fence = BlockState::fence(Connect4::from_dirs(true, true, true, true)).id();
        let fence_boxes = ::client::block_outline_boxes(fence);
        assert_eq!(fence_boxes.len(), 5);
        assert_eq!(
            wireframe_vertices_for_boxes(&fence_boxes, OUTLINE_INFLATE).len(),
            120
        );

        assert!(::client::block_outline_boxes(AIR).is_empty());
        assert!(
            wireframe_vertices_for_boxes(&::client::block_outline_boxes(AIR), OUTLINE_INFLATE)
                .is_empty()
        );
    }

    #[test]
    fn outline_visibility_hides_when_unadmitted_blocked_or_no_target() {
        let pos = BlockPos::new(-3, 64, 12);
        assert_eq!(
            resolve_outline_target(true, false, Some((pos, WHITE_CARPET))),
            Some(([-3.0, 64.0, 12.0], WHITE_CARPET))
        );
        assert_eq!(
            resolve_outline_target(false, false, Some((pos, WHITE_CARPET))),
            None
        );
        assert_eq!(
            resolve_outline_target(true, true, Some((pos, WHITE_CARPET))),
            None
        );
        assert_eq!(resolve_outline_target(true, false, None), None);
    }
}
