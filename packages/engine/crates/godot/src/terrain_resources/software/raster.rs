//! CPU equivalent of the opaque and cutout terrain_near materials.
//! The color channels hold ALBEDO. Alpha carries reverse-Z for the opaque
//! composite pass, leaving zero where the sky or other meshes can show.
use crate::bridge::ATLAS_LAYER_BYTES;
use crate::quad_decode::{ExpandedVertex, QUAD_INDICES};
use crate::terrain_resources::SECTION_EDGE_BLOCKS;

pub(super) struct Surface<'a> {
    pub origin: [f32; 3],
    pub vertices: &'a [ExpandedVertex],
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

#[derive(Clone, Copy)]
struct Vertex {
    clip: [f64; 4],
    uv_light: [f32; 3],
}

struct Screen {
    x: f64,
    y: f64,
    // Perspective interpolation divides the last three values by 1/w.
    values: [f64; 5], // depth, 1/w, u/w, v/w, light/w
}

struct Target<'a> {
    width: usize,
    height: usize,
    pixels: &'a mut [[f32; 4]],
    linear: [f32; 256],
}

struct Material<'a> {
    layer: &'a [[u8; 4]],
    cutout: bool,
}

pub(super) fn render(
    camera: &Camera,
    surfaces: &[Surface<'_>],
    atlas: &[u8],
    output: &mut [[f32; 4]],
) {
    output.fill([0.0; 4]);
    let layers = atlas.as_chunks::<ATLAS_LAYER_BYTES>().0;
    if layers.is_empty() {
        return;
    }
    let mut target = Target {
        width: camera.width,
        height: camera.height,
        pixels: output,
        linear: std::array::from_fn(|i| (i as f32 / 255.0).powf(2.2)),
    };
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
    // Draw nearby sections first to reject obscured fragments before sampling.
    let mut sections: Vec<_> = surfaces
        .iter()
        .map(|surface| {
            let [x, y, z] = surface.origin.map(|n| n + SECTION_EDGE_BLOCKS as f32 * 0.5);
            let distance = camera
                .view
                .iter()
                .map(|[a, b, c, d]| (a * x + b * y + c * z + d).powi(2))
                .sum::<f32>();
            (distance, surface)
        })
        .collect();
    sections.sort_by(|a, b| a.0.total_cmp(&b.0));
    // The per-quad sort only needs the ordering within a section, so omit
    // its common translation and reuse storage across sections.
    let mut batch = Vec::new();
    let [a, b, c, _] = camera.view[2];
    for (_, surface) in sections {
        batch.clear();
        batch.extend(surface.vertices.as_chunks::<4>().0.iter().map(|quad| {
            let [x, y, z] = quad[0].position;
            (-(a * x + b * y + c * z), quad)
        }));
        batch.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(_, quad) in &batch {
            // The decoder emits one layer, sky and block light per quad.
            // Only the baked shade varies between its four corners.
            let first = quad[0];
            let sky = 0.08 + (level - 0.08) * (f32::from(first.sky) / 15.0);
            let base = (sky * ambient).max(f32::from(first.block) / 15.0) * exposure;
            let corners = quad.map(|v| {
                let [x, y, z] = std::array::from_fn(|i| {
                    f64::from(surface.origin[i]) + f64::from(v.position[i])
                });
                let [x, y, z] = view.map(|[a, b, c, d]| a * x + b * y + c * z + d);
                Vertex {
                    clip: projection.map(|[a, b, c, d]| a * x + b * y + c * z + d),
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
            let bytes = &layers[usize::from(first.layer).min(layers.len() - 1)];
            let material = Material {
                layer: bytes.as_chunks::<4>().0,
                cutout: surface.cutout,
            };
            for triangle in QUAD_INDICES.as_chunks::<3>().0 {
                target.clip_triangle(triangle.map(|i| corners[i as usize]), &material);
            }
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
            values: [(1.0 - z * q) * 0.5, q, u, v, light],
        }
    }
}

impl Target<'_> {
    // Clip before the perspective divide. The side planes are enforced by
    // the scanline bounds, and the depth test rejects the far side.
    fn clip_triangle(&mut self, points: [Vertex; 3], material: &Material<'_>) {
        if points.iter().all(|v| v.near() >= 0.0) {
            self.draw(points, material);
            return;
        }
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
            self.draw([poly[0], poly[i - 1], poly[i]], material);
        }
    }

    fn draw(&mut self, points: [Vertex; 3], material: &Material<'_>) {
        let mut points = points.map(|v| v.project(self.width, self.height));
        points.sort_unstable_by(|a, b| a.y.total_cmp(&b.y));
        let [a, b, c] = &points;
        let start = (a.y.ceil() as usize).min(self.height);
        let end = (c.y.ceil() as usize).min(self.height);
        if start >= end {
            return;
        }
        let (bx, by) = (b.x - a.x, b.y - a.y);
        let (cx, cy) = (c.x - a.x, c.y - a.y);
        let area = bx * cy - cx * by;
        if !area.is_finite() || area == 0.0 {
            return;
        }
        // Planes for depth, reciprocal w, UV and light in screen space.
        let mut dx = [0.0; 5];
        let mut dy = [0.0; 5];
        for i in 0..5 {
            let db = b.values[i] - a.values[i];
            let dc = c.values[i] - a.values[i];
            dx[i] = (db * cy - dc * by) / area;
            dy[i] = (dc * bx - db * cx) / area;
        }
        let edge = |p: &Screen, q: &Screen, y: f64| {
            let x = p.x + (q.x - p.x) * ((y - p.y) / (q.y - p.y));
            (x.ceil() as usize).min(self.width)
        };
        // Top and left edges own pixels exactly on the boundary. Evaluate
        // shared edges in the same direction for either triangle winding.
        for row in start..end {
            let y = row as f64;
            let left = edge(a, c, y);
            let right = if y < b.y {
                edge(a, b, y)
            } else {
                edge(b, c, y)
            };
            let (lo, hi) = (left.min(right), left.max(right));
            let base = row * self.width;
            let line = &mut self.pixels[base + lo..base + hi];
            let row_values: [f64; 5] = std::array::from_fn(|i| a.values[i] + dy[i] * (y - a.y));
            for (x, pixel) in (lo..hi).zip(line) {
                let offset = x as f64 - a.x;
                let value = |i: usize| row_values[i] + dx[i] * offset;
                let depth = value(0) as f32;
                if !depth.is_finite() || depth <= pixel[3] {
                    continue;
                }
                let inv_w = value(1);
                if !inv_w.is_finite() || inv_w <= 0.0 {
                    continue;
                }
                let w = inv_w.recip();
                let (u, v) = (value(2) * w, value(3) * w);
                // Match the shader's 2x2 fragment derivatives. The finite
                // difference of (u/w)/(1/w) uses the neighbor's reciprocal
                // w, which matters at a cutout alpha threshold.
                let footprint = |d: [f64; 5], offset: f64| {
                    let du = d[2] - u * d[1];
                    let dv = d[3] - v * d[1];
                    (du * du + dv * dv) / (value(1) + offset * d[1]).powi(2)
                };
                let gx = if x % 2 == 0 { 1.0 } else { -1.0 };
                let gy = if row % 2 == 0 { 1.0 } else { -1.0 };
                let area = footprint(dx, gx).max(footprint(dy, gy)) * 256.0;
                if let Some(rgb) = material.sample(u as f32, v as f32, area as f32, &self.linear) {
                    let light = (value(4) * w) as f32;
                    let [r, g, b] = rgb.map(|c| {
                        let x = light * c;
                        (x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
                    });
                    *pixel = [r, g, b, depth.min(1.0)];
                }
            }
        }
    }
}

impl Material<'_> {
    fn sample(&self, u: f32, v: f32, area: f32, linear: &[f32; 256]) -> Option<[f32; 3]> {
        // Repeat even for negative UVs. Nearest texel within each level,
        // linear blend between levels, then decode the RGBA8 data as sRGB.
        let x = ((u * 16.0).floor() as i32 & 15) as usize;
        let y = ((v * 16.0).floor() as i32 & 15) as usize;
        let texel = |level: usize| {
            let start = [0, 256, 320, 336, 340][level];
            self.layer[start + (y >> level) * (16 >> level) + (x >> level)]
        };
        if area.is_nan() || area <= 1.0 {
            let [r, g, b, a] = texel(0);
            return (!self.cutout || a >= 128).then(|| [r, g, b].map(|i| linear[i as usize]));
        }
        if area >= 256.0 {
            let [r, g, b, a] = texel(4);
            return (!self.cutout || a >= 128).then(|| [r, g, b].map(|i| linear[i as usize]));
        }
        let lod = area.log2() * 0.5;
        let level = (lod as usize).min(3);
        let t = lod - level as f32;
        let a = texel(level);
        let b = texel(level + 1);
        let blend = |i: usize| f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t;
        if self.cutout && blend(3) < 127.5 {
            return None;
        }
        Some(std::array::from_fn(|i| (blend(i) / 255.0).powf(2.2)))
    }
}

#[cfg(test)]
mod tests;
