use ::client::contracts::{
    ConfirmedRevision, FAMILY_TERRAIN, FamilyKey, FamilyOperation, RecordHeader, SessionEpoch,
};
use ::client::presentation::frame::{FamilyFrame, FamilyRecords, PresentationFrame, TerrainRecord};
use ::client::{
    LightSummary, LodFace, LodQuad, PreparedResourceKey, TerrainKey, TerrainMaterial,
    TerrainVisibility, TilePos,
};
use domain::{Dimension, blocks};

use super::decode::{
    FAR_LOD_Y_BIAS, FarQuad, LOD_TILE_COLUMNS, block_atlas_layer, block_tint_rgb, decode_far_quads,
    decode_far_software_from_iter, decode_lod_quads, effective_far_material, face_shade_factor,
};
use super::{
    FarTerrainAction, FarTileBookkeeping, FarTileKey, FarTileVersion,
    GPU_FAR_UPLOAD_BUDGET_PER_FRAME, extract_far_actions, far_daylight_brightness,
};
use crate::quad_decode::Face;

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[test]
fn decoded_far_faces_have_outward_godot_cw_winding_and_exact_world_alignment() {
    let tile = TilePos::new(-2, 3);
    let base_x = tile.x() * LOD_TILE_COLUMNS;
    let base_z = tile.z() * LOD_TILE_COLUMNS;
    let quads = [
        FarQuad {
            x: base_x + 4,
            z: base_z + 8,
            y: 64,
            w: 4,
            d: 8,
            face: LodFace::Top,
            material: blocks::GRASS,
            shade: 255,
        },
        FarQuad {
            x: base_x + 7,
            z: base_z + 8,
            y: 60,
            w: 4,
            d: 5,
            face: LodFace::PosX,
            material: blocks::STONE,
            shade: 153,
        },
        FarQuad {
            x: base_x + 4,
            z: base_z + 8,
            y: 60,
            w: 4,
            d: 5,
            face: LodFace::NegX,
            material: blocks::DIRT,
            shade: 153,
        },
        FarQuad {
            x: base_x + 4,
            z: base_z + 15,
            y: 60,
            w: 4,
            d: 5,
            face: LodFace::PosZ,
            material: blocks::SAND,
            shade: 204,
        },
        FarQuad {
            x: base_x + 4,
            z: base_z + 8,
            y: 60,
            w: 4,
            d: 5,
            face: LodFace::NegZ,
            material: blocks::WATER_SOURCE,
            shade: 204,
        },
    ];

    let mesh = decode_far_quads(tile, quads);
    assert_eq!(mesh.origin, [base_x as f32, 0.0, base_z as f32]);
    assert_eq!(mesh.positions.len(), 20);
    assert_eq!(mesh.indices.len(), 30);

    for vertex in &mesh.positions[0..4] {
        assert!((vertex[1] - (65.0 + FAR_LOD_Y_BIAS)).abs() < 1e-5);
    }

    for tri in mesh.indices.chunks_exact(3) {
        let v0 = mesh.positions[tri[0] as usize];
        let v1 = mesh.positions[tri[1] as usize];
        let v2 = mesh.positions[tri[2] as usize];
        let n = mesh.normals[tri[0] as usize];
        let front = cross(sub(v2, v0), sub(v1, v0));
        assert!(
            dot(front, n) > 0.0,
            "triangle winding disagreed with normal {n:?}: front={front:?}"
        );
    }

    assert!(mesh.colors[0][1] > 0.6);
    assert_ne!(
        block_tint_rgb(blocks::GRASS),
        block_tint_rgb(blocks::WATER_SOURCE)
    );
    assert_eq!(block_tint_rgb(999), block_tint_rgb(999));

    let empty = decode_lod_quads(tile, &[LodQuad::default()]);
    assert!(empty.is_empty());
}

