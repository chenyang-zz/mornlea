use super::collision::CheckedGrid;
pub use crate::step::movement_target;

use crate::native::contracts::{
    CollisionGrid, KernelError,
    physics::{
        PhysicsControls, PhysicsOp, PhysicsRequest, PhysicsResult, PhysicsState, PhysicsTuning,
        SweepBounds,
    },
};
use crate::step::{IntegrationParams, integrate};

pub struct NativePhysics;

impl PhysicsOp for NativePhysics {
    fn step(&self, request: &PhysicsRequest<'_>) -> Result<PhysicsResult, KernelError> {
        step_physics(request)
    }
}

pub fn step_physics(request: &PhysicsRequest<'_>) -> Result<PhysicsResult, KernelError> {
    for axis in 0..3 {
        let min = request.sweep.minimum[axis];
        let max = request.sweep.maximum[axis];
        if !min.is_finite() || !max.is_finite() || min > max {
            return Err(KernelError::InvalidInput);
        }
    }
    let motion = PreparedMotion::integrated(request.state, request.controls, request.tuning)?;
    for (i, &disp) in motion.displacement.iter().enumerate() {
        let min = request.sweep.minimum[i].next_down();
        let max = request.sweep.maximum[i].next_up();
        if !(min <= disp && disp <= max) {
            return Err(KernelError::DisplacementOutOfBounds);
        }
    }

    motion.resolve(request.grid)
}

/// One integration supplies both the broad-phase scan and the collision solver.
pub struct PreparedMotion {
    state: PhysicsState,
    velocity: [f32; 3],
    displacement: [f32; 3],
    step_height: f32,
    sweep: SweepBounds,
}

impl PreparedMotion {
    pub fn try_new(
        state: PhysicsState,
        controls: PhysicsControls,
        tuning: PhysicsTuning,
    ) -> Result<Self, KernelError> {
        let motion = Self::integrated(state, controls, tuning)?;
        if motion
            .sweep
            .minimum
            .iter()
            .chain(&motion.sweep.maximum)
            .any(|v| !v.is_finite())
        {
            return Err(KernelError::InvalidInput);
        }
        Ok(motion)
    }

    fn integrated(
        state: PhysicsState,
        controls: PhysicsControls,
        tuning: PhysicsTuning,
    ) -> Result<Self, KernelError> {
        if !(-1..=1).contains(&controls.move_x) || !(-1..=1).contains(&controls.move_z) {
            return Err(KernelError::InvalidInput);
        }

        let floats = [
            state.position[0],
            state.position[1],
            state.position[2],
            state.velocity[0],
            state.velocity[1],
            state.velocity[2],
            controls.yaw_sin,
            controls.yaw_cos,
            tuning.fixed_delta_seconds,
            tuning.step_height,
            tuning.walk_speed,
            tuning.ground_acceleration,
            tuning.ground_deceleration,
            tuning.air_acceleration,
            tuning.jump_speed,
            tuning.gravity,
            tuning.terminal_fall_speed,
            tuning.fluid_gravity,
            tuning.fluid_sink_speed,
            tuning.fluid_ascend_speed,
            tuning.fluid_horizontal_drag,
            tuning.sprint_speed_multiplier,
            tuning.sneak_speed_multiplier,
        ];
        for f in floats {
            if !f.is_finite() {
                return Err(KernelError::InvalidInput);
            }
        }

        let params = IntegrationParams {
            velocity: state.velocity,
            on_ground: state.on_ground,
            jump: controls.jump,
            move_x: controls.move_x,
            move_z: controls.move_z,
            yaw_sin: controls.yaw_sin,
            yaw_cos: controls.yaw_cos,
            fixed_delta_seconds: tuning.fixed_delta_seconds,
            walk_speed: tuning.walk_speed,
            ground_acceleration: tuning.ground_acceleration,
            ground_deceleration: tuning.ground_deceleration,
            air_acceleration: tuning.air_acceleration,
            jump_speed: tuning.jump_speed,
            gravity: tuning.gravity,
            terminal_fall_speed: tuning.terminal_fall_speed,
            body_in_fluid: controls.body_in_fluid,
            sprinting: controls.sprinting,
            sneaking: controls.sneaking,
            fluid_gravity: tuning.fluid_gravity,
            fluid_sink_speed: tuning.fluid_sink_speed,
            fluid_ascend_speed: tuning.fluid_ascend_speed,
            fluid_horizontal_drag: tuning.fluid_horizontal_drag,
            sprint_speed_multiplier: tuning.sprint_speed_multiplier,
            sneak_speed_multiplier: tuning.sneak_speed_multiplier,
        };

        let (velocity, displacement) = integrate(&params);

        let mut previous = state.velocity.map(|v| v * tuning.fixed_delta_seconds);
        if controls.jump && (controls.body_in_fluid || state.on_ground) {
            previous[1] = 0.0;
        }
        let sweep = SweepBounds {
            minimum: std::array::from_fn(|i| 0.0_f32.min(previous[i]).min(displacement[i])),
            maximum: std::array::from_fn(|i| 0.0_f32.max(previous[i]).max(displacement[i])),
        };
        Ok(Self {
            state,
            velocity,
            displacement,
            step_height: tuning.step_height,
            sweep,
        })
    }

    pub fn sweep(&self) -> SweepBounds {
        self.sweep
    }

    pub fn resolve(self, grid: CollisionGrid<'_>) -> Result<PhysicsResult, KernelError> {
        let Self {
            mut velocity,
            displacement,
            ..
        } = self;
        // The raw ABI keeps its historical overflow behavior. Native callers must
        // receive a typed failure before derived nonfinite state can be published.
        if velocity
            .iter()
            .chain(&displacement)
            .any(|value| !value.is_finite())
        {
            return Err(KernelError::InvalidInput);
        }

        let wrapper = CheckedGrid::new(grid);
        let collision_input = crate::collision::CollisionInputData {
            cells: &wrapper,
            position: self.state.position,
            displacement,
            began_grounded: self.state.on_ground,
            step_height: self.step_height,
        };

        let collision_result = crate::collision::resolve_move_and_step(&collision_input);
        if wrapper.failed()
            || collision_result
                .position
                .iter()
                .any(|value| !value.is_finite())
        {
            return Err(KernelError::InvalidInput);
        }

        for (i, &clip) in collision_result.clipped.iter().enumerate() {
            if clip {
                velocity[i] = 0.0;
            }
        }

        Ok(PhysicsResult {
            state: PhysicsState {
                position: collision_result.position,
                velocity,
                on_ground: collision_result.on_ground,
            },
            clipped: collision_result.clipped,
            used_step: collision_result.used_step,
            hit_unknown: collision_result.hit_unknown,
        })
    }
}
