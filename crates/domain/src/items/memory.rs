use std::mem::{align_of, size_of};

use super::components::{
    ArmorTrim, ComponentValue, ItemComponents, ItemCustomName, PotionContents, ResourceId,
    StatusEffectInstance, UseCooldown,
};
use super::stack::ItemStack;

const fn align_up(size: usize, align: usize) -> usize {
    (size + align - 1) & !(align - 1)
}

const fn arc_alloc_bytes(payload_size: usize, payload_align: usize) -> usize {
    let ptr = size_of::<usize>();
    let align = if payload_align > ptr {
        payload_align
    } else {
        ptr
    };
    align_up(2 * ptr + payload_size, align)
}

// Conservative upper bound for Rust's std BTreeMap (B = 6, capacity 11, min 5 keys per non-root node).
fn btree_map_heap_bytes<K, V>(len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let ptr = size_of::<usize>();
    let node_align = align_of::<usize>()
        .max(align_of::<K>())
        .max(align_of::<V>());
    let leaf_bytes = align_up(
        2 * ptr + 11 * size_of::<K>() + align_of::<K>() + 11 * size_of::<V>() + align_of::<V>(),
        node_align,
    );
    let internal_bytes = align_up(leaf_bytes + 12 * ptr, node_align);
    if len <= 10 {
        leaf_bytes
    } else {
        (1 + len / 5) * leaf_bytes + (1 + len / 25) * internal_bytes
    }
}

impl ResourceId {
    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        arc_alloc_bytes(self.as_str().len(), align_of::<usize>())
    }
}

impl ItemCustomName {
    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        self.capacity()
    }
}

impl StatusEffectInstance {
    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        self.effect.heap_bytes_estimate()
    }
}

impl PotionContents {
    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        self.potion
            .as_ref()
            .map_or(0, ResourceId::heap_bytes_estimate)
            + self
                .custom_name
                .as_ref()
                .map_or(0, ItemCustomName::heap_bytes_estimate)
            + self.custom_effects.capacity() * size_of::<StatusEffectInstance>()
            + self
                .custom_effects
                .iter()
                .map(StatusEffectInstance::heap_bytes_estimate)
                .sum::<usize>()
    }
}

impl ArmorTrim {
    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        self.material.heap_bytes_estimate() + self.pattern.heap_bytes_estimate()
    }
}

impl UseCooldown {
    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        self.group().map_or(0, ResourceId::heap_bytes_estimate)
    }
}

impl ComponentValue {
    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        match self {
            Self::Bool(_) | Self::Int(_) => 0,
            Self::Text(text) => text.capacity(),
            Self::Bytes(bytes) => bytes.len(),
        }
    }
}

impl ItemComponents {
    /// Conservative heap estimate including this `Arc<ItemComponents>` header, `BTreeMap` nodes,
    /// `ResourceId` allocations, and backing capacities of strings, vectors, and nested stacks.
    pub fn heap_bytes_estimate(&self) -> usize {
        let mut total = arc_alloc_bytes(size_of::<Self>(), align_of::<Self>());
        total += btree_map_heap_bytes::<ResourceId, u8>(self.enchantments.len());
        for id in self.enchantments.keys() {
            total += id.heap_bytes_estimate();
        }
        total += btree_map_heap_bytes::<ResourceId, u8>(self.stored_enchantments.len());
        for id in self.stored_enchantments.keys() {
            total += id.heap_bytes_estimate();
        }
        if let Some(name) = &self.custom_name {
            total += name.heap_bytes_estimate();
        }
        if let Some(potion) = &self.potion_contents {
            total += potion.heap_bytes_estimate();
        }
        total += btree_map_heap_bytes::<u8, ItemStack>(self.container.len());
        for stack in self.container.values() {
            total += stack.heap_bytes_estimate();
        }
        if let Some(trim) = &self.trim {
            total += trim.heap_bytes_estimate();
        }
        if let Some(cooldown) = &self.use_cooldown {
            total += cooldown.heap_bytes_estimate();
        }
        total += btree_map_heap_bytes::<ResourceId, ComponentValue>(self.custom.len());
        for (key, value) in &self.custom {
            total += key.heap_bytes_estimate() + value.heap_bytes_estimate();
        }
        total
    }
}
