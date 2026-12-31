use super::*;
use crate::session::WorldConfirmed;
use domain::{
    ChunkPos, ChunkSnapshot, ChunkSnapshotParts, FiniteVec3, HeldActions, LocomotionState,
    MotionState, MotionStateParts, Movement, PalettedSection, PlayerControlParts, PlayerStateParts,
    Season, SurvivalState, SurvivalStateParts, Weather, WorldState, WorldStateParts,
    chunk_block_index,
};

fn world(dimension: Dimension, blocks: impl Fn(BlockPos) -> u16) -> WorldConfirmed {
    let mut world = WorldConfirmed::default();
    for cx in -1..=2 {
        for cz in -1..=1 {
            let mut sections =
                Box::new(std::array::from_fn(|_| PalettedSection::single(0).unwrap()));
            for sy in 3..=4 {
                let mut words = vec![0u64; 1024];
                for y in 0..16 {
                    for z in 0..16 {
                        for x in 0..16 {
                            let pos =
                                BlockPos::new(cx * 16 + x, (sy as i32) * 16 - 64 + y, cz * 16 + z);
                            let index = chunk_block_index(pos) as usize % 4096;
                            words[index / 4] |= u64::from(blocks(pos)) << ((index % 4) * 15);
                        }
                    }
                }
                sections[sy] = PalettedSection::direct(words.into_boxed_slice()).unwrap();
            }
            world
                .apply_snapshot(
                    &ChunkSnapshot::try_new(ChunkSnapshotParts {
                        dimension,
                        chunk: ChunkPos::new(cx, cz),
                        revision: 1,
                        sections,
                        biomes: domain::uniform_biome_column(domain::BiomeId::PLAINS),
                    })
                    .unwrap(),
                    &ClientLimits::try_new().unwrap(),
                )
                .unwrap();
        }
    }
    world
}

fn authority(
    tick: u64,
    ack: u64,
    dimension: Dimension,
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
) -> PlayerState {
    PlayerState::new(PlayerStateParts {
        server_tick: tick,
        last_input_sequence: ack,
        dimension,
        motion: MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new(velocity).unwrap(),
            on_ground,
        }),
        look: LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap(),
        locomotion: LocomotionState::default(),
        ready: true,
        reset: false,
        mining: MiningState::Idle,
        survival: SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap(),
        world: WorldState::try_new(WorldStateParts {
            day_phase_offset: 0,
            world_time_ticks: 0,
            weather: Weather::Clear,
            season: Season::Spring,
            season_progress: 0,
            temperature: 0,
        })
        .unwrap(),
    })
}

fn key(tick: u64) -> ObservationKey {
    ObservationKey::try_new(
        SessionEpoch::try_new(1).unwrap(),
        ConfirmedRevision::new(tick),
        0,
    )
    .unwrap()
}

fn owner(state: &PlayerState, world: &WorldConfirmed) -> PredictionReplay {
    let mut owner = PredictionReplay::try_new(
        SessionEpoch::try_new(1).unwrap(),
        ClientLimits::try_new().unwrap(),
    )
    .unwrap();
    owner.apply_world(&key(1), state, world).unwrap();
    owner
}

fn control() -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap(),
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    })
}

fn mining_world(block: u16) -> WorldConfirmed {
    world(Dimension::OVERWORLD, |pos| {
        if pos == BlockPos::new(5, 2, 0) {
            block
        } else {
            u16::from(pos.y() == 0)
        }
    })
}

fn mine(
    owner: &mut PredictionReplay,
    world: &WorldConfirmed,
    seq: u64,
    primary: bool,
) -> MiningFeedback {
    let control = PlayerControl::new(PlayerControlParts {
        movement: control().movement(),
        actions: HeldActions {
            primary,
            ..control().actions()
        },
        look: control().look(),
    });
    owner.admit_through(seq).unwrap();
    owner
        .predict_world(seq, control, world, Dimension::OVERWORLD)
        .unwrap();
    owner.projection().unwrap().mining_feedback()
}

#[test]
fn mining_ray_sees_through_the_upper_half_of_an_open_door() {
    use domain::blocks::{BlockState, DoorHalf, DoorHinge, HorizontalFacing};

    let dimension = Dimension::OVERWORLD;
    let upper_open = BlockState::door(
        HorizontalFacing::West,
        DoorHalf::Upper,
        DoorHinge::Left,
        true,
    )
    .id();
    let world = world(dimension, |p| match (p.x(), p.y(), p.z()) {
        (3, 1, 0) => 65,
        (3, 2, 0) => upper_open,
        (5, 2, 0) => 3,
        (_, 0, _) => 1,
        _ => 0,
    });
    let mut owner = owner(
        &authority(1, 0, dimension, [0.5, 1., 0.5], [0.; 3], true),
        &world,
    );
    assert_eq!(
        mine(&mut owner, &world, 1, true),
        MiningFeedback::Crack {
            target: BlockPos::new(5, 2, 0),
            stage: 0,
        }
    );
}

