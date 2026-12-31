use std::f32::consts::{FRAC_PI_2, PI, TAU};

use ::client::SessionPhase;
use ::client::contracts::{
    ConfirmedRevision, FAMILY_ACTORS, FAMILY_PLAYER_VIEW, FAMILY_SESSION, FAMILY_TERRAIN,
    FamilyKey, FamilyOperation, RecordHeader, SessionEpoch,
};
use ::client::preparation::{LightSummary, SectionKey, TerrainKey, TerrainVisibility};
use ::client::presentation::frame::{
    ActorDetail, ActorDimension, ActorId, ActorKind, ActorRecord, FamilyFrame, FamilyRecords,
    PlayerViewRecord, PresentationFrame, SessionRecord, TerrainMaterial, TerrainRecord,
};
use ::client::presentation::{BoundedText, MovementIntent, Pose, TextKind};
use domain::items::{
    ITEM_ANVIL, ITEM_APPLE, ITEM_ARROW, ITEM_BIRCH_LOG, ITEM_CACTUS, ITEM_CHIPPED_ANVIL,
    ITEM_DAMAGED_ANVIL, ITEM_DRAGON_EGG, ITEM_FEATHER, ITEM_FLINT, ITEM_FLINT_AND_STEEL,
    ITEM_GUNPOWDER, ITEM_IRON_INGOT, ITEM_MELON, ITEM_MELON_SLICE, ITEM_NETHERRACK,
    ITEM_POINTED_DRIPSTONE, ITEM_PUMPKIN, ITEM_RED_SAND, ITEM_SPRUCE_LOG, ITEM_STONE, ITEM_TNT,
    ITEM_WHITE_CONCRETE, ITEM_WHITE_CONCRETE_POWDER, ItemStack,
};
use domain::{
    ChunkPos, CompanionId, Dimension, DropId, FallingBlockId, HostileId, MiningState, PassiveId,
    PlayerId, PrimedTntId, ProjectileId,
};
use protocol::{
    HOSTILE_KIND_BONE_THROWER, HOSTILE_KIND_CREEPER, HOSTILE_KIND_NIGHTWALKER,
    PASSIVE_KIND_CHICKEN, PASSIVE_KIND_COW, PROJECTILE_KIND_ARROW, PROJECTILE_KIND_SHARD,
};

use super::EntityPresentationState;
use super::companions::CompanionPoolState;
use super::drops::{
    DROP_BASE_HEIGHT, DROP_BOB_AMPLITUDE, DROP_BOB_SPEED, DROP_SPIN_SPEED, DropPoolState,
    drop_phase_offset, item_fallback_color,
};
use super::falling_blocks::{FallingBlockPoolState, MAX_FALLING_BLOCKS, falling_block_visual_spec};
use super::interpolate::{HIT_FLASH_DURATION, SlotPool, SmoothPose};
use super::mobs::{HostileArchetype, MobPoolState, PassiveArchetype};
use super::name_tags::{
    NAME_TAG_HEIGHT_OFFSET, NAME_TAG_MAX_DISTANCE, NameTagKey, is_name_tag_visible,
};
use super::primed_tnt::{
    MAX_PRIMED_TNT, PrimedTntPoolState, primed_tnt_flash_active, primed_tnt_swell_scale,
};
use super::projectiles::{
    MAX_PROJECTILES, ProjectileArchetype, ProjectilePoolState, direction_to_quaternion,
    rotate_vec3_by_quat,
};

fn header(op: FamilyOperation) -> RecordHeader {
    RecordHeader::try_new(
        SessionEpoch::try_new(1).unwrap(),
        ConfirmedRevision::new(1),
        Some(1),
        op,
    )
    .unwrap()
}

fn uuid_v4(byte: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes[15] = byte;
    bytes
}

fn hostile_record(
    id: u64,
    op: FamilyOperation,
    pos: Option<[f64; 3]>,
    vel: Option<[f64; 3]>,
    archetype: u8,
    health: u8,
) -> ActorRecord {
    ActorRecord::try_new(
        header(op),
        ActorKind::Hostile,
        ActorId::Hostile(HostileId::try_new(id).unwrap()),
        ActorDimension::Known(Dimension::new(0).unwrap()),
        pos,
        pos.map(|_| 0.25),
        None,
        vel,
        (op == FamilyOperation::Upsert).then_some(ActorDetail::Hostile { archetype, health }),
    )
    .unwrap()
}

fn passive_record(
    id: u64,
    op: FamilyOperation,
    pos: Option<[f64; 3]>,
    archetype: Option<u8>,
    health: Option<u8>,
) -> ActorRecord {
    ActorRecord::try_new(
        header(op),
        ActorKind::Passive,
        ActorId::Passive(PassiveId::try_new(id).unwrap()),
        ActorDimension::Known(Dimension::new(0).unwrap()),
        pos,
        pos.map(|_| 0.0),
        None,
        None,
        (archetype.is_some() || health.is_some()).then_some(ActorDetail::Passive {
            archetype,
            health,
            despawn_reason: None,
        }),
    )
    .unwrap()
}

fn companion_record(
    id_byte: u8,
    op: FamilyOperation,
    dim: u8,
    pos: Option<[f64; 3]>,
    name: Option<&str>,
    reset: Option<bool>,
) -> ActorRecord {
    let detail = if op == FamilyOperation::Upsert {
        Some(ActorDetail::Companion {
            name: name.map(|s| BoundedText::try_new(s.to_owned(), TextKind::Name).unwrap()),
            reset,
        })
    } else {
        None
    };
    ActorRecord::try_new(
        header(op),
        ActorKind::Companion,
        ActorId::Companion(CompanionId::try_from_bytes(uuid_v4(id_byte)).unwrap()),
        ActorDimension::Known(Dimension::new(dim).unwrap()),
        pos,
        pos.map(|_| 0.4),
        pos.map(|_| -0.1),
        None,
        detail,
    )
    .unwrap()
}

