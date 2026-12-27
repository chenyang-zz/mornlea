use super::*;

pub(super) fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

pub(super) fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + t * (b - a)
}

pub(super) fn grad2(h: u8, x: f64, y: f64) -> f64 {
    match h & 3 {
        0 => x + y,
        1 => -x + y,
        2 => x - y,
        _ => -x - y,
    }
}

pub(super) fn grad3(h: u8, x: f64, y: f64, z: f64) -> f64 {
    let h = h & 15;
    let u = if h < 8 { x } else { y };
    let v = if h < 4 {
        y
    } else if h == 12 || h == 14 {
        x
    } else {
        z
    };
    let first = if h & 1 == 0 { u } else { -u };
    let second = if h & 2 == 0 { v } else { -v };
    first + second
}

#[inline]
pub(super) fn trilerp(corners: [f64; 8], tx: f64, ty: f64, tz: f64) -> f64 {
    let x00 = lerp(corners[0], corners[1], tx);
    let x10 = lerp(corners[2], corners[3], tx);
    let x01 = lerp(corners[4], corners[5], tx);
    let x11 = lerp(corners[6], corners[7], tx);
    let y0 = lerp(x00, x10, ty);
    let y1 = lerp(x01, x11, ty);
    lerp(y0, y1, tz)
}

impl WorldgenParams {
    pub(super) fn noise_at(&self, x: f64, z: f64) -> f64 {
        let fx = x.floor();
        let fz = z.floor();
        let xi = ((fx as i64) & 255) as usize;
        let zi = ((fz as i64) & 255) as usize;
        let xf = x - fx;
        let zf = z - fz;
        let u = fade(xf);
        let v = fade(zf);

        let perm = &self.perm;
        let aa = perm[perm[xi] as usize + zi];
        let ab = perm[perm[xi] as usize + zi + 1];
        let ba = perm[perm[xi + 1] as usize + zi];
        let bb = perm[perm[xi + 1] as usize + zi + 1];

        let x1 = lerp(grad2(aa, xf, zf), grad2(ba, xf - 1.0, zf), u);
        let x2 = lerp(grad2(ab, xf, zf - 1.0), grad2(bb, xf - 1.0, zf - 1.0), u);
        lerp(x1, x2, v)
    }

    pub(super) fn noise3_at(&self, x: f64, y: f64, z: f64) -> f64 {
        let fx = x.floor();
        let fy = y.floor();
        let fz = z.floor();
        let xi = ((fx as i64) & 255) as usize;
        let yi = ((fy as i64) & 255) as usize;
        let zi = ((fz as i64) & 255) as usize;
        let xf = x - fx;
        let yf = y - fy;
        let zf = z - fz;
        let u = fade(xf);
        let v = fade(yf);
        let w = fade(zf);

        let perm = &self.perm;
        let a = perm[xi] as usize + yi;
        let aa = perm[a] as usize + zi;
        let ab = perm[a + 1] as usize + zi;
        let b = perm[xi + 1] as usize + yi;
        let ba = perm[b] as usize + zi;
        let bb = perm[b + 1] as usize + zi;

        let corners = [
            grad3(perm[aa], xf, yf, zf),
            grad3(perm[ba], xf - 1.0, yf, zf),
            grad3(perm[ab], xf, yf - 1.0, zf),
            grad3(perm[bb], xf - 1.0, yf - 1.0, zf),
            grad3(perm[aa + 1], xf, yf, zf - 1.0),
            grad3(perm[ba + 1], xf - 1.0, yf, zf - 1.0),
            grad3(perm[ab + 1], xf, yf - 1.0, zf - 1.0),
            grad3(perm[bb + 1], xf - 1.0, yf - 1.0, zf - 1.0),
        ];
        trilerp(corners, u, v, w)
    }

    pub(super) fn fbm(&self, x: f64, z: f64) -> f64 {
        let mut sum = 0.0f64;
        let mut norm = 0.0f64;
        let mut amp = 1.0f64;
        let mut freq = 1.0f64;
        for _ in 0..OCTAVES {
            sum += self.noise_at(x * freq, z * freq) * amp;
            norm += amp;
            freq *= LACUNARITY;
            amp *= GAIN;
        }
        sum / norm
    }
}
