use std::sync::OnceLock;

static LINEAR_LUT: OnceLock<[f32; 256]> = OnceLock::new();
static LOG2_LUT: OnceLock<[f32; 257]> = OnceLock::new();
static EXP_NEG_LUT: OnceLock<[f32; 1025]> = OnceLock::new();

const EXP_LUT_MAX: f32 = 8.0;
const EXP_LUT_STEPS: f32 = 1024.0;
const EXP_LUT_SCALE: f32 = EXP_LUT_STEPS / EXP_LUT_MAX;

pub(super) fn linear_lut() -> &'static [f32; 256] {
    LINEAR_LUT.get_or_init(|| std::array::from_fn(|i| (i as f32 / 255.0).powf(2.2)))
}

pub(super) fn log2_lut() -> &'static [f32; 257] {
    LOG2_LUT.get_or_init(|| std::array::from_fn(|i| (1.0 + i as f32 / 256.0).log2()))
}

pub(super) fn exp_neg_lut() -> &'static [f32; 1025] {
    EXP_NEG_LUT.get_or_init(|| {
        std::array::from_fn(|i| (-(i as f32) * (EXP_LUT_MAX / EXP_LUT_STEPS)).exp())
    })
}

#[inline]
fn display_to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

#[inline]
pub(super) fn exp_neg_fast(x: f32, lut: &[f32; 1025]) -> f32 {
    if x <= 0.0 {
        return 1.0;
    }
    if x >= EXP_LUT_MAX {
        return 0.0;
    }
    let scaled = x * EXP_LUT_SCALE;
    let index = (scaled as usize).min(1023);
    let t = scaled - index as f32;
    lut[index] + (lut[index + 1] - lut[index]) * t
}

const SKY_DEPTH_SENTINEL: [u8; 2] = [0, 0];

#[inline]
pub(super) fn encode_quarter_power_depth_rg8(depth: f32) -> [u8; 2] {
    if !depth.is_finite() || depth <= 0.0 {
        return SKY_DEPTH_SENTINEL;
    }
    let q = depth.min(1.0).sqrt().sqrt();
    let u = (q * 65_535.0).round().clamp(1.0, 65_535.0) as u16;
    [(u >> 8) as u8, (u & 0xff) as u8]
}

#[cfg(test)]
#[inline]
pub(super) fn decode_quarter_power_depth_rg8(bytes: [u8; 2]) -> f32 {
    let u = u16::from_be_bytes(bytes);
    if u == 0 {
        return 0.0;
    }
    let q = f32::from(u) / 65_535.0;
    let q2 = q * q;
    q2 * q2
}

const ENCLOSED_FOG_END: f32 = 48.0;

#[derive(Clone, Copy, Debug)]
pub(in crate::terrain_resources::software) struct QuantizedAtmosphere {
    daylight_raw: f32,
    sky_light_floor_raw: f32,
    daylight_q: u8,
    sky_light_floor_q: u8,
    pub(super) sky_srgb: [u8; 3],
    pub(super) fog_srgb: [u8; 3],
    pub(super) fog_density_q: u16,
    pub(super) enclosed_fog: bool,
}

impl PartialEq for QuantizedAtmosphere {
    fn eq(&self, other: &Self) -> bool {
        self.daylight_q == other.daylight_q
            && self.sky_light_floor_q == other.sky_light_floor_q
            && self.sky_srgb == other.sky_srgb
            && self.fog_srgb == other.fog_srgb
            && self.fog_density_q == other.fog_density_q
            && self.enclosed_fog == other.enclosed_fog
    }
}

impl Eq for QuantizedAtmosphere {}

impl Default for QuantizedAtmosphere {
    fn default() -> Self {
        Self::from_raw(1.0, 0.0, [0.46, 0.71, 0.96], [0.68, 0.82, 0.96], 0.0, false)
    }
}

impl QuantizedAtmosphere {
    #[cfg(test)]
    pub(in crate::terrain_resources::software) fn from_daylight(daylight: f32) -> Self {
        Self::from_raw(
            daylight,
            0.0,
            [0.46, 0.71, 0.96],
            [0.68, 0.82, 0.96],
            0.0,
            false,
        )
    }

    pub(in crate::terrain_resources::software) fn from_raw(
        daylight: f32,
        sky_light_floor: f32,
        sky_rgb: [f32; 3],
        fog_rgb: [f32; 3],
        fog_density: f32,
        enclosed_fog: bool,
    ) -> Self {
        let dl = super::super::sanitize_daylight(daylight);
        let floor = super::super::sanitize_daylight(sky_light_floor);
        let density = if fog_density.is_finite() {
            fog_density.clamp(0.0, 0.25)
        } else {
            0.0
        };
        let to_u8 =
            |rgb: [f32; 3]| rgb.map(|c| (super::super::sanitize_daylight(c) * 255.0).round() as u8);
        Self {
            daylight_raw: dl,
            sky_light_floor_raw: floor,
            daylight_q: (dl * 255.0).round() as u8,
            sky_light_floor_q: (floor * 255.0).round() as u8,
            sky_srgb: to_u8(sky_rgb),
            fog_srgb: to_u8(fog_rgb),
            fog_density_q: (density * 100_000.0).round().clamp(0.0, 65_535.0) as u16,
            enclosed_fog,
        }
    }

