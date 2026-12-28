use super::*;
use crate::core::contracts::{BlockWrite, ServerLimits, SystemRule, TickBudget};
use crate::core::state::{AuthorityState, TickContext};
use crate::core::world::{self, ReadyChunk};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use storage::{Chunk, ContainerSnapshot, StorageKind};

const D: Dimension = Dimension::OVERWORLD;
const COL: SpawnColumn = SpawnColumn { x: 8, z: 8 };
const INVALID: ServerError = ServerError::InvalidInput {
    field: "actor_geometry",
};

#[derive(Default)]
struct CountingWorld {
    ready: BTreeMap<ChunkKey, u64>,
    blocks: BTreeMap<(Dimension, BlockPos), u16>,
    missing_cells: BTreeSet<(Dimension, BlockPos)>,
    readiness: Cell<usize>,
    block_calls: Cell<usize>,
    height_calls: Cell<usize>,
    trace: RefCell<Vec<BlockPos>>,
}
fn key(dimension: Dimension, x: i32, z: i32) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(x, z),
    }
}
impl CountingWorld {
    fn known() -> Self {
        let mut w = Self::default();
        w.ready.insert(key(D, 0, 0), 9);
        w
    }
    fn put(&mut self, x: i32, y: i32, z: i32, block: u16) {
        self.blocks.insert((D, BlockPos::new(x, y, z)), block);
    }
    fn reset(&self) {
        self.readiness.set(0);
        self.block_calls.set(0);
        self.height_calls.set(0);
        self.trace.borrow_mut().clear();
    }
    fn counts(&self) -> (usize, usize, usize) {
        (
            self.readiness.get(),
            self.block_calls.get(),
            self.height_calls.get(),
        )
    }
}
impl PlacementWorld for CountingWorld {
    fn ready_revision(&self, k: ChunkKey) -> Option<u64> {
        self.readiness.set(self.readiness.get() + 1);
        self.ready.get(&k).copied()
    }
    fn block_at(&self, d: Dimension, p: BlockPos) -> Option<u16> {
        self.block_calls.set(self.block_calls.get() + 1);
        self.trace.borrow_mut().push(p);
        if !(-64..320).contains(&p.y()) {
            return Some(0);
        }
        if self.missing_cells.contains(&(d, p)) {
            return None;
        }
        self.ready
            .contains_key(&key(d, p.x() >> 4, p.z() >> 4))
            .then(|| self.blocks.get(&(d, p)).copied().unwrap_or(0))
    }
    fn ready_column_height(&self, _d: Dimension, _x: i32, _z: i32) -> Option<i32> {
        self.height_calls.set(self.height_calls.get() + 1);
        None
    }
}
fn candidate(position: [f32; 3], require_support: bool) -> RestoreCandidate {
    RestoreCandidate {
        dimension: D,
        position,
        require_support,
    }
}
fn check(w: &impl PlacementWorld, p: [f32; 3], support: bool) -> RestoreCheck {
    validate_restore(w, candidate(p, support)).unwrap()
}
fn valid(on_ground: bool) -> RestoreCheck {
    RestoreCheck {
        valid: true,
        ready: true,
        on_ground,
    }
}
fn rejected(on_ground: bool) -> RestoreCheck {
    RestoreCheck {
        valid: false,
        ready: true,
        on_ground,
    }
}
fn waiting() -> RestoreCheck {
    RestoreCheck {
        valid: false,
        ready: false,
        on_ground: false,
    }
}
fn site(y: f32, tier: SpawnTier) -> ColumnSpawn {
    ColumnSpawn {
        ready: true,
        site: Some(SpawnSite {
            position: [8.5, y, 8.5],
            tier,
        }),
    }
}
fn scan(w: &impl PlacementWorld) -> ColumnSpawn {
    scan_spawn_column(w, D, COL, 1.62).unwrap()
}
fn stone() -> CountingWorld {
    let mut w = CountingWorld::known();
    w.put(8, 63, 8, 2);
    w
}

