use crate::quad_decode::QUAD_INDICES;
use crate::terrain_resources::SECTION_EDGE_BLOCKS;

use super::scanline::{Interpolants, PreparedTriangle, Screen, TriangleShade, ceil_clamped_usize};

#[derive(Clone, Copy)]
pub(super) struct Vertex {
    pub(super) clip: [f64; 4],
    pub(super) uv_light: [f32; 3],
}

#[derive(Clone, Copy)]
pub(super) struct PixelBounds {
    min_x: usize,
    min_y: usize,
    max_x: usize,
    max_y: usize,
}

impl PixelBounds {
    pub(super) fn empty() -> Self {
        Self {
            min_x: usize::MAX,
            min_y: usize::MAX,
            max_x: 0,
            max_y: 0,
        }
    }

    pub(super) fn include(&mut self, min_x: usize, min_y: usize, max_x: usize, max_y: usize) {
        self.min_x = self.min_x.min(min_x);
        self.min_y = self.min_y.min(min_y);
        self.max_x = self.max_x.max(max_x);
        self.max_y = self.max_y.max(max_y);
    }

    pub(super) fn to_ndc(self, width: usize, height: usize) -> Option<[f32; 4]> {
        if self.min_x == usize::MAX || self.min_y == usize::MAX || width == 0 || height == 0 {
            return None;
        }
        Some(pixel_bounds_to_ndc(
            (self.min_x, self.min_y, self.max_x, self.max_y),
            width,
            height,
        ))
    }
}

pub(super) fn pixel_bounds_to_ndc(
    bounds: (usize, usize, usize, usize),
    width: usize,
    height: usize,
) -> [f32; 4] {
    let (min_x, min_y, max_x, max_y) = bounds;
    let margin = 2usize;
    let x0 = min_x.saturating_sub(margin) as f32 / width as f32;
    let x1 = max_x.saturating_add(margin).min(width) as f32 / width as f32;
    let y0 = min_y.saturating_sub(margin) as f32 / height as f32;
    let y1 = max_y.saturating_add(margin).min(height) as f32 / height as f32;
    [
        (x0 * 2.0 - 1.0).clamp(-1.0, 1.0),
        (y0 * 2.0 - 1.0).clamp(-1.0, 1.0),
        (x1 * 2.0 - 1.0).clamp(-1.0, 1.0),
        (y1 * 2.0 - 1.0).clamp(-1.0, 1.0),
    ]
}

pub(super) fn camera_world_position(view: &[[f32; 4]; 3]) -> Option<[f32; 3]> {
    for r in 0..3 {
        let len_sq = view[r][0] * view[r][0] + view[r][1] * view[r][1] + view[r][2] * view[r][2];
        if !len_sq.is_finite() || (len_sq - 1.0).abs() > 1e-2 {
            return None;
        }
        for other in (r + 1)..3 {
            let dot = view[r][0] * view[other][0]
                + view[r][1] * view[other][1]
                + view[r][2] * view[other][2];
            if !dot.is_finite() || dot.abs() > 1e-2 {
                return None;
            }
        }
    }
    let world: [f32; 3] = std::array::from_fn(|axis| {
        -(view[0][axis] * view[0][3] + view[1][axis] * view[1][3] + view[2][axis] * view[2][3])
    });
    world.iter().all(|v| v.is_finite()).then_some(world)
}