#[test]
fn mining_advances_from_confirmed_progress_and_rolls_back_without_editing_the_world() {
    use domain::{ActiveMining, ActiveMiningParts};
    let dimension = Dimension::OVERWORLD;
    let world = mining_world(3);
    let target = BlockPos::new(5, 2, 0);
    let pose = [0.5, 1., 0.5];
    let initial = authority(1, 0, dimension, pose, [0.; 3], true);
    let confirmed = MiningState::Active(
        ActiveMining::try_new(ActiveMiningParts {
            target,
            progress: 0.8,
            harvestable: true,
        })
        .unwrap(),
    );
    let active = PlayerState::new(PlayerStateParts {
        server_tick: 1,
        last_input_sequence: 0,
        dimension,
        motion: initial.motion(),
        look: initial.look(),
        locomotion: LocomotionState::default(),
        ready: true,
        reset: false,
        mining: confirmed,
        survival: initial.survival(),
        world: initial.world(),
    });
    let mut owner = owner(&active, &world);
    let crack = |stage| MiningFeedback::Crack { target, stage };
    assert_eq!(owner.projection().unwrap().mining_feedback(), crack(8));
    assert_eq!(mine(&mut owner, &world, 1, true), crack(8));
    assert_eq!(mine(&mut owner, &world, 2, true), crack(9));
    assert_eq!(
        mine(&mut owner, &world, 3, true),
        MiningFeedback::Broken { target }
    );
    assert_eq!(owner.source_mining(), Some(confirmed));
    assert_eq!(world.block_at(dimension, target), Some(3));
    owner.reject_world(3, &world, dimension).unwrap();
    assert_eq!(owner.projection().unwrap().mining_feedback(), crack(9));
    assert_eq!(
        mine(&mut owner, &world, 4, true),
        MiningFeedback::Broken { target }
    );
    owner
        .apply_world(
            &key(2),
            &authority(2, 4, dimension, pose, [0.; 3], true),
            &world,
        )
        .unwrap();
    assert_eq!(
        owner.projection().unwrap().mining_feedback(),
        MiningFeedback::Idle
    );
    assert_eq!(world.block_at(dimension, target), Some(3));
}

#[test]
fn mining_restarts_on_tool_change_and_stops_on_release_or_world_replacement() {
    let dimension = Dimension::OVERWORLD;
    let world = mining_world(2);
    let target = BlockPos::new(5, 2, 0);
    let mut owner = owner(
        &authority(1, 0, dimension, [0.5, 1., 0.5], [0.; 3], true),
        &world,
    );
    owner.select_item(11);
    let crack = |stage| MiningFeedback::Crack { target, stage };
    assert_eq!(mine(&mut owner, &world, 1, true), crack(1));
    assert_eq!(mine(&mut owner, &world, 2, true), crack(2));
    owner.select_item(10);
    assert_eq!(mine(&mut owner, &world, 3, true), crack(0));
    owner.reject_world(3, &world, dimension).unwrap();
    assert_eq!(owner.projection().unwrap().mining_feedback(), crack(2));
    assert_eq!(mine(&mut owner, &world, 4, false), MiningFeedback::Idle);
    let crop = mining_world(44);
    assert_eq!(
        mine(&mut owner, &crop, 5, true),
        MiningFeedback::Broken { target }
    );
    owner
        .refresh_world_targets(&world, dimension, ConfirmedRevision::new(2))
        .unwrap();
    assert_eq!(
        owner.projection().unwrap().mining_feedback(),
        MiningFeedback::Idle
    );
}

#[test]
fn rejection_never_replays_an_old_swing_against_a_replacement_block() {
    let dimension = Dimension::OVERWORLD;
    let original = mining_world(3);
    let replacement = mining_world(44);
    let mut owner = owner(
        &authority(1, 0, dimension, [0.5, 1., 0.5], [0.; 3], true),
        &original,
    );
    mine(&mut owner, &original, 1, true);
    mine(&mut owner, &original, 2, true);
    owner
        .refresh_world_targets(&replacement, dimension, ConfirmedRevision::new(2))
        .unwrap();
    owner.reject_world(2, &replacement, dimension).unwrap();
    assert_eq!(
        owner.projection().unwrap().mining_feedback(),
        MiningFeedback::Idle
    );
    assert_eq!(
        mine(&mut owner, &replacement, 3, true),
        MiningFeedback::Broken {
            target: BlockPos::new(5, 2, 0),
        }
    );
}

#[test]
fn confirmation_and_rejection_replay_preserve_confirmed_cooldown() {
    let dimension = Dimension::OVERWORLD;
    let first = BlockPos::new(5, 2, 0);
    let second = BlockPos::new(6, 2, 0);
    let before = world(dimension, |p| {
        if p == first {
            19
        } else if p == second {
            3
        } else {
            u16::from(p.y() == 0)
        }
    });
    let after = world(dimension, |p| {
        if p == second {
            3
        } else {
            u16::from(p.y() == 0)
        }
    });
    let mut owner = owner(
        &authority(1, 0, dimension, [0.5, 1., 0.5], [0.; 3], true),
        &before,
    );
    owner.select_item(domain::items::ITEM_IRON_HOE);
    assert_eq!(
        mine(&mut owner, &before, 1, true),
        MiningFeedback::Broken { target: first }
    );
    mine(&mut owner, &before, 2, true);
    mine(&mut owner, &before, 3, true);

    let ack = authority(2, 1, dimension, [0.5, 1., 0.5], [0.; 3], true);
    let ack = PlayerState::new(PlayerStateParts {
        server_tick: ack.server_tick(),
        last_input_sequence: ack.last_input_sequence(),
        dimension: ack.dimension(),
        motion: ack.motion(),
        look: ack.look(),
        locomotion: ack.locomotion(),
        ready: ack.ready(),
        reset: ack.reset(),
        mining: MiningState::Cooldown(5),
        survival: ack.survival(),
        world: ack.world(),
    });
    owner.apply_world(&key(2), &ack, &after).unwrap();
    assert_eq!(owner.mining, PredictedMining::Cooldown(3));
    assert_eq!(
        owner.projection().unwrap().mining_feedback(),
        MiningFeedback::Idle
    );

    owner.reject_world(3, &after, dimension).unwrap();
    assert_eq!(owner.mining, PredictedMining::Cooldown(4));
    assert_eq!(
        owner.projection().unwrap().mining_feedback(),
        MiningFeedback::Idle
    );

    for (seq, expected) in [
        (4, PredictedMining::Cooldown(3)),
        (5, PredictedMining::Cooldown(2)),
        (6, PredictedMining::Cooldown(1)),
        (7, PredictedMining::Idle),
    ] {
        owner.begin_frame();
        assert_eq!(mine(&mut owner, &after, seq, true), MiningFeedback::Idle);
        assert_eq!(owner.mining, expected);
    }
    owner.begin_frame();
    assert!(matches!(
        mine(&mut owner, &after, 8, true),
        MiningFeedback::Crack { target, .. } if target == second
    ));
}

