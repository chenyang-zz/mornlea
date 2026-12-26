mod scanline;

use std::sync::Mutex;

use crate::bridge::ATLAS_LAYER_BYTES;
use crate::quad_decode::{ExpandedVertex, QUAD_INDICES};
use crate::terrain_resources::SECTION_EDGE_BLOCKS;
use scanline::{
    Interpolants, PreparedTriangle, Screen, ceil_clamped_usize, linear_lut, log2_lut,
    rasterize_triangle,
};

const STRIP_ROWS: usize = 16;
const PIXEL_BYTES: usize = size_of::<[f32; 4]>();

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Corner {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub shade: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Quad {
    pub corners: [Corner; 4],
    pub layer: u16,
    pub sky: u8,
    pub block: u8,
}

impl Quad {
    pub(super) fn from_vertices(vertices: &[ExpandedVertex; 4]) -> Self {
        let first = vertices[0];
        Self {
            corners: vertices.map(|v| Corner {
                position: v.position,
                uv: v.uv,
                shade: v.shade,
            }),
            layer: first.layer,
            sky: first.sky,
            block: first.block,
        }
    }
}

pub(super) struct Surface<'a> {
    pub origin: [f32; 3],
    pub bounds: Option<([f32; 3], [f32; 3])>,
    pub quads: &'a [Quad],
    pub cutout: bool,
}

#[derive(PartialEq)]
pub(super) struct Camera {
    pub width: usize,
    pub height: usize,
    pub view: [[f32; 4]; 3],
    pub projection: [[f32; 4]; 4],
    pub daylight: f32,
}

/// Reusable frame buffers owned by the software target so steady-state draws
/// avoid reallocating triangle lists, sort buffers, strip bins, and L2 strip scratch.
#[derive(Default)]
pub(super) struct Scratch {
    tris: Vec<PreparedTriangle>,
    batch: Vec<(f32, usize)>,
    bins: Vec<Vec<u32>>,
    strip_bufs: Vec<Vec<[f32; 4]>>,
}

#[derive(Clone, Copy)]
struct Vertex {
    clip: [f64; 4],
    uv_light: [f32; 3],
}

