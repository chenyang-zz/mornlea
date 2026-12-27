use crate::collision::box_collides_world;
use crate::native::contracts::collision::{
    COLLISION_EPSILON, CollisionBox, CollisionError, CollisionWorld,
};

const STEP_SIZE: f64 = 0.05;
pub(crate) const EDGE_BACKOFF_QUERY_BUDGET: usize = 256;

#[inline]
fn signum(v: f64) -> f64 {
    if v == 0.0 || v.is_nan() {
        v
    } else {
        v.signum()
    }
}

#[inline]
fn decrease(v: f64, step: f64) -> f64 {
    if v.abs() <= STEP_SIZE { 0.0 } else { v - step }
}

pub(crate) struct EdgeBackoffInput {
    pub position: [f64; 3],
    pub width: f64,
    pub displacement: [f64; 3],
    pub on_ground: bool,
    pub step_height: f64,
    pub fall_distance: f64,
    pub query_budget: usize,
}

pub(crate) fn back_off_from_edge<W: CollisionWorld>(
    world: &mut W,
    input: EdgeBackoffInput,
) -> Result<[f64; 3], CollisionError<W::Error>> {
    let EdgeBackoffInput {
        position,
        width,
        displacement,
        on_ground,
        step_height,
        fall_distance,
        query_budget,
    } = input;
    if displacement[1] > 0.0 {
        return Ok(displacement);
    }
    let half = width / 2.0;
    let min_x = position[0] - half;
    let min_y = position[1];
    let min_z = position[2] - half;
    let max_x = position[0] + half;
    let max_z = position[2] + half;

    let mut queries = 0usize;
    let mut can_fall = |dx: f64, dz: f64, amount: f64| -> Result<bool, CollisionError<W::Error>> {
        if queries >= query_budget {
            return Ok(false);
        }
        queries += 1;
        let probe = CollisionBox::new(
            [
                min_x + COLLISION_EPSILON + dx,
                min_y - amount - COLLISION_EPSILON,
                min_z + COLLISION_EPSILON + dz,
            ],
            [
                max_x - COLLISION_EPSILON + dx,
                min_y,
                max_z - COLLISION_EPSILON + dz,
            ],
        );
        Ok(!box_collides_world(world, probe)?)
    };

    let should_back_off = on_ground
        || (fall_distance < step_height && !can_fall(0.0, 0.0, step_height - fall_distance)?);
    if !should_back_off {
        return Ok(displacement);
    }

    let mut x = displacement[0];
    let mut z = displacement[2];
    let dx = signum(x) * STEP_SIZE;
    let dz = signum(z) * STEP_SIZE;
    while x != 0.0 && can_fall(x, 0.0, step_height)? {
        if x.abs() <= STEP_SIZE {
            x = 0.0;
            break;
        }
        x -= dx;
    }
    while z != 0.0 && can_fall(0.0, z, step_height)? {
        if z.abs() <= STEP_SIZE {
            z = 0.0;
            break;
        }
        z -= dz;
    }
    while x != 0.0 && z != 0.0 && can_fall(x, z, step_height)? {
        x = decrease(x, dx);
        z = decrease(z, dz);
    }
    Ok([x, displacement[1], z])
}
