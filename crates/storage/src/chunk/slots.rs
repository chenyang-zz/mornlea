use super::*;

const BIOME_STORAGE_SINGLE: u8 = 0;
const BIOME_STORAGE_DENSE: u8 = 1;

pub(super) fn append_section(dst: &mut ByteWriter, index: u32, snapshot: &ContainerSnapshot) {
    dst.u32(index);
    dst.u8(snapshot.kind as u8);
    dst.u8(snapshot.bits);
    dst.u16(snapshot.single);
    dst.u32(snapshot.palette.len() as u32);
    for id in &snapshot.palette {
        dst.u16(*id);
    }
    dst.u32(snapshot.packed.len() as u32);
    for word in &snapshot.packed {
        dst.u64(*word);
    }
}

pub(super) fn append_biome_section(dst: &mut ByteWriter, biome: &BiomeSnapshot) {
    match biome {
        BiomeSnapshot::Single(id) => {
            dst.u8(BIOME_STORAGE_SINGLE);
            dst.u8(*id);
        }
        BiomeSnapshot::Dense(cells) => {
            dst.u8(BIOME_STORAGE_DENSE);
            dst.bytes(cells.as_slice());
        }
    }
}

pub(super) fn decode_biome_section(reader: &mut ByteReader<'_>) -> Result<BiomeSnapshot, String> {
    match reader.u8()? {
        BIOME_STORAGE_SINGLE => {
            let id = reader.u8()?;
            if !domain::registered_biome(id) {
                return Err(format!("unregistered biome id {id}"));
            }
            Ok(BiomeSnapshot::Single(id))
        }
        BIOME_STORAGE_DENSE => {
            let raw = reader.array::<BIOMES_PER_SECTION>()?;
            if let Some(&id) = raw.iter().find(|&&id| !domain::registered_biome(id)) {
                return Err(format!("unregistered biome id {id}"));
            }
            Ok(BiomeSnapshot::Dense(Box::new(raw)))
        }
        kind => Err(format!("unknown biome storage {kind}")),
    }
}

pub(super) fn append_drop_slot(dst: &mut ByteWriter, drop: &DropSlot) {
    dst.u32(drop.generation);
    dst.u8(u8::from(drop.active));
    dst.u16(drop.stack.item);
    dst.u8(drop.stack.count);
    dst.u16(drop.stack.durability);
    dst.u32(drop.block_index);
    dst.u32(drop.age_ticks);
    dst.u8(drop.pickup_delay_ticks);
}

pub(super) fn append_furnace_slot(dst: &mut ByteWriter, furnace: &FurnaceSlot) {
    dst.u32(furnace.generation);
    dst.u8(u8::from(furnace.active));
    dst.u32(furnace.block_index);
    for stack in [furnace.input, furnace.fuel, furnace.output] {
        dst.u16(stack.item);
        dst.u8(stack.count);
        dst.u16(stack.durability);
    }
    dst.u8(furnace.progress_ticks);
    dst.u16(furnace.burn_ticks);
    dst.u16(furnace.burn_total);
}

pub(super) fn append_chest_slot(dst: &mut ByteWriter, chest: &ChestSlot) {
    dst.u32(chest.generation);
    dst.u8(u8::from(chest.active));
    dst.u32(chest.block_index);
    for stack in &chest.items {
        dst.u16(stack.item);
        dst.u8(stack.count);
        dst.u16(stack.durability);
    }
}

pub(super) fn decode_drop_slot(reader: &mut ByteReader<'_>) -> Result<DropSlot, String> {
    let mut drop = DropSlot {
        generation: reader.u32()?,
        ..DropSlot::default()
    };
    let active = reader.u8()?;
    if active > 1 {
        return Err(format!("invalid drop active flag {active}"));
    }
    drop.active = active == 1;
    drop.stack.item = reader.u16()?;
    drop.stack.count = reader.u8()?;
    drop.stack.durability = reader.u16()?;
    drop.block_index = reader.u32()?;
    drop.age_ticks = reader.u32()?;
    drop.pickup_delay_ticks = reader.u8()?;
    validate_drop_slot(&drop)?;
    Ok(drop)
}

pub(super) fn validate_drop_slot(drop: &DropSlot) -> Result<(), String> {
    if !drop.active {
        return Ok(());
    }
    if drop.generation == 0 {
        return Err("active drop slot has zero generation".to_owned());
    }
    if !drop.stack.is_valid() {
        return Err("drop stack is invalid".to_owned());
    }
    if drop.block_index >= (SECTIONS_PER_CHUNK * BLOCKS_PER_SECTION) as u32 {
        return Err(format!(
            "drop block index {} is outside the chunk",
            drop.block_index
        ));
    }
    Ok(())
}

pub(super) fn decode_furnace_slot(reader: &mut ByteReader<'_>) -> Result<FurnaceSlot, String> {
    let mut furnace = FurnaceSlot {
        generation: reader.u32()?,
        ..FurnaceSlot::default()
    };
    let active = reader.u8()?;
    if active > 1 {
        return Err(format!("furnace active flag {active} is not 0 or 1"));
    }
    furnace.active = active == 1;
    furnace.block_index = reader.u32()?;
    for stack in [&mut furnace.input, &mut furnace.fuel, &mut furnace.output] {
        stack.item = reader.u16()?;
        stack.count = reader.u8()?;
        stack.durability = reader.u16()?;
    }
    furnace.progress_ticks = reader.u8()?;
    furnace.burn_ticks = reader.u16()?;
    furnace.burn_total = reader.u16()?;
    if !furnace.is_valid() {
        return Err("furnace slot is not a valid fixed slot".to_owned());
    }
    Ok(furnace)
}

pub(super) fn decode_chest_slot(reader: &mut ByteReader<'_>) -> Result<ChestSlot, String> {
    let mut chest = ChestSlot {
        generation: reader.u32()?,
        ..ChestSlot::default()
    };
    let active = reader.u8()?;
    if active > 1 {
        return Err(format!("chest active flag {active} is not 0 or 1"));
    }
    chest.active = active == 1;
    chest.block_index = reader.u32()?;
    for stack in &mut chest.items {
        stack.item = reader.u16()?;
        stack.count = reader.u8()?;
        stack.durability = reader.u16()?;
    }
    if !chest.is_valid() {
        return Err("chest slot is not a valid fixed slot".to_owned());
    }
    Ok(chest)
}
