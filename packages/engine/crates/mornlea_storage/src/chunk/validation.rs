use super::*;

pub(super) fn require_current_schema(schema: u32) -> StorageResult<()> {
    if schema > CURRENT_SCHEMA {
        return Err(future_version("chunk schema", schema));
    }
    if schema != CURRENT_SCHEMA {
        return Err(corrupt(
            "chunk schema",
            format!("unsupported schema {schema}"),
        ));
    }
    Ok(())
}

/// Rejects a save that could never be read back, before any allocation.
///
/// Key and revision admission stay here. Section, drop, furnace, chest, and
/// active-container checks are the same `validate_chunk` path decode uses, so
/// an encoder cannot publish a chunk the decoder would reject.
pub(super) fn validate_save(save: &ChunkSave) -> StorageResult<()> {
    if save.revision == 0 {
        return Err(corrupt("chunk revision", "zero revision"));
    }
    if save.key.dimension != OVERWORLD && save.key.dimension != DEPTHS {
        return Err(corrupt(
            "chunk dimension",
            format!("unsupported chunk dimension {}", save.key.dimension),
        ));
    }
    validate_chunk(&save.chunk)
}

/// Rejects a chunk whose fixed slot arrays have the wrong length.
fn validate_chunk_shape(chunk: &Chunk) -> StorageResult<()> {
    if chunk.sections.len() != SECTIONS_PER_CHUNK {
        return Err(corrupt(
            "chunk sections",
            format!("{}, want {SECTIONS_PER_CHUNK}", chunk.sections.len()),
        ));
    }
    if chunk.drops.len() != DROPS_PER_CHUNK {
        return Err(corrupt(
            "chunk drops",
            format!("{}, want {DROPS_PER_CHUNK}", chunk.drops.len()),
        ));
    }
    if chunk.furnaces.len() != FURNACES_PER_CHUNK {
        return Err(corrupt(
            "chunk furnaces",
            format!("{}, want {FURNACES_PER_CHUNK}", chunk.furnaces.len()),
        ));
    }
    if chunk.chests.len() != CHESTS_PER_CHUNK {
        return Err(corrupt(
            "chunk chests",
            format!("{}, want {CHESTS_PER_CHUNK}", chunk.chests.len()),
        ));
    }
    Ok(())
}

/// Rejects a chunk that decodes but could not have been a live chunk: every
/// section snapshot must be a loadable container, and every active furnace or
/// chest slot must point at a matching block inside the chunk.
///
/// The derived height map the Go side rebuilds here is not persisted, so it is
/// not modeled.
pub(super) fn validate_chunk(chunk: &Chunk) -> StorageResult<()> {
    validate_chunk_shape(chunk)?;
    // One domain section per snapshot. Active containers read `block_at`
    // instead of scanning the 98,304 cells into a dense buffer.
    let mut sections = Vec::with_capacity(chunk.sections.len());
    for (index, snapshot) in chunk.sections.iter().enumerate() {
        sections.push(checked_section(snapshot).map_err(|err| match err {
            StorageError::Corrupt(detail) => {
                let detail = detail.strip_prefix("section: ").unwrap_or(detail.as_str());
                corrupt("section", format!("{index}: {detail}"))
            }
            other => other,
        })?);
    }
    for (slot, drop) in chunk.drops.iter().enumerate() {
        validate_drop_slot(drop)
            .map_err(|detail| corrupt("drop slot", format!("{slot}: {detail}")))?;
    }
    let mut seen_furnaces: Vec<u32> = Vec::new();
    for (slot, furnace) in chunk.furnaces.iter().enumerate() {
        if !furnace.is_valid() {
            return Err(corrupt(
                "furnace slot",
                format!("{slot} is not a valid fixed slot"),
            ));
        }
        if !furnace.active {
            continue;
        }
        let (section, local) = split_block_index(furnace.block_index).ok_or_else(|| {
            corrupt(
                "furnace slot",
                format!("{slot} block index is outside the chunk"),
            )
        })?;
        if seen_furnaces.contains(&furnace.block_index) {
            return Err(corrupt(
                "furnace slot",
                format!("{slot} shares block index {}", furnace.block_index),
            ));
        }
        seen_furnaces.push(furnace.block_index);
        if sections[section].block_at(local) != Some(FURNACE_BLOCK) {
            return Err(corrupt(
                "furnace slot",
                format!("{slot} does not point at a furnace block"),
            ));
        }
    }
    let mut seen_chests: Vec<u32> = Vec::new();
    for (slot, chest) in chunk.chests.iter().enumerate() {
        if !chest.is_valid() {
            return Err(corrupt(
                "chest slot",
                format!("{slot} is not a valid fixed slot"),
            ));
        }
        if !chest.active {
            continue;
        }
        let (section, local) = split_block_index(chest.block_index).ok_or_else(|| {
            corrupt(
                "chest slot",
                format!("{slot} block index is outside the chunk"),
            )
        })?;
        if seen_chests.contains(&chest.block_index) {
            return Err(corrupt(
                "chest slot",
                format!("{slot} shares block index {}", chest.block_index),
            ));
        }
        seen_chests.push(chest.block_index);
        if sections[section].block_at(local) != Some(CHEST_BLOCK) {
            return Err(corrupt(
                "chest slot",
                format!("{slot} does not point at a chest block"),
            ));
        }
    }
    Ok(())
}

/// Reports whether the input slot is empty or holds a registered smelting input.
pub(super) fn valid_furnace_input(stack: ItemStack) -> bool {
    if !stack.is_valid() {
        return false;
    }
    if stack.item == ITEM_NONE {
        return true;
    }
    domain::smelting_output(stack.item).is_some()
}

/// Reports whether the output slot is empty or holds a smelting product.
pub(super) fn valid_furnace_output(stack: ItemStack) -> bool {
    if !stack.is_valid() {
        return false;
    }
    stack.item == ITEM_NONE || domain::is_smelting_product(stack.item)
}

/// Splits a compact chunk block index into a section index and a linear index
/// inside that section, or reports that it lies outside the chunk.
pub(super) fn split_block_index(index: u32) -> Option<(usize, usize)> {
    let index = index as usize;
    if index >= SECTIONS_PER_CHUNK * BLOCKS_PER_SECTION {
        return None;
    }
    Some((index / BLOCKS_PER_SECTION, index % BLOCKS_PER_SECTION))
}

/// Borrows a checked snapshot without copying its palette or packed words.
pub fn checked_section(raw: &ContainerSnapshot) -> StorageResult<SectionView<'_>> {
    match raw.kind {
        StorageKind::Single if raw.bits == 0 && raw.palette.is_empty() && raw.packed.is_empty() => {
            SectionView::single(raw.single)
        }
        StorageKind::Indexed if raw.single == 0 => {
            SectionView::indexed(raw.bits, &raw.palette, &raw.packed)
        }
        StorageKind::Direct
            if raw.bits == DIRECT_BITS && raw.single == 0 && raw.palette.is_empty() =>
        {
            SectionView::direct(&raw.packed)
        }
        _ => return Err(corrupt("section", "fields do not match storage mode")),
    }
    .map_err(|error| corrupt("section", format!("{error:?}")))
}
