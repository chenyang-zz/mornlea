use super::catalog::{
    ITEM_BOW, ITEM_BROKEN_BOW, ITEM_BROKEN_DIAMOND_AXE, ITEM_BROKEN_DIAMOND_HOE,
    ITEM_BROKEN_DIAMOND_PICKAXE, ITEM_BROKEN_DIAMOND_SHOVEL, ITEM_BROKEN_DIAMOND_SWORD,
    ITEM_BROKEN_GOLDEN_AXE, ITEM_BROKEN_GOLDEN_HOE, ITEM_BROKEN_GOLDEN_PICKAXE,
    ITEM_BROKEN_GOLDEN_SHOVEL, ITEM_BROKEN_GOLDEN_SWORD, ITEM_BROKEN_IRON_AXE,
    ITEM_BROKEN_IRON_HOE, ITEM_BROKEN_IRON_PICKAXE, ITEM_BROKEN_IRON_SHOVEL,
    ITEM_BROKEN_IRON_SWORD, ITEM_BROKEN_SHEARS, ITEM_BROKEN_STONE_AXE, ITEM_BROKEN_STONE_HOE,
    ITEM_BROKEN_STONE_PICKAXE, ITEM_BROKEN_STONE_SHOVEL, ITEM_BROKEN_STONE_SWORD,
    ITEM_BROKEN_WOODEN_AXE, ITEM_BROKEN_WOODEN_HOE, ITEM_BROKEN_WOODEN_PICKAXE,
    ITEM_BROKEN_WOODEN_SHOVEL, ITEM_BROKEN_WOODEN_SWORD, ITEM_CHAINMAIL_BOOTS,
    ITEM_CHAINMAIL_CHESTPLATE, ITEM_CHAINMAIL_HELMET, ITEM_CHAINMAIL_LEGGINGS, ITEM_DIAMOND_AXE,
    ITEM_DIAMOND_BOOTS, ITEM_DIAMOND_CHESTPLATE, ITEM_DIAMOND_HELMET, ITEM_DIAMOND_HOE,
    ITEM_DIAMOND_LEGGINGS, ITEM_DIAMOND_PICKAXE, ITEM_DIAMOND_SHOVEL, ITEM_DIAMOND_SWORD,
    ITEM_EMPTY_BUCKET, ITEM_FLINT_AND_STEEL, ITEM_GOLDEN_AXE, ITEM_GOLDEN_BOOTS,
    ITEM_GOLDEN_CHESTPLATE, ITEM_GOLDEN_HELMET, ITEM_GOLDEN_HOE, ITEM_GOLDEN_LEGGINGS,
    ITEM_GOLDEN_PICKAXE, ITEM_GOLDEN_SHOVEL, ITEM_GOLDEN_SWORD, ITEM_IRON_AXE, ITEM_IRON_BOOTS,
    ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET, ITEM_IRON_HOE, ITEM_IRON_LEGGINGS, ITEM_IRON_PICKAXE,
    ITEM_IRON_SHOVEL, ITEM_IRON_SWORD, ITEM_LAVA_BUCKET, ITEM_LEATHER_BOOTS,
    ITEM_LEATHER_CHESTPLATE, ITEM_LEATHER_HELMET, ITEM_LEATHER_LEGGINGS, ITEM_MILK_BUCKET,
    ITEM_SHEARS, ITEM_SHIELD, ITEM_STONE_AXE, ITEM_STONE_HOE, ITEM_STONE_PICKAXE,
    ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_WATER_BUCKET, ITEM_WOODEN_AXE, ITEM_WOODEN_HOE,
    ITEM_WOODEN_PICKAXE, ITEM_WOODEN_SHOVEL, ITEM_WOODEN_SWORD,
};

pub const SHIELD_RAISE_DELAY_TICKS: u8 = 5;
pub const SHIELD_DISABLE_TICKS: u32 = 100;
pub const SHIELD_WEAR_THRESHOLD: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmorSpec {
    pub slot: usize,
    pub defense: u8,
    pub toughness: f32,
    pub durability: u16,
}

const fn armor(slot: usize, defense: u8, toughness: f32, durability: u16) -> ArmorSpec {
    ArmorSpec {
        slot,
        defense,
        toughness,
        durability,
    }
}

