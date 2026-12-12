use super::*;

/// Per-face directional shade factor, mirroring `terrain.wgsl`
/// `face_shade`: top 1.00, bottom 0.50, X sides 0.68, Z sides 0.84, and
/// the two cross diagonals both 1.00 so the two plant planes show no seam
/// at their intersection.
pub(crate) fn face_shade(face: Face) -> f32 {
    match face {
        Face::PosY | Face::PlantDiagA | Face::PlantDiagB => 1.00,
        Face::NegY => 0.50,
        Face::NegX | Face::PosX => 0.68,
        Face::NegZ | Face::PosZ => 0.84,
    }
}

/// Hemispheric ambient factor, mirroring `terrain.wgsl` `hemi_factor`:
/// ground color 0.38 below, sky 1.0 above, 0.69 at the sides, and a fixed
/// 0.95 for the orientation-less cross diagonals.
pub(crate) fn hemi_factor(face: Face) -> f32 {
    let ny = match face {
        Face::PosY => 1.0,
        Face::NegY => -1.0,
        Face::NegX | Face::PosX | Face::NegZ | Face::PosZ => 0.0,
        Face::PlantDiagA | Face::PlantDiagB => return 0.95,
    };
    0.38 + (1.0 - 0.38) * (ny * 0.5 + 0.5)
}

/// Decode one packed quad into its typed view, fail-closed on every
/// contract-forbidden bit pattern (see the module docs for the exact
/// rejection and tolerance list).
pub(crate) fn decode_quad(packed: u64) -> Result<DecodedQuad, u32> {
    // The rejection order mirrors `UnpackQuad`: the reserved bit first,
    // then the plant-material placement, then the per-shape reserved
    // bits. Every later read is masked to its field width, so no decode
    // below can observe another field's bits.
    if packed >> 63 != 0 {
        return Err(abi::STATUS_INTERNAL);
    }
    let face = match (packed >> SHIFT_FACE) & 7 {
        0 => Face::NegX,
        1 => Face::PosX,
        2 => Face::NegY,
        3 => Face::PosY,
        4 => Face::NegZ,
        5 => Face::PosZ,
        6 => Face::PlantDiagA,
        _ => Face::PlantDiagB,
    };
    let material = ((packed >> SHIFT_MAT) & 0xFFFF) as u16;
    if !face.plant() && plant_material(material) {
        return Err(abi::STATUS_INTERNAL);
    }
    let shape = if face.plant() {
        // Bits 13..19 are reserved for future plant forms; any nonzero
        // value is an encoding error on both sides of the language
        // boundary. Bits 55..62 are deliberately not inspected: the
        // producer writes zero there, Go's boundary ignores them for
        // cross diagonals, and this decode keeps the same acceptance
        // domain.
        if packed & PLANT_RESERVED_MASK != 0 {
            return Err(abi::STATUS_INTERNAL);
        }
        Shape::PlantDiagonal {
            back: (packed >> SHIFT_PLANT_BACK) & 1 == 1,
        }
    } else {
        let corner2 = ((packed >> SHIFT_CORNER2) & 0xF) as u8;
        if corner2 == 0 {
            Shape::Merged {
                w: ((packed >> SHIFT_W) & 0xF) as u8 + 1,
                h: ((packed >> SHIFT_H) & 0xF) as u8 + 1,
            }
        } else {
            Shape::CornerHeights {
                corners: [
                    ((packed >> SHIFT_W) & 0xF) as u8,
                    ((packed >> SHIFT_H) & 0xF) as u8,
                    corner2,
                    ((packed >> SHIFT_CORNER3) & 0xF) as u8,
                ],
            }
        }
    };
    Ok(DecodedQuad {
        x: (packed & 0xF) as u8,
        y: ((packed >> SHIFT_Y) & 0xF) as u8,
        z: ((packed >> SHIFT_Z) & 0xF) as u8,
        face,
        material,
        ao: ((packed >> SHIFT_AO) & 0xFF) as u8,
        light: ((packed >> SHIFT_LIGHT) & 0xFF) as u8,
        shape,
    })
}

/// Classify one decoded quad for surface routing. Water is decided by
/// stream origin alone, mirroring the two-stream producer contract;
/// terrain-stream quads split into cutout by the material set and opaque
/// otherwise. Stream purity itself is a producer invariant that Go never
/// re-validates on upload, so a water-layer quad handed to the terrain
/// stream classifies as opaque rather than being rejected.
pub(crate) fn classify(quad: &DecodedQuad, stream: QuadStream) -> QuadClass {
    match stream {
        QuadStream::Water => QuadClass::Water,
        QuadStream::Terrain => {
            if cutout_material(quad.material) {
                QuadClass::Cutout
            } else {
                QuadClass::Opaque
            }
        }
    }
}

/// Peek which producer stream one packed quad belongs to by material
/// alone. The old client ABI uploads sections as two upload streams
/// before the GPU; the pilot's world family carries one combined payload
/// per section, so the terrain worker re-runs the Go render scheduler's
/// exact split (`q.Mat == assets.LayerWater`) here before classifying.
/// This is a routing peek, not validation: it performs none of
/// `decode_quad`'s rejection work.
pub(crate) fn stream_of(packed: u64) -> QuadStream {
    if ((packed >> SHIFT_MAT) & 0xFFFF) as u16 == WATER_MATERIAL {
        QuadStream::Water
    } else {
        QuadStream::Terrain
    }
}