#[test]
fn body_and_support_source_cell_order() {
    let mut w = CountingWorld::known();
    for x in 0..=1 {
        for z in 0..=1 {
            w.ready.insert(key(D, x, z), 9);
        }
    }
    assert_eq!(
        body_space(&w, D, [16., 64., 16.]).unwrap(),
        BodySpace {
            free: true,
            ready: true
        }
    );
    assert_eq!(
        *w.trace.borrow(),
        vec![
            BlockPos::new(15, 64, 15),
            BlockPos::new(15, 64, 16),
            BlockPos::new(16, 64, 15),
            BlockPos::new(16, 64, 16),
            BlockPos::new(15, 65, 15),
            BlockPos::new(15, 65, 16),
            BlockPos::new(16, 65, 15),
            BlockPos::new(16, 65, 16),
            BlockPos::new(15, 63, 15),
            BlockPos::new(15, 63, 16),
            BlockPos::new(16, 63, 15),
            BlockPos::new(16, 63, 16)
        ]
    );
    w.reset();
    assert_eq!(
        support_contact(&w, D, [16., 64., 16.]).unwrap(),
        SupportContact {
            complete: false,
            any: false
        }
    );
    assert_eq!(
        *w.trace.borrow(),
        vec![
            BlockPos::new(15, 63, 15),
            BlockPos::new(15, 63, 16),
            BlockPos::new(16, 63, 15),
            BlockPos::new(16, 63, 16)
        ]
    );
    w.missing_cells.insert((D, BlockPos::new(15, 63, 15)));
    assert_eq!(
        support_contact(&w, D, [16., 64., 16.]).unwrap(),
        SupportContact {
            complete: false,
            any: false
        }
    );
}
#[test]
fn current_airborne_exact() {
    let w = stone();
    let p = [8.5, 65.25, 8.5];
    assert_eq!(check(&w, p, false), valid(false));
    assert_eq!(check(&w, p, true), rejected(false));
    assert_eq!(p, [8.5, 65.25, 8.5]);
}
#[test]
fn grounded_and_partial_support() {
    let w = stone();
    assert_eq!(
        support_contact(&w, D, [8.5, 64., 8.5]).unwrap(),
        SupportContact {
            complete: true,
            any: true
        }
    );
    assert_eq!(check(&w, [8.5, 64., 8.5], true), valid(true));
    let mut w = CountingWorld::known();
    for x in 0..=1 {
        for z in 0..=1 {
            w.ready.insert(key(D, x, z), 9);
        }
    }
    for (x, z) in [(15, 15), (15, 16), (16, 15)] {
        w.put(x, 63, z, 2);
    }
    assert_eq!(check(&w, [16., 64., 16.], false), valid(true));
    assert_eq!(check(&w, [16., 64., 16.], true), rejected(true));
    w.put(16, 63, 16, 2);
    assert_eq!(check(&w, [16., 64., 16.], true), valid(true));
}
#[test]
fn door_partial_contact_is_distinct_from_full_support() {
    let mut w = CountingWorld::known();
    w.put(8, 63, 8, 62);
    assert_eq!(
        support_contact(&w, D, [8.5, 64., 8.9]).unwrap(),
        SupportContact {
            complete: false,
            any: true
        }
    );
    assert_eq!(check(&w, [8.5, 64., 8.9], false), valid(true));
    assert_eq!(check(&w, [8.5, 64., 8.9], true), rejected(true));
    assert_eq!(
        support_contact(&w, D, [8.5, 64., 8.5]).unwrap(),
        SupportContact {
            complete: false,
            any: false
        }
    );
}
#[test]
fn all_ready_before_collision() {
    let mut w = CountingWorld::known();
    w.put(15, 64, 15, 2);
    assert_eq!(check(&w, [16., 64., 16.], false), waiting());
    assert_eq!(w.block_calls.get(), 0);
    for x in 0..=1 {
        for z in 0..=1 {
            w.ready.insert(key(D, x, z), 9);
        }
    }
    w.reset();
    assert_eq!(check(&w, [16., 64., 16.], false), rejected(false));
    assert_eq!(w.readiness.get(), 4);
    assert_eq!(w.block_calls.get(), 5);
    let trace = w.trace.borrow();
    assert_eq!(
        &trace[1..],
        &[
            BlockPos::new(15, 63, 15),
            BlockPos::new(15, 63, 16),
            BlockPos::new(16, 63, 15),
            BlockPos::new(16, 63, 16)
        ]
    );
}
#[test]
fn inconsistent_ready_body_unknown_waits() {
    let mut w = stone();
    w.missing_cells.insert((D, BlockPos::new(8, 65, 8)));
    assert_eq!(
        body_space(&w, D, [8.5, 64., 8.5]).unwrap(),
        BodySpace {
            free: false,
            ready: false
        }
    );
    assert_eq!(check(&w, [8.5, 64., 8.5], false), waiting());
}
#[test]
fn exact_reduced_tops_and_zero_box_blocks() {
    for (block, y) in [(2, 64.), (35, 63.9375), (76, 63.5625)] {
        let mut w = CountingWorld::known();
        w.put(8, 63, 8, block);
        assert_eq!(check(&w, [8.5, y, 8.5], true), valid(true));
        assert_eq!(scan(&w), site(y, SpawnTier::Dry));
    }
    for b in [0, 27, 34, 37, 71, 85, 70] {
        let mut w = CountingWorld::known();
        w.put(8, 63, 8, b);
        w.put(8, 64, 8, b);
        assert_eq!(
            support_contact(&w, D, [8.5, 64., 8.5]).unwrap(),
            SupportContact {
                complete: false,
                any: false
            }
        );
        assert_eq!(
            body_space(&w, D, [8.5, 64., 8.5]).unwrap(),
            BodySpace {
                free: true,
                ready: true
            }
        );
    }
}
#[test]
fn bounds_are_ordinary_rejections_before_reads() {
    let w = CountingWorld::known();
    for p in [
        [8.5, -64.0625, 8.5],
        [8.5, 319., 8.5],
        [8.5, f32::NAN, 8.5],
        [8.5, f32::INFINITY, 8.5],
        [f32::MAX, 64., 8.5],
        [8.5, f32::MAX, 8.5],
    ] {
        assert_eq!(check(&w, p, false), rejected(false));
        assert_eq!(w.counts(), (0, 0, 0));
    }
    for p in [
        [f32::NAN, 64., 8.5],
        [f32::MAX, 64., 8.5],
        [8.5, f32::MAX, 8.5],
    ] {
        assert_eq!(body_space(&w, D, p), Err(INVALID));
        assert_eq!(support_contact(&w, D, p), Err(INVALID));
    }
    assert_eq!(
        candidate_chunks(candidate([f32::NAN, 64., 8.5], false)),
        Err(INVALID)
    );
    assert_eq!(
        candidate_chunks(candidate([f32::MAX, 64., 8.5], false)),
        Err(INVALID)
    );
    for y in [f32::NAN, f32::MAX] {
        assert_eq!(
            candidate_chunks(candidate([8.5, y, 8.5], false)).unwrap(),
            vec![key(D, 0, 0)]
        );
    }
}
#[test]
fn negative_coordinates_face_contact_and_precision_empty_spans() {
    let mut w = CountingWorld::default();
    w.ready.insert(key(D, -1, -1), 9);
    w.put(-1, 63, -1, 2);
    assert_eq!(
        candidate_chunks(candidate([-0.5, 64., -0.5], false)).unwrap(),
        vec![key(D, -1, -1)]
    );
    assert_eq!(check(&w, [-0.5, 64., -0.5], true), valid(true));
    assert_eq!(
        body_space(&w, D, [-0.5, 63.9375, -0.5]).unwrap(),
        BodySpace {
            free: false,
            ready: true
        }
    );
    let w = CountingWorld::default();
    let p = [16_777_216., 64., 8.5];
    assert!(candidate_chunks(candidate(p, true)).unwrap().is_empty());
    assert_eq!(
        body_space(&w, D, p).unwrap(),
        BodySpace {
            free: true,
            ready: true
        }
    );
    assert_eq!(
        support_contact(&w, D, p).unwrap(),
        SupportContact {
            complete: true,
            any: false
        }
    );
    assert_eq!(w.block_calls.get(), 0);
}
#[test]
fn water_restore_allowed() {
    let mut w = stone();
    w.put(8, 64, 8, 27);
    w.put(8, 65, 8, 34);
    assert_eq!(check(&w, [8.5, 64., 8.5], false), valid(true));
    assert_eq!(check(&w, [8.5, 64., 8.5], true), valid(true));
}
#[test]
fn columns_exact_order_and_caps() {
    let expected = [
        (0, 0),
        (-1, 0),
        (0, -1),
        (0, 1),
        (1, 0),
        (-1, -1),
        (-1, 1),
        (1, -1),
        (1, 1),
    ]
    .map(|(x, z)| SpawnColumn { x, z });
    assert_eq!(spawn_columns(ChunkPos::new(0, 0), 1).unwrap(), expected);
    for (radius, count, keys) in [(16, 1089, 9), (64, 16641, 81)] {
        let cols = spawn_columns(ChunkPos::new(0, 0), radius).unwrap();
        assert_eq!(cols.len(), count);
        assert_eq!(spawn_chunk_keys(D, &cols).unwrap().len(), keys);
        assert_eq!(
            spawn_chunk_keys(D, &cols).unwrap(),
            spawn_chunk_keys(Dimension::DEPTHS, &cols)
                .unwrap()
                .into_iter()
                .map(|k| key(D, k.pos.x(), k.pos.z()))
                .collect::<Vec<_>>()
        );
    }
    for r in [0, 65] {
        assert_eq!(
            spawn_columns(ChunkPos::new(0, 0), r),
            Err(ServerError::InvalidInput {
                field: "spawn_radius"
            })
        );
    }
    for a in [ChunkPos::new(i32::MAX, 0), ChunkPos::new(0, i32::MIN)] {
        assert_eq!(
            spawn_columns(a, 1),
            Err(ServerError::InvalidInput {
                field: "spawn_anchor"
            })
        );
    }
    let mut cols: Vec<_> = (0..16641)
        .map(|x| SpawnColumn { x: x * 16, z: 0 })
        .collect();
    assert_eq!(spawn_chunk_keys(D, &cols).unwrap().len(), 16641);
    cols.push(COL);
    let before = cols.clone();
    assert_eq!(
        spawn_chunk_keys(D, &cols),
        Err(ServerError::InvalidInput {
            field: "spawn_columns"
        })
    );
    assert_eq!(cols, before);
}
#[test]
fn column_top_and_void_literal_read_counts() {
    let w = stone();
    assert_eq!(scan(&w), site(64., SpawnTier::Dry));
    assert_eq!(w.counts(), (0, 264, 1));
    let trace = w.trace.borrow();
    assert_eq!(trace[0], BlockPos::new(8, 319, 8));
    assert_eq!(trace[256], BlockPos::new(8, 63, 8));
    assert_eq!(
        &trace[257..],
        &[
            BlockPos::new(8, 64, 8),
            BlockPos::new(8, 65, 8),
            BlockPos::new(8, 63, 8),
            BlockPos::new(8, 63, 8),
            BlockPos::new(8, 65, 8),
            BlockPos::new(8, 64, 8),
            BlockPos::new(8, 65, 8)
        ]
    );
    let w = CountingWorld::known();
    assert_eq!(
        scan(&w),
        ColumnSpawn {
            ready: true,
            site: None
        }
    );
    assert_eq!(w.counts(), (0, 384, 1));
    assert_eq!(w.trace.borrow().last(), Some(&BlockPos::new(8, -64, 8)));
    let w = CountingWorld::default();
    assert_eq!(
        scan(&w),
        ColumnSpawn {
            ready: false,
            site: None
        }
    );
    assert_eq!(w.counts(), (0, 1, 1));
    let mut w = CountingWorld::known();
    w.put(8, 319, 8, 2);
    assert_eq!(
        scan(&w),
        ColumnSpawn {
            ready: true,
            site: None
        }
    );
    assert_eq!(w.counts(), (0, 384, 1));
    let reader = CountingReader::new(&w);
    assert_eq!(
        scan(&reader),
        ColumnSpawn {
            ready: true,
            site: None
        }
    );
    assert_eq!(reader.counts(), (0, 384, 1, 384));
    w.reset();
    assert_eq!(check(&w, [8.5, 320., 8.5], false), rejected(false));
    assert_eq!(w.counts(), (0, 0, 0));
    w.blocks.clear();
    w.put(8, 317, 8, 2);
    w.reset();
    assert_eq!(scan(&w), site(318., SpawnTier::Dry));
    assert_eq!(w.counts(), (0, 10, 1));
}
#[test]
fn tier_ladder_highest_equal_and_unknown_row_discards_fallback() {
    let mut w = stone();
    w.put(8, 64, 8, 27);
    assert_eq!(scan(&w), site(64., SpawnTier::EyeDry));
    w.put(8, 65, 8, 27);
    assert_eq!(scan(&w), site(64., SpawnTier::Submerged));
    w.put(8, 30, 8, 2);
    assert_eq!(scan(&w), site(31., SpawnTier::Dry));
    w.put(8, 31, 8, 27);
    w.put(8, 32, 8, 27);
    assert_eq!(scan(&w), site(64., SpawnTier::Submerged));
    w.put(8, 32, 8, 0);
    assert_eq!(scan(&w), site(31., SpawnTier::EyeDry));
    w.put(8, 32, 8, 27);
    w.missing_cells.insert((D, BlockPos::new(8, 30, 8)));
    assert_eq!(
        scan(&w),
        ColumnSpawn {
            ready: false,
            site: None
        }
    );
}
#[test]
fn eye_first_body_still_samples_when_eye_is_fluid() {
    let mut w = stone();
    w.put(8, 64, 8, 27);
    w.put(8, 65, 8, 27);
    assert_eq!(scan(&w), site(64., SpawnTier::Submerged));
    let trace = w.trace.borrow();
    let first_eye = trace
        .windows(3)
        .position(|v| {
            v == [
                BlockPos::new(8, 63, 8),
                BlockPos::new(8, 65, 8),
                BlockPos::new(8, 64, 8),
            ]
        })
        .unwrap();
    assert!(first_eye >= 3);
}
#[test]
fn eye_and_large_column_checked_failure_order() {
    let w = stone();
    for eye in [f32::NAN, f32::INFINITY] {
        assert_eq!(
            scan_spawn_column(&w, D, COL, eye),
            Err(ServerError::InvalidInput {
                field: "eye_height"
            })
        );
        assert_eq!(w.counts(), (0, 0, 0));
    }
    assert_eq!(scan_spawn_column(&w, D, COL, f32::MAX), Err(INVALID));
    assert_eq!(w.counts(), (0, 261, 1));
    let c = SpawnColumn { x: i32::MAX, z: 8 };
    let mut w = CountingWorld::default();
    w.ready.insert(key(D, i32::MAX >> 4, 0), 9);
    w.put(i32::MAX, 319, 8, 2);
    assert_eq!(
        scan_spawn_column(&w, D, c, 1.62).unwrap(),
        ColumnSpawn {
            ready: true,
            site: None
        }
    );
    assert_eq!(w.counts(), (0, 384, 1));
    w.blocks.clear();
    w.put(i32::MAX, 317, 8, 2);
    w.reset();
    assert_eq!(scan_spawn_column(&w, D, c, 1.62), Err(INVALID));
    assert_eq!(w.counts(), (0, 3, 1));
    w.blocks.clear();
    w.reset();
    assert_eq!(
        scan_spawn_column(&w, D, c, 1.62).unwrap(),
        ColumnSpawn {
            ready: true,
            site: None
        }
    );
    assert_eq!(w.counts(), (0, 384, 1));
}
#[test]
fn precision_empty_collision_support_keeps_source_fluid_clamp() {
    let c = SpawnColumn {
        x: 16_777_216,
        z: 8,
    };
    let mut w = CountingWorld::default();
    w.ready.insert(key(D, c.x >> 4, 0), 9);
    w.put(c.x, 63, 8, 2);
    w.put(c.x, 64, 8, 27);
    assert_eq!(
        scan_spawn_column(&w, D, c, 1.62).unwrap(),
        ColumnSpawn {
            ready: true,
            site: Some(SpawnSite {
                position: [16_777_216., 64., 8.5],
                tier: SpawnTier::EyeDry
            })
        }
    );
    assert!(w.block_calls.get() <= 89_472);
}
struct Height<'a>(&'a CountingWorld, i32);
impl PlacementWorld for Height<'_> {
    fn ready_revision(&self, k: ChunkKey) -> Option<u64> {
        self.0.ready_revision(k)
    }
    fn block_at(&self, d: Dimension, p: BlockPos) -> Option<u16> {
        self.0.block_at(d, p)
    }
    fn ready_column_height(&self, _d: Dimension, _x: i32, _z: i32) -> Option<i32> {
        self.0.height_calls.set(self.0.height_calls.get() + 1);
        Some(self.1)
    }
}
#[test]
fn empty_and_invalid_height_certificate() {
    let w = CountingWorld::known();
    assert_eq!(
        scan(&Height(&w, -65)),
        ColumnSpawn {
            ready: true,
            site: None
        }
    );
    assert_eq!(w.counts(), (0, 0, 1));
    for h in [-66, 320] {
        w.reset();
        assert_eq!(
            scan_spawn_column(&Height(&w, h), D, COL, 1.62),
            Err(ServerError::Internal {
                invariant: "actor placement height"
            })
        );
        assert_eq!(w.counts(), (0, 0, 1));
    }
}

