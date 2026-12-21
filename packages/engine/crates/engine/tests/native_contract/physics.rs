use std::collections::{BTreeMap, BTreeSet};

use engine::native::contracts::collision::{
    CellBoxes, CollisionBox, CollisionError, CollisionWorld,
};
use engine::native::contracts::physics::{
    FluidCellInfo, MobMoveInput, MoveLocomotion, MovePose, MovementWorld, PhysicsState,
    PhysicsTuning, PlayerMoveInput,
};
use engine::native::physics::{sample_fluid_immersion, step_mob_world, step_player_world};

#[derive(Default)]
struct FlatWorld {
    solids: BTreeSet<[i32; 3]>,
    water: BTreeMap<[i32; 3], FluidCellInfo>,
}

impl FlatWorld {
    fn floor(min_x: i32, max_x: i32, min_z: i32, max_z: i32, y: i32) -> Self {
        let mut world = Self::default();
        for x in min_x..=max_x {
            for z in min_z..=max_z {
                world.solids.insert([x, y, z]);
            }
        }
        world
    }
}

impl CollisionWorld for FlatWorld {
    type Error = ();

    fn cell(&mut self, cell: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error> {
        if self.solids.contains(&cell) {
            Ok(CellBoxes::One(CollisionBox::UNIT))
        } else {
            Ok(CellBoxes::Empty)
        }
    }
}

impl MovementWorld for FlatWorld {
    fn fluid_cell(&mut self, pos: [i32; 3]) -> Result<Option<FluidCellInfo>, Self::Error> {
        if let Some(w) = self.water.get(&pos) {
            return Ok(Some(*w));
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

    fn is_thick_snow(&mut self, _pos: [i32; 3]) -> Result<bool, Self::Error> {
        Ok(false)
    }
}

fn input_for(pos: [f32; 3], on_ground: bool) -> PlayerMoveInput {
    PlayerMoveInput {
        state: PhysicsState {
            position: pos,
            velocity: [0.0; 3],
            on_ground,
        },
        locomotion: MoveLocomotion::default(),
        move_x: 0,
        move_z: 1,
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
fn non_finite_inputs_and_out_of_range_axes_reject() {
    let mut world = FlatWorld::floor(-2, 2, -2, 2, 0);
    let mut nan_pos = input_for([f32::NAN, 1.0, 0.5], true);
    assert_eq!(
        step_player_world(&mut world, &nan_pos),
        Err(CollisionError::InvalidInput)
    );
    nan_pos = input_for([0.5, 1.0, 0.5], true);
    nan_pos.move_x = 2;
    assert_eq!(
        step_player_world(&mut world, &nan_pos),
        Err(CollisionError::InvalidInput)
    );
    nan_pos.move_x = 0;
    nan_pos.standing_eye_height = 0.0;
    assert_eq!(
        step_player_world(&mut world, &nan_pos),
        Err(CollisionError::InvalidInput)
    );
    assert_eq!(
        sample_fluid_immersion(&mut world, [f32::INFINITY, 1.0, 0.5], 0.6, 1.8, 1.62, false),
        Err(CollisionError::InvalidInput)
    );
}

#[test]
fn player_and_mob_share_ground_and_wall_resolution() {
    let mut world = FlatWorld::floor(-5, 5, -5, 5, 0);
    world.solids.insert([0, 1, -1]);
    world.solids.insert([0, 2, -1]);
    let mut p_in = input_for([0.5, 1.0, 0.5], true);
    p_in.sprint_key = true;
    let mut p_state = p_in.state;
    let mut p_loc = p_in.locomotion;
    for _ in 0..10 {
        p_in.state = p_state;
        p_in.locomotion = p_loc;
        let res = step_player_world(&mut world, &p_in).unwrap();
        p_state = res.state;
        p_loc = res.locomotion;
    }
    assert!(p_state.position[2] >= 0.3 - 1.0e-5, "player entered wall");
    assert_eq!(p_loc.pose, MovePose::Standing);

    let mut m_state = PhysicsState {
        position: [0.5, 1.0, 0.5],
        velocity: [0.0; 3],
        on_ground: true,
    };
    for _ in 0..10 {
        let res = step_mob_world(
            &mut world,
            &MobMoveInput {
                state: m_state,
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
        m_state = res.state;
    }
    assert!(m_state.position[2] >= 0.3 - 1.0e-5, "mob entered wall");
}

#[test]
fn extreme_coordinates_refuse_without_panic() {
    let mut world = FlatWorld::default();
    let res = step_player_world(&mut world, &input_for([f32::MAX, 1.0, 0.5], false));
    assert_eq!(res, Err(CollisionError::InvalidInput));
}
