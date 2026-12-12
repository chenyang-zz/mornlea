use super::*;

/// Fallible exact reservation prevents implicit growth on the bounded call path.
pub(super) fn reserved_buffer<T>(count: usize) -> Result<Vec<T>, PathError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| PathError::Allocation)?;
    Ok(values)
}

pub(super) fn initialized_buffer<T: Clone>(count: usize, value: T) -> Result<Vec<T>, PathError> {
    let mut values = reserved_buffer(count)?;
    values.resize(count, value);
    Ok(values)
}

/// Reads the cell bound already reserved by the caller.
pub(super) fn scratch_cells(scratch: &PathScratch) -> usize {
    scratch.space.cost.len()
}
