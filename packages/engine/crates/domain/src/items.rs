//! Registered item values and the ordinary item-stack slot value.
//!
//! The stack-limit, durability and smelting tables are copied once from the Go
//! core (`packages/shared/core/item.go` and `smelting.go`) and are the single
//! Rust authority for those rules: every function here reads the same tables,
//! so a second copy in another module cannot drift from this one.
//!
//! The equipped broken armor exception is deliberately absent. An armor save
//! slot keeps a worn piece at durability zero as raw historical fidelity, which
//! is a player-save concern; relaxing the ordinary stack rule to match it would
//! also let a spent tool pass as an intact one, so this type rejects a durable
//! item at durability zero exactly as the Go `core.ItemStack.Valid` does.

use crate::identity::DomainError;

pub const HOTBAR_SLOTS: usize = crate::HotbarSlot::COUNT as usize;
pub const BACKPACK_SLOTS: usize = 27;
pub const INVENTORY_SLOTS: usize = HOTBAR_SLOTS + BACKPACK_SLOTS;
pub const MAX_STACK_COUNT: u8 = 64;

pub const ITEM_NONE: u16 = 0;
pub const ITEM_STONE: u16 = 1;
pub const ITEM_DIRT: u16 = 2;
pub const ITEM_GRASS: u16 = 3;
pub const ITEM_STONE_BRICK: u16 = 4;
pub const ITEM_COAL: u16 = 5;
pub const ITEM_RAW_IRON: u16 = 6;
pub const ITEM_IRON_INGOT: u16 = 7;
pub const ITEM_FURNACE: u16 = 8;
pub const ITEM_IRON_BLOCK: u16 = 9;
pub const ITEM_STONE_PICKAXE: u16 = 10;
pub const ITEM_IRON_PICKAXE: u16 = 11;
pub const ITEM_BROKEN_STONE_PICKAXE: u16 = 12;
pub const ITEM_BROKEN_IRON_PICKAXE: u16 = 13;
pub const ITEM_CHEST: u16 = 14;
pub const ITEM_LIGHT_BLOCK: u16 = 15;
pub const ITEM_COBBLESTONE: u16 = 16;
pub const ITEM_SMOOTH_STONE: u16 = 17;
pub const ITEM_SAND: u16 = 18;
pub const ITEM_GRAVEL: u16 = 19;
pub const ITEM_OAK_LOG: u16 = 20;
pub const ITEM_OAK_PLANKS: u16 = 21;
pub const ITEM_LEAVES: u16 = 22;
pub const ITEM_GLASS: u16 = 23;
pub const ITEM_BRICK: u16 = 24;
pub const ITEM_WHITE_WOOL: u16 = 25;
pub const ITEM_ROOF_TILE: u16 = 26;
pub const ITEM_CLAY: u16 = 27;
pub const ITEM_SNOW_BLOCK: u16 = 28;
pub const ITEM_MOSSY_COBBLESTONE: u16 = 29;
pub const ITEM_STONE_HOE: u16 = 30;
pub const ITEM_IRON_HOE: u16 = 31;
pub const ITEM_BROKEN_STONE_HOE: u16 = 32;
pub const ITEM_BROKEN_IRON_HOE: u16 = 33;
pub const ITEM_WHEAT_SEEDS: u16 = 34;
pub const ITEM_WHEAT: u16 = 35;
pub const ITEM_BREAD: u16 = 36;
pub const ITEM_STICK: u16 = 37;
pub const ITEM_WORKBENCH: u16 = 38;
pub const ITEM_BONE_MEAL: u16 = 39;
pub const ITEM_POTATO: u16 = 40;
pub const ITEM_CARROT: u16 = 41;
pub const ITEM_POISONOUS_POTATO: u16 = 42;
pub const ITEM_DOOR: u16 = 43;
pub const ITEM_TORCH: u16 = 44;
pub const ITEM_ROTTEN_FLESH: u16 = 45;
pub const ITEM_BED: u16 = 46;
pub const ITEM_WOODEN_SWORD: u16 = 47;
pub const ITEM_STONE_SWORD: u16 = 48;
pub const ITEM_IRON_SWORD: u16 = 49;
pub const ITEM_BROKEN_WOODEN_SWORD: u16 = 50;
pub const ITEM_BROKEN_STONE_SWORD: u16 = 51;
pub const ITEM_BROKEN_IRON_SWORD: u16 = 52;
pub const ITEM_RAW_BEEF: u16 = 53;
pub const ITEM_COOKED_BEEF: u16 = 54;
pub const ITEM_EMPTY_BUCKET: u16 = 55;
pub const ITEM_WATER_BUCKET: u16 = 56;
pub const ITEM_SAPLING: u16 = 57;
pub const ITEM_IRON_HELMET: u16 = 58;
pub const ITEM_IRON_CHESTPLATE: u16 = 59;
pub const ITEM_IRON_LEGGINGS: u16 = 60;
pub const ITEM_IRON_BOOTS: u16 = 61;
pub const ITEM_BOW: u16 = 62;
pub const ITEM_ARROW: u16 = 63;
pub const ITEM_BONE: u16 = 64;
pub const ITEM_BROKEN_BOW: u16 = 65;
pub const ITEM_ID_MAX: u16 = 66;

