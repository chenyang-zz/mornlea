use super::render_script::{
    SCRIPT_CUTOUT, SCRIPT_OPAQUE, SCRIPT_SCENARIO, SCRIPT_WATER, ScriptEvent, ScriptedBackend,
};
use super::{
    RendererFacts, SECTION_EDGE_BLOCKS, SECTION_SURFACE_CLASSES, SectionCoord, TerrainRenderer,
};
use crate::abi;
use crate::mesh_worker::SectionId;
use crate::quad_decode::{ExpandedVertex, QUAD_INDICES, SectionGeometry, SurfaceGeometry};
use godot::prelude::*;

fn scripted_renderer() -> (TerrainRenderer, ScriptedBackend) {
    ScriptedBackend::scripted_renderer()
}

fn vertex(layer: u16) -> ExpandedVertex {
    ExpandedVertex {
        position: [1.0, 2.0, 3.0],
        uv: [0.25, 0.75],
        layer,
        sky: 12,
        block: 3,
        shade: 0.9,
    }
}

fn quad_surface(layer: u16, quads: usize) -> SurfaceGeometry {
    SurfaceGeometry {
        vertices: vec![vertex(layer); quads * 4],
        indices: (0..quads)
            .flat_map(|quad| QUAD_INDICES.map(|index| index + (quad as u32) * 4))
            .collect(),
        cull_faces: Vec::new(),
    }
}

fn geometry(opaque: usize, cutout: usize, water: usize) -> SectionGeometry {
    SectionGeometry {
        opaque: quad_surface(11, opaque),
        cutout: quad_surface(12, cutout),
        water: quad_surface(28, water),
    }
}

fn section(dimension: u32, x: i32, revision: u64) -> SectionId {
    SectionId {
        dimension,
        x,
        y: 3,
        z: 7,
        revision,
    }
}

fn expected_origin(id: SectionId) -> Transform3D {
    Transform3D::new(
        Basis::IDENTITY,
        Vector3::new(
            (id.x as f32) * (SECTION_EDGE_BLOCKS as f32),
            (id.y as f32) * (SECTION_EDGE_BLOCKS as f32) - 64.0,
            (id.z as f32) * (SECTION_EDGE_BLOCKS as f32),
        ),
    )
}

#[test]
fn terrain_resources_maps_storage_section_y_to_world_height() {
    use super::section_transform;

    for (section_y, world_y) in [(0, -64.0), (4, 0.0), (23, 304.0)] {
        let coord = SectionCoord {
            dimension: 0,
            x: -2,
            y: section_y,
            z: 3,
        };
        assert_eq!(
            section_transform(&coord).origin,
            Vector3::new(-32.0, world_y, 48.0),
            "section Y is a zero-based storage index"
        );
    }
}

#[test]
fn terrain_resources_pins_the_frozen_section_bounds() {
    assert_eq!(SECTION_EDGE_BLOCKS, 16);
    assert_eq!(abi::MAX_SECTION_MESH_QUADS, 6 * 16 * 16 * 16);
    assert_eq!(SECTION_SURFACE_CLASSES, 3);
}

#[test]
fn terrain_resources_upsert_builds_surfaces_and_instance() {
    let (mut renderer, script) = scripted_renderer();
    let id = section(0, -3, 5);
    assert_eq!(renderer.upsert_section(id, &geometry(2, 1, 1)), Ok(()));

    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 1,
            surfaces: 3
        }
    );
    assert_eq!(
        script.events(),
        vec![
            ScriptEvent::MeshCreated { mesh: Rid::new(1) },
            ScriptEvent::SurfaceAdded {
                mesh: Rid::new(1),
                vertices: 8,
                material: SCRIPT_OPAQUE
            },
            ScriptEvent::SurfaceAdded {
                mesh: Rid::new(1),
                vertices: 4,
                material: SCRIPT_CUTOUT
            },
            ScriptEvent::SurfaceAdded {
                mesh: Rid::new(1),
                vertices: 4,
                material: SCRIPT_WATER
            },
            ScriptEvent::InstanceCreated {
                mesh: Rid::new(1),
                scenario: SCRIPT_SCENARIO,
                origin: expected_origin(id)
            },
        ]
    );
    assert!(script.free_history().is_empty());
    drop(renderer);
    assert_eq!(script.free_history(), vec![2, 1]);
}

