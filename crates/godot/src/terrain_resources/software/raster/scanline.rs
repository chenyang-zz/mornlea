use crate::bridge::ATLAS_LAYER_BYTES;

use super::color::{
    QuantizedAtmosphere, apply_fog, apply_fog_and_encode, encode_quarter_power_depth_rg8,
    encode_rgba8,
};
use super::sample::{Material, analytic_texel_area_sq, ceil_clamped_usize, tone_map};

#[derive(Clone, Copy)]
pub(super) struct Interpolants {
    pub(super) depth: f64,
    pub(super) inv_w: f64,
    pub(super) u_over_w: f64,
    pub(super) v_over_w: f64,
    pub(super) light_over_w: f64,
}

impl Interpolants {
    fn sub(self, other: Self) -> Self {
        Self {
            depth: self.depth - other.depth,
            inv_w: self.inv_w - other.inv_w,
            u_over_w: self.u_over_w - other.u_over_w,
            v_over_w: self.v_over_w - other.v_over_w,
            light_over_w: self.light_over_w - other.light_over_w,
        }
    }

    pub(super) fn step(self, delta: Self, distance: f64) -> Self {
        Self {
            depth: self.depth + delta.depth * distance,
            inv_w: self.inv_w + delta.inv_w * distance,
            u_over_w: self.u_over_w + delta.u_over_w * distance,
            v_over_w: self.v_over_w + delta.v_over_w * distance,
            light_over_w: self.light_over_w + delta.light_over_w * distance,
        }
    }

    pub(super) fn plane_gradients(a: &Screen, b: &Screen, c: &Screen, area: f64) -> (Self, Self) {
        let inv_area = area.recip();
        let (bx, by) = (b.x - a.x, b.y - a.y);
        let (cx, cy) = (c.x - a.x, c.y - a.y);
        let db = b.values.sub(a.values);
        let dc = c.values.sub(a.values);
        let dx = Self {
            depth: (db.depth * cy - dc.depth * by) * inv_area,
            inv_w: (db.inv_w * cy - dc.inv_w * by) * inv_area,
            u_over_w: (db.u_over_w * cy - dc.u_over_w * by) * inv_area,
            v_over_w: (db.v_over_w * cy - dc.v_over_w * by) * inv_area,
            light_over_w: (db.light_over_w * cy - dc.light_over_w * by) * inv_area,
        };
        let dy = Self {
            depth: (dc.depth * bx - db.depth * cx) * inv_area,
            inv_w: (dc.inv_w * bx - db.inv_w * cx) * inv_area,
            u_over_w: (dc.u_over_w * bx - db.u_over_w * cx) * inv_area,
            v_over_w: (dc.v_over_w * bx - db.v_over_w * cx) * inv_area,
            light_over_w: (dc.light_over_w * bx - db.light_over_w * cx) * inv_area,
        };
        (dx, dy)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Screen {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) values: Interpolants,
}

pub(super) struct PreparedTriangle {
    pub(super) a: Screen,
    pub(super) b_x: f64,
    pub(super) b_y: f64,
    pub(super) ac_slope: f64,
    pub(super) ab_slope: f64,
    pub(super) bc_slope: f64,
    pub(super) start: u32,
    pub(super) end: u32,
    pub(super) min_depth: f32,
    pub(super) max_depth: f32,
    pub(super) dx: Interpolants,
    pub(super) dy: Interpolants,
    pub(super) layer: u16,
    pub(super) cutout: bool,
}

pub(super) struct FlatTriangle {
    pub(super) a_x: f64,
    pub(super) a_y: f64,
    pub(super) a_depth: f64,
    pub(super) b_x: f64,
    pub(super) b_y: f64,
    pub(super) ac_slope: f64,
    pub(super) ab_slope: f64,
    pub(super) bc_slope: f64,
    pub(super) dx_depth: f64,
    pub(super) dy_depth: f64,
    pub(super) start: u32,
    pub(super) end: u32,
    pub(super) min_depth: f32,
    pub(super) max_depth: f32,
    pub(super) rgb: [f32; 3],
}

pub(super) struct RasterContext<'a> {
    pub(super) width: usize,
    pub(super) layers: &'a [[u8; ATLAS_LAYER_BYTES]],
    pub(super) linear: &'a [f32; 256],
    pub(super) log2_table: &'a [f32; 257],
    pub(super) exp_lut: &'a [f32; 1025],
    pub(super) p22: f32,
    pub(super) p23: f32,
    pub(super) atmosphere: QuantizedAtmosphere,
}

