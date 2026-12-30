use std::collections::BTreeMap;
use std::sync::Arc;

use domain::items::{
    ArmorTrim, COMPONENT_TAG_CONTAINER, COMPONENT_TAG_CUSTOM, COMPONENT_TAG_CUSTOM_NAME,
    COMPONENT_TAG_DYED_COLOR, COMPONENT_TAG_ENCHANTMENTS, COMPONENT_TAG_POTION_CONTENTS,
    COMPONENT_TAG_REPAIR_COST, COMPONENT_TAG_STORED_ENCHANTMENTS, COMPONENT_TAG_TRIM,
    COMPONENT_TAG_USE_COOLDOWN, ComponentValue, ITEM_HAS_COMPONENTS_BIT, ITEM_ID_MAX, ITEM_NONE,
    ItemComponents, ItemCustomName, MAX_CONTAINER_DEPTH, MAX_CONTAINER_ENTRIES,
    MAX_CUSTOM_COMPONENTS, MAX_CUSTOM_VALUE_BYTES, MAX_ENCHANTMENTS, MAX_POTION_EFFECTS,
    PotionContents, ResourceId, RgbColor, StatusEffectInstance, UseCooldown,
};

use super::{
    EFFECT_FLAG_AMBIENT, EFFECT_FLAG_ICON, EFFECT_FLAG_PARTICLES, ItemStack, POTION_FLAG_COLOR,
    POTION_FLAG_ID, POTION_FLAG_NAME, VALUE_BOOL, VALUE_BYTES, VALUE_INT, VALUE_TEXT,
};
use crate::bytes::ByteDecoder;
use crate::error::ProtocolError;
use crate::item_stack::{MAX_ITEM_COMPONENTS_WIRE_BYTES, checked, checked_with_components};

pub(in crate::item_stack) fn read_stack(
    decoder: &mut ByteDecoder<'_>,
    depth: u8,
) -> Result<ItemStack, ProtocolError> {
    let raw_item = decoder.u16()?;
    let has_components = raw_item & ITEM_HAS_COMPONENTS_BIT != 0;
    let item = raw_item & !ITEM_HAS_COMPONENTS_BIT;
    let count = decoder.u8()?;
    let durability = decoder.u16()?;
    if !has_components {
        return checked(item, count, durability);
    }
    if item == ITEM_NONE {
        return Err(ProtocolError::InvalidRange);
    }
    if item >= ITEM_ID_MAX {
        return Err(ProtocolError::InvalidEnum);
    }
    let before = decoder.remaining();
    let components = read_components(decoder, depth)?;
    if before - decoder.remaining() > MAX_ITEM_COMPONENTS_WIRE_BYTES {
        return Err(ProtocolError::Allocation);
    }
    checked_with_components(item, count, durability, Some(Arc::new(components)))
}

fn read_resource_id(decoder: &mut ByteDecoder<'_>) -> Result<ResourceId, ProtocolError> {
    let len = usize::from(decoder.u8()?);
    let raw = decoder.take(len)?;
    let text = std::str::from_utf8(raw).map_err(|_| ProtocolError::InvalidString)?;
    ResourceId::try_new(text).map_err(|_| ProtocolError::InvalidString)
}

fn read_text_u8(decoder: &mut ByteDecoder<'_>) -> Result<String, ProtocolError> {
    let len = usize::from(decoder.u8()?);
    let raw = decoder.take(len)?;
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| ProtocolError::InvalidString)
}

fn read_text_u16(decoder: &mut ByteDecoder<'_>) -> Result<String, ProtocolError> {
    let len = usize::from(decoder.u16()?);
    if len > MAX_CUSTOM_VALUE_BYTES {
        return Err(ProtocolError::InvalidString);
    }
    let raw = decoder.take(len)?;
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| ProtocolError::InvalidString)
}

