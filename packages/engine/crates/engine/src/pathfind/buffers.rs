use super::*;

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
