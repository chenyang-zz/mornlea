use super::sample::ceil_clamped_usize;
use super::scanline::{FlatTriangle, Interpolants, PreparedTriangle, Screen};
use crate::quad_decode::QUAD_INDICES;

const MIN_TRI_AREA: f64 = 1e-6;
const FAR_DEPTH_BIAS: f64 = 0.9999;

#[derive(Clone, Copy)]
pub(super) struct Vertex {
    pub(super) clip: [f64; 4],
    pub(super) uv_light: [f32; 3],
}

impl Vertex {
    pub(super) fn near(self) -> f64 {
        self.clip[2] + self.clip[3]
    }

    pub(super) fn intersect(self, outside: Self) -> Self {
        let t = self.near() / (self.near() - outside.near());
        Self {
            clip: std::array::from_fn(|i| self.clip[i] + (outside.clip[i] - self.clip[i]) * t),
            uv_light: std::array::from_fn(|i| {
                self.uv_light[i] + (outside.uv_light[i] - self.uv_light[i]) * t as f32
            }),
        }
    }

    pub(super) fn project(self, width: usize, height: usize) -> Screen {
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

pub(super) fn emit_quad(
    corners: [Vertex; 4],
    width: usize,
    height: usize,
    layer: u16,
    cutout: bool,
    out: &mut Vec<PreparedTriangle>,
) {
    if corners.iter().all(|v| v.near() >= 0.0) {
        let projected = corners.map(|v| v.project(width, height));
        for triangle in QUAD_INDICES.as_chunks::<3>().0 {
            push_screen_triangle(
                triangle.map(|i| projected[i as usize]),
                width,
                height,
                layer,
                cutout,
                out,
            );
        }
    } else {
        for triangle in QUAD_INDICES.as_chunks::<3>().0 {
            clip_and_collect(
                triangle.map(|i| corners[i as usize]),
                width,
                height,
                layer,
                cutout,
                out,
            );
        }
    }
}

fn clip_and_collect(
    points: [Vertex; 3],
    width: usize,
    height: usize,
    layer: u16,
    cutout: bool,
    out: &mut Vec<PreparedTriangle>,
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
        push_screen_triangle(screen, width, height, layer, cutout, out);
    }
}

fn push_screen_triangle(
    mut points: [Screen; 3],
    width: usize,
    height: usize,
    layer: u16,
    cutout: bool,
    out: &mut Vec<PreparedTriangle>,
) {
    points.sort_unstable_by(|a, b| a.y.total_cmp(&b.y));
    let [a, b, c] = points;
    let start = ceil_clamped_usize(a.y, height);
    let end = ceil_clamped_usize(c.y, height);
    if start >= end {
        return;
    }
    if a.x.max(b.x).max(c.x) <= -1.0 || a.x.min(b.x).min(c.x) >= width as f64 {
        return;
    }
    let (bx, by) = (b.x - a.x, b.y - a.y);
    let (cx, cy) = (c.x - a.x, c.y - a.y);
    let area = bx * cy - cx * by;
    if !area.is_finite() || area.abs() < MIN_TRI_AREA {
        return;
    }
    let d_min = a.values.depth.min(b.values.depth).min(c.values.depth);
    let d_max = a.values.depth.max(b.values.depth).max(c.values.depth);
    let min_depth = (d_min as f32).clamp(0.0, 1.0);
    let max_depth = (d_max as f32).clamp(min_depth, 1.0);
    let (dx, dy) = Interpolants::plane_gradients(&a, &b, &c, area);
    let ac_slope = cx / cy;
    let ab_slope = if by != 0.0 { bx / by } else { 0.0 };
    let bc_slope = if c.y != b.y {
        (c.x - b.x) / (c.y - b.y)
    } else {
        0.0
    };
    out.push(PreparedTriangle {
        a,
        b_x: b.x,
        b_y: b.y,
        ac_slope,
        ab_slope,
        bc_slope,
        start: start as u32,
        end: end as u32,
        min_depth,
        max_depth,
        dx,
        dy,
        layer,
        cutout,
    });
}

#[derive(Clone, Copy)]
struct FlatVertex {
    clip: [f64; 4],
}

impl FlatVertex {
    fn near(self) -> f64 {
        self.clip[2] + self.clip[3]
    }