#[test]
fn terrain_resources_upsert_skips_empty_surface_classes() {
    let (mut renderer, script) = scripted_renderer();
    assert_eq!(
        renderer.upsert_section(section(1, 2, 1), &geometry(0, 0, 3)),
        Ok(())
    );
    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 1,
            surfaces: 1
        }
    );
    let surfaces: Vec<ScriptEvent> = script
        .events()
        .into_iter()
        .filter(|event| matches!(event, ScriptEvent::SurfaceAdded { .. }))
        .collect();
    assert_eq!(
        surfaces,
        vec![ScriptEvent::SurfaceAdded {
            mesh: Rid::new(1),
            vertices: 12,
            material: SCRIPT_WATER
        }]
    );
}

#[test]
fn terrain_resources_replacement_swaps_the_whole_section() {
    let (mut renderer, script) = scripted_renderer();
    assert_eq!(
        renderer.upsert_section(section(0, 4, 5), &geometry(2, 0, 0)),
        Ok(())
    );
    let old_mesh = Rid::new(1);
    let old_instance = Rid::new(2);
    assert_eq!(
        renderer.upsert_section(section(0, 4, 6), &geometry(0, 1, 2)),
        Ok(())
    );

    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 1,
            surfaces: 2
        }
    );
    assert_eq!(script.free_history(), vec![2, 1]);
    assert!(!script.is_alive(old_mesh));
    assert!(!script.is_alive(old_instance));
    assert!(script.is_alive(Rid::new(3)));
    assert!(script.is_alive(Rid::new(4)));
    match script.events().last() {
        Some(ScriptEvent::Freed { rid }) => assert_eq!(*rid, old_mesh),
        other => panic!("expected the old mesh free last, got {other:?}"),
    }
}

#[test]
fn terrain_resources_refuses_stale_equal_and_zero_revisions() {
    let (mut renderer, script) = scripted_renderer();
    let id = section(0, 9, 7);
    assert_eq!(renderer.upsert_section(id, &geometry(1, 1, 1)), Ok(()));
    let events_before = script.events().len();

    for stale in [0, 7, 3] {
        assert_eq!(
            renderer.upsert_section(
                SectionId {
                    revision: stale,
                    ..id
                },
                &geometry(1, 0, 0)
            ),
            Err(abi::STATUS_INPUT_REJECTED)
        );
    }
    for stale in [0, 7, 2] {
        assert_eq!(
            renderer.drop_section(SectionId {
                revision: stale,
                ..id
            }),
            Err(abi::STATUS_INPUT_REJECTED)
        );
    }
    assert_eq!(script.events().len(), events_before);
    assert!(script.free_history().is_empty());
    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 1,
            surfaces: 3
        }
    );

    assert_eq!(
        renderer.upsert_section(SectionId { revision: 8, ..id }, &geometry(1, 0, 0)),
        Ok(())
    );
    assert_eq!(script.free_history().len(), 2);
}