#[derive(Default)]
pub(super) struct StripScratch {
    pub(super) opaque_rgb: Vec<[f32; 3]>,
    pub(super) opaque_depth: Vec<f32>,
    pub(super) water_rgb: Vec<[f32; 3]>,
    pub(super) water_alpha: Vec<f32>,
    pub(super) water_depth: Vec<f32>,
    pub(super) color_out: Vec<u8>,
    pub(super) depth_out: Vec<u8>,
    pub(super) water_color_out: Vec<u8>,
}

impl StripScratch {
    pub(super) fn prepare(&mut self, pixels: usize, has_water: bool) {
        self.opaque_rgb.resize(pixels, [0.0; 3]);
        self.opaque_depth.resize(pixels, 0.0);
        self.opaque_depth.fill(0.0);
        if has_water {
            self.water_rgb.resize(pixels, [0.0; 3]);
            self.water_alpha.resize(pixels, 0.0);
            self.water_depth.resize(pixels, 0.0);
            self.water_depth.fill(0.0);
            self.water_color_out.resize(pixels * 4, 0);
        }
        self.color_out.resize(pixels * 4, 0);
        self.depth_out.resize(pixels * 4, 0);
    }
}

pub(super) fn rasterize_strip_buffers(
    scratch: &mut StripScratch,
    rows: std::ops::Range<usize>,
    bin: &[u32],
    far_bin: &[u32],
    water_bin: &[u32],
    tris: &[PreparedTriangle],
    far_tris: &[FlatTriangle],
    water_tris: &[PreparedTriangle],
    ctx: &RasterContext<'_>,
) {
    let pixels = (rows.end - rows.start) * ctx.width;
    let has_water = !water_bin.is_empty();
    scratch.prepare(pixels, has_water);
    for &idx in bin {
        rasterize_opaque_tri(
            &mut scratch.opaque_rgb,
            &mut scratch.opaque_depth,
            rows.clone(),
            &tris[idx as usize],
            ctx,
        );
    }
    for &idx in far_bin {
        rasterize_flat_tri(
            &mut scratch.opaque_rgb,
            &mut scratch.opaque_depth,
            rows.clone(),
            &far_tris[idx as usize],
            ctx.width,
        );
    }
    if has_water {
        for &idx in water_bin {
            rasterize_water_tri(scratch, rows.clone(), &water_tris[idx as usize], ctx);
        }
    }

    let sky_rgba = ctx.atmosphere.sky_rgba8();
    let sky_rgb = ctx.atmosphere.sky_rgb_f32();
    let fog_rgb = ctx.atmosphere.fog_rgb_f32();
    let fog_density = ctx.atmosphere.fog_density();
    let enclosed_fog = ctx.atmosphere.enclosed_fog;
    let color_chunks = scratch.color_out.as_chunks_mut::<4>().0;
    let depth_chunks = scratch.depth_out.as_chunks_mut::<4>().0;
    let water_chunks = if has_water {
        scratch.water_color_out.as_chunks_mut::<4>().0
    } else {
        &mut [][..]
    };
    for i in 0..pixels {
        let opaque_depth = scratch.opaque_depth[i];
        let od = encode_quarter_power_depth_rg8(opaque_depth);
        let water_depth = if has_water {
            scratch.water_depth[i]
        } else {
            0.0
        };
        if water_depth > opaque_depth {
            let bg = if opaque_depth > 0.0 {
                apply_fog(
                    scratch.opaque_rgb[i],
                    opaque_depth,
                    ctx.p22,
                    ctx.p23,
                    fog_density,
                    enclosed_fog,
                    fog_rgb,
                    ctx.exp_lut,
                )
            } else {
                sky_rgb
            };
            let wc = apply_fog(
                scratch.water_rgb[i],
                water_depth,
                ctx.p22,
                ctx.p23,
                fog_density,
                enclosed_fog,
                fog_rgb,
                ctx.exp_lut,
            );
            let a = scratch.water_alpha[i];
            let blended = [
                wc[0] * a + bg[0] * (1.0 - a),
                wc[1] * a + bg[1] * (1.0 - a),
                wc[2] * a + bg[2] * (1.0 - a),
            ];
            color_chunks[i] = encode_rgba8(blended, 1.0);
            water_chunks[i] = encode_rgba8(wc, a);
            let wd = encode_quarter_power_depth_rg8(water_depth);
            depth_chunks[i] = [od[0], od[1], wd[0], wd[1]];
        } else {
            color_chunks[i] = if opaque_depth > 0.0 {
                apply_fog_and_encode(
                    scratch.opaque_rgb[i],
                    opaque_depth,
                    ctx.p22,
                    ctx.p23,
                    fog_density,
                    enclosed_fog,
                    fog_rgb,
                    ctx.exp_lut,
                )
            } else {
                sky_rgba
            };
            depth_chunks[i] = [od[0], od[1], 0, 0];
            if has_water {
                water_chunks[i] = [0, 0, 0, 0];
            }
        }
    }
}