fn remote_player_record(
    id_byte: u8,
    op: FamilyOperation,
    dim: u8,
    pos: Option<[f64; 3]>,
    display_name: Option<&str>,
    reset: Option<bool>,
) -> ActorRecord {
    let detail = if op == FamilyOperation::Upsert {
        Some(ActorDetail::RemotePlayer {
            display_name: display_name
                .map(|s| BoundedText::try_new(s.to_owned(), TextKind::Name).unwrap()),
            reset,
        })
    } else {
        None
    };
    ActorRecord::try_new(
        header(op),
        ActorKind::RemotePlayer,
        ActorId::RemotePlayer(PlayerId::try_from_bytes(uuid_v4(id_byte)).unwrap()),
        ActorDimension::Known(Dimension::new(dim).unwrap()),
        pos,
        pos.map(|_| 0.2),
        pos.map(|_| 0.0),
        None,
        detail,
    )
    .unwrap()
}

fn drop_record(
    slot: u8,
    generation: u32,
    op: FamilyOperation,
    pos: Option<[f64; 3]>,
    item_id: u16,
) -> ActorRecord {
    let id = DropId::try_new(0, ChunkPos::new(0, 0), slot, generation).unwrap();
    let detail = (op == FamilyOperation::Upsert).then(|| ActorDetail::Drop {
        block_index: 42,
        stack: ItemStack::try_new(item_id, 1, 0).unwrap(),
    });
    ActorRecord::try_new(
        header(op),
        ActorKind::Drop,
        ActorId::Drop(id),
        ActorDimension::DropRaw(0),
        pos,
        None,
        None,
        None,
        detail,
    )
    .unwrap()
}

fn projectile_record(
    id: u64,
    op: FamilyOperation,
    pos: Option<[f64; 3]>,
    vel: Option<[f64; 3]>,
    archetype: Option<u8>,
) -> ActorRecord {
    ActorRecord::try_new(
        header(op),
        ActorKind::Projectile,
        ActorId::Projectile(ProjectileId::try_new(id).unwrap()),
        ActorDimension::Known(Dimension::new(0).unwrap()),
        pos,
        None,
        None,
        vel,
        archetype.map(|code| ActorDetail::Projectile {
            archetype: Some(code),
        }),
    )
    .unwrap()
}

#[test]
fn slot_pool_allocates_reuses_retired_slot_and_enforces_capacity() {
    let mut pool: SlotPool<u32, u32> = SlotPool::new(2);
    assert_eq!(pool.capacity(), 2);
    assert_eq!(pool.upsert(10, || 100, |_| {}), Some((0, true)));
    assert_eq!(pool.upsert(20, || 200, |_| {}), Some((1, true)));
    assert_eq!(pool.upsert(30, || 300, |_| {}), None);
    assert_eq!(pool.active_count(), 2);

    assert_eq!(pool.remove(&10), Some((0, 100)));
    assert_eq!(pool.active_count(), 1);
    assert_eq!(pool.upsert(30, || 300, |_| {}), Some((0, true)));
    assert_eq!(pool.get(&30), Some((0, &300)));
}

#[test]
fn hostile_archetypes_distinguish_profiles_and_trigger_hit_flash_on_health_drop() {
    let mut mobs = MobPoolState::default();
    let nw_id = HostileId::try_new(1).unwrap();
    let bt_id = HostileId::try_new(2).unwrap();
    let cow_id = PassiveId::try_new(3).unwrap();
    let chicken_id = PassiveId::try_new(4).unwrap();

    mobs.apply_record(&hostile_record(
        1,
        FamilyOperation::Upsert,
        Some([1.0, 64.0, 2.0]),
        None,
        HOSTILE_KIND_NIGHTWALKER,
        20,
    ));
    mobs.apply_record(&hostile_record(
        2,
        FamilyOperation::Upsert,
        Some([5.0, 64.0, 2.0]),
        None,
        HOSTILE_KIND_BONE_THROWER,
        20,
    ));
    mobs.apply_record(&passive_record(
        3,
        FamilyOperation::Upsert,
        Some([8.0, 64.0, 2.0]),
        Some(PASSIVE_KIND_COW),
        Some(10),
    ));
    mobs.apply_record(&passive_record(
        4,
        FamilyOperation::Upsert,
        Some([10.0, 64.0, 2.0]),
        Some(PASSIVE_KIND_CHICKEN),
        Some(4),
    ));

    let (_, nw) = mobs.hostile(nw_id).unwrap();
    let (_, bt) = mobs.hostile(bt_id).unwrap();
    let (_, cow) = mobs.passive(cow_id).unwrap();
    let (_, chicken) = mobs.passive(chicken_id).unwrap();
    assert_eq!(nw.archetype, HostileArchetype::Nightwalker);
    assert_eq!(bt.archetype, HostileArchetype::BoneThrower);
    assert!((nw.archetype.height() - 1.95).abs() < 1e-5);
    assert!((bt.archetype.height() - 1.99).abs() < 1e-5);
    assert_eq!(cow.archetype, PassiveArchetype::Cow);
    assert_eq!(chicken.archetype, PassiveArchetype::Chicken);
    assert!((cow.archetype.height() - 1.4).abs() < 1e-5);
    assert!((chicken.archetype.height() - 0.7).abs() < 1e-5);
    assert!(!nw.pose.hit_flash_active());

    mobs.apply_record(&hostile_record(
        1,
        FamilyOperation::Upsert,
        Some([1.5, 64.0, 2.0]),
        Some([2.0, 0.0, 0.0]),
        HOSTILE_KIND_NIGHTWALKER,
        20,
    ));
    assert!(!mobs.hostile(nw_id).unwrap().1.pose.hit_flash_active());

    mobs.apply_record(&hostile_record(
        1,
        FamilyOperation::Upsert,
        Some([1.5, 64.0, 2.0]),
        None,
        HOSTILE_KIND_NIGHTWALKER,
        15,
    ));
    assert!(mobs.hostile(nw_id).unwrap().1.pose.hit_flash_active());

    mobs.apply_record(&passive_record(
        3,
        FamilyOperation::Upsert,
        Some([8.0, 64.0, 2.0]),
        None,
        Some(6),
    ));
    mobs.apply_record(&passive_record(
        4,
        FamilyOperation::Upsert,
        Some([10.5, 64.0, 2.0]),
        None,
        Some(2),
    ));
    assert!(mobs.passive(cow_id).unwrap().1.pose.hit_flash_active());
    let (_, chicken_after) = mobs.passive(chicken_id).unwrap();
    assert_eq!(chicken_after.archetype, PassiveArchetype::Chicken);
    assert!(chicken_after.pose.hit_flash_active());

    for _ in 0..4 {
        mobs.step(0.08);
    }
    assert!(!mobs.hostile(nw_id).unwrap().1.pose.hit_flash_active());
    assert!(!mobs.passive(cow_id).unwrap().1.pose.hit_flash_active());
    assert!(!mobs.passive(chicken_id).unwrap().1.pose.hit_flash_active());
    assert!(HIT_FLASH_DURATION > 0.0);

    mobs.apply_record(&hostile_record(
        1,
        FamilyOperation::Remove,
        None,
        None,
        HOSTILE_KIND_NIGHTWALKER,
        0,
    ));
    assert_eq!(mobs.hostile_count(), 1);
    assert_eq!(mobs.passive_count(), 2);
    assert!(mobs.hostile(nw_id).is_none());
    mobs.apply_record(&passive_record(
        3,
        FamilyOperation::Remove,
        None,
        None,
        None,
    ));
    mobs.apply_record(&passive_record(
        4,
        FamilyOperation::Remove,
        None,
        None,
        None,
    ));
    assert_eq!(mobs.passive_count(), 0);
}

