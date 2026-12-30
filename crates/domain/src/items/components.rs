use std::collections::BTreeMap;
use std::sync::Arc;

use super::ItemStack;
use crate::identity::DomainError;

pub const MAX_RESOURCE_ID_BYTES: usize = 64;
pub const MAX_CUSTOM_NAME_SCALARS: usize = 50;
pub const MAX_CUSTOM_NAME_BYTES: usize = 200;
pub const MAX_ENCHANTMENTS: usize = 32;
pub const MAX_ENCHANTMENT_LEVEL: u8 = 255;
pub const MAX_REPAIR_COST: u32 = i32::MAX as u32;
pub const MAX_POTION_EFFECTS: usize = 16;
pub const MAX_CONTAINER_ENTRIES: usize = 64;
pub const MAX_CONTAINER_DEPTH: u8 = 4;
pub const MAX_CUSTOM_COMPONENTS: usize = 16;
pub const MAX_CUSTOM_VALUE_BYTES: usize = 256;
pub const MAX_COOLDOWN_TICKS: u32 = i32::MAX as u32;
pub const MAX_ACTIVE_COOLDOWNS: usize = 64;

/// High bit set on the serialized `u16` item ID when a TLV component payload follows.
pub const ITEM_HAS_COMPONENTS_BIT: u16 = 0x8000;

pub const COMPONENT_TAG_ENCHANTMENTS: u8 = 1;
pub const COMPONENT_TAG_STORED_ENCHANTMENTS: u8 = 2;
pub const COMPONENT_TAG_CUSTOM_NAME: u8 = 3;
pub const COMPONENT_TAG_REPAIR_COST: u8 = 4;
pub const COMPONENT_TAG_POTION_CONTENTS: u8 = 5;
pub const COMPONENT_TAG_CONTAINER: u8 = 6;
pub const COMPONENT_TAG_TRIM: u8 = 7;
pub const COMPONENT_TAG_DYED_COLOR: u8 = 8;
pub const COMPONENT_TAG_USE_COOLDOWN: u8 = 9;
pub const COMPONENT_TAG_CUSTOM: u8 = 10;

fn is_pinned_control(ch: char) -> bool {
    matches!(ch, '\u{0000}'..='\u{001F}' | '\u{007F}'..='\u{009F}')
}

fn valid_namespace_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
}

fn valid_path_byte(byte: u8) -> bool {
    valid_namespace_byte(byte) || byte == b'/'
}

/// Checked ASCII identifier for enchantments, effects, trims, cooldown groups, and custom keys.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ResourceId(Arc<str>);