#[cfg(test)]
pub(super) fn rasterize_strip_linear(
    out_pixels: &mut [[f32; 4]],
    rows: std::ops::Range<usize>,
    bin: &[u32],
    far_bin: &[u32],
    tris: &[PreparedTriangle],
    far_tris: &[FlatTriangle],
    ctx: &RasterContext<'_>,
) {
    let pixels = (rows.end - rows.start) * ctx.width;
    let mut rgb = vec![[0.0; 3]; pixels];
    let mut depth = vec![0.0; pixels];
    for &idx in bin {
        rasterize_opaque_tri(&mut rgb, &mut depth, rows.clone(), &tris[idx as usize], ctx);
    }
    for &idx in far_bin {
        rasterize_flat_tri(
            &mut rgb,
            &mut depth,
            rows.clone(),
            &far_tris[idx as usize],
            ctx.width,
        );
    }
    for i in 0..pixels {
        out_pixels[i] = [rgb[i][0], rgb[i][1], rgb[i][2], depth[i]];
    }
}

fn rasterize_opaque_tri(
    rgb_buf: &mut [[f32; 3]],
    depth_buf: &mut [f32],
    rows: std::ops::Range<usize>,
    tri: &PreparedTriangle,
    ctx: &RasterContext<'_>,
) {
    let material = Material {
        layer: ctx.layers[tri.layer as usize].as_chunks::<4>().0,
        cutout: tri.cutout,
    };
    let r_lo = (tri.start as usize).max(rows.start);
    let r_hi = (tri.end as usize).min(rows.end);
    let dx = tri.dx;
    let dy = tri.dy;
    for row in r_lo..r_hi {
        let y = row as f64;
        let left = ceil_clamped_usize(tri.a.x + (y - tri.a.y) * tri.ac_slope, ctx.width);
        let right = if y < tri.b_y {
            ceil_clamped_usize(tri.a.x + (y - tri.a.y) * tri.ab_slope, ctx.width)
        } else {
            ceil_clamped_usize(tri.b_x + (y - tri.b_y) * tri.bc_slope, ctx.width)
        };
        let (lo, hi) = (left.min(right), left.max(right));
        if lo >= hi {
            continue;
        }
        let base = (row - rows.start) * ctx.width;
        let row_values = tri.a.values.step(dy, y - tri.a.y);
        let mut fx = lo as f64 - tri.a.x;
        let mut depth = row_values.depth + dx.depth * fx;
        for x in lo..hi {
            let idx = base + x;
            let raw_d = depth as f32;
            depth += dx.depth;
            if !raw_d.is_finite() {
                fx += 1.0;
                continue;
            }
            let d = raw_d.clamp(tri.min_depth, tri.max_depth);
            if d <= depth_buf[idx] {
                fx += 1.0;
                continue;
            }
            let inv_w = row_values.inv_w + dx.inv_w * fx;
            if !inv_w.is_finite() || inv_w <= 0.0 {
                fx += 1.0;
                continue;
            }
            let w = inv_w.recip();
            let u = (row_values.u_over_w + dx.u_over_w * fx) * w;
            let v = (row_values.v_over_w + dx.v_over_w * fx) * w;
            let area = analytic_texel_area_sq(dx, dy, u, v, w);
            let rgb = if area <= 1.0 {
                material.sample_mip0(u as f32, v as f32, ctx.linear)
            } else {
                material.sample(u as f32, v as f32, area as f32, ctx.linear, ctx.log2_table)
            };
            if let Some(rgb) = rgb {
                let light = ((row_values.light_over_w + dx.light_over_w * fx) * w) as f32;
                rgb_buf[idx] = tone_map(rgb, light);
                depth_buf[idx] = d;
            }
            fx += 1.0;
        }
    }
}