#[test]
fn projectile_quaternion_aligns_cardinal_diagonal_vertical_and_zero_vectors() {
    let cases: [[f32; 3]; 8] = [
        [0.0, 0.0, -1.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [3.0, 4.0, -5.0],
        [-2.0, -7.0, 1.5],
    ];
    for dir in cases {
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        let expected = [dir[0] / len, dir[1] / len, dir[2] / len];
        let q = direction_to_quaternion(dir);
        let q_len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        assert!(
            (q_len - 1.0).abs() < 1e-5,
            "quaternion not unit for {dir:?}"
        );
        let rotated = rotate_vec3_by_quat(q, [0.0, 0.0, -1.0]);
        for axis in 0..3 {
            assert!(
                (rotated[axis] - expected[axis]).abs() < 1e-4,
                "axis {axis} mismatch for {dir:?}: got {rotated:?}, want {expected:?}"
            );
        }
    }

    assert_eq!(
        direction_to_quaternion([0.0, 0.0, 0.0]),
        [0.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        direction_to_quaternion([f32::NAN, 1.0, 0.0]),
        [0.0, 0.0, 0.0, 1.0]
    );
}

#[test]
fn projectile_pool_retains_archetype_and_computes_heading_from_position_delta() {
    let mut projectiles = ProjectilePoolState::default();
    let arrow_id = ProjectileId::try_new(7).unwrap();
    let shard_id = ProjectileId::try_new(8).unwrap();

    projectiles
        .apply_record(&projectile_record(
            7,
            FamilyOperation::Upsert,
            Some([0.0, 70.0, 0.0]),
            Some([0.0, 0.0, -10.0]),
            Some(PROJECTILE_KIND_ARROW),
        ))
        .unwrap();
    projectiles
        .apply_record(&projectile_record(
            8,
            FamilyOperation::Upsert,
            Some([2.0, 70.0, 2.0]),
            Some([1.0, 0.0, 0.0]),
            Some(PROJECTILE_KIND_SHARD),
        ))
        .unwrap();
    assert_eq!(projectiles.active_count(), 2);
    assert_eq!(
        projectiles.get(arrow_id).unwrap().1.archetype,
        ProjectileArchetype::Arrow
    );
    assert_eq!(
        projectiles.get(shard_id).unwrap().1.archetype,
        ProjectileArchetype::Shard
    );

    projectiles
        .apply_record(&projectile_record(
            7,
            FamilyOperation::Upsert,
            Some([2.0, 69.0, 0.0]),
            None,
            None,
        ))
        .unwrap();
    let (_, entry) = projectiles.get(arrow_id).unwrap();
    assert_eq!(entry.archetype, ProjectileArchetype::Arrow);
    let forward = rotate_vec3_by_quat(entry.orientation, [0.0, 0.0, -1.0]);
    let inv = 1.0 / (5.0_f32).sqrt();
    assert!((forward[0] - 2.0 * inv).abs() < 1e-4);
    assert!((forward[1] + inv).abs() < 1e-4);
    assert!(forward[2].abs() < 1e-4);
}

#[test]
fn projectile_pool_supports_server_capacity_and_reports_overflow() {
    assert_eq!(MAX_PROJECTILES, domain::MAX_RESIDENT_PROJECTILES);
    let mut state = EntityPresentationState::default();
    let mut records = Vec::with_capacity(MAX_PROJECTILES);
    for id in 1..=(MAX_PROJECTILES as u64) {
        records.push(projectile_record(
            id,
            FamilyOperation::Upsert,
            Some([id as f64, 70.0, 0.0]),
            Some([0.0, 0.0, -5.0]),
            Some(PROJECTILE_KIND_ARROW),
        ));
    }
    state.apply_actor_records(&records).unwrap();
    assert_eq!(state.projectiles.active_count(), MAX_PROJECTILES);

    state
        .apply_actor_records(&[projectile_record(
            1,
            FamilyOperation::Upsert,
            Some([1.5, 70.0, -1.0]),
            Some([0.0, 0.0, -5.0]),
            None,
        )])
        .unwrap();
    assert_eq!(state.projectiles.active_count(), MAX_PROJECTILES);

    let overflow = state.apply_actor_records(&[projectile_record(
        (MAX_PROJECTILES as u64) + 1,
        FamilyOperation::Upsert,
        Some([0.0, 70.0, 0.0]),
        Some([0.0, 0.0, -5.0]),
        Some(PROJECTILE_KIND_SHARD),
    )]);
    assert!(overflow.is_err());
    assert_eq!(state.projectiles.active_count(), MAX_PROJECTILES);
}

#[test]
fn drop_bob_and_spin_advance_deterministically_with_age_and_phase() {
    let mut drops = DropPoolState::default();
    let id_a = DropId::try_new(0, ChunkPos::new(0, 0), 1, 1).unwrap();
    let id_b = DropId::try_new(0, ChunkPos::new(0, 0), 2, 1).unwrap();

    drops.apply_record(&drop_record(
        1,
        1,
        FamilyOperation::Upsert,
        Some([10.0, 64.0, 20.0]),
        ITEM_STONE,
    ));
    drops.apply_record(&drop_record(
        2,
        1,
        FamilyOperation::Upsert,
        Some([11.0, 64.0, 20.0]),
        ITEM_IRON_INGOT,
    ));
    assert_eq!(drops.active_count(), 2);
    assert_ne!(drop_phase_offset(id_a), drop_phase_offset(id_b));
    assert_ne!(
        item_fallback_color(ITEM_STONE),
        item_fallback_color(ITEM_ARROW)
    );
    assert_ne!(
        item_fallback_color(ITEM_FLINT),
        item_fallback_color(ITEM_FEATHER)
    );
    assert_ne!(
        item_fallback_color(ITEM_BIRCH_LOG),
        item_fallback_color(ITEM_SPRUCE_LOG)
    );
    assert_ne!(
        item_fallback_color(ITEM_PUMPKIN),
        item_fallback_color(ITEM_MELON)
    );
    assert_ne!(
        item_fallback_color(ITEM_MELON_SLICE),
        item_fallback_color(ITEM_CACTUS)
    );
    assert_eq!(item_fallback_color(ITEM_APPLE), [0.84, 0.16, 0.16]);
    assert_eq!(
        item_fallback_color(ITEM_FLINT_AND_STEEL),
        [0.64, 0.66, 0.72]
    );
    assert_eq!(item_fallback_color(ITEM_NETHERRACK), [0.46, 0.21, 0.21]);
    assert_eq!(item_fallback_color(ITEM_TNT), [0.84, 0.22, 0.18]);
    assert_eq!(item_fallback_color(ITEM_GUNPOWDER), [0.44, 0.44, 0.46]);
    assert_eq!(
        item_fallback_color(domain::items::ITEM_REDSTONE_TORCH),
        [0.88, 0.22, 0.18]
    );
    assert_eq!(
        item_fallback_color(domain::items::ITEM_SEA_LANTERN),
        [0.66, 0.85, 0.82]
    );
    assert_eq!(
        item_fallback_color(domain::items::ITEM_JACK_O_LANTERN),
        [0.92, 0.56, 0.18]
    );
    assert_eq!(
        item_fallback_color(domain::items::ITEM_SOUL_TORCH),
        [0.24, 0.84, 0.92]
    );
    assert_eq!(
        item_fallback_color(domain::items::ITEM_SOUL_LANTERN),
        [0.26, 0.72, 0.84]
    );
    assert_eq!(
        item_fallback_color(domain::items::ITEM_SOUL_CAMPFIRE),
        [0.34, 0.62, 0.66]
    );
    assert_eq!(
        item_fallback_color(domain::items::ITEM_REDSTONE_LAMP),
        [0.46, 0.26, 0.20]
    );
    assert_eq!(
        item_fallback_color(domain::items::ITEM_SHROOMLIGHT),
        [0.92, 0.58, 0.22]
    );
    assert_eq!(
        item_fallback_color(domain::items::ITEM_MAGMA_BLOCK),
        [0.62, 0.26, 0.14]
    );
    assert_eq!(
        item_fallback_color(domain::items::ITEM_CRYING_OBSIDIAN),
        [0.32, 0.14, 0.52]
    );

    let initial_yaw = drops.get(id_a).unwrap().1.spin_yaw();
    for _ in 0..10 {
        drops.step(0.05);
    }
    let (_, after) = drops.get(id_a).unwrap();
    assert!((after.age_secs - 0.5).abs() < 1e-5);
    let expected_yaw = (0.5 * DROP_SPIN_SPEED + after.phase_offset).rem_euclid(TAU);
    assert!((after.spin_yaw() - expected_yaw).abs() < 1e-5);
    assert_ne!(after.spin_yaw(), initial_yaw);

    let bob = after.bob_offset_y();
    let expected_bob =
        (0.5 * DROP_BOB_SPEED + after.phase_offset).sin() * DROP_BOB_AMPLITUDE + DROP_BOB_AMPLITUDE;
    assert!((bob - expected_bob).abs() < 1e-5);
    assert!((0.0..=2.0 * DROP_BOB_AMPLITUDE + 1e-5).contains(&bob));
    let render_pos = after.render_position();
    assert!((render_pos[0] - 10.5).abs() < 1e-5);
    assert!((render_pos[1] - (64.0 + DROP_BASE_HEIGHT + bob)).abs() < 1e-5);
    assert!((render_pos[2] - 20.5).abs() < 1e-5);
}

#[test]
fn teleport_reset_snaps_immediately_while_normal_updates_interpolate_and_swing_limbs() {
    let mut pose = SmoothPose::spawned([0.0, 64.0, 0.0], 0.0, 0.0);
    pose.apply_target([10.0, 64.0, 0.0], FRAC_PI_2, 0.2, None, false);
    assert_eq!(pose.current_pos, [0.0, 64.0, 0.0]);
    pose.step(0.05);
    assert!(pose.current_pos[0] > 0.5 && pose.current_pos[0] < 9.5);
    assert!(pose.walk_amplitude > 0.0);
    assert!(pose.limb_swing_angle().abs() > 0.0);

    pose.apply_target([100.0, 80.0, -50.0], -PI * 0.5, -0.3, None, true);
    assert_eq!(pose.current_pos, [100.0, 80.0, -50.0]);
    assert!((pose.current_pitch + 0.3).abs() < 1e-5);
    assert_eq!(pose.walk_amplitude, 0.0);

    let mut companions = CompanionPoolState::default();
    let cid = CompanionId::try_from_bytes(uuid_v4(9)).unwrap();
    companions.apply_record(&companion_record(
        9,
        FamilyOperation::Upsert,
        0,
        Some([0.0, 64.0, 0.0]),
        Some("Pip"),
        None,
    ));
    companions.apply_record(&companion_record(
        9,
        FamilyOperation::Upsert,
        0,
        Some([25.0, 70.0, -12.0]),
        None,
        Some(true),
    ));
    let (_, entry) = companions.get(cid).unwrap();
    assert_eq!(companions.active_count(), 1);
    assert_eq!(entry.name.as_deref(), Some("Pip"));
    assert_eq!(entry.pose.current_pos, [25.0, 70.0, -12.0]);
}

#[test]
fn name_tags_hover_above_head_and_cull_by_64_block_range_and_dimension() {
    assert!(is_name_tag_visible(
        [0.0, 64.0, 0.0],
        0,
        [63.9, 64.0, 0.0],
        Some(0),
        "Alice"
    ));
    assert!(!is_name_tag_visible(
        [0.0, 64.0, 0.0],
        0,
        [NAME_TAG_MAX_DISTANCE, 64.0, 0.0],
        Some(0),
        "Alice"
    ));
    assert!(!is_name_tag_visible(
        [0.0, 64.0, 0.0],
        1,
        [1.0, 64.0, 0.0],
        Some(0),
        "Alice"
    ));
    assert!(!is_name_tag_visible(
        [0.0, 64.0, 0.0],
        0,
        [0.0, 64.0, 0.0],
        Some(0),
        ""
    ));

    let mut state = EntityPresentationState::default();
    let session = SessionRecord::try_new(
        header(FamilyOperation::Upsert),
        SessionPhase::Admitted,
        Some(PlayerId::try_from_bytes(uuid_v4(1)).unwrap()),
        None,
    )
    .unwrap();
    let player_view = PlayerViewRecord::try_new(
        header(FamilyOperation::Upsert),
        Pose::try_new([0.0, 64.0, 0.0], 0.0, 0.0).unwrap(),
        None,
        None,
        MovementIntent::try_new(None, true).unwrap(),
        None,
        MiningState::Idle,
    )
    .unwrap();
    let terrain = TerrainRecord::try_new(
        header(FamilyOperation::Upsert),
        Dimension::new(0).unwrap(),
        TerrainKey::Section(SectionKey::try_new(ChunkPos::new(0, 0), 4).unwrap()),
        1,
        1,
        TerrainMaterial::Opaque,
        TerrainVisibility::Near,
        LightSummary::try_new(15, 0).unwrap(),
        None,
    )
    .unwrap();
    let frame = PresentationFrame::try_new(
        SessionEpoch::try_new(1).unwrap(),
        ConfirmedRevision::new(1),
        1,
        vec![
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_SESSION).unwrap(),
                FamilyRecords::Session(vec![session]),
            )
            .unwrap(),
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_PLAYER_VIEW).unwrap(),
                FamilyRecords::PlayerView(vec![player_view]),
            )
            .unwrap(),
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_TERRAIN).unwrap(),
                FamilyRecords::Terrain(vec![terrain]),
            )
            .unwrap(),
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_ACTORS).unwrap(),
                FamilyRecords::Actors(vec![
                    remote_player_record(
                        2,
                        FamilyOperation::Upsert,
                        0,
                        Some([10.0, 64.0, 0.0]),
                        Some("Scout"),
                        None,
                    ),
                    companion_record(
                        3,
                        FamilyOperation::Upsert,
                        0,
                        Some([100.0, 64.0, 0.0]),
                        Some("FarBot"),
                        None,
                    ),
                    companion_record(
                        4,
                        FamilyOperation::Upsert,
                        1,
                        Some([2.0, 64.0, 0.0]),
                        Some("OtherDim"),
                        None,
                    ),
                ]),
            )
            .unwrap(),
        ],
    )
    .unwrap();

    state.apply_frame(&frame).unwrap();
    assert_eq!(state.viewer_dimension(), Some(0));
    assert_eq!(state.name_tags.active_count(), 3);

    let scout_key = NameTagKey::RemotePlayer(crate::features::format_player_uuid(&uuid_v4(2)));
    let (scout_slot, _) = state.name_tags.get(&scout_key).unwrap();
    let scout_render = state
        .name_tags
        .render_state(scout_slot, state.viewer_pos(), state.viewer_dimension())
        .unwrap();
    assert!(scout_render.visible);
    assert_eq!(scout_render.text, "Scout");
    assert!((scout_render.world_pos[1] - (64.0 + NAME_TAG_HEIGHT_OFFSET)).abs() < 1e-5);

    let far_key = NameTagKey::Companion(crate::features::format_player_uuid(&uuid_v4(3)));
    let (far_slot, _) = state.name_tags.get(&far_key).unwrap();
    let far_render = state
        .name_tags
        .render_state(far_slot, state.viewer_pos(), state.viewer_dimension())
        .unwrap();
    assert!(!far_render.visible);

    let dim_key = NameTagKey::Companion(crate::features::format_player_uuid(&uuid_v4(4)));
    let (dim_slot, _) = state.name_tags.get(&dim_key).unwrap();
    let dim_render = state
        .name_tags
        .render_state(dim_slot, state.viewer_pos(), state.viewer_dimension())
        .unwrap();
    assert!(!dim_render.visible);

    let closing = SessionRecord::try_new(
        header(FamilyOperation::Upsert),
        SessionPhase::Closing,
        None,
        None,
    )
    .unwrap();
    let closing_frame = PresentationFrame::try_new(
        SessionEpoch::try_new(1).unwrap(),
        ConfirmedRevision::new(2),
        2,
        vec![
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_SESSION).unwrap(),
                FamilyRecords::Session(vec![closing]),
            )
            .unwrap(),
        ],
    )
    .unwrap();
    state.apply_frame(&closing_frame).unwrap();
    assert_eq!(state.name_tags.active_count(), 0);
    assert_eq!(state.companions.active_count(), 0);
    assert_eq!(state.viewer_dimension(), None);
}

