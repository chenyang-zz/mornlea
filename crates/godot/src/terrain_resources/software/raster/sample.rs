use super::scanline::Interpolants;

const MIP_STARTS: [usize; 5] = [0, 256, 320, 336, 340];

/// Exact `value.floor() as i32` without calling libm `floorf`.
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

pub(super) struct Material<'a> {
    pub(super) layer: &'a [[u8; 4]],
    pub(super) cutout: bool,
}

impl Material<'_> {
    #[inline]
    pub(super) fn sample_mip0(&self, u: f32, v: f32, linear: &[f32; 256]) -> Option<[f32; 3]> {
        let x = (floor_i32(u * 16.0) & 15) as usize;
        let y = (floor_i32(v * 16.0) & 15) as usize;
        let [r, g, b, a] = self.layer[y * 16 + x];
        (!self.cutout || a >= 128)
            .then(|| [linear[r as usize], linear[g as usize], linear[b as usize]])
    }

    #[inline]
    pub(super) fn sample_mip0_rgba(&self, u: f32, v: f32, linear: &[f32; 256]) -> ([f32; 3], f32) {
        let x = (floor_i32(u * 16.0) & 15) as usize;
        let y = (floor_i32(v * 16.0) & 15) as usize;
        let [r, g, b, a] = self.layer[y * 16 + x];
        (
            [linear[r as usize], linear[g as usize], linear[b as usize]],
            f32::from(a) / 255.0,
        )
    }

    #[inline]
    pub(super) fn mip0_alpha_opaque(&self, u: f32, v: f32) -> bool {
        let x = (floor_i32(u * 16.0) & 15) as usize;
        let y = (floor_i32(v * 16.0) & 15) as usize;
        self.layer[y * 16 + x][3] >= 128
    }

    pub(super) fn sample(
        &self,
        u: f32,
        v: f32,
        area: f32,
        linear: &[f32; 256],
        log2_table: &[f32; 257],
    ) -> Option<[f32; 3]> {
        if self.cutout && !self.mip0_alpha_opaque(u, v) {
            return None;
        }
        let Some(blended) = BlendedMipArea::try_new(area) else {
            return if area >= 256.0 {
                let [r, g, b, _] = self.layer[340];
                Some([linear[r as usize], linear[g as usize], linear[b as usize]])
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
        Some(std::array::from_fn(|i| linear_interp(linear, blend(i))))
    }
}

#[inline]
pub(super) fn tone_map(rgb: [f32; 3], light: f32) -> [f32; 3] {
    rgb.map(|c| {
        let x = light * c;
        (x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
    })
}

#[inline]
pub(super) fn analytic_texel_area_sq(
    dx: Interpolants,
    dy: Interpolants,
    u: f64,
    v: f64,
    w: f64,
) -> f64 {
    let du_dx = (dx.u_over_w - u * dx.inv_w) * w;
    let dv_dx = (dx.v_over_w - v * dx.inv_w) * w;
    let du_dy = (dy.u_over_w - u * dy.inv_w) * w;
    let dv_dy = (dy.v_over_w - v * dy.inv_w) * w;
    let sx = du_dx * du_dx + dv_dx * dv_dx;
    let sy = du_dy * du_dy + dv_dy * dv_dy;
    sx.max(sy) * 256.0
}
