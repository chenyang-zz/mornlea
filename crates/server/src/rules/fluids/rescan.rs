use super::*;

pub fn rescan(
    schedule: &mut FluidSchedule,
    ctx: &mut TickContext<'_>,
    scope: &BTreeSet<ChunkKey>,
    now: u64,
    delay: u64,
) -> Result<PhaseReport, ServerError> {
    rescan_filtered(schedule, ctx, |key| scope.contains(&key), now, delay)
}

fn rescan_filtered<F>(
    schedule: &mut FluidSchedule,
    ctx: &mut TickContext<'_>,
    in_scope: F,
    now: u64,
    delay: u64,
) -> Result<PhaseReport, ServerError>
where
    F: Fn(ChunkKey) -> bool,
{
    schedule.rescans.retain(|work| in_scope(work.key));
    let mut examined = 0usize;
    let mut applied = 0usize;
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

pub fn rescan_active_chunks(
    schedule: &mut FluidSchedule,
    ctx: &mut TickContext<'_>,
    scope: &BTreeSet<ChunkKey>,
    now: u64,
    delay: u64,
) -> Result<PhaseReport, ServerError> {
    let mut ready_scope = std::mem::take(&mut schedule.scope_scratch);
    ready_scope.clear();
    {
        let view = ctx.read();
        for &key in scope {
            if view.ready_chunk(key) {
                ready_scope.push(key);
            }
        }
    }
    let mut report = rescan_filtered(
        schedule,
        ctx,
        |key| ready_scope.binary_search(&key).is_ok(),
        now,
        delay,
    )?;
    if schedule.active_scope.as_deref() == Some(ready_scope.as_slice()) {
        ready_scope.clear();
        schedule.scope_scratch = ready_scope;
    } else {
        let previous = schedule.active_scope.take();
        for &key in &ready_scope {
            if !previous
                .as_deref()
                .is_some_and(|prev| prev.binary_search(&key).is_ok())
            {
                schedule.enqueue_chunk_rescan(key);
            }
        }
        schedule
            .auto_rescans
            .retain(|work| ready_scope.binary_search(&work.key).is_ok());
        if let Some(mut old) = previous {
            old.clear();
            schedule.scope_scratch = old;
        }
        schedule.active_scope = Some(ready_scope);
    }
    let automatic = advance_auto_rescans(schedule, ctx, now, delay)?;
    report.examined += automatic.examined;
    report.applied += automatic.applied;
    report.carried += automatic.carried;
    report.rejected += automatic.rejected;
    Ok(report)
}

fn advance_auto_rescans(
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
    let mut emitted = std::mem::take(&mut schedule.rescan_emitted);
    let result = (|| -> Result<(), ServerError> {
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
            for section in current.section..WORLD_SECTIONS {
                if !ctx.can_rescan_section() {
                    break;
                }
                emitted.clear();
                let spent = {
                    let view = ctx.read();
                    let Some(reader) = AuthorityFluidRescanReader::new(&view, bounds.key) else {
                        advance_auto_plane(schedule);
                        break;
                    };
                    let outcome = scan_rescan_section(&reader, section, bounds.range, |pos| {
                        emitted.push(pos);
                    })
                    .map_err(rescan_error)?;
                    outcome.spent as usize
                };
                ctx.charge(WorkKind::RescanCells(current.key.dimension), spent)?;
                let view = ctx.read();
                for &[x, y, z] in &emitted {
                    let pos = BlockPos::new(x, y, z);
                    let Some((kind, due)) =
                        view.block(bounds.key.dimension, pos).and_then(|block| {
                            fluid_schedule_for(bounds.key.dimension, block, now, delay)
                        })
                    else {
                        continue;
                    };
                    if schedule.enqueue_fluid_kind_checked(bounds.key, pos, kind, due) {
                        report.applied += 1;
                    }
                }
                report.examined += 1;
                advance_auto_cursor(schedule);
            }
        }
        Ok(())
    })();
    emitted.clear();
    schedule.rescan_emitted = emitted;
    result?;
    report.carried = schedule.auto_rescans.len();
    Ok(report)
}

fn advance_auto_cursor(schedule: &mut FluidSchedule) {
    let Some(current) = schedule.auto_rescans.first_mut() else {
        return;
    };
    current.section += 1;
    if current.section >= WORLD_SECTIONS {
        advance_auto_plane(schedule);
    }
}

fn advance_auto_plane(schedule: &mut FluidSchedule) {
    let Some(current) = schedule.auto_rescans.first_mut() else {
        return;
    };
    current.plane += 1;
    current.section = 0;
    if current.plane >= RESCAN_PLANES.len() {
        schedule.auto_rescans.remove(0);
    }
}

fn plane_region(center: ChunkKey, plane: RescanPlane) -> Option<RescanBounds> {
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
        range: RescanRange { x0, x1, z0, z1 },
    })
}

fn rescan_error(_: KernelError) -> ServerError {
    ServerError::Internal {
        invariant: "live fluid rescan",
    }
}