#[test]
fn remote_player_pool_preserves_display_name_and_reset_flag_across_updates() {
    use crate::features::remote_players::{RemotePlayerPool, SlotUpdate};

    let mut pool = RemotePlayerPool::default();
    let spawn = pool
        .apply_records(
            true,
            &[remote_player_record(
                5,
                FamilyOperation::Upsert,
                0,
                Some([1.0, 64.0, 2.0]),
                Some("Wanderer"),
                None,
            )],
        )
        .unwrap();
    match spawn.get(&0) {
        Some(SlotUpdate::Active(entity)) => {
            assert_eq!(entity.display_name.as_deref(), Some("Wanderer"));
            assert!(!entity.reset);
        }
        other => panic!("expected active remote entity, got {other:?}"),
    }

    let teleport = pool
        .apply_records(
            true,
            &[remote_player_record(
                5,
                FamilyOperation::Upsert,
                0,
                Some([40.0, 72.0, -10.0]),
                None,
                Some(true),
            )],
        )
        .unwrap();
    match teleport.get(&0) {
        Some(SlotUpdate::Active(entity)) => {
            assert_eq!(entity.display_name.as_deref(), Some("Wanderer"));
            assert!(entity.reset);
        }
        other => panic!("expected active teleport entity, got {other:?}"),
    }
}

