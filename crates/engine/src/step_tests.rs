use std::collections::{BTreeMap, BTreeSet};

use crate::native::contracts::collision::{CellBoxes, CollisionBox, CollisionWorld};
use crate::native::contracts::physics::{
    FluidCellInfo, MobMoveInput, MoveLocomotion, MovePose, MovementWorld, PhysicsState,
    PhysicsTuning, PlayerMoveInput,
};
use crate::step::{sample_fluid_immersion, step_mob_world, step_player_world};

#[derive(Default)]
struct TestWorld {
    solids: BTreeSet<[i32; 3]>,
    fluids: BTreeMap<[i32; 3], FluidCellInfo>,
    snow: BTreeSet<[i32; 3]>,
    climbable: BTreeSet<[i32; 3]>,
    unloaded: BTreeSet<[i32; 3]>,
}

impl TestWorld {
    fn flat_floor(&mut self, min_x: i32, max_x: i32, min_z: i32, max_z: i32, y: i32) {
        for x in min_x..=max_x {
            for z in min_z..=max_z {
                self.solids.insert([x, y, z]);
            }
        }
    }

    fn water_source(x: i32, y: i32, z: i32) -> ([i32; 3], FluidCellInfo) {
        (
            [x, y, z],
            FluidCellInfo {
                is_water: true,
                is_source: true,
                is_falling: false,
                own_height: 8.0 / 9.0,
                blocks_flow: false,
                sturdy_down: false,
                solid_wall: false,
            },
        )
    }

    fn water_flowing(x: i32, y: i32, z: i32, amount: u8) -> ([i32; 3], FluidCellInfo) {
        (
            [x, y, z],
            FluidCellInfo {
                is_water: true,
                is_source: false,
                is_falling: false,
                own_height: f32::from(amount) / 9.0,
                blocks_flow: false,
                sturdy_down: false,
                solid_wall: false,
            },
        )
    }
}

impl CollisionWorld for TestWorld {
    type Error = ();

    fn cell(&mut self, cell: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error> {
        if self.unloaded.contains(&cell) {
            return Ok(CellBoxes::Unloaded);
        }
        if self.solids.contains(&cell) {
            Ok(CellBoxes::One(CollisionBox::UNIT))
        } else {
            Ok(CellBoxes::Empty)
        }
    }
}

impl MovementWorld for TestWorld {
    fn fluid_cell(&mut self, pos: [i32; 3]) -> Result<Option<FluidCellInfo>, Self::Error> {
        if self.unloaded.contains(&pos) {
            return Ok(None);
        }
        if let Some(info) = self.fluids.get(&pos) {
            return Ok(Some(*info));
        }
        if self.solids.contains(&pos) {
            return Ok(Some(FluidCellInfo {
                is_water: false,
                is_source: false,
                is_falling: false,
                own_height: 0.0,
                blocks_flow: true,
                sturdy_down: true,
                solid_wall: true,
            }));
        }
        Ok(Some(FluidCellInfo::AIR))
    }

    fn is_thick_snow(&mut self, pos: [i32; 3]) -> Result<bool, Self::Error> {
        Ok(self.snow.contains(&pos))
    }