#[test]
fn terrain_resources_failure_mid_surface_preserves_the_old_section() {
    for fail_at in 0..SECTION_SURFACE_CLASSES {
        let (mut renderer, script) = scripted_renderer();
        let first = section(0, 1, 10);
        assert_eq!(renderer.upsert_section(first, &geometry(2, 1, 1)), Ok(()));
        let old_mesh = Rid::new(1);
        let old_instance = Rid::new(2);
        let events_before = script.events().len();

        script.fail_surface_in(fail_at);
        let second = section(0, 1, 11);
        assert_eq!(
            renderer.upsert_section(second, &geometry(2, 1, 1)),
            Err(abi::STATUS_INTERNAL),
            "surface {fail_at} must fail the whole upsert"
        );

        assert!(script.is_alive(old_mesh));
        assert!(script.is_alive(old_instance));
        assert_eq!(script.free_history(), vec![3], "failure at {fail_at}");
        assert_eq!(
            renderer.facts(),
            RendererFacts {
                sections: 1,
                surfaces: 3
            }
        );
        assert_eq!(
            script.events().len(),
            events_before + 1 + fail_at + 1,
            "mesh creation, {fail_at} surfaces, and the rollback free; the failing surface records no event"
        );

        script.recover();
        assert_eq!(renderer.upsert_section(second, &geometry(1, 1, 1)), Ok(()));
        assert_eq!(script.free_history(), vec![3, 2, 1]);
        assert_eq!(
            renderer.facts(),
            RendererFacts {
                sections: 1,
                surfaces: 3
            }
        );
    }
}

#[test]
fn terrain_resources_failure_at_allocation_or_instance_preserves_the_old_section() {
    let (mut renderer, script) = scripted_renderer();
    assert_eq!(
        renderer.upsert_section(section(0, 2, 4), &geometry(1, 1, 1)),
        Ok(())
    );
    script.fail_mesh_create();
    assert_eq!(
        renderer.upsert_section(section(0, 2, 5), &geometry(1, 0, 0)),
        Err(abi::STATUS_INTERNAL)
    );
    assert!(script.free_history().is_empty());
    assert!(script.is_alive(Rid::new(1)) && script.is_alive(Rid::new(2)));
    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 1,
            surfaces: 3
        }
    );

    script.recover();
    script.fail_instance();
    assert_eq!(
        renderer.upsert_section(section(0, 2, 6), &geometry(1, 0, 0)),
        Err(abi::STATUS_INTERNAL)
    );
    assert_eq!(script.free_history(), vec![3]);
    assert!(script.is_alive(Rid::new(1)) && script.is_alive(Rid::new(2)));
    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 1,
            surfaces: 3
        }
    );

    script.recover();
    assert_eq!(
        renderer.upsert_section(section(0, 2, 6), &geometry(1, 0, 0)),
        Ok(())
    );
    assert_eq!(script.free_history(), vec![3, 2, 1]);
}

#[test]
fn terrain_resources_drop_frees_once_and_missing_drop_is_a_noop() {
    let (mut renderer, script) = scripted_renderer();
    assert_eq!(
        renderer.upsert_section(section(0, 3, 1), &geometry(1, 0, 1)),
        Ok(())
    );
    assert_eq!(renderer.drop_section(section(0, 3, 2)), Ok(()));

    assert_eq!(script.free_history(), vec![2, 1]);
    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 0,
            surfaces: 0
        }
    );

    let events_before = script.events().len();
    assert_eq!(renderer.drop_section(section(0, 3, 9)), Ok(()));
    assert_eq!(renderer.drop_section(section(4, 8, 1)), Ok(()));
    assert_eq!(script.events().len(), events_before);
}

#[test]
fn terrain_resources_dimensions_key_independently() {
    let (mut renderer, script) = scripted_renderer();
    let overworld = section(0, 6, 1);
    let depths = section(1, 6, 1);
    assert_eq!(
        renderer.upsert_section(overworld, &geometry(1, 0, 0)),
        Ok(())
    );
    assert_eq!(renderer.upsert_section(depths, &geometry(0, 0, 1)), Ok(()));

    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 2,
            surfaces: 2
        }
    );
    assert_eq!(
        renderer.sections_in_dimension(0),
        vec![SectionCoord::of(overworld)]
    );
    assert_eq!(
        renderer.sections_in_dimension(1),
        vec![SectionCoord::of(depths)]
    );
    assert!(renderer.sections_in_dimension(7).is_empty());

    assert_eq!(renderer.drop_section(section(0, 6, 2)), Ok(()));
    assert_eq!(script.free_history(), vec![2, 1]);
    assert!(script.is_alive(Rid::new(3)));
    assert!(script.is_alive(Rid::new(4)));
    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 1,
            surfaces: 1
        }
    );
}

