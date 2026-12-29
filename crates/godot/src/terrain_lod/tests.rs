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
    FarQuad, LOD_TILE_COLUMNS, block_tint_rgb, decode_far_quads, decode_lod_quads,
};
use super::{
    FarTerrainAction, FarTileBookkeeping, FarTileKey, FarTileVersion, extract_far_actions,
    far_daylight_brightness,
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
        assert!((vertex[1] - 65.0).abs() < 1e-5);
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
    ];
    for (extended, default_id) in pairs {
        assert_eq!(
            block_tint_rgb(extended),
            block_tint_rgb(default_id),
            "extended state {extended} vs default {default_id}"
        );
    }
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