#[test]
fn depths_scan_clamps_to_logical_height_and_rejects_body_over_cap() {
    assert!(fits_world_height(Dimension::OVERWORLD, [8.5, 127.0, 8.5]));
    assert!(!fits_world_height(Dimension::DEPTHS, [8.5, 127.0, 8.5]));
    assert!(fits_world_height(Dimension::DEPTHS, [8.5, 125.0, 8.5]));
    let mut w = CountingWorld::default();
    w.ready.insert(key(Dimension::DEPTHS, 0, 0), 9);
    w.blocks
        .insert((Dimension::DEPTHS, BlockPos::new(8, 124, 8)), 2);
    assert_eq!(
        scan_spawn_column(&Height(&w, 319), Dimension::DEPTHS, COL, 1.62).unwrap(),
        ColumnSpawn {
            ready: true,
            site: Some(SpawnSite {
                position: [8.5, 125.0, 8.5],
                tier: SpawnTier::Dry
            })
        }
    );
    let trace = w.trace.borrow();
    assert_eq!(trace[0], BlockPos::new(8, 126, 8));
    assert!(trace.iter().all(|pos| pos.y() <= 126));

    let mut w = CountingWorld::default();
    w.ready.insert(key(Dimension::DEPTHS, 0, 0), 9);
    w.blocks
        .insert((Dimension::DEPTHS, BlockPos::new(8, 125, 8)), 2);
    assert_eq!(
        scan_spawn_column(&Height(&w, 126), Dimension::DEPTHS, COL, 1.62).unwrap(),
        ColumnSpawn {
            ready: true,
            site: None
        }
    );
}

