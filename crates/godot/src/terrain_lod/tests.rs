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
    decode_lod_quads, effective_far_material, face_shade_factor,
};
use super::{
    FarTerrainAction, FarTileBookkeeping, FarTileKey, FarTileVersion,
    GPU_FAR_UPLOAD_BUDGET_PER_FRAME, extract_far_actions, far_daylight_brightness,
};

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
    assert_eq!(block_tint_rgb(blocks::LAVA_SOURCE), [0.92, 0.36, 0.08]);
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
fn far_decode_applies_cliff_strata_and_near_shading() {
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
    let step_grass = FarQuad {
        face: LodFace::PosX,
        d: 1,
        shade: 153,
        ..top_grass
    };
    let shallow_cliff = FarQuad {
        face: LodFace::PosX,
        d: 2,
        shade: 153,
        ..top_grass
    };
    let shallow_snow = FarQuad {
        face: LodFace::PosX,
        d: 2,
        material: blocks::SNOW_BLOCK,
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

    assert_eq!(effective_far_material(top_grass), blocks::GRASS);
    assert_eq!(effective_far_material(step_grass), blocks::GRASS);
    assert_eq!(effective_far_material(shallow_cliff), blocks::DIRT);
    assert_eq!(effective_far_material(shallow_snow), blocks::SNOW_BLOCK);
    assert_eq!(effective_far_material(tall_cliff), blocks::STONE);
    assert!((face_shade_factor(LodFace::Top, 255) - 1.0).abs() < 1e-6);
    assert!((face_shade_factor(LodFace::PosZ, 204) - 0.84 * 0.69).abs() < 1e-6);
    assert!((face_shade_factor(LodFace::PosX, 153) - 0.68 * 0.69).abs() < 1e-6);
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

#[test]
fn extended_block_states_match_their_default_block_tints() {
    use blocks::{
        Axis, BlockId, BlockState, ChestType, DoorHalf, DoorHinge, DripstoneThickness,
        HorizontalFacing, PlantHalf, VerticalDirection, WoodSpecies,
    };

    let pairs = [
        (BlockState::oak_log(Axis::X).id(), blocks::OAK_LOG),
        (
            BlockState::wood_log(WoodSpecies::Birch, Axis::X).id(),
            blocks::BIRCH_LOG,
        ),
        (
            BlockState::wood_log(WoodSpecies::Spruce, Axis::Z).id(),
            blocks::SPRUCE_LOG,
        ),
        (
            BlockState::furnace(HorizontalFacing::South, true).id(),
            blocks::FURNACE,
        ),
        (
            BlockState::chest(HorizontalFacing::East, ChestType::Left).id(),
            blocks::CHEST,
        ),
        (BlockState::leaves(7, true).unwrap().id(), blocks::LEAVES),
        (
            BlockState::wood_leaves(WoodSpecies::Acacia, 7, true)
                .unwrap()
                .id(),
            blocks::ACACIA_LEAVES,
        ),
        (
            BlockState::tall_grass(PlantHalf::Upper).id(),
            blocks::TALL_GRASS_LOWER,
        ),
        (
            BlockState::large_fern(PlantHalf::Upper).id(),
            blocks::LARGE_FERN_LOWER,
        ),
        (BlockState::sugar_cane(5).unwrap().id(), blocks::SUGAR_CANE),
        (BlockState::cactus(7).unwrap().id(), blocks::CACTUS),
        (
            BlockState::door(
                HorizontalFacing::West,
                DoorHalf::Upper,
                DoorHinge::Right,
                true,
            )
            .id(),
            blocks::DOOR_LOWER_SOUTH_CLOSED,
        ),
        (blocks::LAVA_FALLING, blocks::LAVA_SOURCE),
        (blocks::LAVA_LEVEL_7, blocks::LAVA_SOURCE),
        (BlockState::basalt(Axis::X).id(), blocks::BASALT),
        (BlockState::basalt(Axis::Z).id(), blocks::BASALT),
        (
            BlockState::anvil(BlockId::Anvil, HorizontalFacing::East)
                .unwrap()
                .id(),
            blocks::ANVIL,
        ),
        (
            BlockState::anvil(BlockId::ChippedAnvil, HorizontalFacing::West)
                .unwrap()
                .id(),
            blocks::CHIPPED_ANVIL,
        ),
        (
            BlockState::anvil(BlockId::DamagedAnvil, HorizontalFacing::South)
                .unwrap()
                .id(),
            blocks::DAMAGED_ANVIL,
        ),
        (
            BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Base, true)
                .id(),
            blocks::POINTED_DRIPSTONE,
        ),
        (BlockState::fire(1).unwrap().id(), blocks::FIRE),
        (BlockState::fire(15).unwrap().id(), blocks::FIRE),
    ];
    for (extended, default_id) in pairs {
        assert_eq!(
            block_tint_rgb(extended),
            block_tint_rgb(default_id),
            "extended state {extended} vs default {default_id}"
        );
    }
    for face in [
        LodFace::Top,
        LodFace::PosX,
        LodFace::NegX,
        LodFace::PosZ,
        LodFace::NegZ,
    ] {
        for age in 0..=15u8 {
            let id = BlockState::fire(age).unwrap().id();
            assert_eq!(block_atlas_layer(id, face), Some(255));
        }
        assert_eq!(block_atlas_layer(blocks::SOUL_FIRE, face), Some(452));
        assert_eq!(block_atlas_layer(blocks::NETHERRACK, face), Some(453));
        assert_eq!(
            block_atlas_layer(blocks::TNT, face),
            Some(if face == LodFace::Top { 456 } else { 455 })
        );
    }
    assert_eq!(block_tint_rgb(blocks::TNT), [0.84, 0.22, 0.18]);
    assert_eq!(
        block_atlas_layer(blocks::REDSTONE_TORCH, LodFace::Top),
        Some(459)
    );
    assert_eq!(
        block_atlas_layer(
            BlockState::redstone_torch(blocks::TorchMount::WallPosX, false).id(),
            LodFace::Top
        ),
        Some(460)
    );
    assert_eq!(
        block_atlas_layer(blocks::SEA_LANTERN, LodFace::Top),
        Some(461)
    );
    let jack_north = BlockState::jack_o_lantern(HorizontalFacing::North).id();
    assert_eq!(block_atlas_layer(jack_north, LodFace::Top), Some(218));
    assert_eq!(block_atlas_layer(jack_north, LodFace::NegZ), Some(462));
    assert_eq!(block_atlas_layer(jack_north, LodFace::PosZ), Some(219));
    assert_eq!(
        block_atlas_layer(blocks::SOUL_TORCH, LodFace::PosX),
        Some(463)
    );
    assert_eq!(
        block_atlas_layer(blocks::SOUL_LANTERN, LodFace::Top),
        Some(464)
    );
    assert_eq!(
        block_atlas_layer(blocks::SOUL_CAMPFIRE, LodFace::Top),
        Some(465)
    );
    assert_eq!(
        block_atlas_layer(blocks::SOUL_CAMPFIRE, LodFace::PosX),
        Some(268)
    );
    assert_eq!(
        block_atlas_layer(
            BlockState::soul_campfire(HorizontalFacing::North, false, false, false).id(),
            LodFace::Top
        ),
        Some(268)
    );
    assert_eq!(
        block_atlas_layer(blocks::REDSTONE_LAMP, LodFace::Top),
        Some(466)
    );
    assert_eq!(
        block_atlas_layer(BlockState::redstone_lamp(true).id(), LodFace::Top),
        Some(467)
    );
    assert_eq!(
        block_atlas_layer(blocks::SHROOMLIGHT, LodFace::Top),
        Some(468)
    );
    assert_eq!(
        block_atlas_layer(blocks::MAGMA_BLOCK, LodFace::Top),
        Some(469)
    );
    assert_eq!(
        block_atlas_layer(blocks::CRYING_OBSIDIAN, LodFace::Top),
        Some(470)
    );
    assert_ne!(
        block_tint_rgb(blocks::SOUL_TORCH),
        block_tint_rgb(blocks::REDSTONE_TORCH)
    );
    assert_ne!(
        block_tint_rgb(blocks::SEA_LANTERN),
        block_tint_rgb(blocks::SHROOMLIGHT)
    );
    assert_ne!(
        block_tint_rgb(blocks::MAGMA_BLOCK),
        block_tint_rgb(blocks::CRYING_OBSIDIAN)
    );
    assert_eq!(
        block_tint_rgb(BlockState::redstone_lamp(true).id()),
        block_tint_rgb(blocks::REDSTONE_LAMP)
    );
    assert_ne!(
        block_tint_rgb(blocks::SOUL_FIRE),
        block_tint_rgb(blocks::FIRE)
    );
    assert_ne!(
        block_tint_rgb(blocks::NETHERRACK),
        block_tint_rgb(blocks::STONE)
    );
    assert_ne!(
        block_tint_rgb(blocks::RED_SAND),
        block_tint_rgb(blocks::SAND)
    );
    assert_ne!(
        block_tint_rgb(blocks::WHITE_CONCRETE_POWDER),
        block_tint_rgb(blocks::WHITE_CONCRETE)
    );
    assert_ne!(
        block_tint_rgb(blocks::ANVIL),
        block_tint_rgb(blocks::DAMAGED_ANVIL)
    );
    assert_ne!(
        block_tint_rgb(blocks::DRAGON_EGG),
        block_tint_rgb(blocks::POINTED_DRIPSTONE)
    );
    assert_ne!(
        block_tint_rgb(blocks::OBSIDIAN),
        block_tint_rgb(blocks::BLUE_ICE)
    );
    assert_ne!(
        block_tint_rgb(blocks::SOUL_SOIL),
        block_tint_rgb(blocks::FIRE)
    );
    assert_ne!(
        block_tint_rgb(blocks::BIRCH_LOG),
        block_tint_rgb(blocks::SPRUCE_LOG)
    );
    assert_ne!(
        block_tint_rgb(blocks::DANDELION),
        block_tint_rgb(blocks::CORNFLOWER)
    );
    assert_ne!(
        block_tint_rgb(blocks::PUMPKIN),
        block_tint_rgb(blocks::MELON)
    );
    assert_ne!(
        block_tint_rgb(blocks::ORANGE_WOOL),
        block_tint_rgb(blocks::BLUE_WOOL)
    );
    assert_ne!(
        block_tint_rgb(blocks::SANDSTONE),
        block_tint_rgb(blocks::COAL_BLOCK)
    );
    assert_eq!(
        block_tint_rgb(blocks::BlockState::barrel(blocks::Facing6::Up, true).id()),
        block_tint_rgb(blocks::BARREL)
    );
    assert_eq!(
        block_tint_rgb(blocks::BLOCK_ID_MAX),
        block_tint_rgb(blocks::BLOCK_ID_MAX)
    );
}