fn multiply_view_proj(view: &[[f64; 4]; 3], projection: &[[f64; 4]; 4]) -> [[f64; 4]; 4] {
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

fn section_matrix(vp: &[[f64; 4]; 4], origin: [f32; 3]) -> [[f64; 4]; 4] {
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

fn bounds_outside_frustum(min: [f32; 3], max: [f32; 3], m: &[[f64; 4]; 4]) -> bool {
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

#[inline]
fn write_pixels_to_bytes(pixels: &[[f32; 4]], out_bytes: &mut [u8]) {
    for (dst, px) in out_bytes
        .as_chunks_mut::<PIXEL_BYTES>()
        .0
        .iter_mut()
        .zip(pixels)
    {
        dst[0..4].copy_from_slice(&px[0].to_ne_bytes());
        dst[4..8].copy_from_slice(&px[1].to_ne_bytes());
        dst[8..12].copy_from_slice(&px[2].to_ne_bytes());
        dst[12..16].copy_from_slice(&px[3].to_ne_bytes());
    }
}

#[cfg(test)]
pub(super) fn render(
    camera: &Camera,
    surfaces: &[Surface<'_>],
    atlas: &[u8],
    output: &mut [[f32; 4]],
) {
    let mut scratch = Scratch::default();
    let mut bytes = vec![0u8; output.len() * PIXEL_BYTES];
    render_to_bytes_with_scratch(camera, surfaces, atlas, &mut bytes, &mut scratch);
    for (dst, chunk) in output.iter_mut().zip(bytes.as_chunks::<PIXEL_BYTES>().0) {
        *dst = [
            f32::from_ne_bytes(chunk[0..4].try_into().unwrap()),
            f32::from_ne_bytes(chunk[4..8].try_into().unwrap()),
            f32::from_ne_bytes(chunk[8..12].try_into().unwrap()),
            f32::from_ne_bytes(chunk[12..16].try_into().unwrap()),
        ];
    }
}

pub(super) fn render_to_bytes_with_scratch(
    camera: &Camera,
    surfaces: &[Surface<'_>],
    atlas: &[u8],
    out_bytes: &mut [u8],
    scratch: &mut Scratch,
) {
    let layers = atlas.as_chunks::<ATLAS_LAYER_BYTES>().0;
    if layers.is_empty() || camera.width == 0 || camera.height == 0 {
        out_bytes.fill(0);
        return;
    }
    let level = if camera.daylight.is_finite() {
        camera.daylight.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let gate = ((level - 0.15) / 0.35).clamp(0.0, 1.0);
    let day = gate * gate * (3.0 - 2.0 * gate);
    let ambient = 0.3 + 0.7 * day;
    let exposure = 0.5 + 0.5 * day;
    let view = camera.view.map(|row| row.map(f64::from));
    let projection = camera.projection.map(|row| row.map(f64::from));
    let vp = multiply_view_proj(&view, &projection);

    let mut sections: Vec<_> = surfaces
        .iter()
        .filter_map(|surface| {
            let m = section_matrix(&vp, surface.origin);
            if let Some((min, max)) = surface.bounds
                && bounds_outside_frustum(min, max, &m)
            {
                return None;
            }
            let [x, y, z] = surface.origin.map(|n| n + SECTION_EDGE_BLOCKS as f32 * 0.5);
            let distance = camera
                .view
                .iter()
                .map(|[a, b, c, d]| (a * x + b * y + c * z + d).powi(2))
                .sum::<f32>();
            Some((distance, m, surface))
        })
        .collect();
    sections.sort_by(|a, b| a.0.total_cmp(&b.0));

    scratch.tris.clear();
    let [a, b, c, _] = camera.view[2];
    let max_layer = layers.len() - 1;
    for (_, m, surface) in sections {
        scratch.batch.clear();
        scratch
            .batch
            .extend(surface.quads.iter().enumerate().map(|(index, quad)| {
                let [x, y, z] = quad.corners[0].position;
                (-(a * x + b * y + c * z), index)
            }));
        scratch.batch.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(_, index) in &scratch.batch {
            let quad = &surface.quads[index];
            let sky = 0.08 + (level - 0.08) * (f32::from(quad.sky) / 15.0);
            let base = (sky * ambient).max(f32::from(quad.block) / 15.0) * exposure;
            let corners = quad.corners.map(|v| {
                let [px, py, pz] = v.position.map(f64::from);
                Vertex {
                    clip: m.map(|[r0, r1, r2, r3]| r0 * px + r1 * py + r2 * pz + r3),
                    uv_light: [v.uv[0], v.uv[1], v.shade * base],
                }
            });
            if (0..3).any(|i| {
                corners.iter().all(|v| v.clip[i] < -v.clip[3])
                    || corners.iter().all(|v| v.clip[i] > v.clip[3])
            }) {
                continue;
            }
            // The decode permits every u16. A sampler2DArray clamps the
            // layer index even when its UV addressing mode is repeat.
            let layer = usize::from(quad.layer).min(max_layer) as u16;
            if corners.iter().all(|v| v.near() >= 0.0) {
                let projected = corners.map(|v| v.project(camera.width, camera.height));
                for triangle in QUAD_INDICES.as_chunks::<3>().0 {
                    push_screen_triangle(
                        triangle.map(|i| projected[i as usize]),
                        camera.width,
                        camera.height,
                        layer,
                        surface.cutout,
                        &mut scratch.tris,
                    );
                }
            } else {
                for triangle in QUAD_INDICES.as_chunks::<3>().0 {
                    clip_and_collect(
                        triangle.map(|i| corners[i as usize]),
                        camera.width,
                        camera.height,
                        layer,
                        surface.cutout,
                        &mut scratch.tris,
                    );
                }
            }
        }
    }

    if scratch.tris.is_empty() {
        out_bytes.fill(0);
        return;
    }

    let linear = linear_lut();
    let log2_table = log2_lut();
    let width = camera.width;
    let height = camera.height;
    let strip_count = height.div_ceil(STRIP_ROWS);
    let strip_pixels = STRIP_ROWS.min(height) * width;
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(4)
        .min(strip_count);

    if scratch.strip_bufs.len() < threads {
        scratch.strip_bufs.resize_with(threads, Vec::new);
    }
    for buf in &mut scratch.strip_bufs[..threads] {
        buf.resize(strip_pixels, [0.0; 4]);
    }

    if threads <= 1 {
        let strip_buf = &mut scratch.strip_bufs[0][..height * width];
        strip_buf.fill([0.0; 4]);
        for tri in &scratch.tris {
            rasterize_triangle(strip_buf, width, 0, height, tri, layers, linear, log2_table);
        }
        write_pixels_to_bytes(strip_buf, out_bytes);
        return;
    }

    if scratch.bins.len() < strip_count {
        scratch.bins.resize_with(strip_count, Vec::new);
    }
    for bin in &mut scratch.bins[..strip_count] {
        bin.clear();
    }
    for (idx, tri) in scratch.tris.iter().enumerate() {
        let first = tri.start as usize / STRIP_ROWS;
        let last = (tri.end as usize - 1) / STRIP_ROWS;
        for bin in &mut scratch.bins[first..=last] {
            bin.push(idx as u32);
        }
    }

    let tris_ref = &scratch.tris;
    let bins_ref = &scratch.bins[..strip_count];
    let strip_bytes = STRIP_ROWS * width * PIXEL_BYTES;
    let work = Mutex::new(out_bytes.chunks_mut(strip_bytes).zip(bins_ref).enumerate());
    let worker_bufs = &mut scratch.strip_bufs[..threads];
    let run_worker = |strip_buf: &mut Vec<[f32; 4]>| loop {
        let next = work.lock().expect("strip work").next();
        let Some((strip, (out_chunk, bin))) = next else {
            break;
        };
        let row_start = strip * STRIP_ROWS;
        let row_end = (row_start + STRIP_ROWS).min(height);
        let pixels = &mut strip_buf[..(row_end - row_start) * width];
        pixels.fill([0.0; 4]);
        for &idx in bin {
            rasterize_triangle(
                pixels,
                width,
                row_start,
                row_end,
                &tris_ref[idx as usize],
                layers,
                linear,
                log2_table,
            );
        }
        write_pixels_to_bytes(pixels, out_chunk);
    };
    let (first_buf, rest_bufs) = worker_bufs.split_first_mut().expect("at least one worker");
    std::thread::scope(|scope| {
        for buf in rest_bufs {
            scope.spawn(move || run_worker(buf));
        }
        run_worker(first_buf);
    });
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
        layer,
        cutout,
    });
}

#[cfg(test)]
mod tests;