#[test]
fn velocity_extrapolation_bounds_drift_during_packet_pauses() {
    let mut pose = SmoothPose::spawned([0.0, 64.0, 0.0], 0.0, 0.0);
    pose.apply_target([0.0, 64.0, 0.0], 0.0, 0.0, Some([10.0, 0.0, 0.0]), false);
    for _ in 0..20 {
        pose.step(0.05);
    }
    assert!(pose.target_pos[0] <= 1.21);
    assert!(pose.current_pos[0] > 1.0 && pose.current_pos[0] <= 1.21);
}

#[test]
fn living_target_ray_filters_by_kind_range_occlusion_dimension_and_health() {
    use crate::features::camera::perspective::look_forward;
    use domain::combat::MELEE_REACH;

    let (eye, dir) = ([0.5, 65.62, 0.5], look_forward(0.0, 0.0));
    let mut s = EntityPresentationState::default();
    let rec = |kind, id, dim: u8, pos: [f64; 3], detail| {
        ActorRecord::try_new(
            header(FamilyOperation::Upsert),
            kind,
            id,
            ActorDimension::Known(Dimension::new(dim).unwrap()),
            Some(pos),
            Some(0.0),
            None,
            None,
            detail,
        )
        .unwrap()
    };
    let set = |s: &mut EntityPresentationState, records: &[ActorRecord]| {
        s.clear();
        s.viewer_dimension = Some(0);
        s.apply_actor_records(records).unwrap();
    };
    let mob = |id, dim, z, archetype, health| {
        rec(
            ActorKind::Hostile,
            ActorId::Hostile(HostileId::try_new(id).unwrap()),
            dim,
            [0.5, 64.0, z],
            Some(ActorDetail::Hostile { archetype, health }),
        )
    };
    let cow = |id, health| {
        rec(
            ActorKind::Passive,
            ActorId::Passive(PassiveId::try_new(id).unwrap()),
            0,
            [0.5, 64.5, -1.8],
            Some(ActorDetail::Passive {
                archetype: Some(protocol::PASSIVE_KIND_COW),
                health,
                despawn_reason: None,
            }),
        )
    };
    let chicken = |id, health| {
        rec(
            ActorKind::Passive,
            ActorId::Passive(PassiveId::try_new(id).unwrap()),
            0,
            [0.5, 64.5, -1.8],
            Some(ActorDetail::Passive {
                archetype: Some(protocol::PASSIVE_KIND_CHICKEN),
                health,
                despawn_reason: None,
            }),
        )
    };

    set(
        &mut s,
        &[
            mob(1, 0, -2.0, HOSTILE_KIND_NIGHTWALKER, 0),
            mob(2, 1, -2.0, HOSTILE_KIND_NIGHTWALKER, 20),
            mob(3, 0, -3.0, HOSTILE_KIND_BONE_THROWER, 20),
        ],
    );
    assert!(!s.has_living_target_along_ray(eye, dir, MELEE_REACH));
    s.apply_actor_records(&[mob(4, 0, -2.0, HOSTILE_KIND_BONE_THROWER, 12)])
        .unwrap();
    assert!(s.has_living_target_along_ray(eye, dir, MELEE_REACH));
    assert!(!s.has_living_target_along_ray(eye, dir, 1.5));

    set(&mut s, &[cow(10, Some(0))]);
    assert!(!s.has_living_target_along_ray(eye, dir, MELEE_REACH));
    s.apply_actor_records(&[cow(11, None)]).unwrap();
    assert!(s.has_living_target_along_ray(eye, dir, MELEE_REACH));

    set(&mut s, &[chicken(12, Some(4))]);
    assert!(!s.has_living_target_along_ray(eye, dir, MELEE_REACH));
    assert!(s.has_living_target_along_ray([0.5, 64.9, 0.5], dir, MELEE_REACH));

    let pid = ActorId::RemotePlayer(PlayerId::try_from_bytes(uuid_v4(7)).unwrap());
    set(
        &mut s,
        &[rec(
            ActorKind::RemotePlayer,
            pid,
            0,
            [0.5, 64.0, -1.5],
            None,
        )],
    );
    assert!(s.has_living_target_along_ray(eye, dir, MELEE_REACH));
    s.viewer_dimension = Some(1);
    assert!(!s.has_living_target_along_ray(eye, dir, MELEE_REACH));
}

