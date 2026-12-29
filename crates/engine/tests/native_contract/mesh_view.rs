use engine::native::contracts::{
    KernelError, MeshModel, MeshOp, MeshQuad, MeshRegistry, MeshRegistryEntry, MeshScratch,
    MeshView,
};
use engine::native::mesh::{NativeMesh, build_light};

const AIR: u16 = 0;
const STONE: u16 = 1;
const LAMP: u16 = 2;
const UNKNOWN: u16 = 60_000;
const BLOCKS: usize = 27 * 4096;

fn entry(id: u16) -> MeshRegistryEntry {
    MeshRegistryEntry {
        id,
        opaque: id == STONE,
        emission: 0,
        material: [0; 6],
        fluid_height: 0,
        light_attenuation: 0,
        block_top_raw: 0,
        model: MeshModel::Default,
    }
}

fn visibility(count: usize) -> Vec<u64> {
    vec![0_u64; count * count.div_ceil(64)]
}

fn cell(x: i32, y: i32, z: i32) -> usize {
    let shifted = |value: i32| value + 16;
    let section = (shifted(x) >> 4) * 3 + (shifted(y) >> 4);
    let section = (section * 3 + (shifted(z) >> 4)) as usize;
    let offset = ((shifted(y) & 15) << 8) | ((shifted(z) & 15) << 4) | (shifted(x) & 15);
    section * 4096 + offset as usize
}

struct Section {
    blocks: Box<[u16; BLOCKS]>,
    heights_present: Box<[bool; 9]>,
    heights: Box<[[i16; 256]; 9]>,
}

impl Section {
    fn air() -> Self {
        Self {
            blocks: Box::new([0; BLOCKS]),
            heights_present: Box::new([false; 9]),
            heights: Box::new([[0; 256]; 9]),
        }
    }

    fn view<'a>(&'a self, registry: &'a MeshRegistry) -> MeshView<'a> {
        MeshView {
            blocks: &self.blocks,
            heights_present: &self.heights_present,
            heights: &self.heights,
            section_origin_y: 0,
            registry,
        }
    }
}

#[test]
fn registry_accepts_2048_entries_and_rejects_out_of_range_counts() {
    let entries: Vec<MeshRegistryEntry> = (0..2048).map(entry).collect();
    let words = visibility(2048);
    assert_eq!(words.len(), 65536, "2048 entries need R*ceil(R/64) words");
    assert!(MeshRegistry::try_new(&entries, &words, AIR, STONE).is_ok());
    assert!(MeshRegistry::try_new(&entries[..1029], &visibility(1029), AIR, STONE).is_ok());
    assert!(MeshRegistry::try_new(&entries[..512], &visibility(512), AIR, STONE).is_ok());
    assert!(MeshRegistry::try_new(&entries[..257], &visibility(257), AIR, STONE).is_ok());

    let words_161 = visibility(161);
    assert_eq!(words_161.len(), 483, "161 entries need 161*3 words");
    assert!(MeshRegistry::try_new(&entries[..161], &words_161, AIR, STONE).is_ok());

    let over: Vec<MeshRegistryEntry> = (0..2049).map(entry).collect();
    assert_eq!(
        MeshRegistry::try_new(&over, &visibility(2049), AIR, STONE).unwrap_err(),
        KernelError::InvalidRegistry,
    );

    assert_eq!(
        MeshRegistry::try_new(&[], &[], AIR, STONE).unwrap_err(),
        KernelError::InvalidRegistry,
    );

    assert_eq!(
        MeshRegistry::try_new(&[entry(AIR)], &visibility(1), AIR, STONE).unwrap_err(),
        KernelError::InvalidRegistry,
    );

    assert_eq!(
        MeshRegistry::try_new(&entries, &words[..65535], AIR, STONE).unwrap_err(),
        KernelError::InvalidRegistry,
    );
    let mut extra = words.clone();
    extra.push(0);
    assert_eq!(
        MeshRegistry::try_new(&entries, &extra, AIR, STONE).unwrap_err(),
        KernelError::InvalidRegistry,
    );
}

