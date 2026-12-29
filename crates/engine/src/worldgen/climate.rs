mod depth;
mod noise;
mod temperature;

use sha2::{Digest, Sha256};
use std::cell::RefCell;

const QUART_SIZE: i32 = 4;

thread_local! {
    static CLIMATE: RefCell<Option<Climate>> = const { RefCell::new(None) };
}

fn with_climate<T>(seed: i64, sample: impl FnOnce(&mut Climate) -> T) -> T {
    CLIMATE.with_borrow_mut(|slot| {
        let climate = match slot {
            Some(c) if c.world_seed == seed => c,
            _ => slot.insert(Climate::new(seed)),
        };
        sample(climate)
    })
}

pub(super) fn snow_at(seed: i64, pos: [i32; 3]) -> bool {
    with_climate(seed, |c| c.snowy(pos))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Surface {
    pub temperature: f32,
    pub humidity: f32,
    pub continents: f32,
    pub erosion: f32,
    pub ridge: f32,
    pub offset: f32,
}

impl Surface {
    pub(super) fn reference_y(self) -> f32 {
        (depth::BASE_OFFSET + self.offset) * 128.
    }

    fn lerp(self, other: Self, t: f32) -> Self {
        let mix = |a, b| a + t * (b - a);
        Self {
            temperature: mix(self.temperature, other.temperature),
            humidity: mix(self.humidity, other.humidity),
            continents: mix(self.continents, other.continents),
            erosion: mix(self.erosion, other.erosion),
            ridge: mix(self.ridge, other.ridge),
            offset: mix(self.offset, other.offset),
        }
    }
}

fn quart_index(block: i32) -> i32 {
    block.div_euclid(QUART_SIZE)
}

pub(super) fn quart_surface(seed: i64, block: [i32; 2]) -> Surface {
    let [qx, qz] = block.map(quart_index);
    with_climate(seed, |c| c.column(qx, qz).surface)
}

#[derive(Clone, Copy)]
pub(crate) struct QuartCorners {
    c00: Surface,
    c10: Surface,
    c01: Surface,
    c11: Surface,
}

impl QuartCorners {
    #[inline]
    pub(super) fn sample(self, x: i32, z: i32) -> Surface {
        let [tx, tz] = [x, z].map(|n| n.rem_euclid(QUART_SIZE) as f32 / QUART_SIZE as f32);
        if tx == 0. && tz == 0. {
            return self.c00;
        }
        let row0 = self.c00.lerp(self.c10, tx);
        let row1 = self.c01.lerp(self.c11, tx);
        row0.lerp(row1, tz)
    }
}

pub(super) fn quart_corners(seed: i64, x: i32, z: i32) -> QuartCorners {
    with_climate(seed, |c| {
        let [qx, qz] = [x, z].map(quart_index);
        QuartCorners {
            c00: c.column(qx, qz).surface,
            c10: c.column(qx + 1, qz).surface,
            c01: c.column(qx, qz + 1).surface,
            c11: c.column(qx + 1, qz + 1).surface,
        }
    })
}

pub(super) fn surface(seed: i64, x: i32, z: i32) -> Surface {
    with_climate(seed, |c| {
        let [qx, qz] = [x, z].map(quart_index);
        let [tx, tz] = [x, z].map(|n| n.rem_euclid(QUART_SIZE) as f32 / QUART_SIZE as f32);
        if tx == 0. && tz == 0. {
            return c.column(qx, qz).surface;
        }
        let mut row = |z| {
            c.column(qx, z)
                .surface
                .lerp(c.column(qx + 1, z).surface, tx)
        };
        row(qz).lerp(row(qz + 1), tz)
    })
}

struct Climate {
    world_seed: i64,
    zoom_seed: u64,
    columns: Box<[Option<Column>; 512]>,
    fields: noise::Fields,
}

struct Column {
    key: [i32; 2],
    surface: Surface,
    candidate: Option<(Biome, depth::BiomeDistances)>,
}

impl Climate {
    fn new(seed: i64) -> Self {
        let digest = Sha256::digest(seed.to_le_bytes());
        let columns: Box<[Option<Column>; 512]> = (0..512)
            .map(|_| None)
            .collect::<Vec<_>>()
            .into_boxed_slice()
            .try_into()
            .ok()
            .expect("fixed 512-entry climate cache");
        Self {
            world_seed: seed,
            columns,
            zoom_seed: u64::from_le_bytes(digest[..8].try_into().unwrap()),
            fields: noise::Fields::new(seed),
        }
    }

    fn column(&mut self, x: i32, z: i32) -> &Column {
        let slot = &mut self.columns[((x & 31) + 32 * (z & 15)) as usize];
        if slot.as_ref().is_none_or(|c| c.key != [x, z]) {
            let surface = self.fields.sample(x, z);
            *slot = Some(Column {
                key: [x, z],
                surface,
                candidate: snow_candidate(surface),
            });
        }
        slot.as_ref().unwrap()
    }

    fn snowy(&mut self, pos: [i32; 3]) -> bool {
        let [x, y, z] = self.quart(pos);
        let column = self.column(x, z);
        let s = column.surface;
        const MAX_QUART_Y_BELOW_WINDSWEPT_SNOW: i32 = 24;
        if y <= MAX_QUART_Y_BELOW_WINDSWEPT_SNOW
            && s.temperature > -0.45
            && (s.temperature >= 0.2 || s.erosion > -0.375)
        {
            return false;
        }
        column
            .candidate
            .as_ref()
            .is_some_and(|(region, distances)| {
                !distances.prefers_cave_biome(y) && region.snowy(pos)
            })
    }

    fn quart(&self, pos: [i32; 3]) -> [i32; 3] {
        let shifted = pos.map(|n| n.wrapping_sub(2));
        let mix = |s: u64, k: u64| {
            s.wrapping_mul(
                s.wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407),
            )
            .wrapping_add(k)
        };
        let mut nearest = [0; 3];
        let mut best = f64::INFINITY;
        for corner in 0..8 {
            let offset = [corner >> 2, (corner >> 1) & 1, corner & 1];
            let q = std::array::from_fn(|i| (shifted[i] >> 2) + offset[i]);
            let mut state = self.zoom_seed;
            for axis in q.into_iter().chain(q) {
                state = mix(state, axis as u64);
            }
            let mut delta = [0.; 3];
            for i in 0..3 {
                let jitter = (((state >> 24) & 1023) as f64 / 1024. - 0.5) * 0.9;
                delta[i] = f64::from(shifted[i] & 3) * 0.25 - f64::from(offset[i]) + jitter;
                state = mix(state, self.zoom_seed);
            }
            let [dx, dy, dz] = delta;
            let distance = dz * dz + dy * dy + dx * dx;
            if distance < best {
                best = distance;
                nearest = q;
            }
        }
        nearest
    }
}