/// Item numbers that hold at most one per slot, from the Go
/// `core.ItemStackLimit` branch that returns `1`: tools and their spent forms,
/// buckets, the four iron armor pieces, and the bow with its spent form.
const SINGLE_COUNT_ITEMS: [u16; 22] = [
    ITEM_STONE_PICKAXE,
    ITEM_IRON_PICKAXE,
    ITEM_BROKEN_STONE_PICKAXE,
    ITEM_BROKEN_IRON_PICKAXE,
    ITEM_STONE_HOE,
    ITEM_IRON_HOE,
    ITEM_BROKEN_STONE_HOE,
    ITEM_BROKEN_IRON_HOE,
    ITEM_WOODEN_SWORD,
    ITEM_STONE_SWORD,
    ITEM_IRON_SWORD,
    ITEM_BROKEN_WOODEN_SWORD,
    ITEM_BROKEN_STONE_SWORD,
    ITEM_BROKEN_IRON_SWORD,
    ITEM_EMPTY_BUCKET,
    ITEM_WATER_BUCKET,
    ITEM_IRON_HELMET,
    ITEM_IRON_CHESTPLATE,
    ITEM_IRON_LEGGINGS,
    ITEM_IRON_BOOTS,
    ITEM_BOW,
    ITEM_BROKEN_BOW,
];

/// Durability maxima by item number, from the Go `core.ItemMaxDurability`
/// including the armor-domain values that table references. The broken tool
/// and armor forms carry no entry because their durability is expressed by the
/// item number itself rather than by a remaining budget.
const DURABILITY_MAXIMA: [(u16, u16); 12] = [
    (ITEM_STONE_PICKAXE, 131),
    (ITEM_IRON_PICKAXE, 250),
    (ITEM_STONE_HOE, 131),
    (ITEM_IRON_HOE, 250),
    (ITEM_WOODEN_SWORD, 59),
    (ITEM_STONE_SWORD, 131),
    (ITEM_IRON_SWORD, 250),
    (ITEM_IRON_HELMET, 165),
    (ITEM_IRON_CHESTPLATE, 240),
    (ITEM_IRON_LEGGINGS, 225),
    (ITEM_IRON_BOOTS, 195),
    (ITEM_BOW, 384),
];

pub const ARMOR_SLOTS: usize = 4;
pub const MAX_ARMOR_POINTS: u8 = 20;
pub const FURNACE_SMELT_TICKS: u8 = 200;
pub const MAX_FURNACE_BURN_TICKS: u16 = 1600;

const SMELTING_INPUTS: [(u16, u16); 6] = [
    (ITEM_RAW_IRON, ITEM_IRON_INGOT),
    (ITEM_SAND, ITEM_GLASS),
    (ITEM_CLAY, ITEM_BRICK),
    (ITEM_RAW_BEEF, ITEM_COOKED_BEEF),
    (ITEM_COBBLESTONE, ITEM_STONE),
    (ITEM_STONE, ITEM_SMOOTH_STONE),
];

const FURNACE_FUELS: [(u16, u16); 10] = [
    (ITEM_COAL, 1600),
    (ITEM_OAK_LOG, 300),
    (ITEM_OAK_PLANKS, 300),
    (ITEM_WORKBENCH, 300),
    (ITEM_CHEST, 300),
    (ITEM_DOOR, 200),
    (ITEM_WOODEN_SWORD, 200),
    (ITEM_STICK, 100),
    (ITEM_SAPLING, 100),
    (ITEM_WHITE_WOOL, 100),
];

pub fn fuel_burn_ticks(item: u16) -> Option<u16> {
    FURNACE_FUELS
        .iter()
        .find(|(id, _)| *id == item)
        .map(|(_, ticks)| *ticks)
}

