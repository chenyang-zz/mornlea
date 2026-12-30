#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SourceDeathReset {
    pub(crate) dimension: domain::Dimension,
    pub(crate) candidate: Option<super::actor_placement::RestoreCandidate>,
}

pub(super) struct PreparedDeathInventory {
    pub(super) after: super::contracts::InventoryRecord,
    pub(super) drops: Vec<super::contracts::RuleEffect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PreparedDeathBed {
    pub(super) respawn: Option<(domain::Dimension, domain::BlockPos)>,
    pub(super) candidate: Option<super::actor_placement::RestoreCandidate>,
}

pub(super) fn prepare_inventory(
    view: &super::state::AuthorityReadView<'_>,
    actor: super::contracts::ActorKey,
    dimension: domain::Dimension,
    position: [f32; 3],
    pickup_delay: u8,
    before: super::contracts::InventoryRecord,
) -> Result<PreparedDeathInventory, super::contracts::ServerError> {
    let (mut after, mut overflow) = crate::rules::menu::clear_inventory_with_crafting(before);
    let mut drops = Vec::new();
    if let Some(block) = crate::rules::hostile_outcomes::death_block(position) {
        let mut rehearsal = view.drop_rehearsal();
        for candidate in crate::rules::hostile_outcomes::death_candidates(view, dimension, block) {
            for stack in after
                .slots
                .iter_mut()
                .chain(after.armor.iter_mut())
                .chain(overflow.iter_mut())
            {
                crate::rules::hostile_outcomes::drop_player_stack(
                    crate::rules::hostile_outcomes::DeathDrop {
                        rehearsal: &mut rehearsal,
                        actor,
                        tick: view.tick(),
                        dimension,
                        block,
                        candidate,
                        stack,
                        pickup_delay,
                        drops: &mut drops,
                    },
                );
            }
        }
    }
    Ok(PreparedDeathInventory { after, drops })
}

pub(super) fn prepare_bed(
    view: &super::state::AuthorityReadView<'_>,
    dimension: domain::Dimension,
    respawn: Option<(domain::Dimension, domain::BlockPos)>,
) -> Result<PreparedDeathBed, super::contracts::ServerError> {
    let retained = PreparedDeathBed {
        respawn,
        candidate: None,
    };
    let Some((bed_dimension, foot)) = respawn else {
        return Ok(retained);
    };
    if bed_dimension != dimension {
        return Ok(retained);
    }
    let Some(form) = super::actor_placement::PlacementWorld::block_at(view, dimension, foot) else {
        return Ok(retained);
    };
    let invalid = PreparedDeathBed {
        respawn: None,
        candidate: None,
    };
    if !crate::rules::sleep::is_bed_foot(form) {
        return Ok(invalid);
    }
    let Some(direction) = crate::rules::sleep::bed_dir(form) else {
        return Ok(invalid);
    };
    let Some(head) = crate::rules::sleep::bed_head_neighbor(foot, direction) else {
        return Ok(retained);
    };
    let Some(head_form) = super::actor_placement::PlacementWorld::block_at(view, dimension, head)
    else {
        return Ok(retained);
    };
    let head_matches = domain::blocks::state_of(form)
        .zip(domain::blocks::state_of(head_form))
        .is_some_and(|(foot_state, head_state)| {
            foot_state.block() == head_state.block()
                && head_state.bed_part() == Some(domain::blocks::BedPart::Head)
                && head_state.facing() == foot_state.facing()
        });
    if !head_matches {
        return Ok(invalid);
    }
    let top = world::block_collision_box(form)
        .ok_or(super::contracts::ServerError::Internal {
            invariant: "source player death bed",
        })?
        .maximum[1] as f32;
    Ok(PreparedDeathBed {
        respawn,
        candidate: Some(super::actor_placement::RestoreCandidate {
            dimension,
            position: [
                foot.x() as f32 + 0.5,
                foot.y() as f32 + top,
                foot.z() as f32 + 0.5,
            ],
            require_support: false,
        }),
    })
}