#[test]
fn creative_mining_mode_persists_through_replay_and_resets_with_epoch() {
    use domain::mining::MiningMode;

    let dimension = Dimension::OVERWORLD;
    let target = BlockPos::new(5, 2, 0);
    let world = mining_world(domain::blocks::BEDROCK);
    let mut owner = owner(
        &authority(1, 0, dimension, [0.5, 1.0, 0.5], [0.0; 3], true),
        &world,
    );
    assert_eq!(owner.mining_mode(), MiningMode::Survival);

    owner.set_mining_mode(MiningMode::Creative);
    assert_eq!(owner.mining_mode(), MiningMode::Creative);
    assert_eq!(
        mine(&mut owner, &world, 1, true),
        MiningFeedback::Broken { target }
    );
    assert_eq!(owner.predicted_mining(), MiningState::Cooldown(5));
    assert_eq!(
        mine(&mut owner, &world, 2, true),
        MiningFeedback::Broken { target }
    );
    assert_eq!(owner.predicted_mining(), MiningState::Cooldown(4));

    // Pending steps carry their own recorded mode across replay and rejection.
    owner.set_mining_mode(MiningMode::Survival);
    owner
        .apply_world(
            &key(2),
            &authority(2, 0, dimension, [0.5, 1.0, 0.5], [0.0; 3], true),
            &world,
        )
        .unwrap();
    assert_eq!(owner.predicted_mining(), MiningState::Cooldown(4));
    assert_eq!(
        owner.projection().unwrap().mining_feedback(),
        MiningFeedback::Broken { target }
    );

    owner.reject_world(2, &world, dimension).unwrap();
    assert_eq!(owner.predicted_mining(), MiningState::Cooldown(5));
    assert_eq!(
        owner.projection().unwrap().mining_feedback(),
        MiningFeedback::Broken { target }
    );

    owner.set_mining_mode(MiningMode::Creative);
    owner
        .reset_epoch(SessionEpoch::try_new(2).unwrap())
        .unwrap();
    assert_eq!(owner.mining_mode(), MiningMode::Survival);
}

#[test]
fn projection_keeps_the_actual_authority_dimension() {
    for dimension in [Dimension::OVERWORLD, Dimension::DEPTHS] {
        let world = world(dimension, |_| 0);
        let state = authority(1, 0, dimension, [3.5, 2.0, 5.5], [0.0; 3], true);
        assert_eq!(
            owner(&state, &world)
                .projection()
                .unwrap()
                .world_dimension(),
            Some(dimension)
        );
    }
}

#[test]
fn world_ray_targets_interaction_cells_without_collision_boxes() {
    use domain::blocks::{SAPLING, SHORT_GRASS, TORCH_STANDING, WHEAT_FIRST, WHEAT_MATURE};
    const WHEAT_STAGE_0_AIM_Y: f32 = 2.06;
    const MID_CELL_AIM_Y: f32 = 2.5;
    for id in [
        WHEAT_FIRST,
        WHEAT_MATURE,
        TORCH_STANDING,
        SHORT_GRASS,
        SAPLING,
    ] {
        let world = world(Dimension::OVERWORLD, |p| {
            if p == BlockPos::new(6, 2, 5) { id } else { 0 }
        });
        let low = authority(
            1,
            0,
            Dimension::OVERWORLD,
            [3.5, WHEAT_STAGE_0_AIM_Y, 5.5],
            [0.0; 3],
            true,
        );
        assert_eq!(
            owner(&low, &world)
                .confirmed_target()
                .map(|hit| hit.position()),
            Some(BlockPos::new(6, 2, 5)),
            "low ray id {id}"
        );
        let mid = authority(
            1,
            0,
            Dimension::OVERWORLD,
            [3.5, MID_CELL_AIM_Y, 5.5],
            [0.0; 3],
            true,
        );
        let expected = if id == WHEAT_FIRST {
            None
        } else {
            Some(BlockPos::new(6, 2, 5))
        };
        assert_eq!(
            owner(&mid, &world)
                .confirmed_target()
                .map(|hit| hit.position()),
            expected,
            "mid ray id {id}"
        );
    }
}

#[test]
fn compact_world_steps_land_on_asymmetric_registered_shapes() {
    for (id, height) in [(2, 1.0), (35, 15.0 / 16.0), (76, 9.0 / 16.0)] {
        let world = world(Dimension::OVERWORLD, |p| {
            if p == BlockPos::new(3, 0, 5) { id } else { 0 }
        });
        let state = authority(
            1,
            0,
            Dimension::OVERWORLD,
            [3.5, 1.2, 5.5],
            [0.0, -0.5, 0.0],
            false,
        );
        let mut owner = owner(&state, &world);
        for sequence in 1..=3 {
            owner.admit_through(sequence).unwrap();
            owner
                .predict_world(sequence, control(), &world, Dimension::OVERWORLD)
                .unwrap();
        }
        let predicted = owner.predicted.unwrap();
        assert_eq!(predicted.position[1], height, "id {id}");
        assert!(predicted.on_ground, "id {id}");
    }
}

