//! Seeded horizontal climate fields. Each octave has two independently
//! permuted gradients. Frequencies use f64 and interpolation uses f32.

type Seed = [u64; 2];

// MD5 of each namespaced field and octave name, read as big-endian words.
// These fixed keys keep string allocation and hashing out of world generation.
const OFFSET: Seed = [0x080518cf6af25384, 0x3f3dfb40a54febd5];
const TEMPERATURE: Seed = [0x5c7e6b29735f0d7f, 0xf7d86f1bbc734988];
const VEGETATION: Seed = [0x81bb4d22e8dc168e, 0xf1c8b4bea16303cd];
const CONTINENTALNESS: Seed = [0x83886c9d0ae3a662, 0xafa638a61b42e8ad];
const EROSION: Seed = [0xd02491e6058f6fd8, 0x4792512c94c17a80];
const RIDGE: Seed = [0xefc8ef4d36102b34, 0x1beeeb324a0f24ea];
const OCTAVES: [Seed; 10] = [
    [0x36d326eed40efeb2, 0x5be9ce18223c636a],
    [0x082fe255f8be6631, 0x4e96119e22dedc81],
    [0x0ef68ec68504005e, 0x48b6bf93a2789640],
    [0xf11268128982754f, 0x257a1d670430b0aa],
    [0xe51c98ce7d1de664, 0x5f9478a733040c45],
    [0x6d7b49e7e429850a, 0x2e3063c622a24777],
    [0xbd90d5377ba1b762, 0xc07317d419a7548d],
    [0x53d39c6752dac858, 0xbcd1c5a80ab65b3e],
    [0xb4a24d7a84e7677b, 0x023ff9668e89b5c4],
    [0xdffa22b534c5f608, 0xb9b67517d3665ca9],
];

struct Random(Seed);

