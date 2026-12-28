use super::*;

pub(crate) fn face_shade(face: Face) -> f32 {
    match face {
        Face::PosY | Face::PlantDiagA | Face::PlantDiagB => 1.00,
        Face::NegY => 0.50,
        Face::NegX | Face::PosX => 0.68,
        Face::NegZ | Face::PosZ => 0.84,
    }
}

pub(crate) fn hemi_factor(face: Face) -> f32 {
    match face {
        Face::PosY => 1.00,
        Face::NegY => 0.38,
        Face::NegX | Face::PosX | Face::NegZ | Face::PosZ => 0.69,
        Face::PlantDiagA | Face::PlantDiagB => 0.95,
    }
}

pub(crate) fn decode_quad(packed: u64) -> Result<DecodedQuad, u32> {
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
        if packed & PLANT_RESERVED_MASK != 0 {
            return Err(abi::STATUS_INTERNAL);
        }
        Shape::PlantDiagonal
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

pub(crate) fn decode_sub_box(sub: SubBoxQuad) -> Result<DecodedQuad, u32> {
    let packed = sub.packed;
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
        _ => return Err(abi::STATUS_INTERNAL),
    };
    let material = ((packed >> SHIFT_MAT) & 0xFFFF) as u16;
    if plant_material(material) {
        return Err(abi::STATUS_INTERNAL);
    }
    let [u0, v0, u1, v1, depth] = sub.bounds;
    if !(u0 < u1 && u1 <= 16 && v0 < v1 && v1 <= 16 && depth <= 16) {
        return Err(abi::STATUS_INTERNAL);
    }
    Ok(DecodedQuad {
        x: (packed & 0xF) as u8,
        y: ((packed >> SHIFT_Y) & 0xF) as u8,
        z: ((packed >> SHIFT_Z) & 0xF) as u8,
        face,
        material,
        ao: ((packed >> SHIFT_AO) & 0xFF) as u8,
        light: ((packed >> SHIFT_LIGHT) & 0xFF) as u8,
        shape: Shape::SubBox {
            u0,
            v0,
            u1,
            v1,
            depth,
        },
    })
}

pub(crate) fn classify(quad: &DecodedQuad) -> QuadClass {
    if quad.material == WATER_MATERIAL {
        QuadClass::Water
    } else if cutout_material(quad.material) {
        QuadClass::Cutout
    } else {
        QuadClass::Opaque
    }
}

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

fn face_uv(face: Face, position: [f32; 3]) -> [f32; 2] {
    match face {
        Face::NegX | Face::PosX => [position[2], -position[1]],
        Face::NegY | Face::PosY => [position[2], position[0]],
        Face::NegZ | Face::PosZ => [position[0], -position[1]],
        Face::PlantDiagA | Face::PlantDiagB => [position[0], -position[1]],
    }
}

pub(crate) fn expand(quad: &DecodedQuad) -> ExpandedQuad {
    let base = [f32::from(quad.x), f32::from(quad.y), f32::from(quad.z)];
    let shade_base = face_shade(quad.face) * hemi_factor(quad.face);
    let vertices = std::array::from_fn(|corner| {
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
            Shape::PlantDiagonal => (diagonal_position(quad.face, base, corner), 0),
            Shape::SubBox {
                u0,
                v0,
                u1,
                v1,
                depth,
            } => {
                let axis = quad.face.axis();
                let ua = (axis + 1) % 3;
                let va = (axis + 2) % 3;
                let u = if CU[corner] == 0.0 {
                    f32::from(u0)
                } else {
                    f32::from(u1)
                } / 16.0;
                let v = if CV[corner] == 0.0 {
                    f32::from(v0)
                } else {
                    f32::from(v1)
                } / 16.0;
                let mut pos = base;
                pos[axis] += f32::from(depth) / 16.0;
                pos[ua] += u;
                pos[va] += v;
                (pos, 0)
            }
        };
        if raw != 0 {
            position[1] = f32::from(quad.y) + (f32::from(raw) + 1.0) / 16.0;
        }
        let ao_level = f32::from((quad.ao >> (corner * 2)) & 0x3);
        let ao_factor = 0.55 + 0.45 * (ao_level / 3.0);
        ExpandedVertex {
            uv: face_uv(quad.face, position),
            position,
            layer: quad.material,
            sky: (quad.light >> 4) & 0xF,
            block: quad.light & 0xF,
            shade: shade_base * ao_factor,
        }
    });
    ExpandedQuad { vertices }
}
