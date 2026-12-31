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
    ByteReader, EFFECT_FLAG_AMBIENT, EFFECT_FLAG_ICON, EFFECT_FLAG_PARTICLES, ItemStack,
    MAX_STACK_COMPONENTS_BYTES, POTION_FLAG_COLOR, POTION_FLAG_ID, POTION_FLAG_NAME, VALUE_BOOL,
    VALUE_BYTES, VALUE_INT, VALUE_TEXT,
};

pub(crate) fn decode_stack(reader: &mut ByteReader<'_>) -> Result<ItemStack, String> {
    decode_stack_at_depth(reader, 0)
}

fn decode_stack_at_depth(reader: &mut ByteReader<'_>, depth: u8) -> Result<ItemStack, String> {
    let raw_item = reader.u16()?;
    let has_components = raw_item & ITEM_HAS_COMPONENTS_BIT != 0;
    let item = raw_item & !ITEM_HAS_COMPONENTS_BIT;
    let count = reader.u8()?;
    let durability = reader.u16()?;
    if !has_components {
        return Ok(ItemStack::plain(item, count, durability));
    }
    if item == ITEM_NONE || item >= ITEM_ID_MAX {
        return Err(format!("component stack has invalid item {item}"));
    }
    let start_remaining = reader.remaining();
    let components = decode_components(reader, depth)?;
    let consumed = start_remaining - reader.remaining();
    if consumed > MAX_STACK_COMPONENTS_BYTES {
        return Err(format!(
            "component payload {consumed} exceeds limit {MAX_STACK_COMPONENTS_BYTES}"
        ));
    }
    let stack = ItemStack::with_components(item, count, durability, Some(Arc::new(components)));
    if !stack.is_valid() {
        return Err("decoded component stack is not valid".to_owned());
    }
    Ok(stack)
}

fn read_resource_id(reader: &mut ByteReader<'_>) -> Result<ResourceId, String> {
    let len = usize::from(reader.u8()?);
    let raw = reader.take_bytes(len)?;
    let text = std::str::from_utf8(raw).map_err(|_| "resource id is not UTF-8".to_owned())?;
    ResourceId::try_new(text).map_err(|_| "invalid resource id".to_owned())
}

fn read_text_u8(reader: &mut ByteReader<'_>) -> Result<String, String> {
    let len = usize::from(reader.u8()?);
    let raw = reader.take_bytes(len)?;
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| "component text is not UTF-8".to_owned())
}

fn read_text_u16(reader: &mut ByteReader<'_>) -> Result<String, String> {
    let len = usize::from(reader.u16()?);
    if len > MAX_CUSTOM_VALUE_BYTES {
        return Err("custom text exceeds limit".to_owned());
    }
    let raw = reader.take_bytes(len)?;
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| "custom text is not UTF-8".to_owned())
}

fn decode_levels(reader: &mut ByteReader<'_>) -> Result<BTreeMap<ResourceId, u8>, String> {
    let count = usize::from(reader.u8()?);
    if count == 0 || count > MAX_ENCHANTMENTS {
        return Err(format!("invalid enchantment count {count}"));
    }
    let mut map = BTreeMap::new();
    for _ in 0..count {
        let id = read_resource_id(reader)?;
        let level = reader.u8()?;
        if level == 0 || map.insert(id, level).is_some() {
            return Err("invalid or duplicate enchantment entry".to_owned());
        }
    }
    Ok(map)
}

fn decode_potion(reader: &mut ByteReader<'_>) -> Result<PotionContents, String> {
    let flags = reader.u8()?;
    if flags & !(POTION_FLAG_ID | POTION_FLAG_COLOR | POTION_FLAG_NAME) != 0 {
        return Err(format!("invalid potion flags {flags:#x}"));
    }
    let potion = if flags & POTION_FLAG_ID != 0 {
        Some(read_resource_id(reader)?)
    } else {
        None
    };
    let custom_color = if flags & POTION_FLAG_COLOR != 0 {
        Some(RgbColor::try_new(reader.u32()?).map_err(|_| "invalid potion color".to_owned())?)
    } else {
        None
    };
    let custom_name = if flags & POTION_FLAG_NAME != 0 {
        Some(
            ItemCustomName::try_new(read_text_u8(reader)?)
                .map_err(|_| "invalid potion custom name".to_owned())?,
        )
    } else {
        None
    };
    let count = usize::from(reader.u8()?);
    if count > MAX_POTION_EFFECTS {
        return Err(format!("potion effect count {count} exceeds limit"));
    }
    let mut custom_effects = Vec::with_capacity(count);
    for _ in 0..count {
        let effect = read_resource_id(reader)?;
        let amplifier = reader.u8()?;
        let duration_ticks = reader.u32()? as i32;
        let ef = reader.u8()?;
        if ef & !(EFFECT_FLAG_AMBIENT | EFFECT_FLAG_PARTICLES | EFFECT_FLAG_ICON) != 0 {
            return Err(format!("invalid status effect flags {ef:#x}"));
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
            .map_err(|_| "invalid status effect".to_owned())?,
        );
    }
    let result = PotionContents {
        potion,
        custom_color,
        custom_effects,
        custom_name,
    };
    result
        .validate()
        .map_err(|_| "invalid potion contents".to_owned())?;
    Ok(result)
}