impl Random {
    fn new(seed: i64) -> Self {
        let lo = seed as u64 ^ 0x6a09_e667_f3bc_c909;
        Self([lo, lo.wrapping_add(0x9e37_79b9_7f4a_7c15)].map(|mut n| {
            n = (n ^ (n >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            n = (n ^ (n >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            n ^ (n >> 31)
        }))
    }

    fn keyed(seed: Seed, key: Seed) -> Self {
        let words = [seed[0] ^ key[0], seed[1] ^ key[1]];
        Self(if words == [0, 0] {
            [0x9e37_79b9_7f4a_7c15, 0x6a09_e667_f3bc_c909]
        } else {
            words
        })
    }

    fn next(&mut self) -> u64 {
        let [a, b] = self.0;
        let t = a ^ b;
        self.0 = [a.rotate_left(49) ^ t ^ (t << 21), t.rotate_left(28)];
        a.wrapping_add(b).rotate_left(17).wrapping_add(a)
    }

    fn pair(&mut self) -> Seed {
        [self.next(), self.next()]
    }

    fn index(&mut self, bound: u32) -> usize {
        loop {
            let n = u64::from(self.next() as u32) * u64::from(bound);
            if n as u32 >= bound.wrapping_neg() % bound {
                return (n >> 32) as usize;
            }
        }
    }
}

// Index by the low four hash bits. The last four entries repeat directions
// from the first twelve in the order required by the seeded noise.
const GRADIENTS: [[f32; 3]; 16] = [
    [1., 1., 0.],
    [-1., 1., 0.],
    [1., -1., 0.],
    [-1., -1., 0.],
    [1., 0., 1.],
    [-1., 0., 1.],
    [1., 0., -1.],
    [-1., 0., -1.],
    [0., 1., 1.],
    [0., -1., 1.],
    [0., 1., -1.],
    [0., -1., -1.],
    [1., 1., 0.],
    [0., -1., 1.],
    [-1., 1., 0.],
    [0., -1., -1.],
];

struct Perlin {
    offsets: [f64; 3],
    perm: [u8; 256],
}

impl Perlin {
    fn new(mut random: Random) -> Self {
        let offsets = std::array::from_fn(|_| (random.next() >> 11) as f64 / (1u64 << 45) as f64);
        let mut perm = std::array::from_fn(|i| i as u8);
        for i in 0..256 {
            perm.swap(i, i + random.index(256 - i as u32));
        }
        Self { offsets, perm }
    }

    fn sample(&self, point: [f64; 3]) -> f32 {
        let shifted: [f64; 3] = std::array::from_fn(|i| {
            let x = point[i];
            x - (x / 33_554_432.0 + 0.5).floor() * 33_554_432.0 + self.offsets[i]
        });
        let [ix, iy, iz] = shifted.map(|x| x.floor() as i32);
        let [x, y, z] = shifted.map(|x| (x - x.floor()) as f32);
        let [u, v, w] = [x, y, z].map(|t| t * t * t * (t * (t * 6.0 - 15.0) + 10.0));
        let hash = |n: i32| i32::from(self.perm[(n & 255) as usize]);
        let corner = |a: i32, b: i32, c: i32| {
            let g = hash(hash(hash(ix + a) + iy + b) + iz + c) & 15;
            let (dx, dy, dz) = (x - a as f32, y - b as f32, z - c as f32);
            let [gx, gy, gz] = GRADIENTS[g as usize];
            gx * dx + gy * dy + gz * dz
        };
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let row = |b, c| mix(corner(0, b, c), corner(1, b, c), u);
        let plane = |c| mix(row(0, c), row(1, c), v);
        mix(plane(0), plane(1), w)
    }
}

struct Octave {
    frequency: f64,
    amplitude: f32,
    pair: [Perlin; 2],
}

struct Field<const N: usize>([Octave; N]);

impl<const N: usize> Field<N> {
    fn new(root: Seed, name: Seed, base: i32, count: i32, weights: [f64; N]) -> Self {
        let mut source = Random::keyed(root, name);
        let seeds = [source.pair(), source.pair()];
        let amplitude =
            (5.0 / 6.0) / (1.0 + 1.0 / weights.len() as f64) / (1.0 - 2.0f64.powi(-count));
        Self(std::array::from_fn(|i| {
            let weight = weights[i];
            let exponent = base + i as i32;
            let key = OCTAVES[(10 + exponent) as usize];
            Octave {
                frequency: 2.0f64.powi(exponent),
                amplitude: (amplitude * weight * 2.0f64.powi(-(i as i32))) as f32,
                pair: seeds.map(|seed| Perlin::new(Random::keyed(seed, key))),
            }
        }))
    }

    fn sample(&self, xyz: [f64; 3]) -> f32 {
        let mut value = 0.0;
        for o in &self.0 {
            if o.amplitude == 0.0 {
                continue;
            }
            let second = o.frequency * 1.018_126_888_217_522_7;
            value += o.amplitude * o.pair[0].sample(xyz.map(|x| x * o.frequency));
            value += o.amplitude * o.pair[1].sample(xyz.map(|x| x * second));
        }
        value
    }
}

pub(super) struct Fields {
    shift: Field<3>,
    temperature: Field<3>,
    continents: Field<9>,
    erosion: Field<5>,
    ridge: Field<3>,
    humidity: Field<2>,
}

impl Fields {
    pub(super) fn new(seed: i64) -> Self {
        let root = Random::new(seed).pair();
        Self {
            shift: Field::new(root, OFFSET, -3, 4, [1., 1., 1.]),
            temperature: Field::new(root, TEMPERATURE, -10, 6, [1.5, 0., 1.]),
            continents: Field::new(
                root,
                CONTINENTALNESS,
                -9,
                9,
                [1., 1., 2., 2., 2., 1., 1., 1., 1.],
            ),
            erosion: Field::new(root, EROSION, -9, 5, [1., 1., 0., 1., 1.]),
            ridge: Field::new(root, RIDGE, -7, 6, [1., 2., 1.]),
            humidity: Field::new(root, VEGETATION, -8, 6, [1., 1.]),
        }
    }

    pub(super) fn sample(&self, key: super::ColumnKey) -> Option<[f32; 5]> {
        let (x, z) = (f64::from(key.x), f64::from(key.z));
        let px = x + f64::from(self.shift.sample([x, 0., z]) * 4.);
        let pz = z + f64::from(self.shift.sample([z, x, 0.]) * 4.);
        let at = [px, 0., pz];
        let temperature = self.temperature.sample(at);
        let erosion = self.erosion.sample(at);
        let outside_cold_band = temperature > -0.45;
        let excludes_snowy_mountains = temperature >= 0.2 || erosion > -0.375;
        if key.below_windswept_snow && outside_cold_band && excludes_snowy_mountains {
            return None;
        }
        Some([
            temperature,
            self.humidity.sample(at),
            self.continents.sample(at),
            erosion,
            self.ridge.sample(at),
        ])
    }
}
