use std::collections::BTreeMap;

use domain::items::{
    COMPONENT_TAG_CONTAINER, COMPONENT_TAG_CUSTOM, COMPONENT_TAG_CUSTOM_NAME,
    COMPONENT_TAG_DYED_COLOR, COMPONENT_TAG_ENCHANTMENTS, COMPONENT_TAG_POTION_CONTENTS,
    COMPONENT_TAG_REPAIR_COST, COMPONENT_TAG_STORED_ENCHANTMENTS, COMPONENT_TAG_TRIM,
    COMPONENT_TAG_USE_COOLDOWN, ComponentValue, ITEM_HAS_COMPONENTS_BIT, ItemComponents,
    MAX_CONTAINER_DEPTH, PotionContents, ResourceId,
};

use super::{ItemStack, MAX_ITEM_COMPONENTS_WIRE_BYTES};
use crate::bytes::SliceWriter;
use crate::error::ProtocolError;

mod decode;
pub(super) use decode::read_stack;

const VALUE_BOOL: u8 = 0;
const VALUE_INT: u8 = 1;
const VALUE_TEXT: u8 = 2;
const VALUE_BYTES: u8 = 3;

const POTION_FLAG_ID: u8 = 1 << 0;
const POTION_FLAG_COLOR: u8 = 1 << 1;
const POTION_FLAG_NAME: u8 = 1 << 2;

const EFFECT_FLAG_AMBIENT: u8 = 1 << 0;
const EFFECT_FLAG_PARTICLES: u8 = 1 << 1;
const EFFECT_FLAG_ICON: u8 = 1 << 2;

trait WireOut {
    fn u8(&mut self, value: u8);
    fn u16(&mut self, value: u16);
    fn u32(&mut self, value: u32);
    fn bytes(&mut self, value: &[u8]);
}

impl WireOut for SliceWriter<'_> {
    fn u8(&mut self, value: u8) {
        SliceWriter::u8(self, value);
    }
    fn u16(&mut self, value: u16) {
        SliceWriter::u16(self, value);
    }
    fn u32(&mut self, value: u32) {
        SliceWriter::u32(self, value);
    }
    fn bytes(&mut self, value: &[u8]) {
        SliceWriter::bytes(self, value);
    }
}

struct LenCounter(usize);

impl WireOut for LenCounter {
    fn u8(&mut self, _: u8) {
        self.0 = self.0.saturating_add(1);
    }
    fn u16(&mut self, _: u16) {
        self.0 = self.0.saturating_add(2);
    }
    fn u32(&mut self, _: u32) {
        self.0 = self.0.saturating_add(4);
    }
    fn bytes(&mut self, value: &[u8]) {
        self.0 = self.0.saturating_add(value.len());
    }
}

pub(super) fn encoded_len(components: &ItemComponents) -> Result<usize, ProtocolError> {
    components
        .validate()
        .map_err(|_| ProtocolError::InvalidRange)?;
    let mut counter = LenCounter(0);
    write_components(&mut counter, components, 0);
    if counter.0 > MAX_ITEM_COMPONENTS_WIRE_BYTES {
        return Err(ProtocolError::Allocation);
    }
    Ok(counter.0)
}

pub(super) fn write_stack(stack: &ItemStack, out: &mut SliceWriter<'_>, depth: u8) {
    write_stack_out(stack, out, depth);
}

fn write_stack_out<W: WireOut>(stack: &ItemStack, out: &mut W, depth: u8) {
    let data = stack.components().filter(|c| !c.is_empty());
    let item = if data.is_some() {
        stack.item() | ITEM_HAS_COMPONENTS_BIT
    } else {
        stack.item()
    };
    out.u16(item);
    out.u8(stack.count());
    out.u16(stack.durability());
    if let Some(c) = data {
        write_components(out, c, depth);
    }
}

fn write_resource_id<W: WireOut>(out: &mut W, id: &ResourceId) {
    let raw = id.as_str().as_bytes();
    out.u8(raw.len() as u8);
    out.bytes(raw);
}

fn write_text_u8<W: WireOut>(out: &mut W, text: &str) {
    let raw = text.as_bytes();
    out.u8(raw.len() as u8);
    out.bytes(raw);
}

fn write_text_u16<W: WireOut>(out: &mut W, text: &str) {
    let raw = text.as_bytes();
    out.u16(raw.len() as u16);
    out.bytes(raw);
}

fn payload_len_of(write: impl FnOnce(&mut LenCounter)) -> u16 {
    let mut counter = LenCounter(0);
    write(&mut counter);
    counter.0.min(usize::from(u16::MAX)) as u16
}

fn write_tlv<W: WireOut>(out: &mut W, tag: u8, len: u16, write: impl FnOnce(&mut W)) {
    out.u8(tag);
    out.u16(len);
    write(out);
}

fn write_levels<W: WireOut>(out: &mut W, levels: &BTreeMap<ResourceId, u8>) {
    out.u8(levels.len() as u8);
    for (id, &level) in levels {
        write_resource_id(out, id);
        out.u8(level);
    }
}

