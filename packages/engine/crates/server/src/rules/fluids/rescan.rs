use super::*;

/// Boundary rescan: drops out-of-scope pending sections, then scans each
/// pending section whole within the frozen shared rescan target.
///
/// Sections are atomic: a refused charge carries the section with its cursor
/// unmoved and stops the scan, so carried sections resume whole next tick.
/// `examined` counts completed sections, `applied` counts newly queued fluid
/// items, and `carried` counts the sections left pending.
pub fn rescan(
    schedule: &mut FluidSchedule,
    ctx: &mut TickContext<'_>,
    scope: &BTreeSet<ChunkKey>,
    now: u64,
    delay: u64,
) -> Result<PhaseReport, ServerError> {
    // The mixed-dimension FIFO consumes one target while attributing each charge locally.
    // A scope exit drops the cursor: pending sections outside the active set
    // leave without touching the world, while everything in scope carries on.
    // This mirrors Go `dropOutOfScope`, including the head rule — dropping the
    // queue head resets the shared cursor there; here each entry carries its
    // own cursor, so dropping entries is the whole reset.
    schedule.rescans.retain(|work| scope.contains(&work.key));
    let mut examined = 0usize;
    let mut applied = 0usize;
    // Entries complete head-first: each finished section leaves the queue, so
    // the head always names the next unstarted section and whatever remains at
    // a refusal break is exactly the carried set.
    while !schedule.rescans.is_empty() {
        let work = schedule.rescans[0].clone();
        if work.next_cell as usize >= SECTION_CELLS {
            schedule.rescans.remove(0);
            examined += 1;
            continue;
        }
        let start = work.next_cell as usize;
        if is_uniform_section(&ctx.read(), &work) {
            if ctx
                .charge(WorkKind::RescanCells(work.key.dimension), 1)
                .is_err()
            {
                break;
            }
            schedule.rescans.remove(0);
            examined += 1;
            continue;
        }
        let cells = SECTION_CELLS - start;
        if ctx
            .charge(WorkKind::RescanCells(work.key.dimension), cells)
            .is_err()
        {
            break;
        }
        applied += scan_section(schedule, &ctx.read(), &work, start, now, delay);
        schedule.rescans.remove(0);
        examined += 1;
    }
    let carried = schedule.rescans.len();
    Ok(PhaseReport {
        examined,
        applied,
        carried,
        rejected: 0,
    })
}
/// Scans each newly active Ready chunk and the four adjacent faces once.
/// Explicit and automatic scans share the tick budget. Leaving scope cancels
/// the remaining sections, so re-entry starts at the bottom.
pub fn rescan_active_chunks(
    schedule: &mut FluidSchedule,
    ctx: &mut TickContext<'_>,
    scope: &BTreeSet<ChunkKey>,
    now: u64,
    delay: u64,
) -> Result<PhaseReport, ServerError> {
    let ready_scope: BTreeSet<ChunkKey> = {
        let view = ctx.read();
        scope
            .iter()
            .copied()
            .filter(|key| view.ready_chunk(*key))
            .collect()
    };
    let mut report = rescan(schedule, ctx, &ready_scope, now, delay)?;
    let previous = schedule.active_scope.take().unwrap_or_default();
    for key in ready_scope.difference(&previous) {
        schedule.enqueue_chunk_rescan(*key);
    }
    schedule
        .auto_rescans
        .retain(|work| ready_scope.contains(&work.key));
    schedule.active_scope = Some(ready_scope);
    let automatic = advance_auto_rescans(schedule, ctx, now, delay)?;
    report.examined += automatic.examined;
    report.applied += automatic.applied;
    report.carried += automatic.carried;
    report.rejected += automatic.rejected;
    Ok(report)
}
pub(super) fn advance_auto_rescans(
    schedule: &mut FluidSchedule,
    ctx: &mut TickContext<'_>,
    now: u64,
    delay: u64,
) -> Result<PhaseReport, ServerError> {
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    if schedule.auto_rescans.is_empty() || !ctx.can_rescan_section() {
        report.carried = schedule.auto_rescans.len();
        return Ok(report);
    }
    let mut scratch =
        RescanScratch::try_with_capacity(SECTION_CELLS * WORLD_SECTIONS).map_err(rescan_error)?;
    let mut dst = vec![[0; 3]; SECTION_CELLS];
    let mut input = RescanInput::new();
    while let Some(current) = schedule.auto_rescans.first().copied() {
        let plane = RESCAN_PLANES[current.plane];
        let Some(bounds) = plane_region(current.key, plane) else {
            advance_auto_plane(schedule);
            continue;
        };
        if !ctx.read().ready_chunk(bounds.key) {
            advance_auto_plane(schedule);
            continue;
        }
        if !ctx.can_rescan_section() {
            break;
        }
        let view = input.capture(&ctx.read(), bounds.key)?;
        for section in current.section..WORLD_SECTIONS {
            if !ctx.can_rescan_section() {
                break;
            }
            let pass = NativeFluidRescan
                .rescan(
                    &RescanRequest {
                        view,
                        range: bounds.range,
                        start_section: section as u8,
                        budget: 1,
                    },
                    &mut scratch,
                    &mut dst,
                )
                .map_err(rescan_error)?;
            ctx.charge(
                WorkKind::RescanCells(current.key.dimension),
                pass.spent as usize,
            )?;
            for &[x, y, z] in &dst[..pass.written] {
                if schedule.enqueue_fluid_checked(
                    bounds.key,
                    BlockPos::new(x, y, z),
                    now.saturating_add(delay),
                ) {
                    report.applied += 1;
                }
            }
            report.examined += 1;
            advance_auto_cursor(schedule);
        }
    }
    report.carried = schedule.auto_rescans.len();
    Ok(report)
}
pub(super) fn advance_auto_cursor(schedule: &mut FluidSchedule) {
    let Some(current) = schedule.auto_rescans.first_mut() else {
        return;
    };
    current.section += 1;
    if current.section >= WORLD_SECTIONS {
        advance_auto_plane(schedule);
    }
}
pub(super) fn advance_auto_plane(schedule: &mut FluidSchedule) {
    let Some(current) = schedule.auto_rescans.first_mut() else {
        return;
    };
    current.plane += 1;
    current.section = 0;
    if current.plane >= RESCAN_PLANES.len() {
        schedule.auto_rescans.remove(0);
    }
}
pub(super) fn plane_region(center: ChunkKey, plane: RescanPlane) -> Option<RescanBounds> {
    let (dx, dz, x0, x1, z0, z1) = match plane {
        RescanPlane::Chunk => (0, 0, 0, 15, 0, 15),
        RescanPlane::PosX => (1, 0, 0, 0, 0, 15),
        RescanPlane::NegX => (-1, 0, 15, 15, 0, 15),
        RescanPlane::PosZ => (0, 1, 0, 15, 0, 0),
        RescanPlane::NegZ => (0, -1, 0, 15, 15, 15),
    };
    let x = center.pos.x().checked_add(dx)?;
    let z = center.pos.z().checked_add(dz)?;
    for axis in [x, z] {
        let base = axis.checked_mul(SECTION_SIZE)?;
        base.checked_sub(1)?;
        base.checked_add(SECTION_SIZE)?;
    }
    Some(RescanBounds {
        key: ChunkKey {
            dimension: center.dimension,
            pos: ChunkPos::new(x, z),
        },
        range: RescanRange {
            x0: x0 + 1,
            x1: x1 + 1,
            z0: z0 + 1,
            z1: z1 + 1,
        },
    })
}
pub(super) fn rescan_error(_: KernelError) -> ServerError {
    ServerError::Internal {
        invariant: "live fluid rescan",
    }
}