#[test]
fn water_boundary_is_dry_but_positive_body_volume_uses_fluid_physics() {
    let world = world(Dimension::OVERWORLD, |p| {
        if p.x() == 1 && p.y() == 0 { 27 } else { 0 }
    });
    const WATER_FACE_X: f32 = 1.0;
    const PLAYER_HALF_WIDTH: f32 = 0.3;
    const FLUID_BOX_DEFLATE: f32 = 0.001;
    let dry_x = WATER_FACE_X - PLAYER_HALF_WIDTH + FLUID_BOX_DEFLATE;
    let wet_x = dry_x + 0.0001;
    for (x, expected) in [(dry_x, -0.0784), (wet_x, -0.005)] {
        let mut owner = owner(
            &authority(1, 0, Dimension::OVERWORLD, [x, 0.0, 0.5], [0.0; 3], false),
            &world,
        );
        owner.admit_through(1).unwrap();
        let witness = owner
            .predict_world(1, control(), &world, Dimension::OVERWORLD)
            .unwrap();
        assert!((witness.velocity()[1] - expected).abs() < 1e-5);
    }
}

#[test]
fn correction_rebuilds_each_step_and_each_ray_in_the_actual_dimension() {
    for dimension in [Dimension::OVERWORLD, Dimension::DEPTHS] {
        let world = world(dimension, |p| {
            if p.y() == 0 || (p.x() == 20 && (1..=3).contains(&p.y())) {
                2
            } else {
                0
            }
        });
        let mut owner = owner(
            &authority(1, 0, dimension, [14.0, 1.0, 0.5], [30.0, 0.0, 0.0], true),
            &world,
        );
        for sequence in 1..=8 {
            owner.begin_frame();
            owner.admit_through(sequence).unwrap();
            owner
                .predict_world(sequence, control(), &world, dimension)
                .unwrap();
        }
        let witness = owner
            .apply_world(
                &key(2),
                &authority(2, 0, dimension, [15.0, 1.0, 0.5], [30.0, 0.0, 0.0], true),
                &world,
            )
            .unwrap();
        assert_eq!(witness.replayed(), 8);
        assert!((owner.predicted.unwrap().position[0] - 19.7).abs() < 1e-5);
        assert_eq!(
            owner.confirmed_target().unwrap().position(),
            BlockPos::new(20, 1, 0)
        );
        assert_eq!(
            owner.predicted_target().unwrap().position(),
            BlockPos::new(20, 1, 0)
        );
        assert!(owner.reject_world(8, &world, dimension).unwrap().is_some());
        assert_eq!(owner.pending.len(), 7);
        assert!((owner.predicted.unwrap().position[0] - 19.7).abs() < 1e-5);
    }
}

#[test]
fn replay_target_grid_follows_predicted_pose_far_from_confirmed_origin() {
    let dimension = Dimension::DEPTHS;
    let world = world(dimension, |p| {
        if p.y() == 0 || (p.x() == 44 && p.y() == 1) {
            2
        } else {
            0
        }
    });
    let mut owner = owner(
        &authority(1, 0, dimension, [3.0, 1.0, 0.5], [100.0, 0.0, 0.0], true),
        &world,
    );
    for sequence in 1..=8 {
        owner.begin_frame();
        owner.admit_through(sequence).unwrap();
        owner
            .predict_world(sequence, control(), &world, dimension)
            .unwrap();
    }
    owner
        .apply_world(
            &key(2),
            &authority(2, 0, dimension, [4.0, 1.0, 0.5], [100.0, 0.0, 0.0], true),
            &world,
        )
        .unwrap();
    assert!((owner.predicted.unwrap().position[0] - 43.7).abs() < 1e-5);
    assert!(owner.confirmed_target().is_none());
    assert_eq!(
        owner.predicted_target().unwrap().position(),
        BlockPos::new(44, 1, 0)
    );
}

#[test]
fn nonmovement_admission_acknowledges_without_allowing_future_input() {
    let world = world(Dimension::OVERWORLD, |_| 0);
    let state = authority(1, 0, Dimension::OVERWORLD, [0.5, 0.0, 0.5], [0.0; 3], false);
    let mut owner = owner(&state, &world);
    owner.admit_through(0).unwrap();
    assert_eq!(
        owner.predict_world(1, control(), &world, Dimension::OVERWORLD),
        Err(ClientError::InvalidInput)
    );
    assert!(owner.pending.is_empty());
    assert_eq!(owner.frame_steps, 0);
    owner.admit_through(3).unwrap();
    owner.admit_through(3).unwrap();
    assert_eq!(owner.admit_through(2), Err(ClientError::InvalidInput));
    owner
        .apply_world(
            &key(2),
            &authority(2, 3, Dimension::OVERWORLD, [0.5, 0.0, 0.5], [0.0; 3], false),
            &world,
        )
        .unwrap();
    assert_eq!(owner.last_acknowledged_sequence(), 3);
    let before = owner.projection().unwrap();
    assert_eq!(
        owner.apply_world(
            &key(3),
            &authority(3, 4, Dimension::OVERWORLD, [5.0, 0.0, 0.5], [0.0; 3], false),
            &world
        ),
        Err(ClientError::InvalidInput)
    );
    assert_eq!(
        owner.projection().unwrap().confirmed_pose(),
        before.confirmed_pose()
    );
    assert_eq!(owner.last_server_tick, 2);
    owner
        .reset_epoch(SessionEpoch::try_new(2).unwrap())
        .unwrap();
    assert_eq!(owner.admitted_high_water, 0);
}