/// Axial-face vertex position: the cell corner offset by the positive-face
/// step, plus the U and V corner parameters scaled by the quad's extent
/// (1x1 for corner-height quads, `w`/`h` for merged quads).
fn axial_position(face: Face, base: [f32; 3], u: f32, v: f32) -> [f32; 3] {
    let axis = face.axis();
    let ua = (axis + 1) % 3;
    let va = (axis + 2) % 3;
    let positive = f32::from(u8::from(face.positive()));
    let mut position = base;
    position[axis] += positive;
    position[ua] += u;
    position[va] += v;
    position
}

/// Cross-diagonal vertex position: U is the horizontal walk along the
/// diagonal and V the vertical rise; diagonal B mirrors the horizontal
/// walk so the plane spans (x+1, z) to (x, z+1).
fn diagonal_position(face: Face, base: [f32; 3], corner: usize) -> [f32; 3] {
    let s = CU[corner];
    let mut position = base;
    position[0] = if face == Face::PlantDiagB {
        base[0] + 1.0 - s
    } else {
        base[0] + s
    };
    position[1] += CV[corner];
    position[2] += s;
    position
}

/// World-space UV of one final vertex position under the wgpu convention:
/// X faces project (z, -y), Y faces (z, x), Z faces (x, -y), and the cross
/// diagonals pin (x, -y) explicitly because their face field carries no
/// axis semantics.
fn face_uv(face: Face, position: [f32; 3]) -> [f32; 2] {
    match face {
        Face::NegX | Face::PosX => [position[2], -position[1]],
        Face::NegY | Face::PosY => [position[2], position[0]],
        Face::NegZ | Face::PosZ => [position[0], -position[1]],
        Face::PlantDiagA | Face::PlantDiagB => [position[0], -position[1]],
    }
}

/// Unit face normal mirroring `cull.wgsl`: axial faces take their axis
/// vector negated on the negative end; the diagonals take the cull pass's
/// raw directions scaled to unit length, negated on the back face. The
/// cull pass consumes only the normal's sign, so scaling preserves it.
fn face_normal(face: Face, back: bool) -> [f32; 3] {
    let unit = std::f32::consts::FRAC_1_SQRT_2;
    let sign = if back { -1.0 } else { 1.0 };
    match face {
        Face::NegX => [-1.0, 0.0, 0.0],
        Face::PosX => [1.0, 0.0, 0.0],
        Face::NegY => [0.0, -1.0, 0.0],
        Face::PosY => [0.0, 1.0, 0.0],
        Face::NegZ => [0.0, 0.0, -1.0],
        Face::PosZ => [0.0, 0.0, 1.0],
        Face::PlantDiagA => [unit * sign, 0.0, -unit * sign],
        Face::PlantDiagB => [unit * sign, 0.0, unit * sign],
    }
}

/// Expand one decoded quad into four section-local vertices, mirroring
/// `terrain.wgsl` and `water.wgsl` vertex construction plus `cull.wgsl`
/// normals; see the module docs for the UV and lighting conventions.
pub(crate) fn expand(quad: &DecodedQuad) -> ExpandedQuad {
    let base = [f32::from(quad.x), f32::from(quad.y), f32::from(quad.z)];
    let shade_base = face_shade(quad.face) * hemi_factor(quad.face);
    let back = matches!(quad.shape, Shape::PlantDiagonal { back: true });
    let mut vertices = [zero_vertex(); 4];
    for (corner, vertex) in vertices.iter_mut().enumerate() {
        let (mut position, raw) = match quad.shape {
            Shape::Merged { w, h } => (
                axial_position(
                    quad.face,
                    base,
                    CU[corner] * f32::from(w),
                    CV[corner] * f32::from(h),
                ),
                0,
            ),
            Shape::CornerHeights { corners } => (
                axial_position(quad.face, base, CU[corner], CV[corner]),
                corners[corner],
            ),
            Shape::PlantDiagonal { .. } => (diagonal_position(quad.face, base, corner), 0),
        };
        // Corner-height lift: a nonzero raw height places the vertex on
        // the cell's top layer at (raw + 1) / 16; zero leaves the
        // axis-face position, which is the block base for base corners.
        if raw != 0 {
            position[1] = f32::from(quad.y) + (f32::from(raw) + 1.0) / 16.0;
        }
        let ao_level = f32::from((quad.ao >> (corner * 2)) & 0x3);
        let ao_factor = 0.55 + 0.45 * (ao_level / 3.0);
        *vertex = ExpandedVertex {
            uv: face_uv(quad.face, position),
            normal: face_normal(quad.face, back),
            position,
            layer: quad.material,
            ao_factor,
            sky: (quad.light >> 4) & 0xF,
            block: quad.light & 0xF,
            shade: shade_base * ao_factor,
        };
    }
    ExpandedQuad { vertices }
}