fn falling_block_record(
    id: u64,
    op: FamilyOperation,
    pos: Option<[f64; 3]>,
    vel: Option<[f64; 3]>,
    block_state: Option<u16>,
) -> ActorRecord {
    ActorRecord::try_new(
        header(op),
        ActorKind::FallingBlock,
        ActorId::FallingBlock(FallingBlockId::try_new(id).unwrap()),
        ActorDimension::Known(Dimension::new(0).unwrap()),
        pos,
        None,
        None,
        vel,
        block_state.map(|state| ActorDetail::FallingBlock { block_state: state }),
    )
    .unwrap()
}

#[test]
fn falling_block_visual_spec_sizes_cubes_anvils_dragon_egg_and_dripstone_thicknesses() {
    use domain::blocks::{
        BlockId, BlockState, DRAGON_EGG, DripstoneThickness, HorizontalFacing, RED_SAND,
        VerticalDirection, WHITE_CONCRETE_POWDER,
    };

    let red_sand_spec = falling_block_visual_spec(RED_SAND);
    assert_eq!(red_sand_spec.box_size, [0.98, 0.98, 0.98]);
    assert_eq!(red_sand_spec.center_offset, [0.0, 0.49, 0.0]);
    let powder_spec = falling_block_visual_spec(WHITE_CONCRETE_POWDER);
    assert_ne!(red_sand_spec.fallback_rgb, powder_spec.fallback_rgb);

    let anvil_ns = BlockState::anvil(BlockId::Anvil, HorizontalFacing::North)
        .unwrap()
        .id();
    let anvil_ew = BlockState::anvil(BlockId::DamagedAnvil, HorizontalFacing::East)
        .unwrap()
        .id();
    assert_eq!(
        falling_block_visual_spec(anvil_ns).box_size,
        [0.98, 0.98, 0.75]
    );
    assert_eq!(
        falling_block_visual_spec(anvil_ew).box_size,
        [0.75, 0.98, 0.98]
    );

    assert_eq!(
        falling_block_visual_spec(DRAGON_EGG).box_size,
        [0.86, 0.98, 0.86]
    );

    let tip_up =
        BlockState::pointed_dripstone(VerticalDirection::Up, DripstoneThickness::Tip, false).id();
    let tip_down =
        BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Tip, false).id();
    let frustum =
        BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Frustum, false)
            .id();
    let middle =
        BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Middle, false)
            .id();
    let base =
        BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Base, false)
            .id();
    let w_tip = falling_block_visual_spec(tip_down).box_size[0];
    let w_frustum = falling_block_visual_spec(frustum).box_size[0];
    let w_middle = falling_block_visual_spec(middle).box_size[0];
    let w_base = falling_block_visual_spec(base).box_size[0];
    assert!(w_tip < w_frustum && w_frustum < w_middle && w_middle < w_base);
    assert!(
        falling_block_visual_spec(tip_down).center_offset[1]
            > falling_block_visual_spec(tip_up).center_offset[1]
    );

    assert_ne!(
        item_fallback_color(ITEM_RED_SAND),
        item_fallback_color(ITEM_WHITE_CONCRETE_POWDER)
    );
    assert_ne!(
        item_fallback_color(ITEM_WHITE_CONCRETE),
        item_fallback_color(ITEM_ANVIL)
    );
    assert_ne!(
        item_fallback_color(ITEM_CHIPPED_ANVIL),
        item_fallback_color(ITEM_DAMAGED_ANVIL)
    );
    assert_ne!(
        item_fallback_color(ITEM_DRAGON_EGG),
        item_fallback_color(ITEM_POINTED_DRIPSTONE)
    );
}

