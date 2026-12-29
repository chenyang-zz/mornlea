use domain::BlockPos;
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{ArrayMesh, MeshInstance3D, Node, Shader, ShaderMaterial};
use godot::obj::EngineEnum;
use godot::prelude::*;

pub(crate) const OUTLINE_INFLATE: f32 = 0.004;
const OUTLINE_ALPHA: f32 = 0.45;
const OUTLINE_WARMUP_FRAMES: u8 = 2;
const OUTLINE_SHADER_CODE: &str = "\
shader_type spatial;
render_mode unshaded, cull_disabled;

uniform float line_alpha = 0.45;

void fragment() {
    ALBEDO = vec3(0.0);
    ALPHA = line_alpha;
}
";

pub(crate) fn wireframe_line_vertices(inflate: f32) -> [[f32; 3]; 24] {
    let inflate = if inflate.is_finite() && inflate >= 0.0 {
        inflate
    } else {
        OUTLINE_INFLATE
    };
    let lo = -inflate;
    let hi = 1.0 + inflate;
    [
        [lo, lo, lo],
        [hi, lo, lo],
        [hi, lo, lo],
        [hi, lo, hi],
        [hi, lo, hi],
        [lo, lo, hi],
        [lo, lo, hi],
        [lo, lo, lo],
        [lo, hi, lo],
        [hi, hi, lo],
        [hi, hi, lo],
        [hi, hi, hi],
        [hi, hi, hi],
        [lo, hi, hi],
        [lo, hi, hi],
        [lo, hi, lo],
        [lo, lo, lo],
        [lo, hi, lo],
        [hi, lo, lo],
        [hi, hi, lo],
        [hi, lo, hi],
        [hi, hi, hi],
        [lo, lo, hi],
        [lo, hi, hi],
    ]
}

pub(crate) fn resolve_outline_position(
    admitted: bool,
    ui_blocked: bool,
    target: Option<BlockPos>,
) -> Option<[f32; 3]> {
    if !admitted || ui_blocked {
        return None;
    }
    let pos = target?;
    Some([pos.x() as f32, pos.y() as f32, pos.z() as f32])
}

fn build_outline_mesh() -> Gd<ArrayMesh> {
    let verts = wireframe_line_vertices(OUTLINE_INFLATE);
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
    mesh
}

fn build_outline_material() -> Gd<ShaderMaterial> {
    let mut shader = Shader::new_gd();
    shader.set_code(OUTLINE_SHADER_CODE);
    let mut material = ShaderMaterial::new_gd();
    material.set_shader(&shader);
    material.set_shader_parameter("line_alpha", &0.0_f32.to_variant());
    material
}

#[derive(Default)]
pub(crate) struct TargetOutlineNode {
    mesh_node: Option<Gd<MeshInstance3D>>,
    material: Option<Gd<ShaderMaterial>>,
    warmup_frames: u8,
    alpha_live: bool,
}

impl TargetOutlineNode {
    pub(crate) fn ensure_mounted(&mut self, parent: &mut Node) {
        if self.mesh_node.is_some() {
            return;
        }
        let mesh = build_outline_mesh();
        let material = build_outline_material();

        let mut instance = MeshInstance3D::new_alloc();
        instance.set_name("TargetOutline");
        instance.set_mesh(&mesh);
        instance.set_material_override(&material);
        instance.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        instance.set_visible(false);

        parent.add_child(&instance);
        self.mesh_node = Some(instance);
        self.material = Some(material);
        self.warmup_frames = OUTLINE_WARMUP_FRAMES;
        self.alpha_live = false;
    }

    fn set_alpha_live(&mut self, live: bool) {
        if self.alpha_live == live {
            return;
        }
        self.alpha_live = live;
        if let Some(material) = self.material.as_mut() {
            let alpha = if live { OUTLINE_ALPHA } else { 0.0 };
            material.set_shader_parameter("line_alpha", &alpha.to_variant());
        }
    }

    pub(crate) fn update(
        &mut self,
        admitted: bool,
        ui_blocked: bool,
        target: Option<BlockPos>,
        warmup_anchor: Option<Vector3>,
    ) {
        match resolve_outline_position(admitted, ui_blocked, target) {
            Some(origin) => {
                self.warmup_frames = 0;
                self.set_alpha_live(true);
                if let Some(node) = self.mesh_node.as_mut() {
                    node.set_extra_cull_margin(0.0);
                    node.set_position(Vector3::from_array(origin));
                    node.set_visible(true);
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
        self.material = None;
        self.warmup_frames = 0;
        self.alpha_live = false;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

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
    fn outline_visibility_hides_when_unadmitted_blocked_or_no_target() {
        let pos = BlockPos::new(-3, 64, 12);
        assert_eq!(
            resolve_outline_position(true, false, Some(pos)),
            Some([-3.0, 64.0, 12.0])
        );
        assert_eq!(resolve_outline_position(false, false, Some(pos)), None);
        assert_eq!(resolve_outline_position(true, true, Some(pos)), None);
        assert_eq!(resolve_outline_position(true, false, None), None);
    }
}