struct CertifiedWorld<'a>(&'a CountingWorld);
impl PlacementWorld for CertifiedWorld<'_> {
    fn ready_revision(&self, k: ChunkKey) -> Option<u64> {
        self.0.ready_revision(k)
    }
    fn block_at(&self, d: Dimension, p: BlockPos) -> Option<u16> {
        self.0.block_at(d, p)
    }
    fn ready_column_height(&self, d: Dimension, x: i32, z: i32) -> Option<i32> {
        assert!(self.0.missing_cells.is_empty());
        self.0.height_calls.set(self.0.height_calls.get() + 1);
        if !self.0.ready.contains_key(&key(d, x >> 4, z >> 4)) {
            return None;
        }
        Some(
            self.0
                .blocks
                .iter()
                .filter(|((bd, p), b)| {
                    *bd == d && p.x() == x && p.z() == z && (-64..320).contains(&p.y()) && **b != 0
                })
                .map(|((_, p), _)| p.y())
                .max()
                .unwrap_or(-65),
        )
    }
}
fn assert_bit_equal(a: ColumnSpawn, b: ColumnSpawn) {
    assert_eq!(a.ready, b.ready);
    match (a.site, b.site) {
        (None, None) => {}
        (Some(a), Some(b)) => {
            assert_eq!(a.tier, b.tier);
            assert_eq!(a.position.map(f32::to_bits), b.position.map(f32::to_bits));
        }
        _ => panic!("certificate changed site"),
    }
}
#[test]
fn certified_skip_equivalence_static_source_scenes() {
    let mut scenes = vec![CountingWorld::known(), stone()];
    for block in [35, 76, 62, 27, 37, 71, 85, 70] {
        let mut w = CountingWorld::known();
        w.put(8, 63, 8, block);
        scenes.push(w);
    }
    let mut w = CountingWorld::known();
    w.put(8, 319, 8, 2);
    scenes.push(w);
    let mut w = stone();
    w.put(8, 64, 8, 27);
    scenes.push(w);
    let mut w = stone();
    w.put(8, 64, 8, 27);
    w.put(8, 65, 8, 27);
    scenes.push(w);
    let mut w = stone();
    w.put(8, 64, 8, 27);
    w.put(8, 65, 8, 27);
    w.put(8, 30, 8, 2);
    scenes.push(w);
    let mut w = stone();
    w.put(8, 64, 8, 27);
    w.put(8, 65, 8, 27);
    w.put(8, 30, 8, 2);
    w.put(8, 31, 8, 27);
    w.put(8, 32, 8, 27);
    scenes.push(w);
    for w in scenes {
        assert_bit_equal(scan(&w), scan(&CertifiedWorld(&w)));
        assert!(w.block_calls.get() <= 2 * 89_472);
    }
}
fn consume(
    w: &impl PlacementWorld,
    current: RestoreCandidate,
    safe: RestoreCandidate,
) -> (RestoreCheck, usize) {
    let c = validate_restore(w, current).unwrap();
    if c.valid || !c.ready {
        return (c, 1);
    }
    (validate_restore(w, safe).unwrap(), 2)
}
#[test]
fn executing_consumer_double() {
    let mut w = stone();
    let current = candidate([8.5, 64., 8.5], false);
    let safe = candidate([8.5, 70., 8.5], true);
    w.ready.clear();
    assert_eq!(consume(&w, current, safe), (waiting(), 1));
    assert_eq!(w.block_calls.get(), 0);
    w.ready.insert(key(D, 0, 0), 9);
    w.put(8, 64, 8, 2);
    w.put(8, 69, 8, 2);
    assert_eq!(consume(&w, current, safe), (valid(true), 2));
}