#[test]
fn missing_world_content_remains_unknown_while_loaded_air_is_empty() {
    let loaded = world(Dimension::OVERWORLD, |_| 0);
    let missing = WorldConfirmed::default();
    let state = authority(
        1,
        0,
        Dimension::OVERWORLD,
        [0.5, 1.0, 0.5],
        [0.0, -0.1, 0.0],
        false,
    );
    for (world, unknown) in [(&missing, true), (&loaded, false)] {
        let mut owner = owner(&state, world);
        owner.admit_through(1).unwrap();
        let witness = owner
            .predict_world(1, control(), world, Dimension::OVERWORLD)
            .unwrap();
        assert_eq!(witness.hit_unknown(), unknown);
        assert!(owner.confirmed_target().is_none());
        assert!(owner.predicted_target().is_none());
    }
}

#[test]
fn world_changes_refresh_targets_without_relabeling_the_confirmed_pose() {
    use domain::{BlockChange, BlockChanges, BlockChangesParts};
    let dimension = Dimension::DEPTHS;
    let target = BlockPos::new(5, 1, 0);
    let mut world = world(dimension, |p| if p.y() == 0 || p == target { 2 } else { 0 });
    let mut owner = owner(
        &authority(1, 0, dimension, [0.5, 1.0, 0.5], [0.0; 3], true),
        &world,
    );
    owner.admit_through(1).unwrap();
    owner
        .predict_world(1, control(), &world, dimension)
        .unwrap();
    let original = owner.projection().unwrap();
    assert_eq!(
        owner.refresh_world_targets(&world, dimension, ConfirmedRevision::new(0)),
        Err(ClientError::InvalidInput)
    );
    assert_eq!(
        owner.confirmed_target().unwrap().source_revision(),
        ConfirmedRevision::new(1)
    );
    owner
        .refresh_world_targets(&world, dimension, ConfirmedRevision::new(2))
        .unwrap();
    assert_eq!(
        owner.confirmed_target().unwrap().source_revision(),
        ConfirmedRevision::new(2)
    );
    assert_eq!(
        owner.predicted_target().unwrap().source_revision(),
        ConfirmedRevision::new(2)
    );
    for (base_revision, block, revision) in [(1, 0, 3), (2, 2, 4)] {
        world
            .apply_changes(
                &BlockChanges::try_new(BlockChangesParts {
                    dimension,
                    chunk: ChunkPos::new(0, 0),
                    base_revision,
                    new_revision: base_revision + 1,
                    changes: vec![BlockChange::try_new(target, block).unwrap()].into_boxed_slice(),
                })
                .unwrap(),
                &ClientLimits::try_new().unwrap(),
            )
            .unwrap();
        owner
            .refresh_world_targets(&world, dimension, ConfirmedRevision::new(revision))
            .unwrap();
        assert_eq!(
            owner.confirmed_target().map(|t| t.position()),
            (block != 0).then_some(target)
        );
        assert_eq!(
            owner.predicted_target().map(|t| t.position()),
            (block != 0).then_some(target)
        );
    }
    world.remove_chunk(dimension, ChunkPos::new(0, 0));
    owner
        .refresh_world_targets(&world, dimension, ConfirmedRevision::new(5))
        .unwrap();
    assert!(owner.confirmed_target().is_none());
    assert!(owner.predicted_target().is_none());
    let refreshed = owner.projection().unwrap();
    assert_eq!(refreshed.confirmed_pose(), original.confirmed_pose());
    assert_eq!(refreshed.predicted_pose(), original.predicted_pose());
    assert_eq!(refreshed.journal(), original.journal());
    assert_eq!(refreshed.revision(), original.revision());
    assert_eq!(owner.last_server_tick, 1);
    assert_eq!(
        owner.confirmed.as_ref().unwrap().revision,
        ConfirmedRevision::new(1)
    );
}

#[test]
fn coordinate_overflow_refuses_prediction_before_owner_mutation() {
    let world = world(Dimension::OVERWORLD, |_| 0);
    let mut owner = owner(
        &authority(
            1,
            0,
            Dimension::OVERWORLD,
            [0.5, 0.0, 0.5],
            [50000000000.0, 0.0, 0.0],
            true,
        ),
        &world,
    );
    owner.admit_through(1).unwrap();
    assert_eq!(
        owner.predict_world(1, control(), &world, Dimension::OVERWORLD),
        Err(ClientError::InvalidInput)
    );
    assert!(owner.pending.is_empty());
    assert!(owner.predicted.is_none());
    assert_eq!(owner.frame_steps, 0);
    assert_eq!(owner.issued_high_water, 0);
    assert_eq!(owner.last_server_tick, 1);
}

#[test]
fn oversized_sweep_preserves_owner_and_sequence_for_retry() {
    let world = world(Dimension::OVERWORLD, |_| 0);
    let mut owner = owner(
        &authority(
            1,
            0,
            Dimension::OVERWORLD,
            [0.5, 0.0, 0.5],
            [2_000_000.0, 0.0, 0.0],
            true,
        ),
        &world,
    );
    owner.admit_through(1).unwrap();
    assert_eq!(
        owner.predict_world(1, control(), &world, Dimension::OVERWORLD),
        Err(ClientError::InvalidInput)
    );
    assert!(owner.pending.is_empty());
    assert!(owner.predicted.is_none());
    assert_eq!(owner.frame_steps, 0);
    assert_eq!(owner.issued_high_water, 0);
    assert!(owner.snow_cues.is_empty());
    owner
        .apply_world(
            &key(2),
            &authority(2, 0, Dimension::OVERWORLD, [0.5, 0.0, 0.5], [0.0; 3], false),
            &world,
        )
        .unwrap();
    owner
        .predict_world(1, control(), &world, Dimension::OVERWORLD)
        .unwrap();
    assert_eq!(owner.pending.len(), 1);
}