fn snow_candidate(s: Surface) -> Option<(Biome, depth::BiomeDistances)> {
    let coords =
        [s.temperature, s.humidity, s.continents, s.erosion, s.ridge].map(|f| (f * 10_000.) as i32);
    match biome(coords) {
        Biome::Dry | Biome::Mild => None,
        region => Some((region, depth::BiomeDistances::new(coords, s.offset))),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Biome {
    Snowy,
    FrozenOcean,
    DeepFrozenOcean,
    Windy,
    Mild,
    Dry,
}

impl Biome {
    fn snowy(self, pos: [i32; 3]) -> bool {
        match self {
            Self::Snowy => true,
            Self::DeepFrozenOcean => {
                temperature::ocean_thaw(pos) && 0.2 - temperature::altitude(pos) < 0.15
            }
            Self::FrozenOcean => {
                !temperature::ocean_thaw(pos) || 0.2 - temperature::altitude(pos) < 0.15
            }
            Self::Windy => 0.2 - temperature::altitude(pos) < 0.15,
            Self::Mild | Self::Dry => false,
        }
    }
}

const COLD_THRESHOLD: i32 = -4500;
const COAST_THRESHOLD: i32 = -1100;
const INLAND_THRESHOLD: i32 = 300;
const FAR_INLAND_THRESHOLD: i32 = 3000;
const EROSION_THRESHOLDS: [i32; 6] = [-7799, -3750, -2225, 500, 4500, 5500];
const RIDGE_THRESHOLDS: [i32; 12] = [
    -9333, -7666, -5666, -4000, -2666, -500, 500, 2666, 4000, 5666, 7666, 9333,
];
const POSITIVE_VALLEY_RIDGE: usize = 7;
const PEAK_RIDGES: [usize; 2] = [2, 10];
const VALLEY_RIDGES: [usize; 3] = [5, 6, 7];
const HIGH_RIDGES: [usize; 6] = [1, 2, 3, 9, 10, 11];

fn is_cold(temperature: i32, ridge: usize) -> bool {
    temperature < COLD_THRESHOLD
        || (temperature == COLD_THRESHOLD && ridge == POSITIVE_VALLEY_RIDGE)
}

fn is_coast(continentalness: i32, cold: bool) -> bool {
    continentalness < COAST_THRESHOLD || (continentalness == COAST_THRESHOLD && !cold)
}

fn erosion_band(erosion: i32) -> usize {
    EROSION_THRESHOLDS.partition_point(|&threshold| erosion >= threshold)
}

fn ridge_band(ridge: i32) -> usize {
    RIDGE_THRESHOLDS
        .partition_point(|&threshold| ridge > threshold || (ridge == threshold && threshold < 0))
}

fn biome([t, h, c, e, w]: [i32; 5]) -> Biome {
    use Biome::*;
    let ridge = ridge_band(w);
    let cold = is_cold(t, ridge);
    if c < -1900 {
        return if !cold || c < -10500 {
            Mild
        } else if c < -4550 {
            DeepFrozenOcean
        } else {
            FrozenOcean
        };
    }
    let coast = is_coast(c, cold);
    let inland = c >= INLAND_THRESHOLD;
    let far = c >= FAR_INLAND_THRESHOLD;
    let erosion = erosion_band(e);
    let peak = PEAK_RIDGES.contains(&ridge);
    let valley = VALLEY_RIDGES.contains(&ridge);
    let high = HIGH_RIDGES.contains(&ridge);
    if coast && erosion <= 2 && matches!(ridge, 0 | 4 | 5 | 7 | 8 | 12) {
        return Windy;
    }
    if t >= 5500 {
        return Dry;
    }
    if t >= 2000 {
        return Mild;
    }
    let windswept = if inland {
        !valley
    } else {
        peak && (ridge == 2 || t < -1500 || h > 3000)
    };
    if erosion == 5 && windswept {
        return Windy;
    }
    if !cold {
        let mountain = if coast { peak } else { !valley };
        return if (erosion == 0 && mountain) || (inland && erosion == 1 && high) {
            Snowy
        } else {
            Mild
        };
    }
    if h <= 3000 {
        return Snowy;
    }
    let icy = if coast {
        match erosion {
            0 | 1 => peak || ridge == 6,
            2 => ridge == 6,
            3 => valley,
            5 => matches!(ridge, 0 | 4..=6),
            _ => matches!(ridge, 0 | 4..=7),
        }
    } else if inland {
        match erosion {
            0 | 1 => ridge != 6,
            2 if far => !valley || ridge == 6,
            2 => high || ridge == 6,
            3 if far => high || ridge == 6,
            _ => ridge == 6,
        }
    } else {
        ridge == 6 || (erosion <= 1 && !valley)
    };
    if icy { Snowy } else { Mild }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precipitation_changes_with_height_in_the_same_column() {
        for (x, z, rain, snow) in [(-51706, -49734, 46, 94), (68702, -84586, 94, 126)] {
            assert!(!snow_at(12345, [x, rain, z]));
            assert!(snow_at(12345, [x, snow, z]));
            assert!(!snow_at(12345, [x, rain, z]));
        }
    }

    #[test]
    fn precipitation_matches_normal_overworld_at_block_positions() {
        for (seed, pos, expected) in [
            (12345, [1931, 66, 1536], true),
            (12345, [-30027, 79, -13959], true),
            (12345, [-3613, 74, -4457], false),
            (12345, [20758, 106, 14079], false),
            (12345, [-2617, 94, -22486], true),
            (12345, [-19761, 87, -32105], false),
            (12345, [-19463, 100, -12438], false),
            (1, [-23595, 124, 8048], true),
            (1, [-22944, 109, -23344], false),
            (1, [-11703, 122, -29180], true),
            (1, [1931, 66, 1536], false),
            (12345, [1931, 66, 1536], true),
        ] {
            assert_eq!(snow_at(seed, pos), expected, "{seed} {pos:?}");
        }
    }

    #[test]
    fn cold_threshold_edge_keeps_positive_valley_bank_frozen() {
        for (coords, expected) in [
            ([-4500, 0, -2000, -5000, 500], Biome::Mild),
            ([-4500, 0, -2000, -5000, 501], Biome::FrozenOcean),
            ([-4500, 0, -2000, -5000, 1500], Biome::FrozenOcean),
            ([-4500, 0, -2000, -5000, 2666], Biome::FrozenOcean),
            ([-4500, 0, -2000, -5000, 2667], Biome::Mild),
            ([-4500, 0, -2000, -5000, -1000], Biome::Mild),
            ([-4500, 0, -2000, -5000, 0], Biome::Mild),
            ([-4501, 0, -2000, -5000, 500], Biome::FrozenOcean),
            ([-4501, 0, -2000, -5000, 2667], Biome::FrozenOcean),
        ] {
            assert_eq!(biome(coords), expected, "{coords:?}");
        }
    }

    #[test]
    fn coast_threshold_at_minus_1100_depends_on_cold_bank() {
        for (coords, expected) in [
            ([-5000, 0, -1100, -8000, -9500], Biome::Snowy),
            ([-5000, 0, -1101, -8000, -9500], Biome::Windy),
            ([0, 0, -1100, -8000, -9500], Biome::Windy),
            ([0, 0, -1099, -8000, -9500], Biome::Snowy),
        ] {
            assert_eq!(biome(coords), expected, "{coords:?}");
        }
    }

    #[test]
    fn snow_queries_do_not_depend_on_query_order() {
        let seed = 12345;
        let points = [
            [1931, 66, 1536],
            [1931, 67, 1536],
            [1931, 94, 1536],
            [-30027, 79, -13959],
            [-3613, 74, -4457],
            [20758, 106, 14079],
            [-2617, 94, -22486],
            [-19761, 87, -32105],
            [-19463, 100, -12438],
        ];
        let forward = std::thread::spawn(move || points.map(|pos| snow_at(seed, pos)));
        let backward = std::thread::spawn(move || {
            let mut order = points;
            order.reverse();
            let mut results = order.map(|pos| snow_at(seed, pos));
            results.reverse();
            results
        });
        assert_eq!(forward.join().unwrap(), backward.join().unwrap());
    }
}
