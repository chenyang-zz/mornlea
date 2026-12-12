use super::{
    IntegrationParams, STEP_HEADER_BYTES, STEP_LAYOUT_VERSION, STEP_OUTPUT_BYTES, StepError,
    StepInput, integrate, physics_step, read_f32, step_input_is_valid, vec3_len,
};

const CELL_BYTES: usize = 196;

fn write_f32(bytes: &mut [u8], offset: usize, value: f32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_bits().to_le_bytes());
}

fn valid_step_bytes() -> Vec<u8> {
    let mut bytes = vec![0u8; STEP_HEADER_BYTES + CELL_BYTES];
    bytes[0..4].copy_from_slice(b"MGP1");
    bytes[4..8].copy_from_slice(&STEP_LAYOUT_VERSION.to_le_bytes());
    write_f32(&mut bytes, 8, 0.5); // position x
    write_f32(&mut bytes, 12, 1.0); // position y
    write_f32(&mut bytes, 16, 0.5); // position z
    write_f32(&mut bytes, 20, 0.0); // velocity x
    write_f32(&mut bytes, 24, -1.6); // velocity y
    write_f32(&mut bytes, 28, 0.0); // velocity z
    bytes[32] = 1; // on_ground
    bytes[34] = 1; // move_x
    write_f32(&mut bytes, 36, 0.0); // yaw_sin
    write_f32(&mut bytes, 40, 1.0); // yaw_cos
    write_f32(&mut bytes, 44, 0.05); // fixed_delta_seconds
    for (index, value) in [0.6f32, 4.3, 40.0, 50.0, 8.0, 8.4, 32.0, 78.4]
        .iter()
        .enumerate()
    {
        write_f32(&mut bytes, 48 + index * 4, *value);
    }
    write_f32(&mut bytes, 80, 0.0); // dx_min
    write_f32(&mut bytes, 84, 4.3 * 0.05); // dx_max
    write_f32(&mut bytes, 88, -1.6 * 0.05); // dy_min
    write_f32(&mut bytes, 92, 0.05); // dy_max
    write_f32(&mut bytes, 96, 0.0); // dz_min
    write_f32(&mut bytes, 100, 0.0); // dz_max
    for index in 0..3 {
        bytes[104 + index * 4..108 + index * 4].copy_from_slice(&0u32.to_le_bytes()); // origin
        bytes[116 + index * 4..120 + index * 4].copy_from_slice(&1u32.to_le_bytes()); // dimensions
    }
    // v2 新增区：默认给一组「水中」参数，浸没标志本身仍为 0（空气）。
    for (index, value) in [6.4f32, 3.0, 4.0, 0.8].iter().enumerate() {
        write_f32(&mut bytes, 132 + index * 4, *value);
    }
    bytes[STEP_HEADER_BYTES] = 1; // cell loaded
    bytes
}

#[test]
fn accepts_valid_input() {
    assert!(step_input_is_valid(&valid_step_bytes()));
}

#[test]
fn vec3_len_matches_go_fma() {
    // 该 delta 是 Task 8 差分语料中触发的真实输入：Go arm64 会把平方和
    // 收缩为 FMA 得到 0x40829268，而严格 IEEE 是 0x40829267。
    let delta = [f32::from_bits(0x3f048e4c), 0.0, f32::from_bits(0x4081842c)];
    assert_eq!(vec3_len(delta).to_bits(), 0x40829268);
}