#[test]
fn terrain_resources_reset_frees_every_section_in_coordinate_order() {
    let (mut renderer, script) = scripted_renderer();
    let first = section(0, 5, 1);
    let second = section(1, -1, 1);
    let third = section(0, -2, 1);
    for id in [first, second, third] {
        assert_eq!(renderer.upsert_section(id, &geometry(1, 0, 0)), Ok(()));
    }
    renderer.reset();
    assert_eq!(script.free_history(), vec![6, 5, 2, 1, 4, 3]);
    assert!(script.live_ids().is_empty());
    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 0,
            surfaces: 0
        }
    );

    assert_eq!(
        renderer.upsert_section(
            SectionId {
                revision: 1,
                ..first
            },
            &geometry(1, 0, 0)
        ),
        Ok(())
    );
    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 1,
            surfaces: 1
        }
    );
}

#[test]
fn terrain_resources_rejects_degenerate_geometry_without_backend_calls() {
    let (mut renderer, script) = scripted_renderer();
    assert_eq!(
        renderer.upsert_section(section(0, 1, 1), &geometry(0, 0, 0)),
        Err(abi::STATUS_INPUT_REJECTED)
    );
    let mut unindexed = geometry(1, 0, 0);
    unindexed.opaque.indices.clear();
    assert_eq!(
        renderer.upsert_section(section(0, 1, 1), &unindexed),
        Err(abi::STATUS_INPUT_REJECTED)
    );
    let oversized = SectionGeometry {
        opaque: SurfaceGeometry {
            vertices: vec![vertex(11); abi::MAX_SECTION_MESH_QUADS as usize * 4 + 1],
            indices: Vec::new(),
            cull_faces: Vec::new(),
        },
        cutout: SurfaceGeometry::default(),
        water: SurfaceGeometry::default(),
    };
    assert_eq!(
        renderer.upsert_section(section(0, 1, 1), &oversized),
        Err(abi::STATUS_INPUT_REJECTED)
    );
    assert!(script.events().is_empty());
    assert_eq!(
        renderer.facts(),
        RendererFacts {
            sections: 0,
            surfaces: 0
        }
    );
}