pub fn is_furnace_fuel(item: u16) -> bool {
    fuel_burn_ticks(item).is_some()
}

pub fn armor_slot_for_item(item: u16) -> Option<(usize, u8)> {
    match item {
        ITEM_IRON_HELMET => Some((0, 2)),
        ITEM_IRON_CHESTPLATE => Some((1, 6)),
        ITEM_IRON_LEGGINGS => Some((2, 5)),
        ITEM_IRON_BOOTS => Some((3, 2)),
        _ => None,
    }
}

pub fn is_repairable(item: u16) -> bool {
    durability_max(item).is_some()
}

/// Reports the per-slot count limit of one item number.
///
/// An unregistered number, including the absent item and the sentinel and
/// everything above it, has no limit and returns `None`, which is what the Go
/// `core.ItemStackLimit` default arm reports.
pub fn item_stack_limit(item: u16) -> Option<u8> {
    if item == ITEM_NONE || item >= ITEM_ID_MAX {
        return None;
    }
    Some(if SINGLE_COUNT_ITEMS.contains(&item) {
        1
    } else {
        MAX_STACK_COUNT
    })
}

/// Reports the durability budget of one item number.
///
/// Only the items the Go `core.ItemMaxDurability` switch names carry a budget;
/// every other registered number is nondurable and returns `None` so a caller
/// can require a zero durability field instead of clamping it.
pub fn durability_max(item: u16) -> Option<u16> {
    DURABILITY_MAXIMA
        .iter()
        .find(|(id, _)| *id == item)
        .map(|(_, max)| *max)
}

/// Reports the unique smelting product of one item number.
///
/// The mapping is a fixed table rather than a rule, so a new product is a new
/// row and an input with no row is simply not smeltable.
pub fn smelting_output(item: u16) -> Option<u16> {
    SMELTING_INPUTS
        .iter()
        .find(|(input, _)| *input == item)
        .map(|(_, output)| *output)
}

/// Reports whether one item number is a smelting product.
///
/// The set is read from `SMELTING_INPUTS` rather than listed again, so a
/// product that stops being produced stops being accepted here in the same
/// edit.
pub fn is_smelting_product(item: u16) -> bool {
    SMELTING_INPUTS.iter().any(|(_, output)| *output == item)
}

/// One ordinary inventory, crafting, container or drop slot value.
///
/// The zero triple is the canonical empty stack and is accepted, because the
/// authority publishes empty slots as exactly that value in every inventory
/// carrying family. Any other value on the absent item number is rejected,
/// which keeps a non-empty stack from hiding behind the empty form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemStack {
    item: u16,
    count: u8,
    durability: u16,
}

impl ItemStack {
    /// The empty slot value: item, count and durability are all exactly zero.
    pub const EMPTY: Self = Self {
        item: ITEM_NONE,
        count: 0,
        durability: 0,
    };

    /// Wraps a slot value, rejecting anything the Go `core.ItemStack.Valid`
    /// rule rejects: an unregistered item number, a count outside `1..=limit`,
    /// a durable item whose durability is zero or above its budget, and a
    /// nondurable item with a nonzero durability.
    pub fn try_new(item: u16, count: u8, durability: u16) -> Result<Self, DomainError> {
        if item == ITEM_NONE {
            // The absent number admits exactly the empty stack, so a nonzero
            // count and a nonzero durability are different rejections rather
            // than one shared "unknown item".
            if count == 0 && durability == 0 {
                return Ok(Self::EMPTY);
            }
            if count != 0 {
                return Err(DomainError::InvalidCount);
            }
            return Err(DomainError::InvalidDurability);
        }
        let limit = item_stack_limit(item).ok_or(DomainError::InvalidItem)?;
        if count == 0 || count > limit {
            return Err(DomainError::InvalidCount);
        }
        match durability_max(item) {
            // A durable item must be intact: durability zero is the spent
            // armor-slot exception, which this ordinary type does not carry.
            Some(max) if (1..=max).contains(&durability) => Ok(Self {
                item,
                count,
                durability,
            }),
            Some(_) => Err(DomainError::InvalidDurability),
            // A nondurable item must keep the field at zero, otherwise two
            // stacks of the same item would refuse to merge over a field that
            // carries no meaning for them.
            None if durability == 0 => Ok(Self {
                item,
                count,
                durability,
            }),
            None => Err(DomainError::InvalidDurability),
        }
    }

    pub fn item(self) -> u16 {
        self.item
    }

    pub fn count(self) -> u8 {
        self.count
    }

    pub fn durability(self) -> u16 {
        self.durability
    }
}