    fn intersect(self, outside: Self) -> Self {
        let t = self.near() / (self.near() - outside.near());
        Self {
            clip: std::array::from_fn(|i| self.clip[i] + (outside.clip[i] - self.clip[i]) * t),
        }
    }

    fn project(self, width: usize, height: usize) -> (f64, f64, f64) {
        let [x, y, z, w] = self.clip;
        let q = 1.0 / w;
        let depth = (1.0 - z * q) * 0.5 * FAR_DEPTH_BIAS;
        (
            (1.0 + x * q) * (width as f64 * 0.5) - 0.5,
            (1.0 - y * q) * (height as f64 * 0.5) - 0.5,
            depth,
        )
    }
}

pub(super) fn emit_far_quad(
    clips: [[f64; 4]; 4],
    width: usize,
    height: usize,
    rgb: [f32; 3],
    out: &mut Vec<FlatTriangle>,
) {
    let corners = clips.map(|clip| FlatVertex { clip });
    if corners.iter().all(|v| v.near() >= 0.0) {
        let p = corners.map(|v| v.project(width, height));
        for tri in QUAD_INDICES.as_chunks::<3>().0 {
            push_flat_triangle(tri.map(|i| p[i as usize]), width, height, rgb, out);
        }
    } else {
        for tri in QUAD_INDICES.as_chunks::<3>().0 {
            let pts = tri.map(|i| corners[i as usize]);
            let mut poly = [pts[0]; 4];
            let mut len = 0;
            let mut prev = pts[2];
            for v in pts {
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
                push_flat_triangle(screen, width, height, rgb, out);
            }
        }
    }
}

fn push_flat_triangle(
    mut points: [(f64, f64, f64); 3],
    width: usize,
    height: usize,
    rgb: [f32; 3],
    out: &mut Vec<FlatTriangle>,
) {
    points.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
    let [a, b, c] = points;
    let start = ceil_clamped_usize(a.1, height);
    let end = ceil_clamped_usize(c.1, height);
    if start >= end {
        return;
    }
    if a.0.max(b.0).max(c.0) <= -1.0 || a.0.min(b.0).min(c.0) >= width as f64 {
        return;
    }
    let (bx, by) = (b.0 - a.0, b.1 - a.1);
    let (cx, cy) = (c.0 - a.0, c.1 - a.1);
    let area = bx * cy - cx * by;
    if !area.is_finite() || area.abs() < MIN_TRI_AREA {
        return;
    }
    let inv_area = area.recip();
    let db = b.2 - a.2;
    let dc = c.2 - a.2;
    let dx_depth = (db * cy - dc * by) * inv_area;
    let dy_depth = (dc * bx - db * cx) * inv_area;
    let d_min = a.2.min(b.2).min(c.2);
    let d_max = a.2.max(b.2).max(c.2);
    let min_depth = (d_min as f32).clamp(0.0, 1.0);
    let max_depth = (d_max as f32).clamp(min_depth, 1.0);
    let ac_slope = cx / cy;
    let ab_slope = if by != 0.0 { bx / by } else { 0.0 };
    let bc_slope = if c.1 != b.1 {
        (c.0 - b.0) / (c.1 - b.1)
    } else {
        0.0
    };
    out.push(FlatTriangle {
        a_x: a.0,
        a_y: a.1,
        a_depth: a.2,
        b_x: b.0,
        b_y: b.1,
        ac_slope,
        ab_slope,
        bc_slope,
        dx_depth,
        dy_depth,
        start: start as u32,
        end: end as u32,
        min_depth,
        max_depth,
        rgb,
    });
}