#[test]
fn far_bookkeeping_extracts_far_records_dedups_versions_and_evicts_on_remove_or_dimension_change() {
    let epoch = SessionEpoch::try_new(1).unwrap();
    let overworld = Dimension::new(0).unwrap();
    let other_dim = Dimension::new(1).unwrap();
    let tile = TilePos::new(1, -1);
    let key = TerrainKey::LodTile(tile);
    let header_upsert = RecordHeader::try_new(
        epoch,
        ConfirmedRevision::new(2),
        Some(2),
        FamilyOperation::Upsert,
    )
    .unwrap();
    let header_remove = RecordHeader::try_new(
        epoch,
        ConfirmedRevision::new(3),
        Some(3),
        FamilyOperation::Remove,
    )
    .unwrap();
    let resource = PreparedResourceKey::try_new(epoch, overworld, key, 1, 1, 7).unwrap();

    let upsert_record = TerrainRecord::try_new(
        header_upsert,
        overworld,
        key,
        1,
        1,
        TerrainMaterial::Opaque,
        TerrainVisibility::Far,
        LightSummary::try_new(15, 0).unwrap(),
        Some(resource),
    )
    .unwrap();
    let remove_record = TerrainRecord::try_new(
        header_remove,
        overworld,
        key,
        1,
        1,
        TerrainMaterial::Opaque,
        TerrainVisibility::Far,
        LightSummary::try_new(15, 0).unwrap(),
        None,
    )
    .unwrap();

    let frame = PresentationFrame::try_new(
        epoch,
        ConfirmedRevision::new(2),
        10,
        vec![
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_TERRAIN).unwrap(),
                FamilyRecords::Terrain(vec![upsert_record]),
            )
            .unwrap(),
        ],
    )
    .unwrap();

    let actions = extract_far_actions(&frame);
    assert_eq!(actions.len(), 1);

    let mut book = FarTileBookkeeping::default();
    assert!(book.apply_action(actions[0]).is_empty());
    assert_eq!(book.pending_len(), 1);

    let pending = book.drain_pending();
    assert_eq!(pending.len(), 1);
    book.mark_uploaded(pending[0].key, pending[0].version);
    assert_eq!(book.active_len(), 1);

    assert!(book.apply_action(actions[0]).is_empty());
    assert_eq!(book.pending_len(), 0);

    let other_resource = PreparedResourceKey::try_new(epoch, other_dim, key, 2, 2, 8).unwrap();
    let other_action = FarTerrainAction::Upsert(super::PendingFarUpsert {
        key: FarTileKey {
            dimension: other_dim,
            tile,
        },
        version: FarTileVersion {
            generation: 2,
            content_revision: 2,
        },
        resource: other_resource,
    });
    let evicted = book.apply_action(other_action);
    assert_eq!(
        evicted,
        vec![FarTileKey {
            dimension: overworld,
            tile
        }]
    );

    let remove_frame = PresentationFrame::try_new(
        epoch,
        ConfirmedRevision::new(3),
        11,
        vec![
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_TERRAIN).unwrap(),
                FamilyRecords::Terrain(vec![remove_record]),
            )
            .unwrap(),
        ],
    )
    .unwrap();
    let remove_actions = extract_far_actions(&remove_frame);
    assert_eq!(
        remove_actions,
        vec![FarTerrainAction::Remove(FarTileKey {
            dimension: overworld,
            tile
        })]
    );

    assert!(far_daylight_brightness(1.0) > far_daylight_brightness(0.08));
}

#[test]
fn far_decode_applies_cliff_strata_near_shading_and_software_quad_mapping() {
    let tile = TilePos::new(1, -2);
    let base_x = tile.x() * LOD_TILE_COLUMNS;
    let base_z = tile.z() * LOD_TILE_COLUMNS;
    let top_grass = FarQuad {
        x: base_x,
        z: base_z,
        y: 64,
        w: 4,
        d: 4,
        face: LodFace::Top,
        material: blocks::GRASS,
        shade: 255,
    };
    let shallow_cliff = FarQuad {
        face: LodFace::PosX,
        d: 2,
        shade: 153,
        ..top_grass
    };
    let tall_cliff = FarQuad {
        face: LodFace::PosZ,
        d: 5,
        material: blocks::SNOW_BLOCK,
        shade: 204,
        ..top_grass
    };
    let unknown_block = FarQuad {
        face: LodFace::Top,
        material: 999,
        ..top_grass
    };

    assert_eq!(effective_far_material(top_grass), blocks::GRASS);
    assert_eq!(effective_far_material(shallow_cliff), blocks::DIRT);
    assert_eq!(effective_far_material(tall_cliff), blocks::STONE);
    assert!((face_shade_factor(LodFace::Top, 255) - 1.0).abs() < 1e-6);
    assert!((face_shade_factor(LodFace::PosZ, 204) - 0.84 * 0.69).abs() < 1e-6);
    assert!((face_shade_factor(LodFace::PosX, 153) - 0.68 * 0.69).abs() < 1e-6);

    let sw =
        decode_far_software_from_iter(tile, [top_grass, shallow_cliff, tall_cliff, unknown_block]);
    assert_eq!(sw.origin, [base_x as f32, 0.0, base_z as f32]);
    assert_eq!(sw.quads.len(), 4);
    assert_eq!(
        sw.quads[0].atlas_layer,
        block_atlas_layer(blocks::GRASS, LodFace::Top)
    );
    assert_eq!(sw.quads[0].cull_face, Face::PosY as u8);
    assert!((sw.quads[0].corners[0][1] - (65.0 + FAR_LOD_Y_BIAS)).abs() < 1e-5);
    assert_eq!(
        sw.quads[1].atlas_layer,
        block_atlas_layer(blocks::DIRT, LodFace::PosX)
    );
    assert_eq!(sw.quads[1].cull_face, Face::PosX as u8);
    assert_eq!(
        sw.quads[2].atlas_layer,
        block_atlas_layer(blocks::STONE, LodFace::PosZ)
    );
    assert_eq!(sw.quads[2].cull_face, Face::PosZ as u8);
    assert_eq!(sw.quads[3].atlas_layer, None);
    assert!(sw.quads[3].fallback_linear_rgb.iter().all(|c| *c > 0.0));
}