#[test]
fn airborne_peak_preserved_across_confirmations_and_resets_on_ground_water_or_reset() {
    let dimension = Dimension::OVERWORLD;
    let test_world = world(dimension, |pos| {
        if pos == BlockPos::new(0, 0, 0) {
            2
        } else if pos == BlockPos::new(5, 0, 5) {
            27
        } else {
            0
        }
    });
    let sneak_hold = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: true,
        },
    });
    let mut replay = owner(
        &authority(1, 0, dimension, [1.2, 3.3, 0.5], [0.0; 3], false),
        &test_world,
    );
    replay
        .apply_world(
            &key(2),
            &authority(2, 0, dimension, [1.2, 1.3, 0.5], [0.2, -0.3, 0.0], false),
            &test_world,
        )
        .unwrap();
    replay.admit_through(1).unwrap();
    let step = replay
        .predict_world(1, sneak_hold, &test_world, dimension)
        .unwrap();
    assert!(
        step.pose().position()[0] > 1.35,
        "preserved fall_distance=2.0 must skip airborne edge backoff, got {:?}",
        step.pose().position()
    );

    replay
        .apply_world(
            &key(3),
            &authority(3, 1, dimension, [1.2, 1.0, 0.5], [0.0; 3], true),
            &test_world,
        )
        .unwrap();
    replay
        .apply_world(
            &key(4),
            &authority(4, 1, dimension, [1.2, 1.3, 0.5], [0.2, -0.3, 0.0], false),
            &test_world,
        )
        .unwrap();
    replay.admit_through(2).unwrap();
    let after_land = replay
        .predict_world(2, sneak_hold, &test_world, dimension)
        .unwrap();
    assert!(
        after_land.pose().position()[0] <= 1.26,
        "landing must reset fall_distance so airborne edge backoff clamps, got {:?}",
        after_land.pose().position()
    );

    replay
        .apply_world(
            &key(5),
            &authority(5, 2, dimension, [1.2, 3.3, 0.5], [0.0; 3], false),
            &test_world,
        )
        .unwrap();
    replay
        .apply_world(
            &key(6),
            &authority(6, 2, dimension, [5.5, 0.1, 5.5], [0.0; 3], false),
            &test_world,
        )
        .unwrap();
    replay
        .apply_world(
            &key(7),
            &authority(7, 2, dimension, [1.2, 1.3, 0.5], [0.2, -0.3, 0.0], false),
            &test_world,
        )
        .unwrap();
    replay.admit_through(3).unwrap();
    let after_water = replay
        .predict_world(3, sneak_hold, &test_world, dimension)
        .unwrap();
    assert!(
        after_water.pose().position()[0] <= 1.26,
        "water immersion must reset fall_distance so airborne edge backoff clamps, got {:?}",
        after_water.pose().position()
    );

    replay
        .apply_world(
            &key(8),
            &authority(8, 3, dimension, [1.2, 3.3, 0.5], [0.0; 3], false),
            &test_world,
        )
        .unwrap();
    let reset_state = PlayerState::new(PlayerStateParts {
        server_tick: 9,
        last_input_sequence: 3,
        dimension,
        motion: MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([1.2, 1.3, 0.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.2, -0.3, 0.0]).unwrap(),
            on_ground: false,
        }),
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        locomotion: LocomotionState::default(),
        ready: true,
        reset: true,
        mining: MiningState::Idle,
        survival: SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap(),
        world: WorldState::try_new(WorldStateParts {
            day_phase_offset: 0,
            world_time_ticks: 0,
            weather: Weather::Clear,
            season: Season::Spring,
            season_progress: 0,
            temperature: 0,
        })
        .unwrap(),
    });
    replay
        .apply_world(&key(9), &reset_state, &test_world)
        .unwrap();
    replay.admit_through(4).unwrap();
    let after_reset = replay
        .predict_world(4, sneak_hold, &test_world, dimension)
        .unwrap();
    assert!(
        after_reset.pose().position()[0] < 1.3,
        "authoritative reset must reset fall_distance so airborne edge backoff clamps, got {:?}",
        after_reset.pose().position()
    );
}

fn inv_state(
    held_item: u16,
    held_durability: u16,
    arrows_in_backpack: u8,
) -> domain::InventoryState {
    let mut hotbar = [domain::ItemStack::EMPTY; domain::items::HOTBAR_SLOTS];
    if held_item != 0 {
        hotbar[0] = domain::ItemStack::try_new(held_item, 1, held_durability).unwrap();
    }
    let mut backpack = [domain::ItemStack::EMPTY; domain::items::BACKPACK_SLOTS];
    if arrows_in_backpack > 0 {
        backpack[0] =
            domain::ItemStack::try_new(domain::items::ITEM_ARROW, arrows_in_backpack, 0).unwrap();
    }
    domain::InventoryState::try_new(domain::InventoryStateParts {
        selected: domain::HotbarSlot::new(0).unwrap(),
        hotbar,
        backpack,
        armor: [domain::ItemStack::EMPTY; domain::items::ARMOR_SLOTS],
        carried: domain::ItemStack::EMPTY,
    })
    .unwrap()
}

fn forward_control(primary: bool) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 1,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        actions: HeldActions {
            primary,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    })
}