#[inline]
pub(super) fn axial_face_culled(cull_face: u8, cam_local: [f32; 3], pos: [f32; 3]) -> bool {
    if cull_face >= 6 {
        return false;
    }
    let axis = (cull_face >> 1) as usize;
    let positive = (cull_face & 1) != 0;
    if positive {
        cam_local[axis] <= pos[axis]
    } else {
        cam_local[axis] >= pos[axis]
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

pub(super) fn surface_distance_sq(
    view: &[[f32; 4]; 3],
    origin: [f32; 3],
    bounds: Option<([f32; 3], [f32; 3])>,
) -> f32 {
    let center = match bounds {
        Some((min, max)) => [
            origin[0] + (min[0] + max[0]) * 0.5,
            origin[1] + (min[1] + max[1]) * 0.5,
            origin[2] + (min[2] + max[2]) * 0.5,
        ],
        None => origin.map(|n| n + SECTION_EDGE_BLOCKS as f32 * 0.5),
    };
    let [x, y, z] = center;
    view.iter()
        .map(|[a, b, c, d]| (a * x + b * y + c * z + d).powi(2))
        .sum()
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

pub(super) fn emit_quad_triangles(
    corners: [Vertex; 4],
    width: usize,
    height: usize,
    shade: TriangleShade,
    out: &mut Vec<PreparedTriangle>,
    bounds: &mut PixelBounds,
) {
    if (0..3).any(|i| {
        corners.iter().all(|v| v.clip[i] < -v.clip[3])
            || corners.iter().all(|v| v.clip[i] > v.clip[3])
    }) {
        return;
    }
    if corners.iter().all(|v| v.near() >= 0.0) {
        let projected = corners.map(|v| v.project(width, height));
        for triangle in QUAD_INDICES.as_chunks::<3>().0 {
            push_screen_triangle(
                triangle.map(|i| projected[i as usize]),
                width,
                height,
                shade,
                out,
                bounds,
            );
        }
    } else {
        for triangle in QUAD_INDICES.as_chunks::<3>().0 {
            clip_and_collect(
                triangle.map(|i| corners[i as usize]),
                width,
                height,
                shade,
                out,
                bounds,
            );
        }
    }
}

impl Vertex {
    fn near(self) -> f64 {
        self.clip[2] + self.clip[3]
    }

    fn intersect(self, outside: Self) -> Self {
        let t = self.near() / (self.near() - outside.near());
        Self {
            clip: std::array::from_fn(|i| self.clip[i] + (outside.clip[i] - self.clip[i]) * t),
            uv_light: std::array::from_fn(|i| {
                self.uv_light[i] + (outside.uv_light[i] - self.uv_light[i]) * t as f32
            }),
        }
    }

    fn project(self, width: usize, height: usize) -> Screen {
        let [x, y, z, w] = self.clip;
        let q = 1.0 / w;
        let [u, v, light] = self.uv_light.map(|a| f64::from(a) * q);
        Screen {
            x: (1.0 + x * q) * (width as f64 * 0.5) - 0.5,
            y: (1.0 - y * q) * (height as f64 * 0.5) - 0.5,
            values: Interpolants {
                depth: (1.0 - z * q) * 0.5,
                inv_w: q,
                u_over_w: u,
                v_over_w: v,
                light_over_w: light,
            },
        }
    }
}

fn clip_and_collect(
    points: [Vertex; 3],
    width: usize,
    height: usize,
    shade: TriangleShade,
    out: &mut Vec<PreparedTriangle>,
    bounds: &mut PixelBounds,
) {
    let mut poly = [points[0]; 4];
    let mut len = 0;
    let mut prev = points[2];
    for v in points {
        let inside = v.near() >= 0.0;
        if inside != (prev.near() >= 0.0) {
            poly[len] = if inside {
                v.intersect(prev)
            } else {
                prev.intersect(v)
            };
            len += 1;
        }
        if inside {
            poly[len] = v;
            len += 1;
        }
        prev = v;
    }
    for i in 2..len {
        let screen = [poly[0], poly[i - 1], poly[i]].map(|v| v.project(width, height));
        push_screen_triangle(screen, width, height, shade, out, bounds);
    }
}

fn push_screen_triangle(
    mut points: [Screen; 3],
    width: usize,
    height: usize,
    shade: TriangleShade,
    out: &mut Vec<PreparedTriangle>,
    bounds: &mut PixelBounds,
) {
    points.sort_unstable_by(|a, b| a.y.total_cmp(&b.y));
    let [a, b, c] = points;
    let start = ceil_clamped_usize(a.y, height);
    let end = ceil_clamped_usize(c.y, height);
    if start >= end {
        return;
    }
    let min_x_f = a.x.min(b.x).min(c.x);
    let max_x_f = a.x.max(b.x).max(c.x);
    if max_x_f <= -1.0 || min_x_f >= width as f64 {
        return;
    }
    let (bx, by) = (b.x - a.x, b.y - a.y);
    let (cx, cy) = (c.x - a.x, c.y - a.y);
    let area = bx * cy - cx * by;
    if !area.is_finite() || area == 0.0 {
        return;
    }
    let (dx, dy) = Interpolants::plane_gradients(&a, &b, &c, area);
    let ac_slope = cx / cy;
    let ab_slope = if by != 0.0 { bx / by } else { 0.0 };
    let bc_slope = if c.y != b.y {
        (c.x - b.x) / (c.y - b.y)
    } else {
        0.0
    };
    let min_x = min_x_f.floor().clamp(0.0, width as f64) as usize;
    let max_x = max_x_f.ceil().clamp(0.0, width as f64) as usize;
    bounds.include(min_x, start, max_x, end);
    out.push(PreparedTriangle {
        a,
        b_x: b.x,
        b_y: b.y,
        ac_slope,
        ab_slope,
        bc_slope,
        start: start as u32,
        end: end as u32,
        dx,
        dy,
        shade,
    });
}
