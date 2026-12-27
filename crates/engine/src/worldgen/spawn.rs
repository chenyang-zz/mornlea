use super::{SECTION_SHIFT, WorldgenParams, climate};

const COARSE_RADIUS: i32 = 2048;

#[derive(Clone, Copy)]
struct Candidate {
    block: [i32; 2],
    score: i64,
}

impl Candidate {
    fn new(seed: i64, block: [i32; 2]) -> Self {
        let [x, z] = block;
        let fields = climate::quart_surface(seed, block);
        let climate_distance = distance_squared(fields.temperature, -10_000, 10_000)
            + distance_squared(fields.humidity, -10_000, 10_000)
            + distance_squared(fields.continents, -1_100, 10_000)
            + distance_squared(fields.erosion, -10_000, 10_000)
            + distance_squared(fields.ridge.abs(), 1_600, 10_000);
        let origin_distance = i64::from(x).pow(2) + i64::from(z).pow(2);
        Self {
            block,
            score: climate_distance * i64::from(COARSE_RADIUS).pow(2) + origin_distance,
        }
    }

    fn chunk(self) -> [i32; 2] {
        self.block.map(|n| n >> SECTION_SHIFT)
    }

    fn has_dry_chunk_origin(self, params: &WorldgenParams) -> bool {
        let [x, z] = self.chunk().map(|n| n << SECTION_SHIFT);
        let height = params.height_at(x, z);
        height > params.water_top_y() && !params.overworld_surface_carved(x, height, z)
    }
}

fn distance_squared(value: f32, min: i64, max: i64) -> i64 {
    let value = (value * 10_000.0) as i64;
    (value - value.clamp(min, max)).pow(2)
}

pub(crate) fn anchor(params: &WorldgenParams) -> Option<[i32; 2]> {
    let mut best_climate = Candidate::new(params.seed, [0, 0]);
    let mut best_dry = best_climate
        .has_dry_chunk_origin(params)
        .then_some(best_climate);

    for (radius_limit, step) in [(COARSE_RADIUS, 512), (512, 32)] {
        let [center_x, center_z] = best_climate.block;
        for radius in (step..=radius_limit).step_by(step as usize) {
            let mut angle = 0.0_f32;
            while f64::from(angle) <= std::f64::consts::TAU {
                let (sin, cos) = f64::from(angle).sin_cos();
                let x = center_x + (sin * f64::from(radius)) as i32;
                let z = center_z + (cos * f64::from(radius)) as i32;
                let candidate = Candidate::new(params.seed, [x, z]);
                if candidate.score < best_climate.score {
                    best_climate = candidate;
                }
                if best_dry.is_none_or(|previous| candidate.score < previous.score)
                    && candidate.has_dry_chunk_origin(params)
                {
                    best_dry = Some(candidate);
                }
                angle += step as f32 / radius as f32;
            }
        }
    }
    best_dry.map(Candidate::chunk)
}