#[test]
fn bow_draw_slowdown_applies_in_prediction_and_journal_replay() {
    let dimension = Dimension::OVERWORLD;
    let floor = world(dimension, |pos| if pos.y() == 0 { 2 } else { 0 });
    let start = authority(1, 0, dimension, [0.5, 1.0, 0.5], [0.0; 3], true);

    let mut normal = owner(&start, &floor);
    normal.admit_through(2).unwrap();
    let n1 = normal
        .predict_world(1, forward_control(false), &floor, dimension)
        .unwrap();
    let normal_disp = 0.5 - n1.pose().position()[2];
    assert!(normal_disp > 0.05);

    let mut replay = owner(&start, &floor);
    replay.observe_inventory(&inv_state(domain::items::ITEM_BOW, 120, 3));
    replay.admit_through(3).unwrap();
    let b1 = replay
        .predict_world(1, forward_control(true), &floor, dimension)
        .unwrap();
    let b1_loc = replay.predicted_locomotion().unwrap();
    let bow_disp = 0.5 - b1.pose().position()[2];
    assert!(
        bow_disp < normal_disp * 0.35,
        "bow draw step disp {bow_disp} should be ~0.2x normal disp {normal_disp}"
    );
    let b2 = replay
        .predict_world(2, forward_control(true), &floor, dimension)
        .unwrap();
    let predicted_pos_2 = b2.pose().position();

    let ack1 = PlayerState::new(PlayerStateParts {
        server_tick: 2,
        last_input_sequence: 1,
        dimension,
        motion: MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(b1.pose().position().map(|v| v as f32)).unwrap(),
            velocity: FiniteVec3::try_new(b1.velocity()).unwrap(),
            on_ground: b1.on_ground(),
        }),
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        locomotion: b1_loc,
        ready: true,
        reset: false,
        mining: MiningState::Idle,
        survival: SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap(),
        world: WorldState::try_new(WorldStateParts {
            day_phase_offset: 0,
            world_time_ticks: 0,
            weather: Weather::Clear,
            season: Season::Spring,
            season_progress: 0,
            temperature: 0,
        })
        .unwrap(),
    });
    replay.apply_world(&key(2), &ack1, &floor).unwrap();
    let replayed_pos_2 = replay
        .projection()
        .unwrap()
        .predicted_pose()
        .unwrap()
        .position();
    for axis in 0..3 {
        assert!(
            (replayed_pos_2[axis] - predicted_pos_2[axis]).abs() < 1.0e-6,
            "axis {axis}: replayed {replayed_pos_2:?} != initial {predicted_pos_2:?}"
        );
    }

    replay
        .predict_world(3, forward_control(true), &floor, dimension)
        .unwrap();
    replay.reject_world(2, &floor, dimension).unwrap();
    let after_reject = replay
        .projection()
        .unwrap()
        .predicted_pose()
        .unwrap()
        .position();
    for axis in 0..3 {
        assert!(
            (after_reject[axis] - predicted_pos_2[axis]).abs() < 1.0e-6,
            "axis {axis}: reject replay {after_reject:?} != single bow step {predicted_pos_2:?}"
        );
    }

    for (label, item, durability, arrows, container_open) in [
        ("no_arrows", domain::items::ITEM_BOW, 120, 0, false),
        ("broken_bow", 65, 0, 3, false),
        ("container_open", domain::items::ITEM_BOW, 120, 3, true),
    ] {
        let mut case = owner(&start, &floor);
        case.observe_inventory(&inv_state(item, durability, arrows));
        case.set_container_open(container_open);
        case.admit_through(1).unwrap();
        let step = case
            .predict_world(1, forward_control(true), &floor, dimension)
            .unwrap();
        let disp = 0.5 - step.pose().position()[2];
        assert!(
            (disp - normal_disp).abs() < 1.0e-6,
            "{label}: expected full walk disp {normal_disp}, got {disp}"
        );
    }
}

#[test]
fn door_upper_collision_follows_its_own_block_state() {
    use domain::blocks::{BlockState, DOOR_UPPER, DoorHalf, DoorHinge, HorizontalFacing};

    let west_closed_upper = BlockState::door(
        HorizontalFacing::West,
        DoorHalf::Upper,
        DoorHinge::Left,
        false,
    )
    .id();
    let west_open_upper = BlockState::door(
        HorizontalFacing::West,
        DoorHalf::Upper,
        DoorHinge::Left,
        true,
    )
    .id();
    for (upper_id, expect_blocked) in [
        (west_closed_upper, true),
        (west_open_upper, false),
        (DOOR_UPPER, false),
    ] {
        let world = world(Dimension::OVERWORLD, |pos| {
            if pos.y() == -1 || pos == BlockPos::new(0, 0, 0) || pos == BlockPos::new(1, 0, 0) {
                2
            } else if pos == BlockPos::new(1, 1, 0) {
                upper_id
            } else {
                0
            }
        });
        let mut owner = owner(
            &authority(
                1,
                0,
                Dimension::OVERWORLD,
                [0.5, 1.0, 0.5],
                [12.0, 0.0, 0.0],
                true,
            ),
            &world,
        );
        owner.admit_through(1).unwrap();
        owner
            .predict_world(1, control(), &world, Dimension::OVERWORLD)
            .unwrap();
        let projected = owner
            .projection()
            .unwrap()
            .predicted_pose()
            .unwrap()
            .position();
        if expect_blocked {
            assert!(
                projected[0] < 0.71,
                "upper {upper_id} should block movement along +X, got {projected:?}"
            );
        } else {
            assert!(
                projected[0] > 0.75,
                "upper {upper_id} should not block movement at z=0.5, got {projected:?}"
            );
        }
    }
}

