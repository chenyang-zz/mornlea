use super::*;
use crate::input::{typed_cell_index, typed_height_slot};
use crate::native::contracts::{MeshModel, MeshQuad};
use crate::native::mesh::mesh_scene;

struct World {
    blocks: Box<[u16; LIGHT_VOLUME]>,
    heights: [[i16; 256]; 9],
    present: [bool; 9],
    registry: MeshRegistry,
}

impl World {
    fn new() -> Self {
        let entries = [0, 1, 2, 3, 4, 5, 6, 40000].map(|id| MeshRegistryEntry {
            id,
            opaque: id == 1 || id == 2,
            emission: match id {
                3 => 14,
                6 => 7,
                40000 => 15,
                _ => 0,
            },
            material: [1; 6],
            fluid_height: if id == 4 { 14 } else { 0 },
            light_attenuation: u8::from(id == 4),
            block_top_raw: if id == 5 { 7 } else { 0 },
            model: if id == 3 {
                MeshModel::StandingTorch
            } else {
                MeshModel::Default
            },
        });
        let mut world = Self {
            blocks: vec![0; LIGHT_VOLUME].into_boxed_slice().try_into().unwrap(),
            heights: [[0; 256]; 9],
            present: [true; 9],
            registry: MeshRegistry::try_new(&entries, &[0, 0, 1, 1, 1, 1, 1, 1], 0, 1).unwrap(),
        };
        for x in -16..32 {
            for z in -16..32 {
                for y in -16..=0 {
                    world.blocks[typed_cell_index(x, y, z).unwrap()] = 2;
                }
            }
        }
        world
    }

    fn set(&mut self, x: i32, y: i32, z: i32, id: u16) {
        self.blocks[typed_cell_index(x, y, z).unwrap()] = id;
        let (col, cell) = typed_height_slot(x, z).unwrap();
        self.heights[col][cell] = (0..32)
            .rev()
            .find(|&y| self.blocks[typed_cell_index(x, y, z).unwrap()] != 0)
            .unwrap_or(-17) as i16;
    }
    fn view(&self) -> MeshView<'_> {
        MeshView {
            blocks: &self.blocks,
            heights_present: &self.present,
            heights: &self.heights,
            section_origin_y: 0,
            registry: &self.registry,
        }
    }
}

fn compare(actual: &MeshScratch, expected: &MeshScratch) {
    if let Some(i) = actual
        .levels
        .iter()
        .zip(expected.levels.iter())
        .position(|(a, b)| a != b)
    {
        panic!(
            "at {:?}, incremental {:#04x}, full {:#04x}",
            point(i),
            actual.levels[i],
            expected.levels[i]
        );
    }
}

#[test]
fn boundary_face_tracks_the_adjacent_chunk_and_its_light() {
    use crate::quad::Face;

    const AIR: u16 = 0;
    const STONE: u16 = 2;
    const TORCH: u16 = 3;
    let mut scratch = MeshScratch::try_new().unwrap();
    for (x, z, nx, nz, tx, tz, face) in [
        (0, 8, -1, 8, -1, 9, Face::NegX),
        (15, 8, 16, 8, 16, 9, Face::PosX),
        (8, 0, 8, -1, 9, -1, Face::NegZ),
        (8, 15, 8, 16, 9, 16, Face::PosZ),
    ] {
        let mut world = World::new();
        world.set(x, 8, z, STONE);
        let mut cache = SceneLighting::default();
        for (block, source, light) in [
            (AIR, AIR, Some(0xf0)),
            (AIR, TORCH, Some(0xfd)),
            (STONE, TORCH, None),
            (AIR, TORCH, Some(0xfd)),
            (AIR, AIR, Some(0xf0)),
        ] {
            world.set(nx, 8, nz, block);
            world.set(tx, 8, tz, source);
            let quads = mesh_scene(&world.view(), &mut scratch, Some(&mut cache)).unwrap();
            let mut faces = quads
                .iter()
                .filter(|q| (q.x(), q.y(), q.z(), q.face()) == (x as u8, 8, z as u8, face as u8));
            assert_eq!(
                faces.next().map(MeshQuad::light),
                light,
                "x={x}, z={z}, neighbor={block}"
            );
            assert!(faces.next().is_none());
        }
    }
}

#[test]
fn edits_match_the_full_light_volume_and_exact_geometry_across_sections() {
    let mut world = World::new();
    let mut cache = SceneLighting::default();
    let mut local = MeshScratch::try_new().unwrap();
    let mut full = MeshScratch::try_new().unwrap();
    for (x, y, z, id) in [
        (15, 1, 8, 4),
        (16, 1, 8, 3),
        (6, 1, 8, 3),
        (16, 1, 8, 0),
        (6, 1, 8, 0),
        (8, 16, 8, 40000),
        (8, 15, 8, 5),
        (8, 15, 8, 2),
        (8, 15, 8, 0),
        (8, 16, 8, 0),
        (8, 1, 8, 4),
        (8, 2, 8, 5),
        (8, 2, 8, 0),
    ] {
        world.set(x, y, z, id);
        local.levels.fill(0xff);
        let a = mesh_scene(&world.view(), &mut local, Some(&mut cache)).unwrap();
        let b = mesh_scene(&world.view(), &mut full, None).unwrap();
        assert!(!a.is_empty());
        assert_eq!(a, b);
        let count = a.len();
        compare(&local, &full);
        if (x, y, z, id) != (15, 1, 8, 4) {
            let visits = cache.visited.unwrap();
            assert!((1..LIGHT_VOLUME).contains(&visits));
            println!("edit {x} {y} {z} id={id} visits={visits} quads={count}");
        }
    }
}