#[test]
fn native_mesh_handles_128_entry_registry_and_unknown_blocks_without_aliasing_row_zero() {
    const SOLID_ZERO: u16 = 0;
    const AIR_ONE: u16 = 1;
    const BARRIER_TWO: u16 = 2;
    const TOP_OPAQUE: u16 = 127;

    let mut entries: Vec<MeshRegistryEntry> = (0..128u16)
        .map(|id| MeshRegistryEntry {
            id,
            opaque: id == SOLID_ZERO || id == BARRIER_TWO || id == TOP_OPAQUE,
            emission: 0,
            material: [id; 6],
            fluid_height: 0,
            light_attenuation: 0,
            block_top_raw: 0,
            model: MeshModel::Default,
        })
        .collect();
    entries[usize::from(AIR_ONE)].opaque = false;

    let mut words = visibility(128);
    let set_vis = |words: &mut [u64], row: usize, col: usize| {
        words[row * 2 + (col / 64)] |= 1_u64 << (col % 64);
    };
    set_vis(&mut words, usize::from(SOLID_ZERO), usize::from(AIR_ONE));
    set_vis(&mut words, usize::from(TOP_OPAQUE), usize::from(AIR_ONE));

    let registry = MeshRegistry::try_new(&entries, &words, AIR_ONE, BARRIER_TWO).unwrap();

    let mut section = Section {
        blocks: Box::new([AIR_ONE; BLOCKS]),
        heights_present: Box::new([false; 9]),
        heights: Box::new([[0; 256]; 9]),
    };
    section.blocks[cell(2, 2, 2)] = UNKNOWN;
    section.blocks[cell(8, 8, 8)] = TOP_OPAQUE;
    section.blocks[cell(9, 8, 8)] = UNKNOWN;

    let mut scratch = MeshScratch::try_new().unwrap();
    let mut dst = vec![MeshQuad::default(); 64];
    let count = NativeMesh
        .mesh(&section.view(&registry), &mut scratch, &mut dst)
        .expect("128-entry registry with unknown blocks must mesh cleanly");
    assert_eq!(
        count, 5,
        "unknown block must emit no faces and hide the adjacent TOP_OPAQUE face, leaving 5 faces"
    );
    assert!(
        dst[..count].iter().all(|q| q.material() == TOP_OPAQUE),
        "unknown block must never alias solid row 0"
    );
}

#[test]
fn registry_rejects_unsorted_duplicate_and_sentinel_conflicts() {
    assert_eq!(
        MeshRegistry::try_new(&[entry(STONE), entry(AIR)], &visibility(2), AIR, STONE).unwrap_err(),
        KernelError::InvalidRegistry,
    );
    assert_eq!(
        MeshRegistry::try_new(&[entry(AIR), entry(AIR)], &visibility(2), AIR, STONE).unwrap_err(),
        KernelError::InvalidRegistry,
    );
    assert_eq!(
        MeshRegistry::try_new(&[entry(AIR), entry(STONE)], &visibility(2), AIR, AIR).unwrap_err(),
        KernelError::InvalidRegistry,
    );
    assert_eq!(
        MeshRegistry::try_new(&[entry(AIR), entry(LAMP)], &visibility(2), AIR, STONE).unwrap_err(),
        KernelError::InvalidRegistry,
    );
    assert_eq!(
        MeshRegistry::try_new(&[entry(STONE), entry(LAMP)], &visibility(2), AIR, STONE)
            .unwrap_err(),
        KernelError::InvalidRegistry,
    );
}