pub const fn armor_spec(item: u16) -> Option<ArmorSpec> {
    match item {
        ITEM_LEATHER_HELMET => Some(armor(0, 1, 0.0, 55)),
        ITEM_LEATHER_CHESTPLATE => Some(armor(1, 3, 0.0, 80)),
        ITEM_LEATHER_LEGGINGS => Some(armor(2, 2, 0.0, 75)),
        ITEM_LEATHER_BOOTS => Some(armor(3, 1, 0.0, 65)),
        ITEM_CHAINMAIL_HELMET => Some(armor(0, 2, 0.0, 165)),
        ITEM_CHAINMAIL_CHESTPLATE => Some(armor(1, 5, 0.0, 240)),
        ITEM_CHAINMAIL_LEGGINGS => Some(armor(2, 4, 0.0, 225)),
        ITEM_CHAINMAIL_BOOTS => Some(armor(3, 1, 0.0, 195)),
        ITEM_IRON_HELMET => Some(armor(0, 2, 0.0, 165)),
        ITEM_IRON_CHESTPLATE => Some(armor(1, 6, 0.0, 240)),
        ITEM_IRON_LEGGINGS => Some(armor(2, 5, 0.0, 225)),
        ITEM_IRON_BOOTS => Some(armor(3, 2, 0.0, 195)),
        ITEM_GOLDEN_HELMET => Some(armor(0, 2, 0.0, 77)),
        ITEM_GOLDEN_CHESTPLATE => Some(armor(1, 5, 0.0, 112)),
        ITEM_GOLDEN_LEGGINGS => Some(armor(2, 3, 0.0, 105)),
        ITEM_GOLDEN_BOOTS => Some(armor(3, 1, 0.0, 91)),
        ITEM_DIAMOND_HELMET => Some(armor(0, 3, 2.0, 363)),
        ITEM_DIAMOND_CHESTPLATE => Some(armor(1, 8, 2.0, 528)),
        ITEM_DIAMOND_LEGGINGS => Some(armor(2, 6, 2.0, 495)),
        ITEM_DIAMOND_BOOTS => Some(armor(3, 3, 2.0, 429)),
        _ => None,
    }
}

/// Returns the broken replacement item when a tool, weapon, or bow exhausts durability.
/// Armor, flint and steel, and shields break directly to empty instead.
pub const fn broken_item_form(item: u16) -> Option<u16> {
    match item {
        ITEM_WOODEN_SWORD => Some(ITEM_BROKEN_WOODEN_SWORD),
        ITEM_WOODEN_PICKAXE => Some(ITEM_BROKEN_WOODEN_PICKAXE),
        ITEM_WOODEN_SHOVEL => Some(ITEM_BROKEN_WOODEN_SHOVEL),
        ITEM_WOODEN_AXE => Some(ITEM_BROKEN_WOODEN_AXE),
        ITEM_WOODEN_HOE => Some(ITEM_BROKEN_WOODEN_HOE),
        ITEM_STONE_SWORD => Some(ITEM_BROKEN_STONE_SWORD),
        ITEM_STONE_PICKAXE => Some(ITEM_BROKEN_STONE_PICKAXE),
        ITEM_STONE_SHOVEL => Some(ITEM_BROKEN_STONE_SHOVEL),
        ITEM_STONE_AXE => Some(ITEM_BROKEN_STONE_AXE),
        ITEM_STONE_HOE => Some(ITEM_BROKEN_STONE_HOE),
        ITEM_IRON_SWORD => Some(ITEM_BROKEN_IRON_SWORD),
        ITEM_IRON_PICKAXE => Some(ITEM_BROKEN_IRON_PICKAXE),
        ITEM_IRON_SHOVEL => Some(ITEM_BROKEN_IRON_SHOVEL),
        ITEM_IRON_AXE => Some(ITEM_BROKEN_IRON_AXE),
        ITEM_IRON_HOE => Some(ITEM_BROKEN_IRON_HOE),
        ITEM_GOLDEN_SWORD => Some(ITEM_BROKEN_GOLDEN_SWORD),
        ITEM_GOLDEN_PICKAXE => Some(ITEM_BROKEN_GOLDEN_PICKAXE),
        ITEM_GOLDEN_SHOVEL => Some(ITEM_BROKEN_GOLDEN_SHOVEL),
        ITEM_GOLDEN_AXE => Some(ITEM_BROKEN_GOLDEN_AXE),
        ITEM_GOLDEN_HOE => Some(ITEM_BROKEN_GOLDEN_HOE),
        ITEM_DIAMOND_SWORD => Some(ITEM_BROKEN_DIAMOND_SWORD),
        ITEM_DIAMOND_PICKAXE => Some(ITEM_BROKEN_DIAMOND_PICKAXE),
        ITEM_DIAMOND_SHOVEL => Some(ITEM_BROKEN_DIAMOND_SHOVEL),
        ITEM_DIAMOND_AXE => Some(ITEM_BROKEN_DIAMOND_AXE),
        ITEM_DIAMOND_HOE => Some(ITEM_BROKEN_DIAMOND_HOE),
        ITEM_BOW => Some(ITEM_BROKEN_BOW),
        ITEM_SHEARS => Some(ITEM_BROKEN_SHEARS),
        _ => None,
    }
}

