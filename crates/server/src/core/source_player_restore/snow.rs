use super::*;

pub(crate) fn capture_snow(
    book: &mut SourcePlayerBook,
    context: &TickContext<'_>,
    session: SessionKey,
) -> Result<(), ServerError> {
    let Some(entry) = book
        .entries
        .get_mut(&session)
        .filter(|entry| entry.ever_spawned)
    else {
        return Ok(());
    };
    let Some((dimension, before, after)) = context.capture_source_player_snow(session)? else {
        return Ok(());
    };
    let (next, candidate) = entry.snow.preview(before, after)?;
    if let Some(pos) = candidate {
        book.snow_pending.append(dimension, pos)?;
    }
    entry.snow = next;
    Ok(())
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettledFootprint {
    Trample,
    Snow,
}

#[cfg(test)]
thread_local! {
    pub(crate) static SETTLED_FOOTPRINTS: std::cell::RefCell<
        Vec<(SettledFootprint, crate::rules::crops::FootprintCell)>,
    > = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn settle_snow(
    book: &mut SourcePlayerBook,
    context: &mut TickContext<'_>,
) -> Result<crate::core::contracts::PhaseReport, ServerError> {
    if book.snow_pending.len > SOURCE_SNOW_CAPACITY {
        return Err(ServerError::Capacity {
            resource: Resource::Players,
            limit: SOURCE_SNOW_CAPACITY,
            observed: book.snow_pending.len,
        });
    }
    #[cfg(test)]
    SETTLED_FOOTPRINTS.with(|seen| {
        seen.borrow_mut().extend(
            book.snow_pending.cells[..book.snow_pending.len]
                .iter()
                .map(|cell| (SettledFootprint::Snow, *cell)),
        )
    });
    let report = crate::rules::crops::settle_captured_source_snow(
        &book.snow_pending.cells[..book.snow_pending.len],
        context,
    )?;
    book.snow_pending.len = 0;
    Ok(report)
}