#[test]
fn registry_entry_ranges_match_the_byte_lane() {
    let ok = |second: MeshRegistryEntry| {
        MeshRegistry::try_new(&[entry(AIR), second], &visibility(2), AIR, STONE)
    };

    let mut fluid = entry(STONE);
    fluid.fluid_height = 1;
    assert!(
        ok(fluid).is_ok(),
        "fluid height 1 is a legal isolated level"
    );

    let mut over_fluid = entry(STONE);
    over_fluid.fluid_height = 15;
    assert_eq!(
        ok(over_fluid).unwrap_err(),
        KernelError::InvalidRegistry,
        "fluid height 15 is reserved for the mesher's full-cell case",
    );

    let mut short = entry(STONE);
    short.block_top_raw = 14;
    assert!(ok(short).is_ok());
    let mut over_top = entry(STONE);
    over_top.block_top_raw = 15;
    assert_eq!(ok(over_top).unwrap_err(), KernelError::InvalidRegistry);

    let mut mutex = entry(STONE);
    mutex.fluid_height = 1;
    mutex.block_top_raw = 1;
    assert_eq!(
        ok(mutex).unwrap_err(),
        KernelError::InvalidRegistry,
        "fluid and short-block geometry must not share one entry",
    );

    let mut bed = entry(STONE);
    bed.model = MeshModel::Bed;
    assert!(ok(bed).is_ok(), "model tag 6 is the bed form");

    let mut bright = entry(STONE);
    bright.emission = 15;
    assert!(ok(bright).is_ok());
    let mut over_bright = entry(STONE);
    over_bright.emission = 16;
    assert_eq!(
        ok(over_bright).unwrap_err(),
        KernelError::EmissionOutOfRange
    );

    let mut attenuating = entry(STONE);
    attenuating.light_attenuation = 1;
    assert!(ok(attenuating).is_ok());
    let mut over_attenuating = entry(STONE);
    over_attenuating.light_attenuation = 2;
    assert_eq!(
        ok(over_attenuating).unwrap_err(),
        KernelError::InvalidRegistry,
        "the registry supports only zero or unit light dampening",
    );
}

#[test]
fn registry_rejects_invalid_semantics_at_construction() {
    let mut bad = entry(STONE);
    bad.light_attenuation = 2;
    assert_eq!(
        MeshRegistry::try_new(&[entry(AIR), bad], &visibility(2), AIR, STONE).unwrap_err(),
        KernelError::InvalidRegistry,
    );
}

#[test]
fn typed_light_accepts_valid_sections_and_unknown_block_ids() {
    let mut lamp = entry(LAMP);
    lamp.emission = 15;
    let registry = MeshRegistry::try_new(
        &[entry(AIR), entry(STONE), lamp],
        &visibility(3),
        AIR,
        STONE,
    )
    .unwrap();

    let mut bright = Section::air();
    bright.blocks[cell(8, 8, 8)] = LAMP;
    bright.blocks[cell(9, 8, 8)] = UNKNOWN;
    let bright = bright.view(&registry);

    let mut scratch = MeshScratch::try_new().unwrap();
    assert_eq!(build_light(&bright, &mut scratch), Ok(()));

    let dark = Section::air();
    let dark = dark.view(&registry);
    assert_eq!(build_light(&dark, &mut scratch), Ok(()));
}

#[test]
fn registry_water_overlay_emits_water_quads_for_waterlogged_sub_boxes() {
    use engine::native::contracts::SubBox;

    const WL_SLAB: u16 = 2;
    const WATER_MAT: u16 = 100;
    let slab = MeshRegistryEntry {
        id: WL_SLAB,
        opaque: false,
        emission: 0,
        material: [7; 6],
        fluid_height: 14,
        light_attenuation: 1,
        block_top_raw: 0,
        model: MeshModel::SubBoxes,
    };
    let registry = MeshRegistry::try_new_with_boxes(
        &[entry(AIR), entry(STONE), slab],
        &visibility(3),
        &[SubBox::new([0, 0, 0], [16, 8, 16])],
        &[(0, 0), (0, 0), (0, 1)],
        AIR,
        STONE,
    )
    .unwrap()
    .with_water_overlay(WATER_MAT, &[WL_SLAB])
    .unwrap();
    assert_eq!(registry.water_overlay_material(), Some(WATER_MAT));
    assert!(registry.is_waterlogged(WL_SLAB));
    assert!(!registry.is_waterlogged(STONE));

    let mut sec = Section::air();
    sec.blocks[cell(4, 4, 4)] = WL_SLAB;
    let mut scratch = MeshScratch::try_new().unwrap();
    let mut dst = vec![MeshQuad::default(); 32];
    let count = NativeMesh
        .mesh(&sec.view(&registry), &mut scratch, &mut dst)
        .unwrap();
    let quads = &dst[..count];
    assert_eq!(quads.iter().filter(|q| q.sub_bounds().is_some()).count(), 6);
    assert_eq!(
        quads
            .iter()
            .filter(|q| q.sub_bounds().is_none() && q.material() == WATER_MAT)
            .count(),
        6
    );
}