#[test]
fn terrain_resources_rid_allocation_is_unique_and_monotonic() {
    let (mut renderer, script) = scripted_renderer();
    let ids: Vec<SectionId> = (0..3).map(|index| section(0, index, 1)).collect();
    for id in &ids {
        assert_eq!(renderer.upsert_section(*id, &geometry(1, 1, 1)), Ok(()));
    }
    assert_eq!(renderer.drop_section(section(0, 0, 2)), Ok(()));
    renderer.reset();
    assert_eq!(
        renderer.upsert_section(
            SectionId {
                revision: 1,
                ..ids[0]
            },
            &geometry(1, 0, 0)
        ),
        Ok(())
    );

    let allocated = script.allocated();
    assert_eq!(allocated.len(), 8);
    assert!(allocated.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(script.live_ids(), vec![7, 8]);
    drop(renderer);
    assert!(script.live_ids().is_empty());
}

#[test]
fn terrain_resources_drop_without_reset_still_frees_everything() {
    let (mut renderer, script) = scripted_renderer();
    assert_eq!(
        renderer.upsert_section(section(0, 0, 1), &geometry(1, 1, 1)),
        Ok(())
    );
    assert_eq!(
        renderer.upsert_section(section(1, 0, 1), &geometry(0, 1, 0)),
        Ok(())
    );
    drop(renderer);
    assert_eq!(script.free_history(), vec![2, 1, 4, 3]);
    assert!(script.live_ids().is_empty());
}

#[test]
fn terrain_upload_preserves_vertex_order_and_lighting_channels() {
    let second = ExpandedVertex {
        position: [1.5, 0.125, 9.0],
        uv: [-1.0, 0.125],
        sky: 0,
        block: 15,
        shade: 0.25,
        ..vertex(164)
    };
    let surface = SurfaceGeometry {
        vertices: vec![vertex(11), second],
        indices: vec![],
        cull_faces: vec![],
    };
    let mut positions = [Vector3::ZERO; 2];
    let mut uvs = [Vector2::ZERO; 2];
    let mut custom = [[0.0; 4]; 2];
    super::write_vertex_channels(&surface, &mut positions, &mut uvs, &mut custom);
    assert_eq!(
        positions,
        [Vector3::new(1.0, 2.0, 3.0), Vector3::new(1.5, 0.125, 9.0)]
    );
    assert_eq!(uvs, [Vector2::new(0.25, 0.75), Vector2::new(-1.0, 0.125)]);
    assert_eq!(custom, [[0.9, 12.0, 3.0, 11.0], [0.25, 0.0, 15.0, 164.0]]);
}

#[test]
fn terrain_shaders_do_not_require_mesh_normals() {
    let strip_comments = |source: &str| {
        source
            .lines()
            .map(|line| line.split("//").next().unwrap())
            .collect::<String>()
    };
    for shader in [
        include_str!("../../../../godot/features/world/terrain_near/opaque.gdshader"),
        include_str!("../../../../godot/features/world/terrain_near/cutout.gdshader"),
        include_str!("../../../../godot/features/world/terrain_near/water.gdshader"),
    ] {
        let code = strip_comments(shader);
        assert!(code.contains("unshaded"));
        assert!(!code.contains("NORMAL"));
    }
    let shared = strip_comments(include_str!(
        "../../../../godot/features/world/terrain_near/shading.gdshaderinc"
    ));
    assert!(!shared.contains("NORMAL"));
}

#[test]
fn software_terrain_targets_apple_software_renderer_and_linux_llvmpipe() {
    use super::uses_software_terrain;

    for (os, adapter, expected) in [
        ("macos", "Apple Software Renderer", true),
        ("macos", "Apple M2", false),
        ("macos", "llvmpipe (LLVM 20.1.2, 256 bits)", false),
        ("linux", "llvmpipe (LLVM 20.1.2, 256 bits)", true),
        ("linux", "LLVMPIPE", true),
        ("linux", "AMD Radeon RX 7900 XTX", false),
        ("linux", "Apple Software Renderer", false),
        ("windows", "llvmpipe (LLVM 20.1.2, 256 bits)", false),
    ] {
        assert_eq!(
            uses_software_terrain(os, adapter),
            expected,
            "os={os} adapter={adapter}"
        );
    }
}

#[test]
fn terrain_resources_set_daylight_forwards_to_backend() {
    use super::{RenderBackend, TerrainMaterials};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct DaylightBackend {
        levels: Rc<RefCell<Vec<f32>>>,
    }

    impl RenderBackend for DaylightBackend {
        fn mesh_create(&self) -> Result<Rid, u32> {
            Err(abi::STATUS_INTERNAL)
        }

        fn mesh_add_surface(
            &self,
            _mesh: Rid,
            _surface: &SurfaceGeometry,
            _material: Rid,
        ) -> Result<(), u32> {
            Err(abi::STATUS_INTERNAL)
        }

        fn instance_create(
            &self,
            _mesh: Rid,
            _scenario: Rid,
            _transform: Transform3D,
        ) -> Result<Rid, u32> {
            Err(abi::STATUS_INTERNAL)
        }

        fn free_rid(&self, _rid: Rid) {}

        fn set_daylight(&self, daylight: f32) {
            self.levels.borrow_mut().push(daylight);
        }
    }

    let levels = Rc::new(RefCell::new(Vec::new()));
    let renderer = TerrainRenderer::new(
        Box::new(DaylightBackend {
            levels: Rc::clone(&levels),
        }),
        SCRIPT_SCENARIO,
        TerrainMaterials {
            opaque: SCRIPT_OPAQUE,
            cutout: SCRIPT_CUTOUT,
            water: SCRIPT_WATER,
        },
    );

    renderer.set_daylight(1.0);
    renderer.set_daylight(0.325);
    renderer.set_daylight(0.08);
    assert_eq!(*levels.borrow(), vec![1.0, 0.325, 0.08]);
}

#[test]
fn software_terrain_sanitizes_daylight_levels() {
    use super::software::sanitize_daylight;

    for (input, expected) in [
        (0.0, 0.0),
        (0.325, 0.325),
        (1.0, 1.0),
        (-0.5, 0.0),
        (1.5, 1.0),
        (f32::NAN, 0.0),
        (f32::INFINITY, 0.0),
        (f32::NEG_INFINITY, 0.0),
    ] {
        assert_eq!(sanitize_daylight(input), expected, "input={input}");
    }
}

#[test]
fn terrain_resources_forwards_atmosphere_and_far_tiles_and_clears_on_reset() {
    use super::{FarTileId, RenderBackend, SoftwareFarTile, TerrainAtmosphere, TerrainMaterials};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct FarCapture {
        atmospheres: Vec<TerrainAtmosphere>,
        upserted: Vec<FarTileId>,
        removed: Vec<FarTileId>,
        clears: usize,
    }

    struct FarBackend(Rc<RefCell<FarCapture>>);

    impl RenderBackend for FarBackend {
        fn mesh_create(&self) -> Result<Rid, u32> {
            Err(abi::STATUS_INTERNAL)
        }

        fn mesh_add_surface(
            &self,
            _mesh: Rid,
            _surface: &SurfaceGeometry,
            _material: Rid,
        ) -> Result<(), u32> {
            Err(abi::STATUS_INTERNAL)
        }

        fn instance_create(
            &self,
            _mesh: Rid,
            _scenario: Rid,
            _transform: Transform3D,
        ) -> Result<Rid, u32> {
            Err(abi::STATUS_INTERNAL)
        }

        fn free_rid(&self, _rid: Rid) {}

        fn uses_software_terrain(&self) -> bool {
            true
        }

        fn set_atmosphere(&self, atmosphere: TerrainAtmosphere) {
            self.0.borrow_mut().atmospheres.push(atmosphere);
        }

        fn upsert_far_tile(&self, key: FarTileId, _tile: SoftwareFarTile) {
            self.0.borrow_mut().upserted.push(key);
        }

        fn remove_far_tile(&self, key: FarTileId) {
            self.0.borrow_mut().removed.push(key);
        }

        fn clear_far_tiles(&self) {
            self.0.borrow_mut().clears += 1;
        }
    }

    let state = Rc::new(RefCell::new(FarCapture::default()));
    let mut renderer = TerrainRenderer::new(
        Box::new(FarBackend(Rc::clone(&state))),
        SCRIPT_SCENARIO,
        TerrainMaterials {
            opaque: SCRIPT_OPAQUE,
            cutout: SCRIPT_CUTOUT,
            water: SCRIPT_WATER,
        },
    );
    assert!(renderer.uses_software_terrain());
    let atmo = TerrainAtmosphere {
        daylight: 0.75,
        fog_color: [0.6, 0.7, 0.9],
        fog_density: 0.004,
    };
    renderer.set_atmosphere(atmo);
    let id = FarTileId {
        dimension: 0,
        x: 2,
        z: -3,
    };
    renderer.upsert_far_tile(id, SoftwareFarTile::default());
    renderer.remove_far_tile(id);
    renderer.reset();

    let captured = state.borrow();
    assert_eq!(captured.atmospheres, vec![atmo]);
    assert_eq!(captured.upserted, vec![id]);
    assert_eq!(captured.removed, vec![id]);
    assert_eq!(captured.clears, 1);
}