fn read_levels(decoder: &mut ByteDecoder<'_>) -> Result<BTreeMap<ResourceId, u8>, ProtocolError> {
    let count = usize::from(decoder.u8()?);
    if count == 0 || count > MAX_ENCHANTMENTS {
        return Err(ProtocolError::InvalidRange);
    }
    let mut map = BTreeMap::new();
    for _ in 0..count {
        let id = read_resource_id(decoder)?;
        let level = decoder.u8()?;
        if level == 0 || map.insert(id, level).is_some() {
            return Err(ProtocolError::InvalidRange);
        }
    }
    Ok(map)
}

fn read_potion(decoder: &mut ByteDecoder<'_>) -> Result<PotionContents, ProtocolError> {
    let flags = decoder.u8()?;
    if flags & !(POTION_FLAG_ID | POTION_FLAG_COLOR | POTION_FLAG_NAME) != 0 {
        return Err(ProtocolError::InvalidEnum);
    }
    let potion = if flags & POTION_FLAG_ID != 0 {
        Some(read_resource_id(decoder)?)
    } else {
        None
    };
    let custom_color = if flags & POTION_FLAG_COLOR != 0 {
        Some(RgbColor::try_new(decoder.u32()?).map_err(|_| ProtocolError::InvalidRange)?)
    } else {
        None
    };
    let custom_name = if flags & POTION_FLAG_NAME != 0 {
        Some(
            ItemCustomName::try_new(read_text_u8(decoder)?)
                .map_err(|_| ProtocolError::InvalidString)?,
        )
    } else {
        None
    };
    let count = usize::from(decoder.u8()?);
    if count > MAX_POTION_EFFECTS {
        return Err(ProtocolError::InvalidRange);
    }
    let mut custom_effects = Vec::with_capacity(count);
    for _ in 0..count {
        let effect = read_resource_id(decoder)?;
        let amplifier = decoder.u8()?;
        let duration_ticks = decoder.u32()? as i32;
        let ef = decoder.u8()?;
        if ef & !(EFFECT_FLAG_AMBIENT | EFFECT_FLAG_PARTICLES | EFFECT_FLAG_ICON) != 0 {
            return Err(ProtocolError::InvalidEnum);
        }
        custom_effects.push(
            StatusEffectInstance::try_new(
                effect,
                amplifier,
                duration_ticks,
                ef & EFFECT_FLAG_AMBIENT != 0,
                ef & EFFECT_FLAG_PARTICLES != 0,
                ef & EFFECT_FLAG_ICON != 0,
            )
            .map_err(|_| ProtocolError::InvalidRange)?,
        );
    }
    let potion = PotionContents {
        potion,
        custom_color,
        custom_effects,
        custom_name,
    };
    potion.validate().map_err(|_| ProtocolError::InvalidRange)?;
    Ok(potion)
}

fn read_container(
    decoder: &mut ByteDecoder<'_>,
    depth: u8,
) -> Result<BTreeMap<u8, ItemStack>, ProtocolError> {
    if depth >= MAX_CONTAINER_DEPTH {
        return Err(ProtocolError::InvalidRange);
    }
    let count = usize::from(decoder.u8()?);
    if count == 0 || count > MAX_CONTAINER_ENTRIES {
        return Err(ProtocolError::InvalidRange);
    }
    let mut map = BTreeMap::new();
    for _ in 0..count {
        let slot = decoder.u8()?;
        let stack = read_stack(decoder, depth + 1)?;
        if stack.is_empty() || map.insert(slot, stack).is_some() {
            return Err(ProtocolError::InvalidRange);
        }
    }
    Ok(map)
}

