use super::*;

pub(super) fn valid_dimension(dimension: i32) -> bool {
    matches!(dimension, OVERWORLD | DEPTHS)
}

pub(super) fn validate_save(save: &ChunkSave) -> StorageResult<()> {
    if save.revision == 0 {
        return Err(corrupt("chunk revision", "zero revision"));
    }
    if !valid_dimension(save.key.dimension) {
        return Err(corrupt(
            "chunk dimension",
            format!("unsupported chunk dimension {}", save.key.dimension),
        ));
    }
    validate_chunk(&save.chunk)
}

fn validate_chunk_shape(chunk: &Chunk) -> StorageResult<()> {
    if chunk.sections.len() != SECTIONS_PER_CHUNK {
        return Err(corrupt(
            "chunk sections",
            format!("{}, want {SECTIONS_PER_CHUNK}", chunk.sections.len()),
        ));
    }
    if chunk.biomes.len() != SECTIONS_PER_CHUNK {
        return Err(corrupt(
            "chunk biomes",
            format!("{}, want {SECTIONS_PER_CHUNK}", chunk.biomes.len()),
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

pub(super) fn validate_chunk(chunk: &Chunk) -> StorageResult<()> {
    validate_chunk_shape(chunk)?;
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
    for (index, biome) in chunk.biomes.iter().enumerate() {
        match biome {
            BiomeSnapshot::Single(id) => {
                if !domain::registered_biome(*id) {
                    return Err(corrupt(
                        "biome section",
                        format!("{index}: unregistered biome id {id}"),
                    ));
                }
            }
            BiomeSnapshot::Dense(cells) => {
                if let Some(&id) = cells.iter().find(|&&id| !domain::registered_biome(id)) {
                    return Err(corrupt(
                        "biome section",
                        format!("{index}: unregistered biome id {id}"),
                    ));
                }
            }
        }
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
        if !sections[section]
            .block_at(local)
            .is_some_and(domain::mining::is_furnace)
        {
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
        if !sections[section]
            .block_at(local)
            .is_some_and(domain::mining::is_storage_container)
        {
            return Err(corrupt(
                "chest slot",
                format!("{slot} does not point at a storage container block"),
            ));
        }
    }
    Ok(())
}

pub(super) fn valid_furnace_output(stack: &ItemStack) -> bool {
    if !stack.is_valid() {
        return false;
    }
    stack.item == ITEM_NONE || domain::is_smelting_product(stack.item)
}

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