    pub(in crate::terrain_resources::software) fn set_daylight(&mut self, daylight: f32) {
        let dl = super::super::sanitize_daylight(daylight);
        self.daylight_raw = dl;
        self.daylight_q = (dl * 255.0).round() as u8;
    }

    pub(in crate::terrain_resources::software) fn set_sky_light_floor(&mut self, floor: f32) {
        let value = super::super::sanitize_daylight(floor);
        self.sky_light_floor_raw = value;
        self.sky_light_floor_q = (value * 255.0).round() as u8;
    }

    #[inline]
    pub(super) fn daylight(self) -> f32 {
        self.daylight_raw
    }

    #[inline]
    pub(super) fn sky_light_floor(self) -> f32 {
        self.sky_light_floor_raw
    }

    #[inline]
    pub(in crate::terrain_resources::software) fn fog_density(self) -> f32 {
        f32::from(self.fog_density_q) / 100_000.0
    }

    #[inline]
    pub(in crate::terrain_resources::software) fn enclosed_fog(self) -> bool {
        self.enclosed_fog
    }

    #[inline]
    pub(in crate::terrain_resources::software) fn fog_key(self) -> ([u8; 3], u16, bool) {
        (self.fog_srgb, self.fog_density_q, self.enclosed_fog)
    }

    #[inline]
    pub(super) fn sky_rgba8(self) -> [u8; 4] {
        [self.sky_srgb[0], self.sky_srgb[1], self.sky_srgb[2], 255]
    }

    #[inline]
    pub(super) fn sky_rgb_f32(self) -> [f32; 3] {
        self.sky_srgb.map(|c| f32::from(c) / 255.0)
    }

    #[inline]
    pub(in crate::terrain_resources::software) fn fog_rgb_f32(self) -> [f32; 3] {
        self.fog_srgb.map(|c| f32::from(c) / 255.0)
    }
}

#[inline]
pub(super) fn recover_view_distance(depth: f32, p22: f32, p23: f32) -> f32 {
    let denom = (1.0 - 2.0 * depth) + p22;
    if denom.abs() < 1e-9 || !denom.is_finite() {
        return 0.0;
    }
    (p23 / denom).abs()
}

#[inline]
pub(super) fn apply_fog(
    rgb: [f32; 3],
    depth: f32,
    p22: f32,
    p23: f32,
    fog_density: f32,
    enclosed_fog: bool,
    fog_rgb: [f32; 3],
    exp_lut: &[f32; 1025],
) -> [f32; 3] {
    if depth > 0.0 && (enclosed_fog || fog_density > 0.0) {
        let dist = recover_view_distance(depth, p22, p23);
        let factor = if enclosed_fog {
            (1.0 - dist / ENCLOSED_FOG_END).clamp(0.0, 1.0)
        } else {
            exp_neg_fast(dist * fog_density, exp_lut)
        };
        [
            fog_rgb[0] + (rgb[0] - fog_rgb[0]) * factor,
            fog_rgb[1] + (rgb[1] - fog_rgb[1]) * factor,
            fog_rgb[2] + (rgb[2] - fog_rgb[2]) * factor,
        ]
    } else {
        rgb
    }
}

#[inline]
pub(super) fn encode_rgba8(rgb: [f32; 3], alpha: f32) -> [u8; 4] {
    [
        display_to_u8(rgb[0]),
        display_to_u8(rgb[1]),
        display_to_u8(rgb[2]),
        display_to_u8(alpha),
    ]
}

#[inline]
pub(super) fn apply_fog_and_encode(
    rgb: [f32; 3],
    depth: f32,
    p22: f32,
    p23: f32,
    fog_density: f32,
    enclosed_fog: bool,
    fog_rgb: [f32; 3],
    exp_lut: &[f32; 1025],
) -> [u8; 4] {
    let final_rgb = apply_fog(
        rgb,
        depth,
        p22,
        p23,
        fog_density,
        enclosed_fog,
        fog_rgb,
        exp_lut,
    );
    encode_rgba8(final_rgb, 1.0)
}

pub(super) fn fill_sky_fallback(
    atmosphere: QuantizedAtmosphere,
    out_color: &mut [u8],
    out_opaque_depth: &mut [u8],
) {
    let sky = atmosphere.sky_rgba8();
    for px in out_color.as_chunks_mut::<4>().0 {
        *px = sky;
    }
    out_opaque_depth.fill(0);
}
