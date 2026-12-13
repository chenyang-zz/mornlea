use super::{
    MeshModel, MeshRegistry, MeshRegistryEntry, MeshScratch, TYPED_AIR, TYPED_STONE, TypedFixture,
    typed_entry, typed_level,
};
use crate::light::{SceneLightTable, build_light_view, build_scene_light};

const WATER: u16 = 27;
const TORCH: u16 = 71;
const BED: u16 = 76;
const SNOW: u16 = 85;
const LOW_SLAB: u16 = 40_000;

fn registry() -> MeshRegistry {
    let entries = [
        typed_entry(TYPED_AIR, 0),
        typed_entry(TYPED_STONE, 0),
        MeshRegistryEntry {
            fluid_height: 14,
            light_attenuation: 1,
            ..typed_entry(WATER, 0)
        },
        MeshRegistryEntry {
            model: MeshModel::StandingTorch,
            ..typed_entry(TORCH, 14)
        },
        MeshRegistryEntry {
            model: MeshModel::Bed,
            ..typed_entry(BED, 0)
        },
        MeshRegistryEntry {
            block_top_raw: 1,
            ..typed_entry(SNOW, 0)
        },
        MeshRegistryEntry {
            block_top_raw: 7,
            ..typed_entry(LOW_SLAB, 0)
        },
    ];
    MeshRegistry::try_new(&entries, &[0; 7], TYPED_AIR, TYPED_STONE).unwrap()
}

#[test]
fn short_roof_takes_sun_on_top_and_seals_the_room_below() {
    let registry = registry();
    let mut fixture = TypedFixture::new();
    fixture.blocks.fill(TYPED_STONE);
    fixture.set_height_section(8, 8, 31);
    fixture.set_height(8, 8, 16);
    for y in 1..32 {
        fixture.set_block(8, y, 8, TYPED_AIR);
    }
    let mut scratch = MeshScratch::try_new().unwrap();
    for roof in [LOW_SLAB, BED, SNOW] {
        fixture.set_block(8, 16, 8, roof);
        scratch.queue.fill(u32::MAX);
        scratch.levels.fill(255);
        build_scene_light(&fixture.view(&registry), &mut scratch).unwrap();
        assert_eq!(typed_level(&scratch, 8, 16, 8), 0xf0);
        assert_eq!(typed_level(&scratch, 8, 15, 8), 0);
    }
    fixture.set_block(8, 16, 8, TYPED_AIR);
    build_scene_light(&fixture.view(&registry), &mut scratch).unwrap();
    assert_eq!(typed_level(&scratch, 8, 1, 8), 0xf0);
}

#[test]
fn upward_and_downward_block_light_stop_at_the_same_floor() {
    let registry = registry();
    let mut fixture = TypedFixture::new();
    fixture.blocks.fill(TYPED_STONE);
    fixture.set_block(8, 0, 8, LOW_SLAB);
    let mut scratch = MeshScratch::try_new().unwrap();
    for (source, target, inside) in [(1, -1, 13), (-1, 1, 0)] {
        fixture.set_block(8, source, 8, TORCH);
        fixture.set_block(8, target, 8, TYPED_AIR);
        build_scene_light(&fixture.view(&registry), &mut scratch).unwrap();
        assert_eq!(typed_level(&scratch, 8, source, 8), 14);
        assert_eq!(typed_level(&scratch, 8, 0, 8), inside);
        assert_eq!(typed_level(&scratch, 8, target, 8), 0);
    }
}

#[test]
fn partial_sides_leave_a_path_across_the_chunk_border() {
    let registry = registry();
    let mut fixture = TypedFixture::new();
    fixture.blocks.fill(TYPED_STONE);
    for (x, id) in [
        (16, TORCH),
        (15, LOW_SLAB),
        (14, BED),
        (13, SNOW),
        (12, WATER),
        (11, TYPED_AIR),
    ] {
        fixture.set_block(x, 8, 8, id);
    }
    let mut scratch = MeshScratch::try_new().unwrap();
    build_scene_light(&fixture.view(&registry), &mut scratch).unwrap();
    for x in 11..=16 {
        assert_eq!(typed_level(&scratch, x, 8, 8), (x - 2) as u8);
    }
    fixture.set_block(15, 8, 8, 60_000);
    build_scene_light(&fixture.view(&registry), &mut scratch).unwrap();
    assert_eq!(typed_level(&scratch, 14, 8, 8), 0);
}

#[test]
fn scene_preserves_both_channels_for_unshaped_materials() {
    let registry = registry();
    let mut fixture = TypedFixture::new();
    let mut scene = MeshScratch::try_new().unwrap();
    let mut shared = MeshScratch::try_new().unwrap();
    for (i, section) in fixture.blocks.chunks_exact_mut(4096).enumerate() {
        for (y, layer) in section.chunks_exact_mut(256).enumerate() {
            if i % 4 == 0 {
                layer.fill(if y < 5 { WATER } else { TYPED_AIR });
            } else {
                for (j, id) in layer.iter_mut().enumerate() {
                    *id = match (i * 119 + j * 71 + y * 17) % 521 {
                        0 => TORCH,
                        1..=51 => WATER,
                        52..=119 => TYPED_STONE,
                        120 => 60_000,
                        _ => TYPED_AIR,
                    };
                }
            }
        }
    }
    for (i, heights) in fixture.heights.iter_mut().enumerate() {
        fixture.heights_present[i] = i % 3 != 0;
        for (j, height) in heights.iter_mut().enumerate() {
            *height = (j % 64) as i16 - 32;
        }
    }
    let view = fixture.view(&registry);
    build_scene_light(&view, &mut scene).unwrap();
    build_light_view(&view, &mut shared).unwrap();
    assert!(scene.levels == shared.levels);
}

#[test]
fn scene_direct_ray_matches_the_local_edit_rule_for_every_height() {
    let registry = registry();
    let mut fixture = TypedFixture::new();
    fixture.set_height_section(0, 0, -17);
    for x in 0..16 {
        for z in 0..16 {
            fixture.set_height(x, z, ((x * 16 + z) % 50 - 17) as i16);
            for (y, id) in [
                (21, LOW_SLAB),
                (16, WATER),
                (3, BED),
                (-8, SNOW),
                (-14, TYPED_STONE),
            ] {
                fixture.set_block(x, y, z, id);
            }
        }
    }
    let mut scratch = MeshScratch::try_new().unwrap();
    let view = fixture.view(&registry);
    let table = SceneLightTable::new(&view).unwrap();
    build_scene_light(&view, &mut scratch).unwrap();
    use crate::light::LightAccess;
    for x in 0..16 {
        for z in 0..16 {
            let mut above = Default::default();
            let mut sun = false;
            for y in (-16..32).rev() {
                let cell = table.get(view.block(x, y, z));
                sun = cell.sunlit(above, sun, y, view.height(x, z));
                assert_eq!(typed_level(&scratch, x, y, z) >> 4 == 15, sun);
                above = cell;
            }
        }
    }
}