impl ResourceId {
    pub fn try_new(raw: impl AsRef<str>) -> Result<Self, DomainError> {
        let text = raw.as_ref();
        if text.is_empty() || text.len() > MAX_RESOURCE_ID_BYTES || !text.is_ascii() {
            return Err(DomainError::InvalidComponents);
        }
        let valid = match text.split_once(':') {
            Some((namespace, path)) => {
                !namespace.is_empty()
                    && !path.is_empty()
                    && !path.contains(':')
                    && namespace.bytes().all(valid_namespace_byte)
                    && path.bytes().all(valid_path_byte)
            }
            None => text.bytes().all(valid_path_byte),
        };
        if !valid {
            return Err(DomainError::InvalidComponents);
        }
        Ok(Self(Arc::from(text)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Packed 24-bit RGB color (`0x00RRGGBB`).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RgbColor(u32);

impl RgbColor {
    pub fn try_new(rgb: u32) -> Result<Self, DomainError> {
        if rgb > 0x00FF_FFFF {
            return Err(DomainError::InvalidComponents);
        }
        Ok(Self(rgb))
    }

    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self(((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    pub const fn red(self) -> u8 {
        ((self.0 >> 16) & 0xFF) as u8
    }

    pub const fn green(self) -> u8 {
        ((self.0 >> 8) & 0xFF) as u8
    }

    pub const fn blue(self) -> u8 {
        (self.0 & 0xFF) as u8
    }
}

/// Checked custom display name (non-empty, `<= 200` bytes, `<= 50` scalars, no controls).
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ItemCustomName(String);

impl ItemCustomName {
    pub fn try_new(text: impl Into<String>) -> Result<Self, DomainError> {
        let text = text.into();
        if text.is_empty() || text.len() > MAX_CUSTOM_NAME_BYTES {
            return Err(DomainError::InvalidComponents);
        }
        let mut scalars = 0usize;
        for ch in text.chars() {
            if is_pinned_control(ch) {
                return Err(DomainError::InvalidComponents);
            }
            scalars += 1;
        }
        if scalars == 0 || scalars > MAX_CUSTOM_NAME_SCALARS {
            return Err(DomainError::InvalidComponents);
        }
        Ok(Self(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct StatusEffectInstance {
    pub effect: ResourceId,
    pub amplifier: u8,
    pub duration_ticks: i32,
    pub ambient: bool,
    pub show_particles: bool,
    pub show_icon: bool,
}

impl StatusEffectInstance {
    pub fn try_new(
        effect: ResourceId,
        amplifier: u8,
        duration_ticks: i32,
        ambient: bool,
        show_particles: bool,
        show_icon: bool,
    ) -> Result<Self, DomainError> {
        if duration_ticks < -1 {
            return Err(DomainError::InvalidComponents);
        }
        Ok(Self {
            effect,
            amplifier,
            duration_ticks,
            ambient,
            show_particles,
            show_icon,
        })
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        if self.duration_ticks < -1 {
            return Err(DomainError::InvalidComponents);
        }
        Ok(())
    }

    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        self.effect.as_str().len()
    }
}

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct PotionContents {
    pub potion: Option<ResourceId>,
    pub custom_color: Option<RgbColor>,
    pub custom_effects: Vec<StatusEffectInstance>,
    pub custom_name: Option<ItemCustomName>,
}

impl PotionContents {
    pub fn is_empty(&self) -> bool {
        self.potion.is_none()
            && self.custom_color.is_none()
            && self.custom_effects.is_empty()
            && self.custom_name.is_none()
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        if self.is_empty() || self.custom_effects.len() > MAX_POTION_EFFECTS {
            return Err(DomainError::InvalidComponents);
        }
        for effect in &self.custom_effects {
            effect.validate()?;
        }
        Ok(())
    }

    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        self.potion.as_ref().map_or(0, |id| id.as_str().len())
            + self.custom_name.as_ref().map_or(0, |n| n.as_str().len())
            + self
                .custom_effects
                .iter()
                .map(|effect| {
                    std::mem::size_of::<StatusEffectInstance>() + effect.heap_bytes_estimate()
                })
                .sum::<usize>()
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ArmorTrim {
    pub material: ResourceId,
    pub pattern: ResourceId,
}

impl ArmorTrim {
    pub fn new(material: ResourceId, pattern: ResourceId) -> Self {
        Self { material, pattern }
    }

    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        self.material.as_str().len() + self.pattern.as_str().len()
    }
}

/// Per-stack cooldown component storing integer ticks for deterministic equality and hashing.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct UseCooldown {
    duration_ticks: u32,
    group: Option<ResourceId>,
}

impl UseCooldown {
    pub fn try_new(duration_ticks: u32, group: Option<ResourceId>) -> Result<Self, DomainError> {
        if duration_ticks == 0 || duration_ticks > MAX_COOLDOWN_TICKS {
            return Err(DomainError::InvalidCooldown);
        }
        Ok(Self {
            duration_ticks,
            group,
        })
    }

    pub fn from_seconds(seconds: f32, group: Option<ResourceId>) -> Result<Self, DomainError> {
        if !seconds.is_finite() || seconds <= 0.0 {
            return Err(DomainError::InvalidCooldown);
        }
        let ticks = (f64::from(seconds) * 20.0).trunc();
        if !ticks.is_finite() || ticks < 1.0 || ticks > f64::from(MAX_COOLDOWN_TICKS) {
            return Err(DomainError::InvalidCooldown);
        }
        Self::try_new(ticks as u32, group)
    }

    pub fn duration_ticks(&self) -> u32 {
        self.duration_ticks
    }

    pub fn group(&self) -> Option<&ResourceId> {
        self.group.as_ref()
    }

    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        self.group.as_ref().map_or(0, |id| id.as_str().len())
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum ComponentValue {
    Bool(bool),
    Int(i64),
    Text(String),
    Bytes(Box<[u8]>),
}

impl ComponentValue {
    pub fn validate(&self) -> Result<(), DomainError> {
        match self {
            Self::Bool(_) | Self::Int(_) => Ok(()),
            Self::Text(text) => {
                if text.len() > MAX_CUSTOM_VALUE_BYTES || text.chars().any(is_pinned_control) {
                    return Err(DomainError::InvalidComponents);
                }
                Ok(())
            }
            Self::Bytes(bytes) => {
                if bytes.len() > MAX_CUSTOM_VALUE_BYTES {
                    return Err(DomainError::InvalidComponents);
                }
                Ok(())
            }
        }
    }

    pub(crate) fn heap_bytes_estimate(&self) -> usize {
        match self {
            Self::Bool(_) | Self::Int(_) => 0,
            Self::Text(text) => text.len(),
            Self::Bytes(bytes) => bytes.len(),
        }
    }
}

/// Optional extensible component payload carried behind `Arc` on `ItemStack`.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct ItemComponents {
    pub enchantments: BTreeMap<ResourceId, u8>,
    pub stored_enchantments: BTreeMap<ResourceId, u8>,
    pub custom_name: Option<ItemCustomName>,
    pub repair_cost: u32,
    pub potion_contents: Option<PotionContents>,
    pub container: BTreeMap<u8, ItemStack>,
    pub trim: Option<ArmorTrim>,
    pub dyed_color: Option<RgbColor>,
    pub use_cooldown: Option<UseCooldown>,
    pub custom: BTreeMap<ResourceId, ComponentValue>,
}

impl ItemComponents {
    pub fn is_empty(&self) -> bool {
        self.enchantments.is_empty()
            && self.stored_enchantments.is_empty()
            && self.custom_name.is_none()
            && self.repair_cost == 0
            && self.potion_contents.is_none()
            && self.container.is_empty()
            && self.trim.is_none()
            && self.dyed_color.is_none()
            && self.use_cooldown.is_none()
            && self.custom.is_empty()
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        self.validate_with_depth(0)
    }

    pub fn validate_with_depth(&self, depth: u8) -> Result<(), DomainError> {
        if self.enchantments.len() > MAX_ENCHANTMENTS
            || self.enchantments.values().any(|&level| level == 0)
        {
            return Err(DomainError::InvalidComponents);
        }
        if self.stored_enchantments.len() > MAX_ENCHANTMENTS
            || self.stored_enchantments.values().any(|&level| level == 0)
        {
            return Err(DomainError::InvalidComponents);
        }
        if self.repair_cost > MAX_REPAIR_COST {
            return Err(DomainError::InvalidComponents);
        }
        if let Some(potion) = &self.potion_contents {
            potion.validate()?;
        }
        if !self.container.is_empty() {
            if depth >= MAX_CONTAINER_DEPTH || self.container.len() > MAX_CONTAINER_ENTRIES {
                return Err(DomainError::InvalidComponents);
            }
            for stack in self.container.values() {
                if stack.is_empty() {
                    return Err(DomainError::InvalidComponents);
                }
                if let Some(nested) = stack.components() {
                    nested.validate_with_depth(depth + 1)?;
                }
            }
        }
        if self.custom.len() > MAX_CUSTOM_COMPONENTS {
            return Err(DomainError::InvalidComponents);
        }
        for value in self.custom.values() {
            value.validate()?;
        }
        Ok(())
    }

    pub fn with_enchantment(mut self, id: ResourceId, level: u8) -> Self {
        self.enchantments.insert(id, level);
        self
    }

    pub fn with_stored_enchantment(mut self, id: ResourceId, level: u8) -> Self {
        self.stored_enchantments.insert(id, level);
        self
    }

    pub fn with_custom_name(mut self, name: ItemCustomName) -> Self {
        self.custom_name = Some(name);
        self
    }

    pub fn with_repair_cost(mut self, repair_cost: u32) -> Self {
        self.repair_cost = repair_cost;
        self
    }

    pub fn with_potion_contents(mut self, potion: PotionContents) -> Self {
        self.potion_contents = Some(potion);
        self
    }

    pub fn with_container_slot(mut self, slot: u8, stack: ItemStack) -> Self {
        self.container.insert(slot, stack);
        self
    }

    pub fn with_trim(mut self, trim: ArmorTrim) -> Self {
        self.trim = Some(trim);
        self
    }

    pub fn with_dyed_color(mut self, color: RgbColor) -> Self {
        self.dyed_color = Some(color);
        self
    }

    pub fn with_use_cooldown(mut self, cooldown: UseCooldown) -> Self {
        self.use_cooldown = Some(cooldown);
        self
    }

    pub fn with_custom(mut self, key: ResourceId, value: ComponentValue) -> Self {
        self.custom.insert(key, value);
        self
    }

    pub fn heap_bytes_estimate(&self) -> usize {
        let mut total = std::mem::size_of::<Self>();
        for (id, _) in &self.enchantments {
            total += id.as_str().len() + std::mem::size_of::<(ResourceId, u8)>();
        }
        for (id, _) in &self.stored_enchantments {
            total += id.as_str().len() + std::mem::size_of::<(ResourceId, u8)>();
        }
        if let Some(name) = &self.custom_name {
            total += name.as_str().len();
        }
        if let Some(potion) = &self.potion_contents {
            total += potion.heap_bytes_estimate();
        }
        for stack in self.container.values() {
            total += std::mem::size_of::<(u8, ItemStack)>() + stack.heap_bytes_estimate();
        }
        if let Some(trim) = &self.trim {
            total += trim.heap_bytes_estimate();
        }
        if let Some(cooldown) = &self.use_cooldown {
            total += cooldown.heap_bytes_estimate();
        }
        for (key, value) in &self.custom {
            total += key.as_str().len()
                + std::mem::size_of::<(ResourceId, ComponentValue)>()
                + value.heap_bytes_estimate();
        }
        total
    }
}