fn decode_container(
    reader: &mut ByteReader<'_>,
    depth: u8,
) -> Result<BTreeMap<u8, domain::ItemStack>, String> {
    if depth >= MAX_CONTAINER_DEPTH {
        return Err("item container exceeds nesting limit".to_owned());
    }
    let count = usize::from(reader.u8()?);
    if count == 0 || count > MAX_CONTAINER_ENTRIES {
        return Err(format!("invalid container entry count {count}"));
    }
    let mut map = BTreeMap::new();
    for _ in 0..count {
        let slot = reader.u8()?;
        let raw = decode_stack_at_depth(reader, depth + 1)?;
        let checked = domain::ItemStack::try_new_with_components(
            raw.item,
            raw.count,
            raw.durability,
            raw.components,
        )
        .map_err(|_| "invalid nested container item".to_owned())?;
        if checked.is_empty() || map.insert(slot, checked).is_some() {
            return Err("empty or duplicate container slot".to_owned());
        }
    }
    Ok(map)
}

fn decode_custom(
    reader: &mut ByteReader<'_>,
) -> Result<BTreeMap<ResourceId, ComponentValue>, String> {
    let count = usize::from(reader.u8()?);
    if count == 0 || count > MAX_CUSTOM_COMPONENTS {
        return Err(format!("invalid custom component count {count}"));
    }
    let mut map = BTreeMap::new();
    for _ in 0..count {
        let key = read_resource_id(reader)?;
        let value = match reader.u8()? {
            VALUE_BOOL => match reader.u8()? {
                0 => ComponentValue::Bool(false),
                1 => ComponentValue::Bool(true),
                other => return Err(format!("invalid custom bool {other}")),
            },
            VALUE_INT => ComponentValue::Int(i64::from_le_bytes(reader.array::<8>()?)),
            VALUE_TEXT => ComponentValue::Text(read_text_u16(reader)?),
            VALUE_BYTES => {
                let len = usize::from(reader.u16()?);
                if len > MAX_CUSTOM_VALUE_BYTES {
                    return Err("custom bytes exceed limit".to_owned());
                }
                ComponentValue::Bytes(reader.take_bytes(len)?.to_vec().into_boxed_slice())
            }
            kind => return Err(format!("unknown custom value kind {kind}")),
        };
        value
            .validate()
            .map_err(|_| "invalid custom component value".to_owned())?;
        if map.insert(key, value).is_some() {
            return Err("duplicate custom component key".to_owned());
        }
    }
    Ok(map)
}

fn decode_components(reader: &mut ByteReader<'_>, depth: u8) -> Result<ItemComponents, String> {
    let count = reader.u8()?;
    if count == 0 {
        return Err("empty component section with presence bit set".to_owned());
    }
    let mut components = ItemComponents::default();
    let mut previous_tag: Option<u8> = None;
    for _ in 0..count {
        let tag = reader.u8()?;
        if previous_tag.is_some_and(|prev| tag <= prev) {
            return Err("component tags are not strictly sorted".to_owned());
        }
        previous_tag = Some(tag);
        let len = usize::from(reader.u16()?);
        let payload = reader.take_bytes(len)?;
        let mut sub = ByteReader::new(payload);
        match tag {
            COMPONENT_TAG_ENCHANTMENTS => components.enchantments = decode_levels(&mut sub)?,
            COMPONENT_TAG_STORED_ENCHANTMENTS => {
                components.stored_enchantments = decode_levels(&mut sub)?;
            }
            COMPONENT_TAG_CUSTOM_NAME => {
                components.custom_name = Some(
                    ItemCustomName::try_new(read_text_u8(&mut sub)?)
                        .map_err(|_| "invalid item custom name".to_owned())?,
                );
            }
            COMPONENT_TAG_REPAIR_COST => {
                let cost = sub.u32()?;
                if cost == 0 {
                    return Err("zero repair cost must be omitted".to_owned());
                }
                components.repair_cost = cost;
            }
            COMPONENT_TAG_POTION_CONTENTS => {
                components.potion_contents = Some(decode_potion(&mut sub)?);
            }
            COMPONENT_TAG_CONTAINER => components.container = decode_container(&mut sub, depth)?,
            COMPONENT_TAG_TRIM => {
                let material = read_resource_id(&mut sub)?;
                let pattern = read_resource_id(&mut sub)?;
                components.trim = Some(ArmorTrim::new(material, pattern));
            }
            COMPONENT_TAG_DYED_COLOR => {
                components.dyed_color = Some(
                    RgbColor::try_new(sub.u32()?).map_err(|_| "invalid dyed color".to_owned())?,
                );
            }
            COMPONENT_TAG_USE_COOLDOWN => {
                let duration_ticks = sub.u32()?;
                let group = match sub.u8()? {
                    0 => None,
                    1 => Some(read_resource_id(&mut sub)?),
                    other => return Err(format!("invalid cooldown group flag {other}")),
                };
                components.use_cooldown = Some(
                    UseCooldown::try_new(duration_ticks, group)
                        .map_err(|_| "invalid use cooldown".to_owned())?,
                );
            }
            COMPONENT_TAG_CUSTOM => components.custom = decode_custom(&mut sub)?,
            other => return Err(format!("unknown component tag {other}")),
        }
        if sub.remaining() != 0 {
            return Err(format!("trailing bytes in component tag {tag}"));
        }
    }
    components
        .validate_with_depth(depth)
        .map_err(|_| "invalid item components".to_owned())?;
    Ok(components)
}