impl PlacementWorld for &CountingWorld {
    fn ready_revision(&self, k: ChunkKey) -> Option<u64> {
        (**self).ready_revision(k)
    }
    fn block_at(&self, d: Dimension, p: BlockPos) -> Option<u16> {
        (**self).block_at(d, p)
    }
    fn ready_column_height(&self, d: Dimension, x: i32, z: i32) -> Option<i32> {
        (**self).ready_column_height(d, x, z)
    }
}
struct CountingReader<W> {
    inner: W,
    ready: Cell<usize>,
    blocks: Cell<usize>,
    heights: Cell<usize>,
    raw: Cell<usize>,
}
impl<W> CountingReader<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            ready: Cell::new(0),
            blocks: Cell::new(0),
            heights: Cell::new(0),
            raw: Cell::new(0),
        }
    }
    fn counts(&self) -> (usize, usize, usize, usize) {
        (
            self.ready.get(),
            self.blocks.get(),
            self.heights.get(),
            self.raw.get(),
        )
    }
}
impl<W: PlacementWorld> PlacementWorld for CountingReader<W> {
    fn ready_revision(&self, k: ChunkKey) -> Option<u64> {
        self.ready.set(self.ready.get() + 1);
        self.inner.ready_revision(k)
    }
    fn block_at(&self, d: Dimension, p: BlockPos) -> Option<u16> {
        self.blocks.set(self.blocks.get() + 1);
        if (-64..320).contains(&p.y()) {
            self.raw.set(self.raw.get() + 1);
        }
        self.inner.block_at(d, p)
    }
    fn ready_column_height(&self, d: Dimension, x: i32, z: i32) -> Option<i32> {
        self.heights.set(self.heights.get() + 1);
        self.inner.ready_column_height(d, x, z)
    }
}
fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap()
}
fn base(x: i32, block: u16) -> ReadyChunk {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: vec![],
            packed: vec![]
        };
        24
    ];
    sections[7].single = block;
    ReadyChunk::try_new(
        key(D, x, 0),
        1,
        9,
        Chunk {
            sections,
            biomes: storage::uniform_biome_sections(0),
            drops: vec![Default::default(); 32],
            furnaces: vec![Default::default(); 32],
            chests: vec![Default::default(); 16],
        },
    )
    .unwrap()
}
fn reset_owners() {
    world::reset_ready_clones();
    world::reset_materializations();
}
fn unchanged_owners() {
    assert_eq!((world::ready_clones(), world::materializations()), (0, 0));
}
fn empty_schedules(a: &AuthorityState) {
    assert_eq!(
        (
            a.fluid_schedule().pending_fluid(D),
            a.fluid_schedule().pending_fluid(Dimension::DEPTHS),
        ),
        (0, 0)
    );
    assert_eq!(a.fluid_schedule().pending_rescans(), 0);
}
type ReadyProbe = (Option<u64>, Option<u16>, Option<u16>, usize);
fn probe_vector(v: AuthorityReadView<'_>) -> Vec<ReadyProbe> {
    [0, 1, 2]
        .into_iter()
        .map(|x| {
            (
                v.ready_chunk_revision(key(D, x, 0)),
                v.observation(D, BlockPos::new(x * 16 + 8, 63, 8))
                    .map(|o| o.block),
                v.observation(D, BlockPos::new(x * 16 + 8, 64, 8))
                    .map(|o| o.block),
                v.actors().len(),
            )
        })
        .collect()
}
#[test]
fn actual_read_view_source_height_air() {
    let mut a = authority();
    empty_schedules(&a);
    let mut ctx = TickContext::harness(&mut a, TickBudget::full());
    for (x, b) in [(0, 2), (1, 35), (2, 76)] {
        ctx.preload_ready_chunk(base(x, b));
    }
    let expected = vec![
        (Some(9), Some(2), Some(0), 0),
        (Some(9), Some(35), Some(0), 0),
        (Some(9), Some(76), Some(0), 0),
    ];
    assert_eq!(probe_vector(ctx.read()), expected);
    reset_owners();
    for (x, y, calls) in [(8, 64., 8), (24, 63.9375, 9), (40, 63.5625, 9)] {
        let reader = CountingReader::new(ctx.read());
        let result = scan_spawn_column(&reader, D, SpawnColumn { x, z: 8 }, 1.62).unwrap();
        assert_eq!(
            result,
            ColumnSpawn {
                ready: true,
                site: Some(SpawnSite {
                    position: [x as f32 + 0.5, y, 8.5],
                    tier: SpawnTier::Dry
                })
            }
        );
        assert_eq!(reader.counts(), (0, calls, 1, calls));
        assert_eq!(
            validate_restore(&reader, candidate([x as f32 + 0.5, y, 8.5], true)).unwrap(),
            valid(true)
        );
        unchanged_owners();
    }
    let v = ctx.read();
    let p = BlockPos::new(160, 320, 8);
    assert_eq!(v.observation(D, p), None);
    assert_eq!(PlacementWorld::block_at(&v, D, p), Some(0));
    assert_eq!(
        PlacementWorld::block_at(&v, D, BlockPos::new(160, 319, 8)),
        None
    );
    let reader = CountingReader::new(v);
    assert_eq!(
        scan_spawn_column(&reader, D, SpawnColumn { x: 160, z: 8 }, 1.62).unwrap(),
        ColumnSpawn {
            ready: false,
            site: None
        }
    );
    assert_eq!(reader.counts(), (0, 1, 1, 1));
    assert_eq!(probe_vector(ctx.read()), expected);
    unchanged_owners();
    drop(ctx);
    empty_schedules(&a);
}
#[test]
fn actual_air_certificate_tracks_real_pending_writes_and_erase() {
    let mut a = authority();
    empty_schedules(&a);
    let mut ctx = TickContext::harness(&mut a, TickBudget::full());
    ctx.preload_ready_chunk(base(0, 0));
    reset_owners();
    let reader = CountingReader::new(ctx.read());
    assert_eq!(reader.ready_column_height(D, 8, 8), Some(-65));
    let reader = CountingReader::new(ctx.read());
    assert_eq!(
        scan(&reader),
        ColumnSpawn {
            ready: true,
            site: None
        }
    );
    assert_eq!(reader.counts(), (0, 0, 1, 0));
    unchanged_owners();
    let observed = ctx.read().observation(D, BlockPos::new(8, 63, 8)).unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(observed, 2).unwrap()],
        )
        .unwrap();
    assert_eq!(ctx.read().ready_chunk_revision(key(D, 0, 0)), Some(10));
    assert_eq!(ctx.read().highest_non_air(D, 8, 8), Some(63));
    reset_owners();
    let reader = CountingReader::new(ctx.read());
    assert_eq!(scan(&reader), site(64., SpawnTier::Dry));
    assert_eq!(reader.counts(), (0, 8, 1, 8));
    unchanged_owners();
    let observed = ctx.read().observation(D, BlockPos::new(8, 63, 8)).unwrap();
    assert_eq!(observed.revision, 10);
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(observed, 0).unwrap()],
        )
        .unwrap();
    assert_eq!(ctx.read().ready_chunk_revision(key(D, 0, 0)), Some(10));
    assert_eq!(ctx.read().highest_non_air(D, 8, 8), Some(-65));
    reset_owners();
    let reader = CountingReader::new(ctx.read());
    assert_eq!(
        scan(&reader),
        ColumnSpawn {
            ready: true,
            site: None
        }
    );
    assert_eq!(reader.counts(), (0, 0, 1, 0));
    unchanged_owners();
    drop(ctx);
    empty_schedules(&a);
}