#[test]
fn falling_block_pool_retains_state_interpolates_removes_and_enforces_capacity() {
    use domain::blocks::ANVIL;

    assert_eq!(MAX_FALLING_BLOCKS, domain::MAX_RESIDENT_FALLING_BLOCKS);
    let mut pool = FallingBlockPoolState::default();
    let id = FallingBlockId::try_new(11).unwrap();
    pool.apply_record(&falling_block_record(
        11,
        FamilyOperation::Upsert,
        Some([2.5, 70.0, -1.5]),
        Some([0.0, -0.8, 0.0]),
        Some(ANVIL),
    ))
    .unwrap();
    assert_eq!(pool.active_count(), 1);
    assert_eq!(pool.get(id).unwrap().1.block_state, ANVIL);

    pool.apply_record(&falling_block_record(
        11,
        FamilyOperation::Upsert,
        Some([2.5, 68.5, -1.5]),
        Some([0.0, -1.6, 0.0]),
        None,
    ))
    .unwrap();
    pool.step(0.05);
    let (_, after) = pool.get(id).unwrap();
    assert_eq!(after.block_state, ANVIL);
    assert!(after.pose.current_pos[1] < 70.0);

    pool.apply_record(&falling_block_record(
        11,
        FamilyOperation::Remove,
        None,
        None,
        None,
    ))
    .unwrap();
    assert_eq!(pool.active_count(), 0);

    let mut state = EntityPresentationState::default();
    let records: Vec<ActorRecord> = (1..=(MAX_FALLING_BLOCKS as u64))
        .map(|i| {
            falling_block_record(
                i,
                FamilyOperation::Upsert,
                Some([i as f64, 70.0, 0.0]),
                Some([0.0, -0.5, 0.0]),
                Some(ANVIL),
            )
        })
        .collect();
    state.apply_actor_records(&records).unwrap();
    assert_eq!(state.falling_blocks.active_count(), MAX_FALLING_BLOCKS);
    assert!(
        state
            .apply_actor_records(&[falling_block_record(
                (MAX_FALLING_BLOCKS as u64) + 1,
                FamilyOperation::Upsert,
                Some([0.0, 70.0, 0.0]),
                Some([0.0, -0.5, 0.0]),
                Some(ANVIL),
            )])
            .is_err()
    );
}

#[test]
fn falling_block_pool_converts_per_tick_wire_velocity_to_units_per_second() {
    use domain::blocks::SAND;

    let mut pool = FallingBlockPoolState::default();
    let id = FallingBlockId::try_new(42).unwrap();

    pool.apply_record(&falling_block_record(
        42,
        FamilyOperation::Upsert,
        Some([2.5, 70.0, -1.5]),
        Some([0.0, -0.5, 0.0]),
        Some(SAND),
    ))
    .unwrap();
    let (_, spawned) = pool.get(id).unwrap();
    assert_eq!(spawned.pose.velocity, [0.0, -10.0, 0.0]);

    pool.step(0.05);
    let (_, after_spawn_step) = pool.get(id).unwrap();
    assert!(
        (after_spawn_step.pose.target_pos[1] - 69.5).abs() < 1e-5,
        "expected target_pos[1] extrapolated by -0.5 blocks in 0.05s, got {}",
        after_spawn_step.pose.target_pos[1]
    );

    pool.apply_record(&falling_block_record(
        42,
        FamilyOperation::Upsert,
        Some([2.5, 69.5, -1.5]),
        Some([0.0, -0.8, 0.0]),
        None,
    ))
    .unwrap();
    let (_, updated) = pool.get(id).unwrap();
    assert_eq!(updated.pose.velocity, [0.0, -16.0, 0.0]);

    pool.step(0.05);
    let (_, after_update_step) = pool.get(id).unwrap();
    assert!(
        (after_update_step.pose.target_pos[1] - 68.7).abs() < 1e-5,
        "expected target_pos[1] extrapolated by -0.8 blocks in 0.05s, got {}",
        after_update_step.pose.target_pos[1]
    );

    pool.apply_record(&falling_block_record(
        42,
        FamilyOperation::Upsert,
        Some([2.5, 68.7, -1.5]),
        Some([0.0, 1e38, 0.0]),
        None,
    ))
    .unwrap();
    let (_, fallback) = pool.get(id).unwrap();
    assert!(
        (fallback.pose.velocity[1] + 16.0).abs() < 1e-4,
        "overflowing wire velocity must fall back to position delta * 20 Hz, got {:?}",
        fallback.pose.velocity
    );
}

