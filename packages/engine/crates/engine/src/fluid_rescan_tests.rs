use super::*;
use crate::fluid_eval::{AIR, BARRIER, SHORT_GRASS, WATER_SOURCE};

const STONE: u16 = 2;
const WORLD_HEIGHT: usize = SECTIONS_PER_CHUNK * SECTION_SIZE;
const SKIRT_COLUMNS: usize = 4 * SECTION_SIZE + 4;

enum SectionData {
    Uniform(u16),
    Dense(Box<[u16; 4096]>),
}

struct TestSource {
    center: [i32; 2],
    sections: Vec<SectionData>,
    skirt: Vec<u16>,
    meta: Vec<Option<u16>>,
}

impl TestSource {
    fn new(cx: i32, cz: i32) -> Self {
        Self {
            center: [cx, cz],
            sections: (0..SECTIONS_PER_CHUNK)
                .map(|_| SectionData::Uniform(STONE))
                .collect(),
            skirt: vec![STONE; SKIRT_COLUMNS * WORLD_HEIGHT],
            meta: vec![Some(STONE); 9 * SECTIONS_PER_CHUNK],
        }
    }

    fn uniform_section(&mut self, section: usize, id: u16) {
        self.sections[section] = SectionData::Uniform(id);
        self.meta[section] = Some(id);
    }

    fn dense_section(&mut self, section: usize, fill: impl Fn(usize, usize, usize) -> u16) {
        let mut cells = Box::new([0_u16; 4096]);
        for y16 in 0..SECTION_SIZE {
            for lz in 0..SECTION_SIZE {
                for lx in 0..SECTION_SIZE {
                    cells[lx + lz * SECTION_SIZE + y16 * 256] = fill(lx, y16, lz);
                }
            }
        }
        self.sections[section] = SectionData::Dense(cells);
        self.meta[section] = None;
    }

    fn set_center_cell(&mut self, section: usize, lx: usize, y16: usize, lz: usize, id: u16) {
        let SectionData::Dense(cells) = &mut self.sections[section] else {
            panic!("section must be dense");
        };
        cells[lx + lz * SECTION_SIZE + y16 * 256] = id;
    }

    fn set_skirt_cell(&mut self, bx: i32, y: usize, bz: i32, id: u16) {
        self.skirt[skirt_column(bx, bz) * WORLD_HEIGHT + y] = id;
    }

    fn set_meta(&mut self, dx: i32, dz: i32, section: usize, value: Option<u16>) {
        self.meta[chunk_meta_index(dx, dz) * SECTIONS_PER_CHUNK + section] = value;
    }

    fn run(&self, start: usize, budget: u32) -> (Vec<[i32; 3]>, u64, bool, usize) {
        let mut out = Vec::new();
        let (spent, done, next) =
            rescan_scan(self, (1, 16, 1, 16), start, budget, &mut |p| out.push(p)).unwrap();
        (out, spent, done, next)
    }
}

impl RescanSource for TestSource {
    fn cell(&self, bx: i32, y: i32, bz: i32) -> Result<u16, KernelError> {
        if !(0..WORLD_HEIGHT as i32).contains(&y) {
            return Ok(BARRIER);
        }
        if (1..=16).contains(&bx) && (1..=16).contains(&bz) {
            let section = y as usize / SECTION_SIZE;
            return Ok(match &self.sections[section] {
                SectionData::Uniform(id) => *id,
                SectionData::Dense(cells) => cells[section_cell_index(bx, y, bz)],
            });
        }
        Ok(self.skirt[skirt_column(bx, bz) * WORLD_HEIGHT + y as usize])
    }

    fn section_uniform(&self, section: usize) -> Option<u16> {
        match &self.sections[section] {
            SectionData::Uniform(id) => Some(*id),
            SectionData::Dense(_) => None,
        }
    }

    fn meta_uniform(&self, dx: i32, dz: i32, section: usize) -> Option<u16> {
        self.meta[chunk_meta_index(dx, dz) * SECTIONS_PER_CHUNK + section]
    }

    fn position(&self, bx: i32, y: i32, bz: i32) -> [i32; 3] {
        box_to_world(self.center, bx, y, bz)
    }
}

#[test]
fn uniform_section_accounting_tiers_and_fixed_points() {
    let mut sealed = TestSource::new(0, 0);
    sealed.uniform_section(1, WATER_SOURCE);
    let (pos, spent, done, _) = sealed.run(0, 100_000);
    assert_eq!((spent, done, pos.is_empty()), (24, true, true));

    let mut per_cell = TestSource::new(0, 0);
    per_cell.uniform_section(2, WATER_SOURCE);
    per_cell.set_meta(1, 0, 2, None);
    let (pos, spent, done, _) = per_cell.run(0, 100_000);
    assert_eq!((spent, done, pos.is_empty()), (2 + 4096 + 21, true, true));

    let mut grass_neighbor = TestSource::new(0, 0);
    grass_neighbor.uniform_section(1, WATER_SOURCE);
    grass_neighbor.set_meta(0, 1, 1, Some(SHORT_GRASS));
    let (pos, spent, done, _) = grass_neighbor.run(0, 100_000);
    assert_eq!((spent, done, pos.is_empty()), (1 + 4096 + 22, true, true));

    let mut records_dense = TestSource::new(0, 0);
    records_dense.dense_section(0, |_, _, _| STONE);
    records_dense.uniform_section(1, WATER_SOURCE);
    let (pos, spent, done, _) = records_dense.run(0, 100_000);
    assert_eq!(
        (spent, done, pos.is_empty()),
        (4096 + 4096 + 22, true, true)
    );
}

#[test]
fn unsealed_edge_and_mixed_dense_sections_emit_in_order() {
    let mut edge = TestSource::new(0, 0);
    edge.uniform_section(3, WATER_SOURCE);
    edge.set_meta(0, 1, 3, Some(AIR));
    for y in 0..WORLD_HEIGHT {
        edge.set_skirt_cell(0, y, 5, AIR);
    }
    let (pos, spent, done, _) = edge.run(0, 100_000);
    let want: Vec<[i32; 3]> = (0..16).map(|y16| [0, 3 * 16 + y16 - 64, 4]).collect();
    assert_eq!(pos, want);
    assert_eq!((spent, done), (3 + 4096 + 20, true));

    let mut mixed = TestSource::new(-3, 2);
    mixed.dense_section(2, |_, _, _| STONE);
    mixed.set_center_cell(2, 3, 1, 4, WATER_SOURCE + 2);
    mixed.set_center_cell(2, 5, 2, 6, WATER_SOURCE);
    mixed.set_center_cell(2, 5, 1, 6, AIR);
    mixed.set_center_cell(2, 8, 3, 9, WATER_SOURCE);
    let (pos, spent, done, _) = mixed.run(0, 100_000);
    assert_eq!(pos, vec![[-45, -31, 36], [-43, -30, 38]]);
    assert_eq!((spent, done), (2 + 4096 + 21, true));
}

#[test]
fn budget_exhaustion_overshoots_at_most_one_section_and_resumes() {
    let mut src = TestSource::new(0, 0);
    src.dense_section(5, |_, _, _| STONE);
    let (pos, spent, done, next) = src.run(0, 10);
    assert_eq!((spent, done, next, pos.is_empty()), (4101, false, 6, true));
    let (_, spent2, done2, _) = src.run(6, 1000);
    assert_eq!((spent2, done2), (18, true));
}