fn read_custom(
    decoder: &mut ByteDecoder<'_>,
) -> Result<BTreeMap<ResourceId, ComponentValue>, ProtocolError> {
    let count = usize::from(decoder.u8()?);
    if count == 0 || count > MAX_CUSTOM_COMPONENTS {
        return Err(ProtocolError::InvalidRange);
    }
    let mut map = BTreeMap::new();
    for _ in 0..count {
        let key = read_resource_id(decoder)?;
        let value = match decoder.u8()? {
            VALUE_BOOL => ComponentValue::Bool(decoder.boolean()?),
            VALUE_INT => ComponentValue::Int(i64::from_le_bytes(decoder.bytes::<8>()?)),
            VALUE_TEXT => ComponentValue::Text(read_text_u16(decoder)?),
            VALUE_BYTES => {
                let len = usize::from(decoder.u16()?);
                if len > MAX_CUSTOM_VALUE_BYTES {
                    return Err(ProtocolError::InvalidRange);
                }
                ComponentValue::Bytes(decoder.take(len)?.to_vec().into_boxed_slice())
            }
            _ => return Err(ProtocolError::InvalidEnum),
        };
        value.validate().map_err(|_| ProtocolError::InvalidRange)?;
        if map.insert(key, value).is_some() {
            return Err(ProtocolError::InvalidRange);
        }
    }
    Ok(map)
}

fn read_components(
    decoder: &mut ByteDecoder<'_>,
    depth: u8,
) -> Result<ItemComponents, ProtocolError> {
    let count = decoder.u8()?;
    if count == 0 {
        return Err(ProtocolError::InvalidRange);
    }
    let mut components = ItemComponents::default();
    let mut previous_tag: Option<u8> = None;
    for _ in 0..count {
        let tag = decoder.u8()?;
        if previous_tag.is_some_and(|prev| tag <= prev) {
            return Err(ProtocolError::InvalidRange);
        }
        previous_tag = Some(tag);
        let len = usize::from(decoder.u16()?);
        if len > MAX_ITEM_COMPONENTS_WIRE_BYTES {
            return Err(ProtocolError::Allocation);
        }
        let payload = decoder.take(len)?;
        let mut sub = ByteDecoder::new(payload);
        match tag {
            COMPONENT_TAG_ENCHANTMENTS => components.enchantments = read_levels(&mut sub)?,
            COMPONENT_TAG_STORED_ENCHANTMENTS => {
                components.stored_enchantments = read_levels(&mut sub)?;
            }
            COMPONENT_TAG_CUSTOM_NAME => {
                components.custom_name = Some(
                    ItemCustomName::try_new(read_text_u8(&mut sub)?)
                        .map_err(|_| ProtocolError::InvalidString)?,
                );
            }
            COMPONENT_TAG_REPAIR_COST => {
                let cost = sub.u32()?;
                if cost == 0 {
                    return Err(ProtocolError::InvalidRange);
                }
                components.repair_cost = cost;
            }
            COMPONENT_TAG_POTION_CONTENTS => {
                components.potion_contents = Some(read_potion(&mut sub)?);
            }
            COMPONENT_TAG_CONTAINER => components.container = read_container(&mut sub, depth)?,
            COMPONENT_TAG_TRIM => {
                let material = read_resource_id(&mut sub)?;
                let pattern = read_resource_id(&mut sub)?;
                components.trim = Some(ArmorTrim::new(material, pattern));
            }
            COMPONENT_TAG_DYED_COLOR => {
                components.dyed_color =
                    Some(RgbColor::try_new(sub.u32()?).map_err(|_| ProtocolError::InvalidRange)?);
            }
            COMPONENT_TAG_USE_COOLDOWN => {
                let duration_ticks = sub.u32()?;
                let group = match sub.u8()? {
                    0 => None,
                    1 => Some(read_resource_id(&mut sub)?),
                    _ => return Err(ProtocolError::InvalidEnum),
                };
                components.use_cooldown = Some(
                    UseCooldown::try_new(duration_ticks, group)
                        .map_err(|_| ProtocolError::InvalidRange)?,
                );
            }
            COMPONENT_TAG_CUSTOM => components.custom = read_custom(&mut sub)?,
            _ => return Err(ProtocolError::InvalidEnum),
        }
        sub.done()?;
    }
    components
        .validate_with_depth(depth)
        .map_err(|_| ProtocolError::InvalidRange)?;
    Ok(components)
}