fn primed_tnt_record(
    id: u64,
    op: FamilyOperation,
    pos: Option<[f64; 3]>,
    vel: Option<[f64; 3]>,
    fuse: Option<u16>,
) -> ActorRecord {
    ActorRecord::try_new(
        header(op),
        ActorKind::PrimedTnt,
        ActorId::PrimedTnt(PrimedTntId::try_new(id).unwrap()),
        ActorDimension::Known(Dimension::new(0).unwrap()),
        pos,
        None,
        None,
        vel,
        fuse.map(|fuse| ActorDetail::PrimedTnt { fuse }),
    )
    .unwrap()
}

#[test]
fn creeper_archetype_maps_wire_code_and_height() {
    assert_eq!(
        HostileArchetype::from_wire(HOSTILE_KIND_CREEPER),
        HostileArchetype::Creeper
    );
    assert!((HostileArchetype::Creeper.height() - 1.7).abs() < 1e-6);

    let mut mobs = MobPoolState::default();
    let creeper_id = HostileId::try_new(55).unwrap();
    mobs.apply_record(&hostile_record(
        55,
        FamilyOperation::Upsert,
        Some([1.0, 64.0, -2.0]),
        None,
        HOSTILE_KIND_CREEPER,
        20,
    ));
    let (_, entry) = mobs.hostile(creeper_id).unwrap();
    assert_eq!(entry.archetype, HostileArchetype::Creeper);
}

#[test]
fn primed_tnt_pool_tracks_fuse_flash_swell_velocity_and_capacity() {
    assert_eq!(MAX_PRIMED_TNT, domain::MAX_RESIDENT_PRIMED_TNT);
    assert!(primed_tnt_flash_active(80));
    assert!(!primed_tnt_flash_active(79));
    assert!(!primed_tnt_flash_active(75));
    assert!(primed_tnt_flash_active(74));
    assert!(primed_tnt_flash_active(0));
    assert!((primed_tnt_swell_scale(80) - 1.0).abs() < 1e-6);
    assert!((primed_tnt_swell_scale(10) - 1.0).abs() < 1e-6);
    assert!((primed_tnt_swell_scale(5) - 1.075).abs() < 1e-6);
    assert!((primed_tnt_swell_scale(0) - 1.3).abs() < 1e-6);

    let mut pool = PrimedTntPoolState::default();
    let id = PrimedTntId::try_new(21).unwrap();
    pool.apply_record(&primed_tnt_record(
        21,
        FamilyOperation::Upsert,
        Some([4.5, 65.0, -2.5]),
        Some([0.02, 0.2, -0.02]),
        Some(80),
    ))
    .unwrap();
    let (_, spawned) = pool.get(id).unwrap();
    assert_eq!(spawned.fuse, 80);
    for (actual, expected) in spawned.pose.velocity.into_iter().zip([0.4_f32, 4.0, -0.4]) {
        assert!(
            (actual - expected).abs() < 1e-5,
            "velocity {actual} != {expected}"
        );
    }

    pool.step(0.05);
    let (_, after_step) = pool.get(id).unwrap();
    assert!((after_step.pose.target_pos[1] - 65.2).abs() < 1e-5);

    pool.apply_record(&primed_tnt_record(
        21,
        FamilyOperation::Upsert,
        Some([4.52, 65.16, -2.52]),
        Some([0.01, 0.16, -0.01]),
        Some(8),
    ))
    .unwrap();
    assert_eq!(pool.get(id).unwrap().1.fuse, 8);

    pool.apply_record(&primed_tnt_record(
        21,
        FamilyOperation::Remove,
        None,
        None,
        None,
    ))
    .unwrap();
    assert_eq!(pool.active_count(), 0);

    let mut state = EntityPresentationState::default();
    let records: Vec<ActorRecord> = (1..=(MAX_PRIMED_TNT as u64))
        .map(|i| {
            primed_tnt_record(
                i,
                FamilyOperation::Upsert,
                Some([i as f64, 65.0, 0.0]),
                Some([0.0, 0.0, 0.0]),
                Some(80),
            )
        })
        .collect();
    state.apply_actor_records(&records).unwrap();
    assert_eq!(state.primed_tnts.active_count(), MAX_PRIMED_TNT);
    assert!(
        state
            .apply_actor_records(&[primed_tnt_record(
                (MAX_PRIMED_TNT as u64) + 1,
                FamilyOperation::Upsert,
                Some([0.0, 65.0, 0.0]),
                Some([0.0, 0.0, 0.0]),
                Some(80),
            )])
            .is_err()
    );
}

#[test]
fn milkable_cow_ray_matches_only_living_cows_in_viewer_dimension() {
    let mut state = EntityPresentationState::default();
    state.viewer_dimension = Some(0);
    state
        .apply_actor_records(&[
            passive_record(
                1,
                FamilyOperation::Upsert,
                Some([0.0, 64.0, -3.0]),
                Some(PASSIVE_KIND_COW),
                Some(10),
            ),
            passive_record(
                2,
                FamilyOperation::Upsert,
                Some([5.0, 64.0, -3.0]),
                Some(PASSIVE_KIND_COW),
                Some(0),
            ),
            passive_record(
                3,
                FamilyOperation::Upsert,
                Some([-5.0, 64.0, -3.0]),
                Some(PASSIVE_KIND_CHICKEN),
                Some(4),
            ),
        ])
        .unwrap();
    assert!(state.has_milkable_cow_along_ray([0.0, 64.8, 0.0], [0.0, 0.0, -1.0], 5.0));
    assert!(!state.has_milkable_cow_along_ray([5.0, 64.8, 0.0], [0.0, 0.0, -1.0], 5.0));
    assert!(!state.has_milkable_cow_along_ray([-5.0, 64.3, 0.0], [0.0, 0.0, -1.0], 5.0));
    assert!(!state.has_milkable_cow_along_ray([0.0, 64.8, 0.0], [0.0, 0.0, -1.0], 2.0));
}