#[test]
fn sparse_edits_near_faces_and_overlapping_light_cones_match_from_scratch() {
    let mut world = World::new();
    let mut cache = SceneLighting::default();
    let mut local = MeshScratch::try_new().unwrap();
    let mut full = MeshScratch::try_new().unwrap();
    let mut seed = 12345u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize
    };
    for _ in 0..96 {
        world.set(
            (next() % 24) as i32 - 4,
            (next() % 7) as i32 + 1,
            (next() % 24) as i32 - 4,
            [2, 3, 4, 5, 6, 40000][next() % 6],
        );
    }
    cache.update(&world.view(), &mut local).unwrap();
    for round in 0..30 {
        for _ in 0..4 {
            let x = [-16, 31, 0, 15, 16, 9, 8, 7][next() % 8];
            let y = [0, 1, 2, 5, 16, 31][next() % 6];
            let z = [-16, 31, -1, 15, 8, 7, 9][next() % 7];
            let id = [0, 0, 1, 2, 3, 4, 5, 6, 40000, 65535][next() % 10];
            world.set(x, y, z, id);
        }
        cache.update(&world.view(), &mut local).unwrap();
        build_scene_light(&world.view(), &mut full).unwrap();
        compare(&local, &full);
        assert!(cache.visited.is_some(), "full pass on sparse round {round}");
    }
}

#[test]
fn external_height_edits_and_rebuild_boundaries_are_exact() {
    let mut world = World::new();
    let mut cache = SceneLighting::default();
    let mut local = MeshScratch::try_new().unwrap();
    let mut full = MeshScratch::try_new().unwrap();
    let mut check = |view: MeshView<'_>| {
        local.levels.fill(0xaa);
        cache.update(&view, &mut local).unwrap();
        build_scene_light(&view, &mut full).unwrap();
        compare(&local, &full);
        cache.visited
    };
    assert_eq!(check(world.view()), None);
    assert_eq!(check(world.view()), Some(0));
    world.heights[4][42] = 200;
    assert!(check(world.view()).unwrap() > 0);
    world.heights[4][42] = 0;
    assert!(check(world.view()).unwrap() > 0);
    world.present[4] = false;
    assert_eq!(check(world.view()), None);
    world.present[4] = true;
    assert_eq!(check(world.view()), None);
    world.blocks[13 * 4096..14 * 4096].fill(3);
    assert_eq!(check(world.view()), None);
    world.registry.entries[3].emission = 8;
    assert_eq!(check(world.view()), None);
    assert_eq!(
        check(MeshView {
            section_origin_y: 16,
            ..world.view()
        }),
        None
    );
}

#[test]
fn invalid_inputs_never_publish_or_poison_a_retained_solution() {
    let mut world = World::new();
    let mut cache = SceneLighting::default();
    let mut scratch = MeshScratch::try_new().unwrap();
    mesh_scene(&world.view(), &mut scratch, Some(&mut cache)).unwrap();
    let mut bad_entries = world.registry.entries().to_vec();
    bad_entries[1].light_attenuation = 2;
    assert_eq!(
        MeshRegistry::try_new(
            &bad_entries,
            world.registry.visibility(),
            world.registry.air(),
            world.registry.barrier(),
        ),
        Err(KernelError::InvalidRegistry)
    );
    assert_eq!(
        mesh_scene(
            &MeshView {
                section_origin_y: i32::MAX,
                ..world.view()
            },
            &mut scratch,
            Some(&mut cache)
        ),
        Err(KernelError::InvalidInput)
    );
    world.set(8, 1, 8, 3);
    let actual = mesh_scene(&world.view(), &mut scratch, Some(&mut cache)).unwrap();
    let mut expected = MeshScratch::try_new().unwrap();
    let other = mesh_scene(&world.view(), &mut expected, None).unwrap();
    assert_eq!(actual, other);
    compare(&scratch, &expected);
}

#[test]
#[ignore = "manual timing, run in release mode"]
fn time_local_edits() {
    use std::{hint::black_box, time::Instant};
    for id in [2, 3, 5] {
        for mesh in [false, true] {
            for incremental in [false, true] {
                let mut world = World::new();
                let mut cache = SceneLighting::default();
                let mut local = MeshScratch::try_new().unwrap();
                let mut times = vec![];
                for run in 0..530 {
                    world.set(8, 1, 8, if run % 2 == 0 { id } else { 0 });
                    let start = Instant::now();
                    if mesh {
                        black_box(
                            mesh_scene(
                                &world.view(),
                                &mut local,
                                incremental.then_some(&mut cache),
                            )
                            .unwrap(),
                        );
                    } else if incremental {
                        cache.update(&world.view(), &mut local).unwrap();
                    } else {
                        build_scene_light(&world.view(), &mut local).unwrap();
                    }
                    black_box(&local.levels);
                    if run >= 30 {
                        times.push(start.elapsed().as_nanos())
                    }
                }
                times.sort_unstable();
                println!(
                    "id={id} mesh={mesh} incremental={incremental} p50={} p95={} mean={}",
                    times[249],
                    times[474],
                    times.iter().sum::<u128>() / 500
                );
            }
        }
    }
}