pub const fn is_intact_axe(item: u16) -> bool {
    matches!(
        item,
        ITEM_WOODEN_AXE | ITEM_STONE_AXE | ITEM_IRON_AXE | ITEM_GOLDEN_AXE | ITEM_DIAMOND_AXE
    )
}

pub const fn is_intact_hoe(item: u16) -> bool {
    matches!(
        item,
        ITEM_WOODEN_HOE | ITEM_STONE_HOE | ITEM_IRON_HOE | ITEM_GOLDEN_HOE | ITEM_DIAMOND_HOE
    )
}

pub const fn is_intact_shovel(item: u16) -> bool {
    matches!(
        item,
        ITEM_WOODEN_SHOVEL
            | ITEM_STONE_SHOVEL
            | ITEM_IRON_SHOVEL
            | ITEM_GOLDEN_SHOVEL
            | ITEM_DIAMOND_SHOVEL
    )
}

pub const fn shield_disable_ticks(item: u16) -> u32 {
    if is_intact_axe(item) {
        SHIELD_DISABLE_TICKS
    } else {
        0
    }
}

pub fn shield_wear_amount(blocked_damage: f32) -> u16 {
    if !blocked_damage.is_finite() || blocked_damage < SHIELD_WEAR_THRESHOLD {
        0
    } else {
        (1.0 + blocked_damage).floor() as u16
    }
}

pub const fn equipment_durability_max(item: u16) -> Option<u16> {
    if let Some(spec) = armor_spec(item) {
        return Some(spec.durability);
    }
    match item {
        ITEM_WOODEN_SWORD | ITEM_WOODEN_PICKAXE | ITEM_WOODEN_SHOVEL | ITEM_WOODEN_AXE
        | ITEM_WOODEN_HOE => Some(59),
        ITEM_STONE_SWORD | ITEM_STONE_PICKAXE | ITEM_STONE_SHOVEL | ITEM_STONE_AXE
        | ITEM_STONE_HOE => Some(131),
        ITEM_IRON_SWORD | ITEM_IRON_PICKAXE | ITEM_IRON_SHOVEL | ITEM_IRON_AXE | ITEM_IRON_HOE => {
            Some(250)
        }
        ITEM_GOLDEN_SWORD | ITEM_GOLDEN_PICKAXE | ITEM_GOLDEN_SHOVEL | ITEM_GOLDEN_AXE
        | ITEM_GOLDEN_HOE => Some(32),
        ITEM_DIAMOND_SWORD | ITEM_DIAMOND_PICKAXE | ITEM_DIAMOND_SHOVEL | ITEM_DIAMOND_AXE
        | ITEM_DIAMOND_HOE => Some(1561),
        ITEM_BOW => Some(384),
        ITEM_SHEARS => Some(238),
        ITEM_FLINT_AND_STEEL => Some(64),
        ITEM_SHIELD => Some(336),
        _ => None,
    }
}

pub const fn is_single_count_equipment(item: u16) -> bool {
    if equipment_durability_max(item).is_some() {
        return true;
    }
    matches!(
        item,
        ITEM_BROKEN_WOODEN_SWORD
            | ITEM_BROKEN_WOODEN_PICKAXE
            | ITEM_BROKEN_WOODEN_SHOVEL
            | ITEM_BROKEN_WOODEN_AXE
            | ITEM_BROKEN_WOODEN_HOE
            | ITEM_BROKEN_STONE_SWORD
            | ITEM_BROKEN_STONE_PICKAXE
            | ITEM_BROKEN_STONE_SHOVEL
            | ITEM_BROKEN_STONE_AXE
            | ITEM_BROKEN_STONE_HOE
            | ITEM_BROKEN_IRON_SWORD
            | ITEM_BROKEN_IRON_PICKAXE
            | ITEM_BROKEN_IRON_SHOVEL
            | ITEM_BROKEN_IRON_AXE
            | ITEM_BROKEN_IRON_HOE
            | ITEM_BROKEN_GOLDEN_SWORD
            | ITEM_BROKEN_GOLDEN_PICKAXE
            | ITEM_BROKEN_GOLDEN_SHOVEL
            | ITEM_BROKEN_GOLDEN_AXE
            | ITEM_BROKEN_GOLDEN_HOE
            | ITEM_BROKEN_DIAMOND_SWORD
            | ITEM_BROKEN_DIAMOND_PICKAXE
            | ITEM_BROKEN_DIAMOND_SHOVEL
            | ITEM_BROKEN_DIAMOND_AXE
            | ITEM_BROKEN_DIAMOND_HOE
            | ITEM_BROKEN_BOW
            | ITEM_BROKEN_SHEARS
            | ITEM_EMPTY_BUCKET
            | ITEM_WATER_BUCKET
            | ITEM_LAVA_BUCKET
            | ITEM_MILK_BUCKET
    )
}
