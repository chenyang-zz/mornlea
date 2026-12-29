use crate::bridge::ATLAS_LAYER_BYTES;

pub(super) const PIXEL_BYTES: usize = size_of::<[f32; 4]>();
const MIP_STARTS: [usize; 5] = [0, 256, 320, 336, 340];

static LINEAR_LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
static LOG2_LUT: std::sync::OnceLock<[f32; 257]> = std::sync::OnceLock::new();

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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct FogParams {
    pub(super) color: [f32; 3],
    pub(super) density: f32,
    pub(super) start: f32,
    pub(super) end: f32,
    pub(super) enabled: bool,
}

#[derive(Clone, Copy)]
pub(super) enum TriangleShade {
    Textured { layer: u16, cutout: bool },
    Flat { rgb: [f32; 3] },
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
    pub(super) dx: Interpolants,
    pub(super) dy: Interpolants,
    pub(super) shade: TriangleShade,
}

pub(super) fn linear_lut() -> &'static [f32; 256] {
    LINEAR_LUT.get_or_init(|| std::array::from_fn(|i| (i as f32 / 255.0).powf(2.2)))
}

pub(super) fn log2_lut() -> &'static [f32; 257] {
    LOG2_LUT.get_or_init(|| std::array::from_fn(|i| (1.0 + i as f32 / 256.0).log2()))
}

/// Exact `value.floor() as i32` without calling libm `floorf` on baseline x86-64.
#[inline]
pub(super) fn floor_i32(value: f32) -> i32 {
    let truncated = value as i32;
    truncated.saturating_sub(i32::from((truncated as f32) > value))
}

/// Exact `(value.ceil() as usize).min(limit)` without calling libm `ceil`.
#[inline]
pub(super) fn ceil_clamped_usize(value: f64, limit: usize) -> usize {
    if value.is_nan() || value <= 0.0 {
        return 0;
    }
    if value >= limit as f64 {
        return limit;
    }
    let truncated = value as usize;
    truncated + usize::from((truncated as f64) < value)
}

#[inline]
fn linear_interp(linear: &[f32; 256], value: f32) -> f32 {
    let clamped = value.clamp(0.0, 255.0);
    let index = (clamped as usize).min(254);
    let t = clamped - index as f32;
    linear[index] + (linear[index + 1] - linear[index]) * t
}

#[derive(Clone, Copy)]
pub(super) struct BlendedMipArea(f32);

impl BlendedMipArea {
    #[inline]
    pub(super) fn try_new(area: f32) -> Option<Self> {
        (area > 1.0 && area < 256.0).then_some(Self(area))
    }

    #[inline]
    pub(super) fn log2(self, log2_table: &[f32; 257]) -> f32 {
        let bits = self.0.to_bits();
        let exponent = ((bits >> 23) as i32 - 127) as f32;
        let index = ((bits >> 15) & 0xff) as usize;
        let frac = ((bits & 0x7fff) as f32) * (1.0 / 32768.0);
        exponent + log2_table[index] + (log2_table[index + 1] - log2_table[index]) * frac
    }
}

pub(super) struct RasterContext<'a> {
    pub(super) width: usize,
    pub(super) layers: &'a [[u8; ATLAS_LAYER_BYTES]],
    pub(super) linear: &'a [f32; 256],
    pub(super) log2_table: &'a [f32; 257],
    pub(super) fog: FogParams,
}

pub(super) struct Material<'a> {
    pub(super) layer: &'a [[u8; 4]],
    pub(super) cutout: bool,
}

impl Material<'_> {
    #[inline]
    fn sample_mip0(&self, u: f32, v: f32, linear: &[f32; 256]) -> Option<[f32; 3]> {
        let x = (floor_i32(u * 16.0) & 15) as usize;
        let y = (floor_i32(v * 16.0) & 15) as usize;
        let [r, g, b, a] = self.layer[y * 16 + x];
        (!self.cutout || a >= 128)
            .then(|| [linear[r as usize], linear[g as usize], linear[b as usize]])
    }

    #[inline]
    fn sample_mip4(&self, linear: &[f32; 256]) -> Option<[f32; 3]> {
        let [r, g, b, a] = self.layer[340];
        (!self.cutout || a >= 128)
            .then(|| [linear[r as usize], linear[g as usize], linear[b as usize]])
    }

    pub(super) fn sample(
        &self,
        u: f32,
        v: f32,
        area: f32,
        linear: &[f32; 256],
        log2_table: &[f32; 257],
    ) -> Option<[f32; 3]> {
        let Some(blended) = BlendedMipArea::try_new(area) else {
            return if area >= 256.0 {
                self.sample_mip4(linear)
            } else {
                self.sample_mip0(u, v, linear)
            };
        };
        let x = (floor_i32(u * 16.0) & 15) as usize;
        let y = (floor_i32(v * 16.0) & 15) as usize;
        let texel = |level: usize| {
            let start = MIP_STARTS[level];
            self.layer[start + (y >> level) * (16 >> level) + (x >> level)]
        };
        let lod = blended.log2(log2_table) * 0.5;
        let level = (lod as usize).min(3);
        let t = lod - level as f32;
        let a = texel(level);
        let b = texel(level + 1);
        let blend = |i: usize| f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t;
        if self.cutout && blend(3) < 127.5 {
            return None;
        }
        Some(std::array::from_fn(|i| linear_interp(linear, blend(i))))
    }
}

