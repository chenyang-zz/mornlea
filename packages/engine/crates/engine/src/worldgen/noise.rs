use super::*;

/// Perlin 六次插值曲线 6t⁵−15t⁴+10t³,与 Go `fade` 逐条一致。
pub(super) fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

pub(super) fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + t * (b - a)
}

/// 从哈希低两位取 2D 梯度方向并与偏移做点积,与 Go `grad2` 一致。
pub(super) fn grad2(h: u8, x: f64, y: f64) -> f64 {
    match h & 3 {
        0 => x + y,
        1 => -x + y,
        2 => x - y,
        _ => -x - y,
    }
}

impl WorldgenParams {
    /// 2D Perlin 噪声,大致落在 [−1,1];运算顺序逐条镜像 Go `perlin.at`。
    pub(super) fn noise_at(&self, x: f64, z: f64) -> f64 {
        let fx = x.floor();
        let fz = z.floor();
        // Go 侧为 `int(fx) & 255`:floor 后的 f64 截断为 64 位整数再取低 8 位;
        // 输入范围内截断不饱和,两侧结果一致。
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

    /// 分形布朗运动,倍频叠加顺序与 Go `fbm` 一致(sum/norm 的除法最后执行)。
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