#[test]
fn far_bookkeeping_coalesces_same_frame_replacements_defers_cutouts_and_budgets_gpu() {
    let epoch = SessionEpoch::try_new(1).unwrap();
    let overworld = Dimension::new(0).unwrap();
    let mk_upsert = |tx: i32, tz: i32, rev: u64| {
        let tile = TilePos::new(tx, tz);
        let key = FarTileKey {
            dimension: overworld,
            tile,
        };
        let resource = PreparedResourceKey::try_new(
            epoch,
            overworld,
            TerrainKey::LodTile(tile),
            rev,
            rev,
            rev,
        )
        .unwrap();
        FarTerrainAction::Upsert(super::PendingFarUpsert {
            key,
            version: FarTileVersion {
                generation: rev,
                content_revision: rev,
            },
            resource,
        })
    };

    let mut book = FarTileBookkeeping::default();
    let k0 = FarTileKey {
        dimension: overworld,
        tile: TilePos::new(0, 0),
    };
    let k1 = FarTileKey {
        dimension: overworld,
        tile: TilePos::new(1, 0),
    };
    let k2 = FarTileKey {
        dimension: overworld,
        tile: TilePos::new(2, 0),
    };

    assert!(book.apply_actions([mk_upsert(0, 0, 1)], false).is_empty());
    let first = book.take_ready_pending(false, None);
    assert_eq!(first.len(), 1);
    book.mark_uploaded(first[0].key, first[0].version);

    let evicted = book.apply_actions([FarTerrainAction::Remove(k0), mk_upsert(0, 0, 2)], false);
    assert!(evicted.is_empty());
    assert_eq!(book.active_len(), 1);
    assert_eq!(book.pending_len(), 1);

    assert!(
        book.apply_actions([mk_upsert(1, 0, 1), mk_upsert(2, 0, 1)], true)
            .is_empty()
    );
    let ready_during_near = book.take_ready_pending(true, Some(GPU_FAR_UPLOAD_BUDGET_PER_FRAME));
    assert_eq!(ready_during_near.len(), 2);
    assert!(ready_during_near.iter().all(|item| item.key != k0));
    for item in ready_during_near {
        book.mark_uploaded(item.key, item.version);
    }
    assert_eq!(book.pending_len(), 1);

    assert!(
        book.apply_actions([FarTerrainAction::Remove(k1)], true)
            .is_empty()
    );
    assert_eq!(book.deferred_remove_len(), 1);
    assert_eq!(book.active_len(), 3);

    let flushed_evictions = book.apply_actions([], false);
    assert_eq!(flushed_evictions, vec![k1]);
    assert_eq!(book.deferred_remove_len(), 0);
    let ready_after = book.take_ready_pending(false, Some(GPU_FAR_UPLOAD_BUDGET_PER_FRAME));
    assert_eq!(ready_after.len(), 1);
    assert_eq!(ready_after[0].key, k0);
    assert_eq!(ready_after[0].version.content_revision, 2);
    let _ = k2;
}