#[test]
fn safe_checkpoint_requires_ready_free_complete_support() {
    for row in 0..6 {
        let mut w = CountingWorld::known();
        let mut pose = [8.5, 64., 8.5];
        w.put(8, 63, 8, 1);
        match row {
            0 => {}
            1 => w.put(8, 64, 8, 27),
            2 => {
                w.put(8, 63, 8, 76);
                pose[1] = 63.5625;
            }
            3 => w.put(8, 63, 8, 0),
            4 => w.put(8, 64, 8, 1),
            5 => {
                pose[0] = 15.9;
                w.ready.insert(key(D, 1, 0), 9);
                w.put(15, 63, 8, 1);
                let contact = support_contact(&w, D, pose).unwrap();
                assert!(contact.any && !contact.complete);
                w.reset();
            }
            _ => unreachable!(),
        }
        assert_eq!(safe_location(&w, D, pose), Ok(row < 3), "row {row}");
    }
}

#[test]
fn safe_checkpoint_checks_all_ready_before_cells() {
    let mut w = CountingWorld::known();
    let pose = [15.9, 64., 8.5];
    w.put(15, 64, 8, 1);
    assert_eq!(safe_location(&w, D, pose), Ok(false));
    assert_eq!(w.counts(), (2, 0, 0));
    w.ready.insert(key(D, 1, 0), 9);
    w.reset();
    assert_eq!(safe_location(&w, D, pose), Ok(false));
    assert!(w.counts().1 > 0);
    for missing in [BlockPos::new(8, 64, 8), BlockPos::new(8, 63, 8)] {
        let mut w = CountingWorld::known();
        w.put(8, 63, 8, 1);
        w.missing_cells.insert((D, missing));
        assert_eq!(safe_location(&w, D, [8.5, 64., 8.5]), Ok(false));
    }
    let mut w = CountingWorld::known();
    for (x, z) in [(0, 1), (1, 0), (1, 1)] {
        w.ready.insert(key(D, x, z), 9);
    }
    assert_eq!(safe_location(&w, D, [15.9, 64.25, 15.9]), Ok(false));
    assert_eq!(w.counts(), (4, 24, 0));
    let mut trace = Vec::new();
    for y in 64..=66 {
        for x in 15..=16 {
            for z in 15..=16 {
                trace.push(BlockPos::new(x, y, z));
            }
        }
    }
    for x in 15..=16 {
        for z in 15..=16 {
            trace.push(BlockPos::new(x, 63, z));
        }
    }
    for x in 15..=16 {
        for z in 15..=16 {
            trace.push(BlockPos::new(x, 64, z));
            trace.push(BlockPos::new(x, 63, z));
        }
    }
    assert_eq!(*w.trace.borrow(), trace);
}

