use super::*;

pub(super) fn local_block_light(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    center: BlockPos,
) -> Result<u8, ServerError> {
    let side = LIGHT_SIDE as i32;
    let (minimum, _) = window_bounds([center.x(), center.y(), center.z()], [LIGHT_RADIUS; 3])?;
    let [base_x, base_y, base_z] = minimum;
    let index_of = |rx: i32, ry: i32, rz: i32| -> usize { ((rx * side + ry) * side + rz) as usize };
    let mut levels = vec![0u8; LIGHT_SIDE * LIGHT_SIDE * LIGHT_SIDE];
    // Seeds: every observed cell's emission, even inside opaque blocks.
    for rx in 0..side {
        for ry in 0..side {
            for rz in 0..side {
                let pos = BlockPos::new(base_x + rx, base_y + ry, base_z + rz);
                if let Some(observed) = view.observation(dimension, pos) {
                    let emission = block_emission(observed.block);
                    if emission > 0 {
                        levels[index_of(rx, ry, rz)] = emission;
                    }
                }
            }
        }
    }
    // Descending-level propagation. Each relaxation target is strictly
    // dimmer than its source, so a single pass per level suffices.
    for level in (1..=LIGHT_MAX_LEVEL).rev() {
        for index in 0..levels.len() {
            if levels[index] != level {
                continue;
            }
            let current = levels[index] as i32;
            if current <= 1 {
                continue;
            }
            let rz = index as i32 % side;
            let ry = (index as i32 / side) % side;
            let rx = index as i32 / (side * side);
            for (dx, dy, dz) in [
                (-1, 0, 0),
                (1, 0, 0),
                (0, -1, 0),
                (0, 1, 0),
                (0, 0, -1),
                (0, 0, 1),
            ] {
                let (nx, ny, nz) = (rx + dx, ry + dy, rz + dz);
                if nx < 0 || nx >= side || ny < 0 || ny >= side || nz < 0 || nz >= side {
                    continue;
                }
                let pos = BlockPos::new(base_x + nx, base_y + ny, base_z + nz);
                let Some(observed) = view.observation(dimension, pos) else {
                    continue;
                };
                if block_opaque(observed.block) {
                    continue;
                }
                let candidate = current - 1 - i32::from(light_attenuation(observed.block));
                if candidate <= 0 {
                    continue;
                }
                let neighbor = index_of(nx, ny, nz);
                if levels[neighbor] >= candidate as u8 {
                    continue;
                }
                levels[neighbor] = candidate as u8;
            }
        }
    }
    Ok(levels[index_of(LIGHT_RADIUS, LIGHT_RADIUS, LIGHT_RADIUS)])
}
/// Emission table (`core.BlockEmission`): the light block emits 15, the five
/// torch forms emit 14, everything else 0.
pub(super) fn block_emission(block: u16) -> u8 {
    if block == LIGHT_BLOCK {
        15
    } else if (TORCH_FIRST..=TORCH_LAST).contains(&block) {
        14
    } else {
        0
    }
}
/// Extra attenuation step (`core.BlockLightAttenuation`): fluids only.
pub(super) fn light_attenuation(block: u16) -> u8 {
    if is_fluid(block) { 1 } else { 0 }
}
/// Opaque table (`core.BlockOpaque`): registered solid cubes block light;
/// air, glass, leaves, fluids, plants, doors, torches, beds and snow layers
/// do not; unregistered ids do not.
pub(super) fn block_opaque(block: u16) -> bool {
    block < BLOCK_ID_MAX
        && block != AIR
        && block != GLASS
        && block != LEAVES
        && !is_fluid(block)
        && !is_plant(block)
        && !is_door(block)
        && !(TORCH_FIRST..=TORCH_LAST).contains(&block)
        && !(BED_FIRST..=BED_LAST).contains(&block)
        && !(SNOW_FIRST..=SNOW_LAST).contains(&block)
}
pub(super) fn is_fluid(block: u16) -> bool {
    (FLUID_FIRST..=FLUID_LAST).contains(&block)
}
pub(super) fn is_plant(block: u16) -> bool {
    (WHEAT_FIRST..=WHEAT_LAST).contains(&block)
        || (POTATO_FIRST..=POTATO_LAST).contains(&block)
        || (CARROT_FIRST..=CARROT_LAST).contains(&block)
        || block == SHORT_GRASS
        || block == SAPLING
}
pub(super) fn is_door(block: u16) -> bool {
    (DOOR_LOWER_FIRST..=DOOR_UPPER).contains(&block)
}
/// Whether a block provides body support (`physics.BlockCollisionBoxes`
/// carrying at least one box): fluids, plants, torches, snow layers and the
/// door upper half do not; the thin door halves, beds and farmland do.
pub(super) fn provides_collision(block: u16) -> bool {
    block != AIR
        && !is_fluid(block)
        && !is_plant(block)
        && !(TORCH_FIRST..=TORCH_LAST).contains(&block)
        && !(SNOW_FIRST..=SNOW_LAST).contains(&block)
        && block != DOOR_UPPER
}
/// The observed block at one cell, or `None` when the cell was never staged
/// (the authority reads no world it was not handed).
pub(super) fn observed_block(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> Result<Option<u16>, ServerError> {
    Ok(view
        .observation(dimension, pos)
        .map(|observed| observed.block))
}
/// Sky exposure (`hostileSkyExposed`): the column straight up from the body
/// top must reach the world top through observed non-opaque cells; any
/// unobserved cell reads as "not exposed" so burn never charges on unloaded
/// world state.
pub(super) fn sky_exposed(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> Result<bool, ServerError> {
    let column = block_pos_of(position)?;
    let mut y = floor_to_i32(position[1] + PLAYER_HEIGHT)?;
    while y < WORLD_MAX_Y {
        match observed_block(view, dimension, BlockPos::new(column.x(), y, column.z()))? {
            None => return Ok(false),
            Some(block) if block_opaque(block) => return Ok(false),
            _ => y += 1,
        }
    }
    Ok(true)
}
