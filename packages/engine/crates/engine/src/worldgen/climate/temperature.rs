//! Temperature variation is independent of the world seed.
use std::sync::OnceLock;

struct Simplex([u8; 256]);

impl Simplex {
    fn new(seed: u64) -> Self {
        Self::shuffle(&mut (seed ^ 0x5deece66d))
    }

    fn shuffle(state: &mut u64) -> Self {
        let mut next = || {
            *state = state.wrapping_mul(0x5deece66d).wrapping_add(11) & ((1 << 48) - 1);
            (*state >> 17) as u32
        };
        // Three double draws precede the permutation even with zero offsets.
        for _ in 0..6 {
            next();
        }
        let mut perm = std::array::from_fn(|i| i as u8);
        for i in 0..256 {
            let bound = (256 - i) as u32;
            let offset = loop {
                let n = next();
                if bound.is_power_of_two() {
                    break ((u64::from(n) * u64::from(bound)) >> 31) as usize;
                }
                if n - n % bound + bound <= 1 << 31 {
                    break (n % bound) as usize;
                }
            };
            perm.swap(i, i + offset);
        }
        Self(perm)
    }

    fn sample(&self, x: f64, z: f64) -> f32 {
        let f = (3.0_f64.sqrt() - 1.) / 2.;
        let g = (3. - 3.0_f64.sqrt()) / 6.;
        let skew = (x + z) * f;
        let [i, j] = [x, z].map(|v| (v + skew).floor() as i32);
        let unskew = f64::from(i.wrapping_add(j)) * g;
        let dx = x - (f64::from(i) - unskew);
        let dz = z - (f64::from(j) - unskew);
        let corner = |a: i32, b: i32| {
            let p = i + a + i32::from(self.0[((j + b) & 255) as usize]);
            let index = self.0[(p & 255) as usize] % 12;
            let shift = f64::from(a + b) * g;
            let x = dx - f64::from(a) + shift;
            let z = dz - f64::from(b) + shift;
            let t = (0.5 - x * x - z * z).max(0.);
            let gx = if index & 1 == 0 { x } else { -x };
            let gz = if index & 2 == 0 { z } else { -z };
            let dot = match index {
                0..=3 => gx + gz,
                4..=7 => gx,
                _ if index & 1 == 0 => z,
                _ => -z,
            };
            (t * t) * (t * t) * dot
        };
        let middle = if dx > dz { corner(1, 0) } else { corner(0, 1) };
        (70. * (corner(0, 0) + middle + corner(1, 1))) as f32
    }
}

pub(super) fn altitude([x, y, z]: [i32; 3]) -> f32 {
    const START: i32 = 63 + 17;
    if y <= START {
        return 0.;
    }
    static HEIGHT: OnceLock<Simplex> = OnceLock::new();
    let variation = HEIGHT
        .get_or_init(|| Simplex::new(1234))
        .sample(f64::from(x as f32 / 8.), f64::from(z as f32 / 8.))
        * 8.;
    (variation + y as f32 - START as f32) * 0.05 / 40.
}

pub(super) fn ocean_thaw([x, _, z]: [i32; 3]) -> bool {
    static FROZEN: OnceLock<[Simplex; 3]> = OnceLock::new();
    static PATCHES: OnceLock<Simplex> = OnceLock::new();
    let layers = FROZEN.get_or_init(|| {
        let mut state = 3456 ^ 0x5deece66d;
        std::array::from_fn(|_| Simplex::shuffle(&mut state))
    });
    let patches = PATCHES.get_or_init(|| Simplex::new(2345));
    let x = f64::from(x);
    let z = f64::from(z);
    let mut ocean = 0.;
    for (layer, scale) in layers.iter().zip([1., 2., 4.]) {
        ocean += layer.sample(x * 0.05 / scale, z * 0.05 / scale) * (scale as f32 / 7.);
    }
    f64::from(ocean * 7.) + f64::from(patches.sample(x * 0.2, z * 0.2)) < 0.3
        && patches.sample(x * 0.09, z * 0.09) < 0.8
}
