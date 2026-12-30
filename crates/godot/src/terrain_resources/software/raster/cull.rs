use crate::quad_decode::Face;

const CULL_EPSILON: f32 = 1e-4;

#[inline]
pub(super) fn axial_face_culled(cull_face: Option<Face>, plane: f32, cam_local: [f32; 3]) -> bool {
    let Some(face) = cull_face else {
        return false;
    };
    if face.plant() {
        return false;
    }
    let axis = face.axis();
    if face.positive() {
        cam_local[axis] < plane - CULL_EPSILON
    } else {
        cam_local[axis] > plane + CULL_EPSILON
    }
}

pub(super) fn multiply_view_proj(
    view: &[[f64; 4]; 3],
    projection: &[[f64; 4]; 4],
) -> [[f64; 4]; 4] {
    std::array::from_fn(|r| {
        let p = projection[r];
        [
            p[0] * view[0][0] + p[1] * view[1][0] + p[2] * view[2][0],
            p[0] * view[0][1] + p[1] * view[1][1] + p[2] * view[2][1],
            p[0] * view[0][2] + p[1] * view[1][2] + p[2] * view[2][2],
            p[0] * view[0][3] + p[1] * view[1][3] + p[2] * view[2][3] + p[3],
        ]
    })
}

pub(super) fn section_matrix(vp: &[[f64; 4]; 4], origin: [f32; 3]) -> [[f64; 4]; 4] {
    let [ox, oy, oz] = origin.map(f64::from);
    std::array::from_fn(|r| {
        let row = vp[r];
        [
            row[0],
            row[1],
            row[2],
            row[0] * ox + row[1] * oy + row[2] * oz + row[3],
        ]
    })
}

pub(super) fn bounds_outside_frustum(min: [f32; 3], max: [f32; 3], m: &[[f64; 4]; 4]) -> bool {
    if !min.iter().chain(&max).all(|v| v.is_finite()) {
        return false;
    }
    let mut mask = 0x3fu8;
    for ix in [f64::from(min[0]), f64::from(max[0])] {
        for iy in [f64::from(min[1]), f64::from(max[1])] {
            for iz in [f64::from(min[2]), f64::from(max[2])] {
                let w = m[3][0] * ix + m[3][1] * iy + m[3][2] * iz + m[3][3];
                let x = m[0][0] * ix + m[0][1] * iy + m[0][2] * iz + m[0][3];
                let y = m[1][0] * ix + m[1][1] * iy + m[1][2] * iz + m[1][3];
                let z = m[2][0] * ix + m[2][1] * iy + m[2][2] * iz + m[2][3];
                let mut out = 0u8;
                if x < -w {
                    out |= 1 << 0;
                }
                if x > w {
                    out |= 1 << 1;
                }
                if y < -w {
                    out |= 1 << 2;
                }
                if y > w {
                    out |= 1 << 3;
                }
                if z < -w {
                    out |= 1 << 4;
                }
                if z > w {
                    out |= 1 << 5;
                }
                mask &= out;
                if mask == 0 {
                    return false;
                }
            }
        }
    }
    mask != 0
}
