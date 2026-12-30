use super::*;

pub(crate) const fn chest_connected_direction(
    facing: HorizontalFacing,
    chest_type: ChestType,
) -> Option<HorizontalFacing> {
    match chest_type {
        ChestType::Left => Some(facing.clockwise()),
        ChestType::Right => Some(facing.counter_clockwise()),
        ChestType::Single => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LeafDistanceProbe {
    pub(crate) distance: u8,
    pub(crate) missing_chunk: Option<ChunkKey>,
}

pub(crate) fn probe_leaf_distance(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
) -> LeafDistanceProbe {
    let mut distance = 7u8;
    let mut missing_chunk = None;
    for face in world::SupportFace::ALL {
        let (dx, dy, dz) = face.offset();
        let (Some(x), Some(y), Some(z)) = (
            pos.x().checked_add(dx),
            pos.y().checked_add(dy),
            pos.z().checked_add(dz),
        ) else {
            continue;
        };
        if !dim.facts().height().contains(y) {
            continue;
        }
        let Some(block) = view.block(dim, BlockPos::new(x, y, z)) else {
            missing_chunk.get_or_insert(ChunkKey {
                dimension: dim,
                pos: ChunkPos::new(x >> 4, z >> 4),
            });
            continue;
        };
        let Some(state) = state_of(block) else {
            continue;
        };
        match state.block() {
            id if id.is_log() => {
                return LeafDistanceProbe {
                    distance: 1,
                    missing_chunk: None,
                };
            }
            id if id.is_leaves() => {
                if let Some(d) = state.leaf_distance() {
                    distance = distance.min(d.saturating_add(1).min(7));
                }
            }
            _ => {}
        }
    }
    LeafDistanceProbe {
        distance,
        missing_chunk,
    }
}

pub(crate) fn compute_leaf_distance(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
) -> u8 {
    probe_leaf_distance(view, dim, pos).distance
}

pub(super) const fn log_axis_for_face(face: RayFace) -> Axis {
    match face {
        RayFace::PosY | RayFace::NegY => Axis::Y,
        RayFace::PosX | RayFace::NegX => Axis::X,
        RayFace::PosZ | RayFace::NegZ => Axis::Z,
    }
}

const fn horizontal_face_dir(face: RayFace) -> Option<HorizontalFacing> {
    match face {
        RayFace::PosZ => Some(HorizontalFacing::South),
        RayFace::NegX => Some(HorizontalFacing::West),
        RayFace::NegZ => Some(HorizontalFacing::North),
        RayFace::PosX => Some(HorizontalFacing::East),
        RayFace::PosY | RayFace::NegY => None,
    }
}

fn candidate_partner(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    dir: HorizontalFacing,
) -> Option<(BlockObservation, HorizontalFacing)> {
    let (dx, dz) = dir.offset();
    let partner_pos = BlockPos::new(pos.x().checked_add(dx)?, pos.y(), pos.z().checked_add(dz)?);
    let obs = view.observation(dim, partner_pos)?;
    let state = state_of(obs.block)?;
    if state.block() == BlockId::Chest && state.chest_type() == Some(ChestType::Single) {
        Some((obs, state.facing()?))
    } else {
        None
    }
}

pub(super) fn resolve_chest_writes(
    view: &AuthorityReadView<'_>,
    actor: ActorKey,
    dim: Dimension,
    target: BlockPos,
    target_observed: BlockObservation,
    facing: HorizontalFacing,
    hit_face: RayFace,
) -> Result<Vec<BlockWrite>, PlacementResolveFailure> {
    let sneaking = view
        .runtime(actor)
        .and_then(|runtime| runtime.controls)
        .is_some_and(|control| control.actions().sneaking);
    let mut chest_facing = facing.opposite();
    let mut chest_type = ChestType::Single;
    let mut partner_write: Option<BlockWrite> = None;

    let partner_chest = |obs: BlockObservation, chest_facing, partner_type| {
        let partner_waterlogged = state_of(obs.block).is_some_and(BlockState::is_waterlogged);
        placement::placement_write(
            obs,
            BlockState::chest(chest_facing, partner_type)
                .with_waterlogged(partner_waterlogged)
                .expect("waterloggable chest")
                .id(),
        )
    };

    if sneaking {
        if let Some(click_dir) = horizontal_face_dir(hit_face) {
            let dir_to_partner = click_dir.opposite();
            if let Some((partner_obs, partner_facing)) =
                candidate_partner(view, dim, target, dir_to_partner)
                && partner_facing != click_dir
                && partner_facing != dir_to_partner
            {
                chest_facing = partner_facing;
                chest_type = if chest_facing.counter_clockwise() == dir_to_partner {
                    ChestType::Right
                } else {
                    ChestType::Left
                };
                partner_write = Some(partner_chest(
                    partner_obs,
                    chest_facing,
                    chest_type.opposite(),
                )?);
            }
        }
    } else if let Some((partner_obs, partner_facing)) =
        candidate_partner(view, dim, target, chest_facing.clockwise())
        && partner_facing == chest_facing
    {
        chest_type = ChestType::Left;
        partner_write = Some(partner_chest(partner_obs, chest_facing, ChestType::Right)?);
    } else if let Some((partner_obs, partner_facing)) =
        candidate_partner(view, dim, target, chest_facing.counter_clockwise())
        && partner_facing == chest_facing
    {
        chest_type = ChestType::Right;
        partner_write = Some(partner_chest(partner_obs, chest_facing, ChestType::Left)?);
    }

    let mut writes = Vec::with_capacity(if partner_write.is_some() { 2 } else { 1 });
    writes.push(placement::placement_write(
        target_observed,
        BlockState::chest(chest_facing, chest_type)
            .with_waterlogged(target_observed.block == WATER_SOURCE)
            .expect("waterloggable chest")
            .id(),
    )?);
    if let Some(partner) = partner_write {
        writes.push(partner);
    }
    Ok(writes)
}

pub(super) fn resolve_door_hinge(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    target: BlockPos,
    facing: HorizontalFacing,
    hit_location: [f64; 3],
) -> DoorHinge {
    let left = facing.counter_clockwise();
    let right = facing.clockwise();
    let above = BlockPos::new(target.x(), target.y() + 1, target.z());
    let sample = |base: BlockPos, dir: HorizontalFacing| -> u16 {
        let (dx, dz) = dir.offset();
        let (Some(x), Some(z)) = (base.x().checked_add(dx), base.z().checked_add(dz)) else {
            return AIR;
        };
        view.block(dim, BlockPos::new(x, base.y(), z))
            .unwrap_or(AIR)
    };
    let left_state = sample(target, left);
    let left_above = sample(above, left);
    let right_state = sample(target, right);
    let right_above = sample(above, right);
    let full = |b: u16| {
        world::block_collision_box(b) == Some(engine::native::contracts::CollisionBox::UNIT)
    };
    let lower_door = |b: u16| {
        state_of(b)
            .is_some_and(|s| s.block() == BlockId::Door && s.door_half() == Some(DoorHalf::Lower))
    };
    let balance = -i32::from(full(left_state)) - i32::from(full(left_above))
        + i32::from(full(right_state))
        + i32::from(full(right_above));
    let door_left = lower_door(left_state);
    let door_right = lower_door(right_state);
    if (door_left && !door_right) || balance > 0 {
        return DoorHinge::Right;
    }
    if (door_right && !door_left) || balance < 0 {
        return DoorHinge::Left;
    }
    let (step_x, step_z) = facing.offset();
    let click_x = hit_location[0] - f64::from(target.x());
    let click_z = hit_location[2] - f64::from(target.z());
    if (step_x >= 0 || click_z >= 0.5)
        && (step_x <= 0 || click_z <= 0.5)
        && (step_z >= 0 || click_x <= 0.5)
        && (step_z <= 0 || click_x >= 0.5)
    {
        DoorHinge::Left
    } else {
        DoorHinge::Right
    }
}