fn write_potion<W: WireOut>(out: &mut W, potion: &PotionContents) {
    let mut flags = 0u8;
    if potion.potion.is_some() {
        flags |= POTION_FLAG_ID;
    }
    if potion.custom_color.is_some() {
        flags |= POTION_FLAG_COLOR;
    }
    if potion.custom_name.is_some() {
        flags |= POTION_FLAG_NAME;
    }
    out.u8(flags);
    if let Some(id) = &potion.potion {
        write_resource_id(out, id);
    }
    if let Some(color) = potion.custom_color {
        out.u32(color.get());
    }
    if let Some(name) = &potion.custom_name {
        write_text_u8(out, name.as_str());
    }
    out.u8(potion.custom_effects.len() as u8);
    for effect in &potion.custom_effects {
        write_resource_id(out, &effect.effect);
        out.u8(effect.amplifier);
        out.u32(effect.duration_ticks as u32);
        let mut ef = 0u8;
        if effect.ambient {
            ef |= EFFECT_FLAG_AMBIENT;
        }
        if effect.show_particles {
            ef |= EFFECT_FLAG_PARTICLES;
        }
        if effect.show_icon {
            ef |= EFFECT_FLAG_ICON;
        }
        out.u8(ef);
    }
}

fn write_container<W: WireOut>(out: &mut W, container: &BTreeMap<u8, ItemStack>, depth: u8) {
    debug_assert!(depth < MAX_CONTAINER_DEPTH);
    out.u8(container.len() as u8);
    for (&slot, stack) in container {
        out.u8(slot);
        write_stack_out(stack, out, depth + 1);
    }
}

fn write_custom<W: WireOut>(out: &mut W, custom: &BTreeMap<ResourceId, ComponentValue>) {
    out.u8(custom.len() as u8);
    for (key, value) in custom {
        write_resource_id(out, key);
        match value {
            ComponentValue::Bool(flag) => {
                out.u8(VALUE_BOOL);
                out.u8(u8::from(*flag));
            }
            ComponentValue::Int(num) => {
                out.u8(VALUE_INT);
                out.bytes(&num.to_le_bytes());
            }
            ComponentValue::Text(text) => {
                out.u8(VALUE_TEXT);
                write_text_u16(out, text);
            }
            ComponentValue::Bytes(raw) => {
                out.u8(VALUE_BYTES);
                out.u16(raw.len() as u16);
                out.bytes(raw);
            }
        }
    }
}

fn write_components<W: WireOut>(out: &mut W, c: &ItemComponents, depth: u8) {
    let count = u8::from(!c.enchantments.is_empty())
        + u8::from(!c.stored_enchantments.is_empty())
        + u8::from(c.custom_name.is_some())
        + u8::from(c.repair_cost != 0)
        + u8::from(c.potion_contents.is_some())
        + u8::from(!c.container.is_empty())
        + u8::from(c.trim.is_some())
        + u8::from(c.dyed_color.is_some())
        + u8::from(c.use_cooldown.is_some())
        + u8::from(!c.custom.is_empty());
    out.u8(count);
    if !c.enchantments.is_empty() {
        let len = payload_len_of(|n| write_levels(n, &c.enchantments));
        write_tlv(out, COMPONENT_TAG_ENCHANTMENTS, len, |w| {
            write_levels(w, &c.enchantments)
        });
    }
    if !c.stored_enchantments.is_empty() {
        let len = payload_len_of(|n| write_levels(n, &c.stored_enchantments));
        write_tlv(out, COMPONENT_TAG_STORED_ENCHANTMENTS, len, |w| {
            write_levels(w, &c.stored_enchantments)
        });
    }
    if let Some(name) = &c.custom_name {
        let len = payload_len_of(|n| write_text_u8(n, name.as_str()));
        write_tlv(out, COMPONENT_TAG_CUSTOM_NAME, len, |w| {
            write_text_u8(w, name.as_str())
        });
    }
    if c.repair_cost != 0 {
        write_tlv(out, COMPONENT_TAG_REPAIR_COST, 4, |w| w.u32(c.repair_cost));
    }
    if let Some(potion) = &c.potion_contents {
        let len = payload_len_of(|n| write_potion(n, potion));
        write_tlv(out, COMPONENT_TAG_POTION_CONTENTS, len, |w| {
            write_potion(w, potion)
        });
    }
    if !c.container.is_empty() {
        let len = payload_len_of(|n| write_container(n, &c.container, depth));
        write_tlv(out, COMPONENT_TAG_CONTAINER, len, |w| {
            write_container(w, &c.container, depth)
        });
    }
    if let Some(trim) = &c.trim {
        let len = payload_len_of(|n| {
            write_resource_id(n, &trim.material);
            write_resource_id(n, &trim.pattern);
        });
        write_tlv(out, COMPONENT_TAG_TRIM, len, |w| {
            write_resource_id(w, &trim.material);
            write_resource_id(w, &trim.pattern);
        });
    }
    if let Some(color) = c.dyed_color {
        write_tlv(out, COMPONENT_TAG_DYED_COLOR, 4, |w| w.u32(color.get()));
    }
    if let Some(cooldown) = &c.use_cooldown {
        let len = payload_len_of(|n| {
            n.u32(cooldown.duration_ticks());
            n.u8(u8::from(cooldown.group().is_some()));
            if let Some(group) = cooldown.group() {
                write_resource_id(n, group);
            }
        });
        write_tlv(out, COMPONENT_TAG_USE_COOLDOWN, len, |w| {
            w.u32(cooldown.duration_ticks());
            w.u8(u8::from(cooldown.group().is_some()));
            if let Some(group) = cooldown.group() {
                write_resource_id(w, group);
            }
        });
    }
    if !c.custom.is_empty() {
        let len = payload_len_of(|n| write_custom(n, &c.custom));
        write_tlv(out, COMPONENT_TAG_CUSTOM, len, |w| {
            write_custom(w, &c.custom)
        });
    }
}