#[test]
fn safe_checkpoint_preserves_height_and_float_edges() {
    let mut w = CountingWorld::known();
    w.put(8, 318, 8, 1);
    assert_eq!(safe_location(&w, D, [8.5, 319., 8.5]), Ok(true));
    w.reset();
    assert!(
        !validate_restore(&w, candidate([8.5, 319., 8.5], true))
            .unwrap()
            .valid
    );
    assert_eq!(w.counts(), (0, 0, 0));
    w.reset();
    w.put(8, -65, 8, 1);
    assert_eq!(safe_location(&w, D, [8.5, -64., 8.5]), Ok(false));
    let w = CountingWorld::default();
    let collapsed = [16777216., 64., 8.5];
    assert_eq!(safe_location(&w, D, collapsed), Ok(true));
    assert_eq!(w.counts(), (0, 0, 0));
    w.reset();
    assert_eq!(
        support_contact(&w, D, collapsed),
        Ok(SupportContact {
            complete: true,
            any: false
        })
    );
    assert_eq!(w.counts(), (0, 0, 0));
    w.reset();
    assert_eq!(safe_location(&w, D, [f32::MAX, 64., 8.5]), Err(INVALID));
    assert_eq!(w.counts(), (0, 0, 0));
}

#[test]
fn trample_geometry_exact_source_coverage() {
    for (pose, expected) in [
        ([8.5, 64., 8.5], vec![BlockPos::new(8, 63, 8)]),
        ([0.3, 1., 0.3], vec![BlockPos::ORIGIN]),
        (
            [-0.1, 0.9375, -0.1],
            vec![
                BlockPos::new(-1, 0, -1),
                BlockPos::new(-1, 0, 0),
                BlockPos::new(0, 0, -1),
                BlockPos::ORIGIN,
            ],
        ),
        (
            [15.9, 63.9375, 15.9],
            vec![
                BlockPos::new(15, 63, 15),
                BlockPos::new(15, 63, 16),
                BlockPos::new(16, 63, 15),
                BlockPos::new(16, 63, 16),
            ],
        ),
        ([16777216., 64., 8.5], vec![]),
    ] {
        let (cells, len) = trample_cells(pose).unwrap();
        assert_eq!(&cells[..len], expected);
        assert!(cells[len..].iter().all(|p| *p == BlockPos::ORIGIN));
    }
}
#[test]
fn trample_geometry_refuses_unrepresentable_without_panic() {
    for pose in [
        [f32::MAX, 64., 8.5],
        [f32::NAN, 64., 8.5],
        [f32::INFINITY, 64., 8.5],
        [2147483648., 64., 8.5],
        [-2147483648., 64., 8.5],
        [8.5, f32::MAX, 8.5],
        [8.5, f32::NAN, 8.5],
        [8.5, f32::INFINITY, 8.5],
        [8.5, 64., f32::MAX],
    ] {
        let result = std::panic::catch_unwind(|| trample_cells(pose));
        assert_eq!(
            result.unwrap(),
            Err(ServerError::InvalidInput {
                field: "actor_geometry"
            })
        );
    }
    assert_eq!(trample_cells([2147483520., 64., 8.5]).unwrap().1, 0);
}
#[test]
fn snow_geometry_source_foot_cell() {
    for (p, cell) in [
        ([8.5, 64., 8.5], BlockPos::new(8, 64, 8)),
        ([-0.1, 0.9375, -0.1], BlockPos::new(-1, 0, -1)),
        ([0., -64., 0.], BlockPos::new(0, -64, 0)),
        ([0., 320., 0.], BlockPos::new(0, 320, 0)),
        ([i32::MIN as f32, 0., 0.], BlockPos::new(i32::MIN, 0, 0)),
        ([2147483520., 0., 0.], BlockPos::new(2147483520, 0, 0)),
    ] {
        assert_eq!(snow_cell(p), Ok(cell));
    }
}
#[test]
fn snow_geometry_checked_refusal() {
    for axis in 0..3 {
        for bad in [f32::MAX, f32::NAN, f32::INFINITY] {
            let mut p = [8.5, 64., 8.5];
            p[axis] = bad;
            for _ in 0..2 {
                assert_eq!(
                    snow_cell(p),
                    Err(ServerError::InvalidInput {
                        field: "actor_geometry"
                    })
                );
            }
        }
    }
    assert_eq!(
        snow_cell([2147483648., 0., 0.]),
        Err(ServerError::InvalidInput {
            field: "actor_geometry"
        })
    );
}

#[test]
fn body_space_and_support_detect_tall_arch_colliders_from_cell_below() {
    for block in [domain::blocks::OAK_FENCE, domain::blocks::COBBLESTONE_WALL] {
        let mut w = CountingWorld::known();
        w.put(8, 63, 8, block);
        // Protruding 1.5-tall collider overlaps feet standing at y = 64.0.
        assert_eq!(
            body_space(&w, D, [8.5, 64.0, 8.5]).unwrap(),
            BodySpace {
                free: false,
                ready: true,
            }
        );
        // Standing on top of the 1.5-tall collider at y = 64.5 is free and supported.
        assert_eq!(
            body_space(&w, D, [8.5, 64.5, 8.5]).unwrap(),
            BodySpace {
                free: true,
                ready: true,
            }
        );
        assert!(support_contact(&w, D, [8.5, 64.5, 8.5]).unwrap().any);
    }
}