#[test]
fn rejects_bad_magic() {
    let mut bytes = valid_step_bytes();
    bytes[0] = b'X';
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_bad_layout() {
    let mut bytes = valid_step_bytes();
    bytes[4] = 0;
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_move_out_of_range() {
    let mut bytes = valid_step_bytes();
    bytes[34] = 2; // move_x = 2
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_non_finite_tunable() {
    let mut bytes = valid_step_bytes();
    write_f32(&mut bytes, 48, f32::NAN);
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_non_finite_sweep_bounds() {
    let mut bytes = valid_step_bytes();
    write_f32(&mut bytes, 84, f32::INFINITY);
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_inverted_sweep_bounds() {
    let mut bytes = valid_step_bytes();
    write_f32(&mut bytes, 84, -1.0); // dx_max < dx_min
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_wrong_length() {
    let mut bytes = valid_step_bytes();
    bytes.pop();
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_too_many_cells() {
    let mut bytes = valid_step_bytes();
    // dimensions 33×8×16 = 4224 > 4096
    for (index, dimension) in [33u32, 8, 16].iter().enumerate() {
        bytes[116 + index * 4..120 + index * 4].copy_from_slice(&dimension.to_le_bytes());
    }
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_invalid_cell() {
    let mut bytes = valid_step_bytes();
    bytes[STEP_HEADER_BYTES + 1] = 9; // cell count > 8
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_on_ground_out_of_range() {
    let mut bytes = valid_step_bytes();
    bytes[32] = 2; // on_ground = 2
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_jump_out_of_range() {
    let mut bytes = valid_step_bytes();
    bytes[33] = 2; // jump = 2
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_move_z_out_of_range() {
    let mut bytes = valid_step_bytes();
    bytes[35] = 2; // move_z = 2
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_non_finite_position() {
    let mut bytes = valid_step_bytes();
    write_f32(&mut bytes, 8, f32::NAN); // position x
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_non_finite_velocity() {
    let mut bytes = valid_step_bytes();
    write_f32(&mut bytes, 20, f32::INFINITY); // velocity x
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_non_finite_yaw() {
    let mut bytes = valid_step_bytes();
    write_f32(&mut bytes, 36, f32::NAN); // yaw_sin
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_non_finite_delta() {
    let mut bytes = valid_step_bytes();
    write_f32(&mut bytes, 44, f32::INFINITY); // fixed_delta_seconds
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_zero_dimension() {
    let mut bytes = valid_step_bytes();
    bytes[116..120].copy_from_slice(&0u32.to_le_bytes()); // dimensions[0] = 0
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_origin_overflow() {
    let mut bytes = valid_step_bytes();
    bytes[104..108].copy_from_slice(&i32::MAX.to_le_bytes()); // origin[0] = i32::MAX
    bytes[116..120].copy_from_slice(&2u32.to_le_bytes()); // dimensions[0] = 2
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_unloaded_cell() {
    let mut bytes = valid_step_bytes();
    bytes[STEP_HEADER_BYTES] = 2; // cell loaded = 2
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_nonzero_cell_reserved() {
    let mut bytes = valid_step_bytes();
    bytes[STEP_HEADER_BYTES + 2] = 1; // cell reserved byte != 0
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn rejects_non_finite_box() {
    let mut bytes = valid_step_bytes();
    bytes[STEP_HEADER_BYTES + 1] = 1; // cell box count = 1
    write_f32(&mut bytes, STEP_HEADER_BYTES + 4, f32::NAN); // box[0] component 0
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn decodes_fields() {
    let bytes = valid_step_bytes();
    let input = StepInput::decode(&bytes);
    assert_eq!(input.position, [0.5, 1.0, 0.5]);
    assert_eq!(input.velocity, [0.0, -1.6, 0.0]);
    assert!(input.on_ground);
    assert!(!input.jump);
    assert_eq!(input.move_x, 1);
    assert_eq!(input.move_z, 0);
    assert_eq!(input.yaw_sin, 0.0);
    assert_eq!(input.yaw_cos, 1.0);
    assert_eq!(input.fixed_delta_seconds, 0.05);
    assert_eq!(input.step_height, 0.6);
    assert_eq!(input.dimensions, [1, 1, 1]);
}

#[test]
fn diagonal_input_accelerates_without_boost() {
    let mut bytes = valid_step_bytes();
    bytes[35] = 1; // move_z = 1，真正的对角输入
    let input = StepInput::decode(Box::leak(bytes.into_boxed_slice()));
    let params = IntegrationParams {
        velocity: input.velocity,
        on_ground: input.on_ground,
        jump: input.jump,
        move_x: input.move_x,
        move_z: input.move_z,
        yaw_sin: input.yaw_sin,
        yaw_cos: input.yaw_cos,
        fixed_delta_seconds: input.fixed_delta_seconds,
        walk_speed: input.walk_speed,
        ground_acceleration: input.ground_acceleration,
        ground_deceleration: input.ground_deceleration,
        air_acceleration: input.air_acceleration,
        jump_speed: input.jump_speed,
        gravity: input.gravity,
        terminal_fall_speed: input.terminal_fall_speed,
        body_in_fluid: input.body_in_fluid,
        sprinting: input.sprinting,
        sneaking: input.sneaking,
        fluid_gravity: input.fluid_gravity,
        fluid_sink_speed: input.fluid_sink_speed,
        fluid_ascend_speed: input.fluid_ascend_speed,
        fluid_horizontal_drag: input.fluid_horizontal_drag,
        sprint_speed_multiplier: input.sprint_speed_multiplier,
        sneak_speed_multiplier: input.sneak_speed_multiplier,
    };
    let (velocity, _) = integrate(&params);
    let horizontal = (velocity[0] * velocity[0] + velocity[2] * velocity[2]).sqrt();
    assert!((horizontal - 2.0).abs() < 1e-5);
}

#[test]
fn sneaking_slows_to_sneak_multiplier() {
    // 站立纯前移 + 潜行位：目标速度恰为 walk*0.3 且单步可达，
    // 积分后 z 速度与 -(4.3*0.3) 逐位一致。
    let mut bytes = valid_step_bytes();
    bytes[34] = 0; // move_x = 0，纯前移
    bytes[35] = 1; // move_z = 1
    bytes[130] = 1; // sneaking
    write_f32(&mut bytes, 152, 0.3); // sneak_speed_multiplier
    let input = StepInput::decode(Box::leak(bytes.into_boxed_slice()));
    let params = IntegrationParams {
        velocity: input.velocity,
        on_ground: input.on_ground,
        jump: input.jump,
        move_x: input.move_x,
        move_z: input.move_z,
        yaw_sin: input.yaw_sin,
        yaw_cos: input.yaw_cos,
        fixed_delta_seconds: input.fixed_delta_seconds,
        walk_speed: input.walk_speed,
        ground_acceleration: input.ground_acceleration,
        ground_deceleration: input.ground_deceleration,
        air_acceleration: input.air_acceleration,
        jump_speed: input.jump_speed,
        gravity: input.gravity,
        terminal_fall_speed: input.terminal_fall_speed,
        body_in_fluid: input.body_in_fluid,
        sprinting: input.sprinting,
        sneaking: input.sneaking,
        fluid_gravity: input.fluid_gravity,
        fluid_sink_speed: input.fluid_sink_speed,
        fluid_ascend_speed: input.fluid_ascend_speed,
        fluid_horizontal_drag: input.fluid_horizontal_drag,
        sprint_speed_multiplier: input.sprint_speed_multiplier,
        sneak_speed_multiplier: input.sneak_speed_multiplier,
    };
    let (velocity, _) = integrate(&params);
    assert_eq!(velocity[2].to_bits(), (-(4.3f32 * 0.3f32)).to_bits());
}

#[test]
fn sneaking_takes_priority_over_sprinting() {
    // 潜行 + 疾跑同置：只减速不加速，结果与纯潜行逐位一致。
    let mut bytes = valid_step_bytes();
    bytes[34] = 0; // move_x = 0，纯前移
    bytes[35] = 1; // move_z = 1
    bytes[129] = 1; // sprinting
    bytes[130] = 1; // sneaking
    write_f32(&mut bytes, 148, 1.3); // sprint_speed_multiplier
    write_f32(&mut bytes, 152, 0.3); // sneak_speed_multiplier
    let input = StepInput::decode(Box::leak(bytes.into_boxed_slice()));
    let params = IntegrationParams {
        velocity: input.velocity,
        on_ground: input.on_ground,
        jump: input.jump,
        move_x: input.move_x,
        move_z: input.move_z,
        yaw_sin: input.yaw_sin,
        yaw_cos: input.yaw_cos,
        fixed_delta_seconds: input.fixed_delta_seconds,
        walk_speed: input.walk_speed,
        ground_acceleration: input.ground_acceleration,
        ground_deceleration: input.ground_deceleration,
        air_acceleration: input.air_acceleration,
        jump_speed: input.jump_speed,
        gravity: input.gravity,
        terminal_fall_speed: input.terminal_fall_speed,
        body_in_fluid: input.body_in_fluid,
        sprinting: input.sprinting,
        sneaking: input.sneaking,
        fluid_gravity: input.fluid_gravity,
        fluid_sink_speed: input.fluid_sink_speed,
        fluid_ascend_speed: input.fluid_ascend_speed,
        fluid_horizontal_drag: input.fluid_horizontal_drag,
        sprint_speed_multiplier: input.sprint_speed_multiplier,
        sneak_speed_multiplier: input.sneak_speed_multiplier,
    };
    let (velocity, _) = integrate(&params);
    assert_eq!(velocity[2].to_bits(), (-(4.3f32 * 0.3f32)).to_bits());
}

#[test]
fn accepts_sneak_bit_and_multiplier() {
    let mut bytes = valid_step_bytes();
    bytes[130] = 1; // sneaking
    write_f32(&mut bytes, 152, 0.3); // sneak_speed_multiplier
    assert!(step_input_is_valid(&bytes));
}

#[test]
fn rejects_nonzero_sneak_tail_reserved() {
    let mut bytes = valid_step_bytes();
    bytes[131] = 1; // v4 保留字节必须为 0
    assert!(!step_input_is_valid(&bytes));
}

#[test]
fn jump_uses_jump_speed() {
    let mut bytes = valid_step_bytes();
    bytes[33] = 1; // jump
    let input = StepInput::decode(Box::leak(bytes.into_boxed_slice()));
    let params = IntegrationParams {
        velocity: input.velocity,
        on_ground: input.on_ground,
        jump: input.jump,
        move_x: input.move_x,
        move_z: input.move_z,
        yaw_sin: input.yaw_sin,
        yaw_cos: input.yaw_cos,
        fixed_delta_seconds: input.fixed_delta_seconds,
        walk_speed: input.walk_speed,
        ground_acceleration: input.ground_acceleration,
        ground_deceleration: input.ground_deceleration,
        air_acceleration: input.air_acceleration,
        jump_speed: input.jump_speed,
        gravity: input.gravity,
        terminal_fall_speed: input.terminal_fall_speed,
        body_in_fluid: input.body_in_fluid,
        sprinting: input.sprinting,
        sneaking: input.sneaking,
        fluid_gravity: input.fluid_gravity,
        fluid_sink_speed: input.fluid_sink_speed,
        fluid_ascend_speed: input.fluid_ascend_speed,
        fluid_horizontal_drag: input.fluid_horizontal_drag,
        sprint_speed_multiplier: input.sprint_speed_multiplier,
        sneak_speed_multiplier: input.sneak_speed_multiplier,
    };
    let (velocity, _) = integrate(&params);
    assert_eq!(velocity[1].to_bits(), 8.4f32.to_bits());
}

#[test]
fn gravity_clamps_to_terminal() {
    let mut bytes = valid_step_bytes();
    bytes[32] = 0; // 空中
    write_f32(&mut bytes, 24, -78.0);
    let input = StepInput::decode(Box::leak(bytes.into_boxed_slice()));
    let params = IntegrationParams {
        velocity: input.velocity,
        on_ground: input.on_ground,
        jump: input.jump,
        move_x: input.move_x,
        move_z: input.move_z,
        yaw_sin: input.yaw_sin,
        yaw_cos: input.yaw_cos,
        fixed_delta_seconds: input.fixed_delta_seconds,
        walk_speed: input.walk_speed,
        ground_acceleration: input.ground_acceleration,
        ground_deceleration: input.ground_deceleration,
        air_acceleration: input.air_acceleration,
        jump_speed: input.jump_speed,
        gravity: input.gravity,
        terminal_fall_speed: input.terminal_fall_speed,
        body_in_fluid: input.body_in_fluid,
        sprinting: input.sprinting,
        sneaking: input.sneaking,
        fluid_gravity: input.fluid_gravity,
        fluid_sink_speed: input.fluid_sink_speed,
        fluid_ascend_speed: input.fluid_ascend_speed,
        fluid_horizontal_drag: input.fluid_horizontal_drag,
        sprint_speed_multiplier: input.sprint_speed_multiplier,
        sneak_speed_multiplier: input.sneak_speed_multiplier,
    };
    let (velocity, _) = integrate(&params);
    assert_eq!(velocity[1].to_bits(), (-78.4f32).to_bits());
}

#[test]
fn zero_input_on_ground_decelerates() {
    let mut bytes = valid_step_bytes();
    bytes[34] = 0; // move_x = 0
    write_f32(&mut bytes, 20, 10.0); // velocity x = 10
    let input = StepInput::decode(Box::leak(bytes.into_boxed_slice()));
    let params = IntegrationParams {
        velocity: input.velocity,
        on_ground: input.on_ground,
        jump: input.jump,
        move_x: input.move_x,
        move_z: input.move_z,
        yaw_sin: input.yaw_sin,
        yaw_cos: input.yaw_cos,
        fixed_delta_seconds: input.fixed_delta_seconds,
        walk_speed: input.walk_speed,
        ground_acceleration: input.ground_acceleration,
        ground_deceleration: input.ground_deceleration,
        air_acceleration: input.air_acceleration,
        jump_speed: input.jump_speed,
        gravity: input.gravity,
        terminal_fall_speed: input.terminal_fall_speed,
        body_in_fluid: input.body_in_fluid,
        sprinting: input.sprinting,
        sneaking: input.sneaking,
        fluid_gravity: input.fluid_gravity,
        fluid_sink_speed: input.fluid_sink_speed,
        fluid_ascend_speed: input.fluid_ascend_speed,
        fluid_horizontal_drag: input.fluid_horizontal_drag,
        sprint_speed_multiplier: input.sprint_speed_multiplier,
        sneak_speed_multiplier: input.sneak_speed_multiplier,
    };
    let (velocity, _) = integrate(&params);
    assert_eq!(velocity[0].to_bits(), 7.5f32.to_bits()); // 10 − 50*0.05
}

// empty_prism_bytes 构造"空中 + 空世界"夹具：position {0.5,1,0.5}、velocity 0、
// on_ground=0、move_x=0、sweep dy=[-0.08,0.05]、prism {1,4,1} 全空 cell。
// 积分结果：velocity {0,-1.6,0}，displacement {0,-0.08,0}，位置落到 y=0.92。
fn empty_prism_bytes() -> Vec<u8> {
    let dimensions = [1u32, 4, 1];
    let cell_count = (dimensions[0] * dimensions[1] * dimensions[2]) as usize;
    let mut bytes = vec![0u8; STEP_HEADER_BYTES + cell_count * CELL_BYTES];
    bytes[0..4].copy_from_slice(b"MGP1");
    bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
    write_f32(&mut bytes, 8, 0.5);
    write_f32(&mut bytes, 12, 1.0);
    write_f32(&mut bytes, 16, 0.5);
    // velocity 保持 0
    bytes[32] = 0; // 空中
    // move_x = 0
    write_f32(&mut bytes, 36, 0.0); // yaw_sin
    write_f32(&mut bytes, 40, 1.0); // yaw_cos
    write_f32(&mut bytes, 44, 0.05); // dt
    for (index, value) in [0.6f32, 4.3, 40.0, 50.0, 8.0, 8.4, 32.0, 78.4]
        .iter()
        .enumerate()
    {
        write_f32(&mut bytes, 48 + index * 4, *value);
    }
    write_f32(&mut bytes, 80, 0.0); // dx_min
    write_f32(&mut bytes, 84, 0.0); // dx_max
    write_f32(&mut bytes, 88, -1.6 * 0.05); // dy_min（与积分 dy 逐位一致）
    write_f32(&mut bytes, 92, 0.05); // dy_max
    write_f32(&mut bytes, 96, 0.0); // dz_min
    write_f32(&mut bytes, 100, 0.0); // dz_max
    for index in 0..3 {
        bytes[104 + index * 4..108 + index * 4].copy_from_slice(&0u32.to_le_bytes());
        bytes[116 + index * 4..120 + index * 4].copy_from_slice(&dimensions[index].to_le_bytes());
    }
    for cell in bytes[STEP_HEADER_BYTES..].chunks_exact_mut(CELL_BYTES) {
        cell[0] = 1; // loaded、count 0
    }
    bytes
}

#[test]
fn physics_step_rejects_displacement_outside_sweep_bounds() {
    // 基础夹具 on_ground=1、velocity y=-1.6、sweep dy=[-0.08,0.05]，
    // 积分 dy = -0.16 越界 → DisplacementOutOfBounds。
    let input_bytes = Box::leak(valid_step_bytes().into_boxed_slice());
    assert!(matches!(
        physics_step(input_bytes),
        Err(StepError::DisplacementOutOfBounds)
    ));
}

#[test]
fn physics_step_allows_one_ulp_outside_sweep_bounds() {
    // Accept exactly one ULP outside the supplied envelope as the frozen
    // ABI contract; explicit Go/Rust FMA parity does not widen this guard.
    let mut bytes = empty_prism_bytes();
    let displacement = {
        let input = StepInput::decode(&bytes);
        {
            let params = IntegrationParams {
                velocity: input.velocity,
                on_ground: input.on_ground,
                jump: input.jump,
                move_x: input.move_x,
                move_z: input.move_z,
                yaw_sin: input.yaw_sin,
                yaw_cos: input.yaw_cos,
                fixed_delta_seconds: input.fixed_delta_seconds,
                walk_speed: input.walk_speed,
                ground_acceleration: input.ground_acceleration,
                ground_deceleration: input.ground_deceleration,
                air_acceleration: input.air_acceleration,
                jump_speed: input.jump_speed,
                gravity: input.gravity,
                terminal_fall_speed: input.terminal_fall_speed,
                body_in_fluid: input.body_in_fluid,
                sprinting: input.sprinting,
                sneaking: input.sneaking,
                fluid_gravity: input.fluid_gravity,
                fluid_sink_speed: input.fluid_sink_speed,
                fluid_ascend_speed: input.fluid_ascend_speed,
                fluid_horizontal_drag: input.fluid_horizontal_drag,
                sprint_speed_multiplier: input.sprint_speed_multiplier,
                sneak_speed_multiplier: input.sneak_speed_multiplier,
            };
            integrate(&params).1
        }
    };
    write_f32(&mut bytes, 88, displacement[1].next_down()); // dy_min 取更小确定值
    write_f32(&mut bytes, 92, displacement[1].next_down()); // dy_max = 位移 − 1 ulp
    let input_bytes = Box::leak(bytes.into_boxed_slice());
    assert!(physics_step(input_bytes).is_ok());
}

#[test]
fn physics_step_rejects_two_ulp_outside_sweep_bounds() {
    // 位移为 sweep_max.next_up().next_up()（界外 2 ulp）→ DisplacementOutOfBounds。
    let mut bytes = empty_prism_bytes();
    let displacement = {
        let input = StepInput::decode(&bytes);
        {
            let params = IntegrationParams {
                velocity: input.velocity,
                on_ground: input.on_ground,
                jump: input.jump,
                move_x: input.move_x,
                move_z: input.move_z,
                yaw_sin: input.yaw_sin,
                yaw_cos: input.yaw_cos,
                fixed_delta_seconds: input.fixed_delta_seconds,
                walk_speed: input.walk_speed,
                ground_acceleration: input.ground_acceleration,
                ground_deceleration: input.ground_deceleration,
                air_acceleration: input.air_acceleration,
                jump_speed: input.jump_speed,
                gravity: input.gravity,
                terminal_fall_speed: input.terminal_fall_speed,
                body_in_fluid: input.body_in_fluid,
                sprinting: input.sprinting,
                sneaking: input.sneaking,
                fluid_gravity: input.fluid_gravity,
                fluid_sink_speed: input.fluid_sink_speed,
                fluid_ascend_speed: input.fluid_ascend_speed,
                fluid_horizontal_drag: input.fluid_horizontal_drag,
                sprint_speed_multiplier: input.sprint_speed_multiplier,
                sneak_speed_multiplier: input.sneak_speed_multiplier,
            };
            integrate(&params).1
        }
    };
    write_f32(&mut bytes, 88, displacement[1].next_down()); // dy_min 取更小确定值
    write_f32(&mut bytes, 92, displacement[1].next_down().next_down()); // dy_max = 位移 − 2 ulp
    let input_bytes = Box::leak(bytes.into_boxed_slice());
    assert!(matches!(
        physics_step(input_bytes),
        Err(StepError::DisplacementOutOfBounds)
    ));
}

#[test]
fn physics_step_encodes_output_layout() {
    let bytes = Box::leak(empty_prism_bytes().into_boxed_slice());
    let output = physics_step(bytes).expect("valid input");
    assert_eq!(output.len(), STEP_OUTPUT_BYTES);
    assert_eq!(read_f32(&output, 0), 0.5); // position x
    assert_eq!(read_f32(&output, 4), 0.92); // position y = 1 − 0.08
    assert_eq!(read_f32(&output, 8), 0.5); // position z
    assert_eq!(read_f32(&output, 12), 0.0); // velocity x
    assert_eq!(read_f32(&output, 16), -1.6); // velocity y（重力 −1.6）
    assert_eq!(read_f32(&output, 20), 0.0); // velocity z
    assert_eq!(output[24], 0); // clipped mask
    assert_eq!(output[25], 0); // on_ground（0.92 处无支撑）
    assert_eq!(output[26], 0); // used_step
    assert_eq!(output[27], 0); // hit_unknown
    assert_eq!(&output[28..32], &[0, 0, 0, 0]); // reserved
}

#[test]
fn physics_step_lands_on_floor_and_clips_velocity() {
    let mut bytes = empty_prism_bytes();
    // 地板：cell (0,0,0)（prism Y/X/Z 顺序的第一个 cell）全立方
    bytes[STEP_HEADER_BYTES + 1] = 1;
    let box_offset = STEP_HEADER_BYTES + 4;
    write_f32(&mut bytes, box_offset, 0.0);
    write_f32(&mut bytes, box_offset + 4, 0.0);
    write_f32(&mut bytes, box_offset + 8, 0.0);
    write_f32(&mut bytes, box_offset + 12, 1.0);
    write_f32(&mut bytes, box_offset + 16, 1.0);
    write_f32(&mut bytes, box_offset + 20, 1.0);
    let input_bytes = Box::leak(bytes.into_boxed_slice());
    let output = physics_step(input_bytes).expect("valid input");
    assert_eq!(read_f32(&output, 4), 1.0); // position y 落回 1.0
    assert_eq!(read_f32(&output, 16), 0.0); // velocity y 被裁剪清零
    assert_eq!(output[25], 1); // on_ground
}
