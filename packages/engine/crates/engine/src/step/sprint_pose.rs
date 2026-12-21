use crate::collision::box_collides_world;
use crate::native::contracts::collision::{
    COLLISION_EPSILON, CollisionBox, CollisionError, CollisionWorld,
};
use crate::native::contracts::physics::{MoveLocomotion, MovePose};

pub(crate) const SPRINT_DOUBLE_TAP_WINDOW: u8 = 7;
pub(crate) const SPRINT_HUNGER_MIN: u8 = 7;

#[inline]
pub(crate) fn pose_box(position: [f64; 3], pose: MovePose) -> CollisionBox {
    let half = f64::from(pose.width()) / 2.0;
    CollisionBox::new(
        [position[0] - half, position[1], position[2] - half],
        [
            position[0] + half,
            position[1] + f64::from(pose.height()),
            position[2] + half,
        ],
    )
}

pub(crate) fn can_fit_pose<W: CollisionWorld>(
    world: &mut W,
    position: [f64; 3],
    pose: MovePose,
) -> Result<bool, CollisionError<W::Error>> {
    let b = pose_box(position, pose);
    let deflated = CollisionBox::new(
        [
            b.minimum[0] + COLLISION_EPSILON,
            b.minimum[1] + COLLISION_EPSILON,
            b.minimum[2] + COLLISION_EPSILON,
        ],
        [
            b.maximum[0] - COLLISION_EPSILON,
            b.maximum[1] - COLLISION_EPSILON,
            b.maximum[2] - COLLISION_EPSILON,
        ],
    );
    Ok(!box_collides_world(world, deflated)?)
}

pub(crate) fn update_swimming(
    locomotion: &mut MoveLocomotion,
    in_water: bool,
    eye_in_water: bool,
    feet_in_water: bool,
) {
    let under_water = eye_in_water && in_water;
    locomotion.swimming = if locomotion.swimming {
        locomotion.sprinting && in_water
    } else {
        locomotion.sprinting && under_water && feet_in_water
    };
}

pub(crate) fn update_local_crouching<W: CollisionWorld>(
    world: &mut W,
    position: [f64; 3],
    sneak_key: bool,
    locomotion: &mut MoveLocomotion,
) -> Result<(), CollisionError<W::Error>> {
    if locomotion.swimming {
        locomotion.local_crouching = false;
        return Ok(());
    }
    if sneak_key {
        locomotion.local_crouching = can_fit_pose(world, position, MovePose::Crouching)?;
        return Ok(());
    }
    locomotion.local_crouching = !can_fit_pose(world, position, MovePose::Standing)?
        && can_fit_pose(world, position, MovePose::Crouching)?;
    Ok(())
}

pub(crate) struct SprintTickInput {
    pub move_z: i8,
    pub sprint_key: bool,
    pub sneak_key: bool,
    pub slow_item: bool,
    pub hunger: u8,
    pub on_ground: bool,
    pub in_water: bool,
    pub eye_in_water: bool,
}

pub(crate) fn tick_sprint(locomotion: &mut MoveLocomotion, input: SprintTickInput) {
    let SprintTickInput {
        move_z,
        sprint_key,
        sneak_key,
        slow_item,
        hunger,
        on_ground,
        in_water,
        eye_in_water,
    } = input;
    if locomotion.sprint_trigger > 0 {
        locomotion.sprint_trigger -= 1;
    }
    let old_forward = locomotion.previous_forward;
    let old_shift = locomotion.previous_shift;
    let forward = move_z > 0;
    let backward = move_z < 0;
    locomotion.previous_forward = forward;
    locomotion.previous_shift = sneak_key;

    if old_shift || slow_item || backward {
        locomotion.sprint_trigger = 0;
    }

    let enough_food = hunger >= SPRINT_HUNGER_MIN;
    let under_water = eye_in_water && in_water;
    let shallow_water = in_water && !under_water;
    let moving_slowly =
        locomotion.local_crouching || (locomotion.pose == MovePose::Swimming && !in_water);

    let can_start = !locomotion.sprinting
        && forward
        && enough_food
        && !shallow_water
        && !slow_item
        && (!moving_slowly || under_water);

    let mut sprinting = locomotion.sprinting;
    if can_start {
        if !old_forward {
            if locomotion.sprint_trigger > 0 {
                sprinting = true;
            } else {
                locomotion.sprint_trigger = SPRINT_DOUBLE_TAP_WINDOW;
            }
        }
        if sprint_key {
            sprinting = true;
        }
    }
    if sprinting {
        let should_stop = if locomotion.swimming {
            !enough_food || !in_water || (!forward && !on_ground && !sneak_key)
        } else {
            !enough_food
                || shallow_water
                || !forward
                || locomotion.horizontal_collision
                || (moving_slowly && !under_water)
                || slow_item
        };
        if should_stop {
            sprinting = false;
        }
    }
    locomotion.sprinting = sprinting;
}

pub(crate) fn update_player_pose<W: CollisionWorld>(
    world: &mut W,
    position: [f64; 3],
    sneak_key: bool,
    locomotion: &mut MoveLocomotion,
) -> Result<(), CollisionError<W::Error>> {
    let desired = if locomotion.swimming {
        MovePose::Swimming
    } else if sneak_key {
        MovePose::Crouching
    } else {
        MovePose::Standing
    };
    if desired.height() >= MovePose::Swimming.height() && can_fit_pose(world, position, desired)? {
        locomotion.pose = desired;
        return Ok(());
    }
    if !can_fit_pose(world, position, MovePose::Swimming)? {
        return Ok(());
    }
    locomotion.pose = if can_fit_pose(world, position, desired)? {
        desired
    } else if can_fit_pose(world, position, MovePose::Crouching)? {
        MovePose::Crouching
    } else {
        MovePose::Swimming
    };
    Ok(())
}