#[test]
fn crosshair_query_detects_lava_and_water_sources_while_lava_stays_dry_for_water_physics() {
    use domain::blocks::{LAVA_FALLING, LAVA_SOURCE, WATER_SOURCE};

    let target_pos = BlockPos::new(2, 1, 0);
    let look = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap();
    let eye = [0.5, 1.5, 0.5];

    for (block, expected_source) in [
        (WATER_SOURCE, Some(target_pos)),
        (LAVA_SOURCE, Some(target_pos)),
        (LAVA_FALLING, None),
    ] {
        let confirmed = world(Dimension::OVERWORLD, |p| {
            if p == target_pos { block } else { 0 }
        });
        let hit = query_crosshair_target(&confirmed, Dimension::OVERWORLD, eye, look);
        assert_eq!(hit.fluid_source, expected_source, "block {block}");
        assert_eq!(hit.block, None, "fluid block {block} has empty outline");
    }

    let lava_world = world(Dimension::OVERWORLD, |p| {
        if p.x() == 1 && p.y() == 0 {
            LAVA_SOURCE
        } else {
            0
        }
    });
    let mut replay = owner(
        &authority(1, 0, Dimension::OVERWORLD, [0.9, 0.0, 0.5], [0.0; 3], false),
        &lava_world,
    );
    replay.admit_through(1).unwrap();
    let witness = replay
        .predict_world(1, control(), &lava_world, Dimension::OVERWORLD)
        .unwrap();
    assert!(
        (witness.velocity()[1] - (-0.0784)).abs() < 1e-5,
        "lava must not trigger water swimming gravity"
    );
}

#[test]
fn crosshair_target_reports_fluid_source_only_for_waterlogged_blocks() {
    use domain::blocks::{
        BlockId, BlockState, ChestType, Connect4, HorizontalFacing, SlabType, StairShape,
        VerticalHalf,
    };

    let dimension = Dimension::OVERWORLD;
    let target_pos = BlockPos::new(5, 2, 0);
    let eye = [3.5, 2.25, 0.5];
    let look = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap();

    let waterloggable = [
        (
            "oak_stairs",
            BlockState::stairs(
                BlockId::OakStairs,
                HorizontalFacing::West,
                VerticalHalf::Bottom,
                StairShape::Straight,
            )
            .unwrap(),
        ),
        (
            "oak_slab",
            BlockState::slab(BlockId::OakSlab, SlabType::Bottom).unwrap(),
        ),
        (
            "oak_fence",
            BlockState::fence(Connect4::from_dirs(false, false, false, false)),
        ),
        (
            "chest",
            BlockState::chest(HorizontalFacing::West, ChestType::Single),
        ),
    ];

    for (label, dry_state) in waterloggable {
        let wl_id = dry_state.with_waterlogged(true).unwrap().id();
        let wl_world = world(dimension, |p| if p == target_pos { wl_id } else { 0 });
        let wl_hit = query_crosshair_target(&wl_world, dimension, eye, look);
        assert_eq!(
            wl_hit.block.map(|b| (b.pos, b.block_id)),
            Some((target_pos, wl_id)),
            "{label} waterlogged block hit"
        );
        assert_eq!(
            wl_hit.fluid_source,
            Some(target_pos),
            "{label} waterlogged fluid_source"
        );

        let dry_world = world(
            dimension,
            |p| {
                if p == target_pos { dry_state.id() } else { 0 }
            },
        );
        let dry_hit = query_crosshair_target(&dry_world, dimension, eye, look);
        assert_eq!(
            dry_hit.block.map(|b| (b.pos, b.block_id)),
            Some((target_pos, dry_state.id())),
            "{label} dry block hit"
        );
        assert_eq!(dry_hit.fluid_source, None, "{label} dry fluid_source");
    }

    let double_slab = BlockState::slab(BlockId::OakSlab, SlabType::Double)
        .unwrap()
        .id();
    let double_world = world(dimension, |p| if p == target_pos { double_slab } else { 0 });
    let double_hit = query_crosshair_target(&double_world, dimension, eye, look);
    assert_eq!(
        double_hit.block.map(|b| (b.pos, b.block_id)),
        Some((target_pos, double_slab))
    );
    assert_eq!(double_hit.fluid_source, None);
}

#[test]
fn movement_world_detects_fluid_and_immersion_in_waterlogged_only_section() {
    use super::world::BorrowedEnvironment;
    use domain::blocks::{BlockId, BlockState, SlabType};

    let dimension = Dimension::OVERWORLD;
    let dry_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let wl_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let pos = BlockPos::new(1, 0, 0);

    let wl_world = world(dimension, |p| if p == pos { wl_slab } else { 0 });
    let dry_world = world(dimension, |p| if p == pos { dry_slab } else { 0 });

    assert!(
        wl_world
            .block_cursor(dimension)
            .section_has_fluid([0, 0], 0)
    );
    assert!(
        !wl_world
            .block_cursor(dimension)
            .section_has_fluid([0, 0], 1)
    );
    assert!(
        !dry_world
            .block_cursor(dimension)
            .section_has_fluid([0, 0], 0)
    );
    assert!(
        BorrowedEnvironment::new(&wl_world, dimension)
            .body_in_fluid([1.5, 0.5, 0.5], PlayerPose::Standing)
            .unwrap()
    );
    assert!(
        !BorrowedEnvironment::new(&dry_world, dimension)
            .body_in_fluid([1.5, 0.5, 0.5], PlayerPose::Standing)
            .unwrap()
    );

    for (test_world, expected_vy, label) in [
        (&dry_world, -0.0784_f32, "dry slab"),
        (&wl_world, -0.005_f32, "waterlogged slab"),
    ] {
        let mut replay = owner(
            &authority(1, 0, dimension, [1.5, 0.65, 0.5], [0.0; 3], false),
            test_world,
        );
        replay.admit_through(1).unwrap();
        let witness = replay
            .predict_world(1, control(), test_world, dimension)
            .unwrap();
        assert!(
            (witness.velocity()[1] - expected_vy).abs() < 1e-5,
            "{label}: expected vy {expected_vy}, got {}",
            witness.velocity()[1]
        );
    }
}