fn rasterize_water_tri(
    scratch: &mut StripScratch,
    rows: std::ops::Range<usize>,
    tri: &PreparedTriangle,
    ctx: &RasterContext<'_>,
) {
    let material = Material {
        layer: ctx.layers[tri.layer as usize].as_chunks::<4>().0,
        cutout: false,
    };
    let r_lo = (tri.start as usize).max(rows.start);
    let r_hi = (tri.end as usize).min(rows.end);
    let dx = tri.dx;
    let dy = tri.dy;
    for row in r_lo..r_hi {
        let y = row as f64;
        let left = ceil_clamped_usize(tri.a.x + (y - tri.a.y) * tri.ac_slope, ctx.width);
        let right = if y < tri.b_y {
            ceil_clamped_usize(tri.a.x + (y - tri.a.y) * tri.ab_slope, ctx.width)
        } else {
            ceil_clamped_usize(tri.b_x + (y - tri.b_y) * tri.bc_slope, ctx.width)
        };
        let (lo, hi) = (left.min(right), left.max(right));
        if lo >= hi {
            continue;
        }
        let base = (row - rows.start) * ctx.width;
        let row_values = tri.a.values.step(dy, y - tri.a.y);
        let mut fx = lo as f64 - tri.a.x;
        let mut depth = row_values.depth + dx.depth * fx;
        for x in lo..hi {
            let idx = base + x;
            let raw_d = depth as f32;
            depth += dx.depth;
            if !raw_d.is_finite() {
                fx += 1.0;
                continue;
            }
            let d = raw_d.clamp(tri.min_depth, tri.max_depth);
            if d <= scratch.opaque_depth[idx] || d <= scratch.water_depth[idx] {
                fx += 1.0;
                continue;
            }
            let inv_w = row_values.inv_w + dx.inv_w * fx;
            if !inv_w.is_finite() || inv_w <= 0.0 {
                fx += 1.0;
                continue;
            }
            let w = inv_w.recip();
            let u = (row_values.u_over_w + dx.u_over_w * fx) * w;
            let v = (row_values.v_over_w + dx.v_over_w * fx) * w;
            let (rgb, alpha) = material.sample_mip0_rgba(u as f32, v as f32, ctx.linear);
            let light = ((row_values.light_over_w + dx.light_over_w * fx) * w) as f32;
            scratch.water_rgb[idx] = tone_map(rgb, light);
            scratch.water_alpha[idx] = alpha;
            scratch.water_depth[idx] = d;
            fx += 1.0;
        }
    }
}

fn rasterize_flat_tri(
    rgb_buf: &mut [[f32; 3]],
    depth_buf: &mut [f32],
    rows: std::ops::Range<usize>,
    tri: &FlatTriangle,
    width: usize,
) {
    let r_lo = (tri.start as usize).max(rows.start);
    let r_hi = (tri.end as usize).min(rows.end);
    for row in r_lo..r_hi {
        let y = row as f64;
        let left = ceil_clamped_usize(tri.a_x + (y - tri.a_y) * tri.ac_slope, width);
        let right = if y < tri.b_y {
            ceil_clamped_usize(tri.a_x + (y - tri.a_y) * tri.ab_slope, width)
        } else {
            ceil_clamped_usize(tri.b_x + (y - tri.b_y) * tri.bc_slope, width)
        };
        let (lo, hi) = (left.min(right), left.max(right));
        if lo >= hi {
            continue;
        }
        let base = (row - rows.start) * width;
        let mut depth =
            tri.a_depth + tri.dy_depth * (y - tri.a_y) + tri.dx_depth * (lo as f64 - tri.a_x);
        for x in lo..hi {
            let idx = base + x;
            let raw_d = depth as f32;
            depth += tri.dx_depth;
            if raw_d.is_finite() {
                let d = raw_d.clamp(tri.min_depth, tri.max_depth);
                if d > depth_buf[idx] {
                    rgb_buf[idx] = tri.rgb;
                    depth_buf[idx] = d;
                }
            }
        }
    }
}
