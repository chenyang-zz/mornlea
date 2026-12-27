mod depth;
mod noise;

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

pub(super) fn surface_at_quart(seed: i64, qx: i32, qz: i32) -> Surface {
    with_climate(seed, |c| c.column(qx, qz).surface)
}

pub(super) fn fill_chunk_quart_surfaces(
    seed: i64,
    base_qx: i32,
    base_qz: i32,
    out: &mut [[Surface; 4]; 4],
) {
    with_climate(seed, |c| {
        for (qz_off, row) in out.iter_mut().enumerate() {
            let qz = base_qz.wrapping_add(qz_off as i32);
            for (qx_off, slot) in row.iter_mut().enumerate() {
                *slot = c.column(base_qx.wrapping_add(qx_off as i32), qz).surface;
            }
        }
    });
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
    columns: [Option<Column>; 128],
    fields: noise::Fields,
}

struct Column {
    key: [i32; 2],
    surface: Surface,
}

impl Climate {
    fn new(seed: i64) -> Self {
        Self {
            world_seed: seed,
            columns: [const { None }; 128],
            fields: noise::Fields::new(seed),
        }
    }

    fn column(&mut self, x: i32, z: i32) -> &Column {
        let slot = &mut self.columns[((x & 15) + 16 * (z & 7)) as usize];
        if slot.as_ref().is_none_or(|c| c.key != [x, z]) {
            let surface = self.fields.sample(x, z);
            *slot = Some(Column {
                key: [x, z],
                surface,
            });
        }
        slot.as_ref().unwrap()
    }
}