#[inline]
pub(super) fn aces_tone_map(rgb: [f32; 3], light: f32) -> [f32; 3] {
    rgb.map(|c| {
        let x = light * c;
        (x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
    })
}

#[inline]
pub(super) fn apply_fog(rgb: [f32; 3], view_depth: f32, fog: FogParams) -> [f32; 3] {
    if !fog.enabled {
        return rgb;
    }
    let dist = view_depth.max(0.0);
    let exp_fog = if fog.density > 0.0 {
        1.0 - (-fog.density * dist).exp()
    } else {
        0.0
    };
    let lin_fog = if fog.end > fog.start {
        ((dist - fog.start) / (fog.end - fog.start)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let f = exp_fog.max(lin_fog).clamp(0.0, 1.0);
    [
        rgb[0] + (fog.color[0] - rgb[0]) * f,
        rgb[1] + (fog.color[1] - rgb[1]) * f,
        rgb[2] + (fog.color[2] - rgb[2]) * f,
    ]
}

#[inline]
fn shade_pixel(rgb: [f32; 3], light: f32, depth: f32, view_depth: f32, fog: FogParams) -> [f32; 4] {
    let [r, g, b] = apply_fog(aces_tone_map(rgb, light), view_depth, fog);
    [r, g, b, depth.min(1.0)]
}

#[derive(Clone, Copy)]
struct NeighborMipFootprint {
    uv_over_w_delta_sq: f64,
    neighbor_reciprocal_w_sq: f64,
}

impl Interpolants {
    #[inline]
    fn neighbor_mip_footprint(
        self,
        pixel_u: f64,
        pixel_v: f64,
        pixel_inv_w: f64,
        neighbor_sign: f64,
    ) -> NeighborMipFootprint {
        let neighbor_inv_w = pixel_inv_w + neighbor_sign * self.inv_w;
        let u_over_w_delta = self.u_over_w - pixel_u * self.inv_w;
        let v_over_w_delta = self.v_over_w - pixel_v * self.inv_w;
        NeighborMipFootprint {
            uv_over_w_delta_sq: u_over_w_delta * u_over_w_delta + v_over_w_delta * v_over_w_delta,
            neighbor_reciprocal_w_sq: neighbor_inv_w * neighbor_inv_w,
        }
    }
}

impl NeighborMipFootprint {
    #[inline]
    fn has_nonzero_reciprocal_w(self) -> bool {
        self.neighbor_reciprocal_w_sq > 0.0
    }

    #[inline]
    fn within_mip0_texel(self) -> bool {
        self.uv_over_w_delta_sq * 256.0 <= self.neighbor_reciprocal_w_sq
    }

    #[inline]
    fn reaches_mip4(self) -> bool {
        self.uv_over_w_delta_sq >= self.neighbor_reciprocal_w_sq
    }

    #[inline]
    fn texel_footprint_area(self) -> f64 {
        self.uv_over_w_delta_sq / self.neighbor_reciprocal_w_sq
    }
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

pub(super) fn rasterize_strip(
    strip_buf: &mut [[f32; 4]],
    out_chunk: &mut [u8],
    rows: std::ops::Range<usize>,
    bin: &[u32],
    tris: &[PreparedTriangle],
    ctx: &RasterContext<'_>,
) {
    if bin.is_empty() {
        out_chunk.fill(0);
        return;
    }
    let pixels = &mut strip_buf[..(rows.end - rows.start) * ctx.width];
    pixels.fill([0.0; 4]);
    for &idx in bin {
        rasterize_triangle(pixels, rows.clone(), &tris[idx as usize], ctx);
    }
    write_pixels_to_bytes(pixels, out_chunk);
}

fn rasterize_triangle(
    pixels: &mut [[f32; 4]],
    rows: std::ops::Range<usize>,
    tri: &PreparedTriangle,
    ctx: &RasterContext<'_>,
) {
    match tri.shade {
        TriangleShade::Textured { layer, cutout } => {
            rasterize_textured_triangle(pixels, rows, tri, layer, cutout, ctx);
        }
        TriangleShade::Flat { rgb } => {
            rasterize_flat_triangle(pixels, rows, tri, rgb, ctx);
        }
    }
}

fn rasterize_flat_triangle(
    pixels: &mut [[f32; 4]],
    rows: std::ops::Range<usize>,
    tri: &PreparedTriangle,
    rgb: [f32; 3],
    ctx: &RasterContext<'_>,
) {
    let r_lo = (tri.start as usize).max(rows.start);
    let r_hi = (tri.end as usize).min(rows.end);
    let dx_depth = tri.dx.depth;
    let dx_inv_w = tri.dx.inv_w;
    let fog = ctx.fog;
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
        let line = &mut pixels[base + lo..base + hi];
        let dy_step = y - tri.a.y;
        let fx0 = lo as f64 - tri.a.x;
        let mut depth = tri.a.values.depth + tri.dy.depth * dy_step + dx_depth * fx0;
        if !fog.enabled {
            for pixel in line {
                let d = depth as f32;
                depth += dx_depth;
                if d.is_finite() && d > pixel[3] {
                    *pixel = [rgb[0], rgb[1], rgb[2], d.min(1.0)];
                }
            }
        } else {
            let mut inv_w = tri.a.values.inv_w + tri.dy.inv_w * dy_step + dx_inv_w * fx0;
            for pixel in line {
                let d = depth as f32;
                depth += dx_depth;
                let iw = inv_w;
                inv_w += dx_inv_w;
                if !d.is_finite() || d <= pixel[3] || !iw.is_finite() || iw <= 0.0 {
                    continue;
                }
                let fogged = apply_fog(rgb, iw.recip() as f32, fog);
                *pixel = [fogged[0], fogged[1], fogged[2], d.min(1.0)];
            }
        }
    }
}

fn rasterize_textured_triangle(
    pixels: &mut [[f32; 4]],
    rows: std::ops::Range<usize>,
    tri: &PreparedTriangle,
    layer: u16,
    cutout: bool,
    ctx: &RasterContext<'_>,
) {
    let material = Material {
        layer: ctx.layers[layer as usize].as_chunks::<4>().0,
        cutout,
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
        let line = &mut pixels[base + lo..base + hi];
        let row_values = tri.a.values.step(dy, y - tri.a.y);
        let gy = if row % 2 == 0 { 1.0 } else { -1.0 };
        let mut fx = lo as f64 - tri.a.x;
        let mut depth = row_values.depth + dx.depth * fx;
        for (x, pixel) in (lo..hi).zip(line) {
            let d = depth as f32;
            depth += dx.depth;
            if !d.is_finite() || d <= pixel[3] {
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
            let gx = if x % 2 == 0 { 1.0 } else { -1.0 };
            let footprint_x = dx.neighbor_mip_footprint(u, v, inv_w, gx);
            let footprint_y = dy.neighbor_mip_footprint(u, v, inv_w, gy);
            let rgb = if footprint_x.has_nonzero_reciprocal_w()
                && footprint_y.has_nonzero_reciprocal_w()
                && footprint_x.within_mip0_texel()
                && footprint_y.within_mip0_texel()
            {
                material.sample_mip0(u as f32, v as f32, ctx.linear)
            } else if footprint_x.has_nonzero_reciprocal_w()
                && footprint_y.has_nonzero_reciprocal_w()
                && (footprint_x.reaches_mip4() || footprint_y.reaches_mip4())
            {
                material.sample_mip4(ctx.linear)
            } else {
                let area = footprint_x
                    .texel_footprint_area()
                    .max(footprint_y.texel_footprint_area())
                    * 256.0;
                material.sample(u as f32, v as f32, area as f32, ctx.linear, ctx.log2_table)
            };
            if let Some(rgb) = rgb {
                let light = ((row_values.light_over_w + dx.light_over_w * fx) * w) as f32;
                *pixel = shade_pixel(rgb, light, d, w as f32, ctx.fog);
            }
            fx += 1.0;
        }
    }
}