    fn is_climbable(&mut self, pos: [i32; 3]) -> Result<bool, Self::Error> {
        Ok(self.climbable.contains(&pos))
    }
}

fn player_input(state: PhysicsState, locomotion: MoveLocomotion, move_z: i8) -> PlayerMoveInput {
    PlayerMoveInput {
        state,
        locomotion,
        move_x: 0,
        move_z,
        jump: false,
        sprint_key: false,
        sneak_key: false,
        slow_item: false,
        yaw: 0.0,
        pitch: 0.0,
        hunger: 20,
        standing_eye_height: 1.62,
        fall_distance: 0.0,
        tuning: PhysicsTuning::HORIZON_DEFAULT,
    }
}

#[test]
fn ground_walk_sprint_and_sneak_converge_to_horizon_speeds() {
    let mut world = TestWorld::default();
    world.flat_floor(-10, 10, -200, 10, 0);

    let mut run = |sprint: bool, sneak: bool| {
        let mut state = PhysicsState {
            position: [0.5, 1.0, 0.5],
            velocity: [0.0; 3],
            on_ground: true,
        };
        let mut loc = MoveLocomotion::default();
        for _ in 0..40 {
            let mut input = player_input(state, loc, 1);
            input.sprint_key = sprint;
            input.sneak_key = sneak;
            let res = step_player_world(&mut world, &input).unwrap();
            state = res.state;
            loc = res.locomotion;
        }
        let prev_z = state.position[2];
        let mut input = player_input(state, loc, 1);
        input.sprint_key = sprint;
        input.sneak_key = sneak;
        let res = step_player_world(&mut world, &input).unwrap();
        prev_z - res.state.position[2]
    };

    let walk = run(false, false);
    let sprint = run(true, false);
    let sneak = run(false, true);
    assert!((walk - 0.2158).abs() < 0.005, "walk speed {walk}");
    assert!((sprint - 0.2806).abs() < 0.005, "sprint speed {sprint}");
    assert!((sneak - 0.0648).abs() < 0.005, "sneak speed {sneak}");
}

#[test]
fn thick_snow_slows_ground_movement_to_70_percent() {
    let mut dry = TestWorld::default();
    dry.flat_floor(-5, 5, -20, 5, 0);
    let mut snowy = TestWorld::default();
    snowy.flat_floor(-5, 5, -20, 5, 0);
    for z in -20..=5 {
        snowy.snow.insert([0, 1, z]);
    }
    let state = PhysicsState {
        position: [0.5, 1.0, 0.5],
        velocity: [0.0; 3],
        on_ground: true,
    };
    let a =
        step_player_world(&mut dry, &player_input(state, MoveLocomotion::default(), 1)).unwrap();
    let b = step_player_world(
        &mut snowy,
        &player_input(state, MoveLocomotion::default(), 1),
    )
    .unwrap();
    let ratio = (0.5 - b.state.position[2]) / (0.5 - a.state.position[2]);
    assert!((ratio - 0.7).abs() < 1.0e-3, "snow ratio {ratio}");
}

#[test]
fn sprint_jump_adds_forward_impulse_and_sets_ten_tick_delay() {
    let mut world = TestWorld::default();
    world.flat_floor(-5, 5, -10, 5, 0);
    let state = PhysicsState {
        position: [0.5, 1.0, 0.5],
        velocity: [0.0; 3],
        on_ground: true,
    };
    let mut input = player_input(state, MoveLocomotion::default(), 1);
    input.sprint_key = true;
    input.jump = true;
    input.yaw = std::f32::consts::FRAC_PI_2;
    let res = step_player_world(&mut world, &input).unwrap();
    assert!(res.locomotion.sprinting);
    assert_eq!(res.locomotion.no_jump_delay, 10);
    assert!(!res.state.on_ground);
    assert!(
        res.state.position[0] < 0.3,
        "expected sprint-jump along -X: {:?}",
        res.state.position
    );
    assert!(
        res.state.position[1] > 1.4,
        "expected jump height ~1.42: {:?}",
        res.state.position
    );
}

#[test]
fn double_tap_sprint_survives_release_and_stops_on_wall_or_hunger() {
    let mut world = TestWorld::default();
    world.flat_floor(-5, 5, -20, 5, 0);
    let state = PhysicsState {
        position: [0.5, 1.0, 0.5],
        velocity: [0.0; 3],
        on_ground: true,
    };
    let loc = MoveLocomotion::default();
    let r1 = step_player_world(&mut world, &player_input(state, loc, 1)).unwrap();
    assert!(!r1.locomotion.sprinting);
    assert_eq!(r1.locomotion.sprint_trigger, 7);

    let r2 = step_player_world(&mut world, &player_input(r1.state, r1.locomotion, 0)).unwrap();
    let r3 = step_player_world(&mut world, &player_input(r2.state, r2.locomotion, 1)).unwrap();
    assert!(r3.locomotion.sprinting);

    let mut hungry = player_input(r3.state, r3.locomotion, 1);
    hungry.hunger = 6;
    let r4 = step_player_world(&mut world, &hungry).unwrap();
    assert!(!r4.locomotion.sprinting);

    world.solids.insert([0, 1, -1]);
    world.solids.insert([0, 2, -1]);
    let mut against_wall = player_input(
        PhysicsState {
            position: [0.5, 1.0, 0.35],
            velocity: [0.0, 0.0, -0.25],
            on_ground: true,
        },
        MoveLocomotion {
            sprinting: true,
            previous_forward: true,
            ..MoveLocomotion::default()
        },
        1,
    );
    against_wall.sprint_key = true;
    let rw = step_player_world(&mut world, &against_wall).unwrap();
    assert!(rw.locomotion.horizontal_collision);
    let rw2 = step_player_world(&mut world, &player_input(rw.state, rw.locomotion, 1)).unwrap();
    assert!(!rw2.locomotion.sprinting);
}

#[test]
fn sneak_edge_backoff_slides_along_edge_and_stops_at_unloaded() {
    let mut world = TestWorld::default();
    world.flat_floor(0, 0, -5, 5, 0);
    let state = PhysicsState {
        position: [0.5, 1.0, 0.5],
        velocity: [0.2, 0.0, -0.2],
        on_ground: true,
    };
    let mut input = player_input(state, MoveLocomotion::default(), 1);
    input.move_x = 1;
    input.sneak_key = true;
    let res = step_player_world(&mut world, &input).unwrap();
    assert!(
        res.state.position[2] < 0.5,
        "should still slide along -Z edge"
    );
    assert!(
        res.state.position[0] <= 0.8 + 1.0e-4,
        "should not fall off +X edge"
    );

    let mut unloaded_world = TestWorld::default();
    unloaded_world.flat_floor(0, 0, 0, 0, 0);
    unloaded_world.unloaded.insert([0, 1, -1]);
    let mut edge_in = player_input(
        PhysicsState {
            position: [0.5, 1.0, 0.5],
            velocity: [0.0; 3],
            on_ground: true,
        },
        MoveLocomotion::default(),
        1,
    );
    edge_in.sneak_key = true;
    let ru = step_player_world(&mut unloaded_world, &edge_in).unwrap();
    assert!(
        ru.state.position[2] >= 0.25,
        "must stop before unloaded cell"
    );
}

#[test]
fn water_height_current_swim_pose_and_exit_jump_match_horizon() {
    let mut shallow = TestWorld::default();
    shallow.flat_floor(-3, 3, -3, 3, 0);
    let (p, info) = TestWorld::water_flowing(0, 1, 0, 1);
    shallow.fluids.insert(p, info);
    let low_imm =
        sample_fluid_immersion(&mut shallow, [0.5, 1.0, 0.5], 0.6, 1.8, 1.62, true).unwrap();
    assert!(low_imm.in_water);
    assert!((low_imm.fluid_height - f64::from(1.0_f32 / 9.0)).abs() < 1.0e-6);
    assert!(!low_imm.eye_in_water);

    let above_box =
        sample_fluid_immersion(&mut shallow, [0.5, 1.5, 0.5], 0.6, 1.8, 1.62, true).unwrap();
    assert!(!above_box.in_water);

    let mut pool = TestWorld::default();
    pool.flat_floor(-3, 3, -10, 3, 0);
    for z in -10..=3 {
        for y in 1..=3 {
            let (p, info) = TestWorld::water_source(0, y, z);
            pool.fluids.insert(p, info);
        }
    }
    let state = PhysicsState {
        position: [0.5, 1.5, 0.5],
        velocity: [0.0; 3],
        on_ground: false,
    };
    let mut loc = MoveLocomotion {
        sprinting: true,
        previous_forward: true,
        ..MoveLocomotion::default()
    };
    let mut swim_in = player_input(state, loc, 1);
    swim_in.sprint_key = true;
    let res = step_player_world(&mut pool, &swim_in).unwrap();
    assert!(res.locomotion.swimming);
    assert_eq!(res.locomotion.pose, MovePose::Swimming);
    assert!(res.body_in_fluid && res.eye_in_fluid);
    loc = res.locomotion;
    assert_eq!(loc.pose.eye_height(1.62), 0.4);

    let mut flow_world = TestWorld::default();
    flow_world.flat_floor(-3, 3, -3, 3, 0);
    let (p0, i0) = TestWorld::water_flowing(0, 1, 0, 7);
    let (p1, i1) = TestWorld::water_flowing(1, 1, 0, 6);
    let (p2, i2) = TestWorld::water_flowing(-1, 1, 0, 8);
    flow_world.fluids.insert(p0, i0);
    flow_world.fluids.insert(p1, i1);
    flow_world.fluids.insert(p2, i2);
    let fi =
        sample_fluid_immersion(&mut flow_world, [0.5, 1.0, 0.5], 0.6, 1.8, 1.62, true).unwrap();
    assert!(
        fi.current[0] > 0.0,
        "expected +X water current: {:?}",
        fi.current
    );

    let mob = step_mob_world(
        &mut flow_world,
        &MobMoveInput {
            state: PhysicsState {
                position: [0.5, 1.0, 0.5],
                velocity: [0.0; 3],
                on_ground: true,
            },
            move_x: 0,
            move_z: 0,
            jump: false,
            yaw: 0.0,
            tuning: PhysicsTuning::HORIZON_DEFAULT,
            eye_height: 1.62,
            height: 1.8,
        },
    )
    .unwrap();
    assert!(
        mob.state.position[0] > 0.5,
        "mob should be pushed by water current"
    );
}

#[test]
fn crouch_pose_stays_crouched_under_low_ceiling() {
    struct LowCeilingWorld {
        base: TestWorld,
    }
    impl CollisionWorld for LowCeilingWorld {
        type Error = ();
        fn cell(&mut self, cell: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error> {
            if cell == [0, 2, 0] {
                return Ok(CellBoxes::One(CollisionBox::new(
                    [0.0, 0.6, 0.0],
                    [1.0, 1.0, 1.0],
                )));
            }
            self.base.cell(cell)
        }
    }
    impl MovementWorld for LowCeilingWorld {
        fn fluid_cell(&mut self, pos: [i32; 3]) -> Result<Option<FluidCellInfo>, Self::Error> {
            self.base.fluid_cell(pos)
        }
        fn is_thick_snow(&mut self, pos: [i32; 3]) -> Result<bool, Self::Error> {
            self.base.is_thick_snow(pos)
        }
    }
    let mut base = TestWorld::default();
    base.flat_floor(-2, 2, -2, 2, 0);
    let mut world = LowCeilingWorld { base };
    let state = PhysicsState {
        position: [0.5, 1.0, 0.5],
        velocity: [0.0; 3],
        on_ground: true,
    };
    let mut crouch_in = player_input(state, MoveLocomotion::default(), 0);
    crouch_in.sneak_key = true;
    let r1 = step_player_world(&mut world, &crouch_in).unwrap();
    assert_eq!(r1.locomotion.pose, MovePose::Crouching);

    let r2 = step_player_world(&mut world, &player_input(r1.state, r1.locomotion, 0)).unwrap();
    assert_eq!(r2.locomotion.pose, MovePose::Crouching);
}

#[test]
fn crouching_and_slow_item_stop_active_land_sprint() {
    let mut world = TestWorld::default();
    world.flat_floor(-5, 5, -50, 5, 0);

    let start = PhysicsState {
        position: [0.5, 1.0, 0.5],
        velocity: [0.0; 3],
        on_ground: true,
    };
    let mut sprinting_in = player_input(start, MoveLocomotion::default(), 1);
    sprinting_in.sprint_key = true;
    let sprinting = step_player_world(&mut world, &sprinting_in).unwrap();
    assert!(sprinting.locomotion.sprinting);

    for hold_sprint_key in [false, true] {
        let mut state = sprinting.state;
        let mut loc = sprinting.locomotion;
        let mut last_disp = 0.0f32;
        for _ in 0..20 {
            let mut input = player_input(state, loc, 1);
            input.sneak_key = true;
            input.sprint_key = hold_sprint_key;
            let prev_z = state.position[2];
            let res = step_player_world(&mut world, &input).unwrap();
            assert!(
                !res.locomotion.sprinting,
                "crouch must clear active sprint (sprint_key={hold_sprint_key})"
            );
            last_disp = (prev_z - res.state.position[2]).abs();
            state = res.state;
            loc = res.locomotion;
        }

        let mut walk_state = start;
        let mut walk_loc = MoveLocomotion::default();
        let mut walk_crouch_disp = 0.0f32;
        for _ in 0..20 {
            let mut input = player_input(walk_state, walk_loc, 1);
            input.sneak_key = true;
            let prev_z = walk_state.position[2];
            let res = step_player_world(&mut world, &input).unwrap();
            walk_crouch_disp = (prev_z - res.state.position[2]).abs();
            walk_state = res.state;
            walk_loc = res.locomotion;
        }
        assert!(
            (last_disp - walk_crouch_disp).abs() < 1.0e-5,
            "crouch from sprint disp {last_disp} != crouch from walk disp {walk_crouch_disp} (sprint_key={hold_sprint_key})"
        );
    }

    let mut slow_in = player_input(sprinting.state, sprinting.locomotion, 1);
    slow_in.slow_item = true;
    let slow_res = step_player_world(&mut world, &slow_in).unwrap();
    assert!(!slow_res.locomotion.sprinting);
}

#[test]
fn water_jump_out_sets_exit_velocity_at_ledge() {
    let mut world = TestWorld::default();
    world.flat_floor(-3, 3, -3, 3, 0);
    world.solids.insert([0, 1, -1]);
    let (p, info) = TestWorld::water_source(0, 1, 0);
    world.fluids.insert(p, info);
    let state = PhysicsState {
        position: [0.5, 1.45, 0.35],
        velocity: [0.0, 0.0, -0.2],
        on_ground: false,
    };
    let res = step_player_world(
        &mut world,
        &player_input(state, MoveLocomotion::default(), 1),
    )
    .unwrap();
    assert!(
        (res.state.velocity[1] - 0.3).abs() < 1.0e-5,
        "expected water ledge hop vy=0.3, got {:?}",
        res.state.velocity
    );
}

#[test]
fn water_jump_out_blocked_by_low_ceiling() {
    let mut world = TestWorld::default();
    world.flat_floor(-3, 3, -3, 3, 0);
    world.solids.insert([0, 1, -1]);
    world.solids.insert([0, 3, 0]);
    let (p, info) = TestWorld::water_source(0, 1, 0);
    world.fluids.insert(p, info);
    let state = PhysicsState {
        position: [0.5, 1.45, 0.35],
        velocity: [0.0, 0.0, -0.2],
        on_ground: false,
    };
    let res = step_player_world(
        &mut world,
        &player_input(state, MoveLocomotion::default(), 1),
    )
    .unwrap();
    assert!(
        res.state.velocity[1] < 0.0,
        "ceiling above water ledge must suppress vy=0.3 jump-out, got {:?}",
        res.state.velocity
    );
}

#[test]
fn water_jump_out_blocked_when_probe_is_underwater() {
    let mut world = TestWorld::default();
    world.flat_floor(-3, 3, -3, 3, 0);
    for x in -1..=1 {
        for y in 1..=5 {
            for z in -1..=1 {
                let (p, info) = TestWorld::water_source(x, y, z);
                world.fluids.insert(p, info);
            }
        }
    }
    world.solids.insert([0, 1, -1]);
    world.fluids.remove(&[0, 1, -1]);

    let mut state = PhysicsState {
        position: [0.5, 1.0, 0.35],
        velocity: [0.0, 0.0, -0.2],
        on_ground: true,
    };
    let mut loc = MoveLocomotion::default();
    for tick in 0..3 {
        let res = step_player_world(&mut world, &player_input(state, loc, 1)).unwrap();
        assert!(
            res.state.velocity[1] < 0.0,
            "underwater obstacle must not apply jump-out on tick {tick}, got {:?}",
            res.state.velocity
        );
        state = res.state;
        loc = res.locomotion;
    }

    let mob_res = step_mob_world(
        &mut world,
        &MobMoveInput {
            state: PhysicsState {
                position: [0.5, 1.0, 0.35],
                velocity: [0.0, 0.0, -0.2],
                on_ground: true,
            },
            move_x: 0,
            move_z: 1,
            jump: false,
            yaw: 0.0,
            tuning: PhysicsTuning::HORIZON_DEFAULT,
            eye_height: 1.62,
            height: 1.8,
        },
    )
    .unwrap();
    assert!(
        mob_res.state.velocity[1] < 0.0,
        "mob underwater obstacle must not apply jump-out, got {:?}",
        mob_res.state.velocity
    );
}

#[test]
fn climbable_cell_supports_ascent_sneak_hold_and_clamped_descent() {
    let mut world = TestWorld::default();
    world.climbable.insert([0, 2, 0]);
    let base = PhysicsState {
        position: [0.5, 2.0, 0.5],
        velocity: [0.0, -0.8, 0.0],
        on_ground: false,
    };

    let mut descend = player_input(base, MoveLocomotion::default(), 0);
    let descended = step_player_world(&mut world, &descend).unwrap();
    assert!(descended.on_climbable);
    assert!(descended.state.velocity[1] >= -0.15 - 1e-6);

    descend.sneak_key = true;
    let held = step_player_world(&mut world, &descend).unwrap();
    assert!(held.on_climbable);
    assert_eq!(held.state.velocity[1], 0.0);
    assert_eq!(held.state.position[1], 2.0);

    let mut climb = player_input(base, MoveLocomotion::default(), 0);
    climb.jump = true;
    let ascended = step_player_world(&mut world, &climb).unwrap();
    assert!(ascended.on_climbable);
    assert!((ascended.state.velocity[1] - 0.2).abs() < 1e-5);
    assert!(ascended.state.position[1] > 2.0);
}
