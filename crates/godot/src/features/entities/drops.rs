use std::collections::HashMap;
use std::f32::consts::TAU;

use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{ActorDetail, ActorId, ActorKind, ActorRecord};
use domain::DropId;
use domain::blocks::DyeColor;
use domain::items::{
    ITEM_ACACIA_LEAVES, ITEM_ACACIA_LOG, ITEM_ACACIA_PLANKS, ITEM_ACACIA_SAPLING, ITEM_ALLIUM,
    ITEM_ANVIL, ITEM_APPLE, ITEM_ARROW, ITEM_AZURE_BLUET, ITEM_BARREL, ITEM_BASALT, ITEM_BED,
    ITEM_BIRCH_LEAVES, ITEM_BIRCH_LOG, ITEM_BIRCH_PLANKS, ITEM_BIRCH_SAPLING, ITEM_BLUE_ICE,
    ITEM_BLUE_ORCHID, ITEM_BONE, ITEM_BONE_MEAL, ITEM_BOOK, ITEM_BOOKSHELF, ITEM_BOW, ITEM_BREAD,
    ITEM_BRICK, ITEM_BROKEN_IRON_SHOVEL, ITEM_BROKEN_SHEARS, ITEM_BROKEN_STONE_SHOVEL,
    ITEM_BROWN_MUSHROOM, ITEM_CACTUS, ITEM_CAMPFIRE, ITEM_CARROT, ITEM_CHEST, ITEM_CHIPPED_ANVIL,
    ITEM_CLAY, ITEM_COAL, ITEM_COAL_BLOCK, ITEM_COBBLED_DEEPSLATE, ITEM_COBBLESTONE,
    ITEM_COBBLESTONE_SLAB, ITEM_COBBLESTONE_STAIRS, ITEM_COBBLESTONE_WALL, ITEM_COMPOSTER,
    ITEM_COOKED_BEEF, ITEM_COPPER_BLOCK, ITEM_COPPER_INGOT, ITEM_CORNFLOWER, ITEM_CRYING_OBSIDIAN,
    ITEM_DAMAGED_ANVIL, ITEM_DANDELION, ITEM_DEEPSLATE, ITEM_DIAMOND, ITEM_DIAMOND_BLOCK,
    ITEM_DIRT, ITEM_DOOR, ITEM_DRAGON_EGG, ITEM_ENCHANTING_TABLE, ITEM_FEATHER, ITEM_FERN,
    ITEM_FLINT, ITEM_FLINT_AND_STEEL, ITEM_FURNACE, ITEM_GLASS, ITEM_GLASS_PANE, ITEM_GLOWSTONE,
    ITEM_GLOWSTONE_DUST, ITEM_GOLD_BLOCK, ITEM_GOLD_INGOT, ITEM_GRASS, ITEM_GRAVEL, ITEM_GUNPOWDER,
    ITEM_ID_MAX, ITEM_IRON_BARS, ITEM_IRON_BLOCK, ITEM_IRON_INGOT, ITEM_IRON_NUGGET,
    ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL, ITEM_IRON_SWORD, ITEM_JACK_O_LANTERN, ITEM_JUNGLE_LEAVES,
    ITEM_JUNGLE_LOG, ITEM_JUNGLE_PLANKS, ITEM_JUNGLE_SAPLING, ITEM_LADDER, ITEM_LANTERN,
    ITEM_LAPIS_BLOCK, ITEM_LAPIS_LAZULI, ITEM_LAVA_BUCKET, ITEM_LEATHER, ITEM_LEAVES,
    ITEM_LIGHT_BLOCK, ITEM_LILY_OF_THE_VALLEY, ITEM_MAGMA_BLOCK, ITEM_MELON, ITEM_MELON_SLICE,
    ITEM_NETHERRACK, ITEM_OAK_FENCE, ITEM_OAK_FENCE_GATE, ITEM_OAK_LOG, ITEM_OAK_PLANKS,
    ITEM_OAK_SIGN, ITEM_OAK_SLAB, ITEM_OAK_STAIRS, ITEM_OAK_TRAPDOOR, ITEM_OBSIDIAN,
    ITEM_OXEYE_DAISY, ITEM_PAPER, ITEM_POINTED_DRIPSTONE, ITEM_POPPY, ITEM_POTATO, ITEM_PUMPKIN,
    ITEM_RAW_BEEF, ITEM_RAW_COPPER, ITEM_RAW_GOLD, ITEM_RAW_IRON, ITEM_RED_MUSHROOM, ITEM_RED_SAND,
    ITEM_REDSTONE, ITEM_REDSTONE_BLOCK, ITEM_REDSTONE_LAMP, ITEM_REDSTONE_TORCH, ITEM_ROTTEN_FLESH,
    ITEM_SAND, ITEM_SANDSTONE, ITEM_SAPLING, ITEM_SEA_LANTERN, ITEM_SHEARS, ITEM_SHROOMLIGHT,
    ITEM_SNOW_BLOCK, ITEM_SOUL_CAMPFIRE, ITEM_SOUL_LANTERN, ITEM_SOUL_SOIL, ITEM_SOUL_TORCH,
    ITEM_SPRUCE_LEAVES, ITEM_SPRUCE_LOG, ITEM_SPRUCE_PLANKS, ITEM_SPRUCE_SAPLING, ITEM_STICK,
    ITEM_STONE, ITEM_STONE_BRICK, ITEM_STONE_PICKAXE, ITEM_STONE_SHOVEL, ITEM_SUGAR_CANE, ITEM_TNT,
    ITEM_TORCH, ITEM_WATER_BUCKET, ITEM_WHEAT, ITEM_WHEAT_SEEDS, ITEM_WHITE_CARPET,
    ITEM_WHITE_CONCRETE, ITEM_WHITE_CONCRETE_POWDER, ITEM_WHITE_WOOL, ITEM_WOODEN_SWORD,
    ITEM_WORKBENCH,
};
use godot::classes::base_material_3d::{CullMode, TextureFilter, TextureParam, Transparency};
use godot::classes::{
    BoxMesh, Material, MeshInstance3D, Node3D, QuadMesh, StandardMaterial3D, Texture2D,
};
use godot::prelude::*;

use crate::hud::atlas;

use super::interpolate::{
    MAX_STEP_DT, SlotPool, actor_dimension_i64, add_pivot, finite_pos, make_box_mesh, make_material,
};

pub(crate) const MAX_DROPS: usize = 128;
pub(crate) const DROP_SCALE: f32 = 0.35;
pub(crate) const DROP_BASE_HEIGHT: f32 = 0.25;
pub(crate) const DROP_BOB_AMPLITUDE: f32 = 0.10;
pub(crate) const DROP_BOB_SPEED: f32 = 2.0;
pub(crate) const DROP_SPIN_SPEED: f32 = 1.0;

pub(crate) fn drop_phase_offset(id: DropId) -> f32 {
    let mut hash = (id.dimension() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    hash ^= (id.chunk().x() as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    hash ^= (id.chunk().z() as u64).wrapping_mul(0x94d0_49bb_1331_11eb);
    hash ^= (u64::from(id.slot()) << 32) | u64::from(id.generation());
    hash = (hash ^ (hash >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    hash ^= hash >> 27;
    let unit = ((hash >> 40) as u32) as f32 / (1u32 << 24) as f32;
    unit * TAU
}

use domain::items::{
    ITEM_BROKEN_DIAMOND_AXE, ITEM_BROKEN_DIAMOND_HOE, ITEM_BROKEN_DIAMOND_PICKAXE,
    ITEM_BROKEN_DIAMOND_SHOVEL, ITEM_BROKEN_DIAMOND_SWORD, ITEM_BROKEN_GOLDEN_AXE,
    ITEM_BROKEN_GOLDEN_HOE, ITEM_BROKEN_GOLDEN_PICKAXE, ITEM_BROKEN_GOLDEN_SHOVEL,
    ITEM_BROKEN_GOLDEN_SWORD, ITEM_BROKEN_IRON_AXE, ITEM_BROKEN_STONE_AXE, ITEM_BROKEN_WOODEN_AXE,
    ITEM_BROKEN_WOODEN_HOE, ITEM_BROKEN_WOODEN_PICKAXE, ITEM_BROKEN_WOODEN_SHOVEL,
    ITEM_CHAINMAIL_BOOTS, ITEM_CHAINMAIL_CHESTPLATE, ITEM_CHAINMAIL_HELMET,
    ITEM_CHAINMAIL_LEGGINGS, ITEM_DIAMOND_AXE, ITEM_DIAMOND_BOOTS, ITEM_DIAMOND_CHESTPLATE,
    ITEM_DIAMOND_HELMET, ITEM_DIAMOND_HOE, ITEM_DIAMOND_LEGGINGS, ITEM_DIAMOND_PICKAXE,
    ITEM_DIAMOND_SHOVEL, ITEM_DIAMOND_SWORD, ITEM_GOLDEN_AXE, ITEM_GOLDEN_BOOTS,
    ITEM_GOLDEN_CHESTPLATE, ITEM_GOLDEN_HELMET, ITEM_GOLDEN_HOE, ITEM_GOLDEN_LEGGINGS,
    ITEM_GOLDEN_PICKAXE, ITEM_GOLDEN_SHOVEL, ITEM_GOLDEN_SWORD, ITEM_IRON_AXE, ITEM_LEATHER_BOOTS,
    ITEM_LEATHER_CHESTPLATE, ITEM_LEATHER_HELMET, ITEM_LEATHER_LEGGINGS, ITEM_MILK_BUCKET,
    ITEM_SHIELD, ITEM_STONE_AXE, ITEM_STRING, ITEM_WOODEN_AXE, ITEM_WOODEN_HOE,
    ITEM_WOODEN_PICKAXE, ITEM_WOODEN_SHOVEL,
};

pub(crate) fn item_fallback_color(item_id: u16) -> [f32; 3] {
    if let Some(color) =
        DyeColor::from_wool_item(item_id).or_else(|| DyeColor::from_bed_item(item_id))
        && color != DyeColor::White
    {
        let rgb = color.rgb();
        return [
            ((rgb >> 16) & 0xff) as f32 / 255.0,
            ((rgb >> 8) & 0xff) as f32 / 255.0,
            (rgb & 0xff) as f32 / 255.0,
        ];
    }
    match item_id {
        ITEM_STONE
        | ITEM_COBBLESTONE
        | ITEM_STONE_BRICK
        | ITEM_GRAVEL
        | ITEM_FURNACE
        | ITEM_STONE_PICKAXE
        | ITEM_STONE_AXE
        | ITEM_BROKEN_STONE_AXE => [0.52, 0.54, 0.56],
        ITEM_DIRT
        | ITEM_OAK_LOG
        | ITEM_WORKBENCH
        | ITEM_CHEST
        | ITEM_STICK
        | ITEM_DOOR
        | ITEM_WOODEN_SWORD
        | ITEM_WOODEN_PICKAXE
        | ITEM_WOODEN_SHOVEL
        | ITEM_WOODEN_AXE
        | ITEM_WOODEN_HOE
        | ITEM_BROKEN_WOODEN_PICKAXE
        | ITEM_BROKEN_WOODEN_SHOVEL
        | ITEM_BROKEN_WOODEN_AXE
        | ITEM_BROKEN_WOODEN_HOE
        | ITEM_LEATHER_HELMET
        | ITEM_LEATHER_CHESTPLATE
        | ITEM_LEATHER_LEGGINGS
        | ITEM_LEATHER_BOOTS
        | ITEM_SHIELD
        | ITEM_BOW => [0.52, 0.36, 0.22],
        ITEM_GRASS | ITEM_LEAVES | ITEM_SAPLING | ITEM_WHEAT_SEEDS => [0.34, 0.62, 0.26],
        ITEM_COAL => [0.16, 0.16, 0.18],
        ITEM_RAW_IRON
        | ITEM_IRON_INGOT
        | ITEM_IRON_BLOCK
        | ITEM_IRON_PICKAXE
        | ITEM_IRON_SWORD
        | ITEM_IRON_AXE
        | ITEM_BROKEN_IRON_AXE
        | ITEM_CHAINMAIL_HELMET
        | ITEM_CHAINMAIL_CHESTPLATE
        | ITEM_CHAINMAIL_LEGGINGS
        | ITEM_CHAINMAIL_BOOTS
        | ITEM_ARROW => [0.78, 0.80, 0.84],
        ITEM_GOLDEN_SWORD
        | ITEM_GOLDEN_PICKAXE
        | ITEM_GOLDEN_SHOVEL
        | ITEM_GOLDEN_AXE
        | ITEM_GOLDEN_HOE
        | ITEM_BROKEN_GOLDEN_SWORD
        | ITEM_BROKEN_GOLDEN_PICKAXE
        | ITEM_BROKEN_GOLDEN_SHOVEL
        | ITEM_BROKEN_GOLDEN_AXE
        | ITEM_BROKEN_GOLDEN_HOE
        | ITEM_GOLDEN_HELMET
        | ITEM_GOLDEN_CHESTPLATE
        | ITEM_GOLDEN_LEGGINGS
        | ITEM_GOLDEN_BOOTS => [0.95, 0.80, 0.30],
        ITEM_DIAMOND_SWORD
        | ITEM_DIAMOND_PICKAXE
        | ITEM_DIAMOND_SHOVEL
        | ITEM_DIAMOND_AXE
        | ITEM_DIAMOND_HOE
        | ITEM_BROKEN_DIAMOND_SWORD
        | ITEM_BROKEN_DIAMOND_PICKAXE
        | ITEM_BROKEN_DIAMOND_SHOVEL
        | ITEM_BROKEN_DIAMOND_AXE
        | ITEM_BROKEN_DIAMOND_HOE
        | ITEM_DIAMOND_HELMET
        | ITEM_DIAMOND_CHESTPLATE
        | ITEM_DIAMOND_LEGGINGS
        | ITEM_DIAMOND_BOOTS => [0.34, 0.86, 0.90],
        ITEM_MILK_BUCKET | ITEM_STRING => [0.93, 0.92, 0.88],
        ITEM_OAK_PLANKS | ITEM_SAND | ITEM_WHEAT | ITEM_BREAD | ITEM_POTATO => [0.80, 0.68, 0.40],
        ITEM_BRICK | ITEM_RAW_BEEF | ITEM_COOKED_BEEF | ITEM_BED => [0.74, 0.28, 0.22],
        ITEM_CARROT | ITEM_TORCH | ITEM_LIGHT_BLOCK => [0.92, 0.60, 0.20],
        ITEM_WATER_BUCKET => [0.24, 0.54, 0.88],
        ITEM_GLASS => [0.74, 0.88, 0.94],
        ITEM_CLAY => [0.62, 0.64, 0.70],
        ITEM_WHITE_WOOL | ITEM_SNOW_BLOCK | ITEM_BONE | ITEM_BONE_MEAL => [0.92, 0.91, 0.87],
        ITEM_ROTTEN_FLESH => [0.54, 0.38, 0.28],
        ITEM_STONE_SHOVEL => [0.60, 0.58, 0.54],
        ITEM_IRON_SHOVEL => [0.80, 0.86, 0.90],
        ITEM_BROKEN_STONE_SHOVEL => [0.46, 0.44, 0.40],
        ITEM_BROKEN_IRON_SHOVEL => [0.58, 0.64, 0.68],
        ITEM_SHEARS => [0.72, 0.76, 0.84],
        ITEM_BROKEN_SHEARS => [0.52, 0.54, 0.60],
        ITEM_FLINT => [0.34, 0.36, 0.42],
        ITEM_FEATHER => [0.95, 0.93, 0.89],
        ITEM_DEEPSLATE | ITEM_COBBLED_DEEPSLATE => [0.28, 0.29, 0.33],
        ITEM_RAW_COPPER | ITEM_COPPER_INGOT => [0.82, 0.49, 0.35],
        ITEM_RAW_GOLD | ITEM_GOLD_INGOT => [0.95, 0.80, 0.32],
        ITEM_REDSTONE => [0.84, 0.20, 0.20],
        ITEM_LAPIS_LAZULI => [0.24, 0.40, 0.84],
        ITEM_DIAMOND => [0.38, 0.88, 0.92],
        ITEM_BIRCH_LOG => [0.84, 0.82, 0.78],
        ITEM_SPRUCE_LOG => [0.34, 0.22, 0.14],
        ITEM_JUNGLE_LOG => [0.42, 0.37, 0.23],
        ITEM_ACACIA_LOG => [0.46, 0.44, 0.41],
        ITEM_BIRCH_PLANKS => [0.85, 0.75, 0.54],
        ITEM_SPRUCE_PLANKS => [0.39, 0.25, 0.15],
        ITEM_JUNGLE_PLANKS => [0.68, 0.46, 0.34],
        ITEM_ACACIA_PLANKS => [0.69, 0.35, 0.17],
        ITEM_BIRCH_LEAVES | ITEM_BIRCH_SAPLING => [0.51, 0.71, 0.25],
        ITEM_SPRUCE_LEAVES | ITEM_SPRUCE_SAPLING => [0.21, 0.39, 0.30],
        ITEM_JUNGLE_LEAVES | ITEM_JUNGLE_SAPLING => [0.30, 0.62, 0.20],
        ITEM_ACACIA_LEAVES | ITEM_ACACIA_SAPLING => [0.48, 0.57, 0.21],
        ITEM_DANDELION => [0.92, 0.82, 0.20],
        ITEM_POPPY => [0.84, 0.24, 0.20],
        ITEM_BLUE_ORCHID => [0.30, 0.72, 0.84],
        ITEM_ALLIUM => [0.74, 0.48, 0.82],
        ITEM_AZURE_BLUET => [0.84, 0.88, 0.86],
        ITEM_OXEYE_DAISY => [0.90, 0.90, 0.76],
        ITEM_CORNFLOWER => [0.28, 0.48, 0.82],
        ITEM_LILY_OF_THE_VALLEY => [0.88, 0.92, 0.88],
        ITEM_FERN => [0.28, 0.59, 0.19],
        ITEM_SUGAR_CANE => [0.50, 0.71, 0.28],
        ITEM_CACTUS => [0.31, 0.56, 0.27],
        ITEM_BROWN_MUSHROOM => [0.65, 0.50, 0.37],
        ITEM_RED_MUSHROOM => [0.82, 0.30, 0.26],
        ITEM_PUMPKIN => [0.85, 0.47, 0.15],
        ITEM_MELON => [0.44, 0.63, 0.21],
        ITEM_MELON_SLICE => [0.82, 0.32, 0.28],
        ITEM_OAK_STAIRS | ITEM_OAK_SLAB | ITEM_OAK_FENCE | ITEM_OAK_FENCE_GATE
        | ITEM_OAK_TRAPDOOR | ITEM_LADDER => [0.70, 0.54, 0.34],
        ITEM_COBBLESTONE_STAIRS | ITEM_COBBLESTONE_SLAB | ITEM_COBBLESTONE_WALL => {
            [0.48, 0.48, 0.50]
        }
        ITEM_GLASS_PANE => [0.74, 0.88, 0.94],
        ITEM_IRON_BARS => [0.52, 0.55, 0.60],
        ITEM_WHITE_CARPET => [0.92, 0.92, 0.90],
        ITEM_LAVA_BUCKET => [0.94, 0.44, 0.12],
        ITEM_OBSIDIAN => [0.14, 0.10, 0.22],
        ITEM_BASALT => [0.32, 0.33, 0.36],
        ITEM_SOUL_SOIL => [0.36, 0.28, 0.23],
        ITEM_BLUE_ICE => [0.46, 0.72, 0.96],
        ITEM_SANDSTONE => [0.86, 0.80, 0.60],
        ITEM_COAL_BLOCK => [0.16, 0.16, 0.18],
        ITEM_COPPER_BLOCK => [0.78, 0.45, 0.32],
        ITEM_GOLD_BLOCK => [0.96, 0.82, 0.30],
        ITEM_REDSTONE_BLOCK => [0.82, 0.18, 0.16],
        ITEM_LAPIS_BLOCK => [0.20, 0.36, 0.78],
        ITEM_DIAMOND_BLOCK => [0.38, 0.86, 0.90],
        ITEM_IRON_NUGGET => [0.82, 0.84, 0.87],
        ITEM_LANTERN => [0.92, 0.74, 0.36],
        ITEM_CAMPFIRE => [0.88, 0.50, 0.20],
        ITEM_GLOWSTONE | ITEM_GLOWSTONE_DUST => [0.94, 0.82, 0.46],
        ITEM_ANVIL => [0.34, 0.35, 0.38],
        ITEM_CHIPPED_ANVIL => [0.32, 0.33, 0.36],
        ITEM_DAMAGED_ANVIL => [0.30, 0.31, 0.34],
        ITEM_ENCHANTING_TABLE => [0.42, 0.18, 0.28],
        ITEM_BOOKSHELF => [0.66, 0.50, 0.32],
        ITEM_PAPER => [0.94, 0.93, 0.89],
        ITEM_LEATHER => [0.62, 0.38, 0.22],
        ITEM_BOOK => [0.54, 0.32, 0.20],
        ITEM_BARREL => [0.62, 0.46, 0.28],
        ITEM_COMPOSTER => [0.58, 0.42, 0.24],
        ITEM_OAK_SIGN => [0.72, 0.56, 0.34],
        ITEM_RED_SAND => [0.79, 0.42, 0.20],
        ITEM_WHITE_CONCRETE_POWDER => [0.89, 0.90, 0.91],
        ITEM_WHITE_CONCRETE => [0.83, 0.85, 0.86],
        ITEM_DRAGON_EGG => [0.16, 0.10, 0.22],
        ITEM_POINTED_DRIPSTONE => [0.54, 0.44, 0.35],
        ITEM_APPLE => [0.84, 0.16, 0.16],
        ITEM_FLINT_AND_STEEL => [0.64, 0.66, 0.72],
        ITEM_NETHERRACK => [0.46, 0.21, 0.21],
        ITEM_TNT => [0.84, 0.22, 0.18],
        ITEM_GUNPOWDER => [0.44, 0.44, 0.46],
        ITEM_REDSTONE_TORCH => [0.88, 0.22, 0.18],
        ITEM_SEA_LANTERN => [0.66, 0.85, 0.82],
        ITEM_JACK_O_LANTERN => [0.92, 0.56, 0.18],
        ITEM_SOUL_TORCH => [0.24, 0.84, 0.92],
        ITEM_SOUL_LANTERN => [0.26, 0.72, 0.84],
        ITEM_SOUL_CAMPFIRE => [0.34, 0.62, 0.66],
        ITEM_REDSTONE_LAMP => [0.46, 0.26, 0.20],
        ITEM_SHROOMLIGHT => [0.92, 0.58, 0.22],
        ITEM_MAGMA_BLOCK => [0.62, 0.26, 0.14],
        ITEM_CRYING_OBSIDIAN => [0.32, 0.14, 0.52],
        _ => {
            let h = u32::from(item_id).wrapping_mul(2_654_435_761);
            let r = 0.35 + ((h & 0xff) as f32 / 255.0) * 0.55;
            let g = 0.35 + (((h >> 8) & 0xff) as f32 / 255.0) * 0.55;
            let b = 0.35 + (((h >> 16) & 0xff) as f32 / 255.0) * 0.55;
            [r, g, b]
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DropEntry {
    pub id: DropId,
    pub dimension: i64,
    pub block_index: u32,
    pub item_id: u16,
    pub count: u8,
    pub base_pos: [f32; 3],
    pub age_secs: f32,
    pub phase_offset: f32,
}

impl DropEntry {
    pub(crate) fn bob_offset_y(&self) -> f32 {
        (self.age_secs * DROP_BOB_SPEED + self.phase_offset).sin() * DROP_BOB_AMPLITUDE
            + DROP_BOB_AMPLITUDE
    }

    pub(crate) fn spin_yaw(&self) -> f32 {
        (self.age_secs * DROP_SPIN_SPEED + self.phase_offset).rem_euclid(TAU)
    }

    pub(crate) fn render_position(&self) -> [f32; 3] {
        [
            self.base_pos[0] + 0.5,
            self.base_pos[1] + DROP_BASE_HEIGHT + self.bob_offset_y(),
            self.base_pos[2] + 0.5,
        ]
    }
}

pub(crate) struct DropPoolState {
    pool: SlotPool<DropId, DropEntry>,
}

impl Default for DropPoolState {
    fn default() -> Self {
        Self {
            pool: SlotPool::new(MAX_DROPS),
        }
    }
}

impl DropPoolState {
    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.pool.active_count()
    }

    #[cfg(test)]
    pub(crate) fn get(&self, id: DropId) -> Option<(usize, &DropEntry)> {
        self.pool.get(&id)
    }

    pub(crate) fn pool(&self) -> &SlotPool<DropId, DropEntry> {
        &self.pool
    }

    pub(crate) fn clear(&mut self) {
        self.pool.clear();
    }

    pub(crate) fn apply_record(&mut self, record: &ActorRecord) {
        if record.kind() != ActorKind::Drop {
            return;
        }
        let ActorId::Drop(id) = *record.id() else {
            return;
        };
        if record.header().operation() == FamilyOperation::Remove {
            self.pool.remove(&id);
            return;
        }
        let Some(base_pos) = record.position().and_then(finite_pos) else {
            return;
        };
        let (block_index, item_id, count) = match record.detail() {
            Some(ActorDetail::Drop { block_index, stack }) => {
                (*block_index, stack.item(), stack.count())
            }
            _ => return,
        };
        let dimension = actor_dimension_i64(record.dimension());
        let phase_offset = drop_phase_offset(id);
        self.pool.upsert(
            id,
            || DropEntry {
                id,
                dimension,
                block_index,
                item_id,
                count,
                base_pos,
                age_secs: 0.0,
                phase_offset,
            },
            |entry| {
                entry.dimension = dimension;
                entry.block_index = block_index;
                entry.item_id = item_id;
                entry.count = count;
                entry.base_pos = base_pos;
            },
        );
    }

    pub(crate) fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(MAX_STEP_DT);
        for (_, entry) in self.pool.iter_mut() {
            entry.age_secs += dt;
        }
    }
}

struct DropSlotNode {
    mesh: Gd<MeshInstance3D>,
    last_item_id: u16,
}

pub(crate) struct DropVisuals {
    root: Gd<Node3D>,
    atlas_sheet: Option<atlas::Sheet>,
    atlas_tiles: i32,
    quad_mesh: Gd<QuadMesh>,
    fallback_box_mesh: Gd<BoxMesh>,
    materials: HashMap<u16, Gd<Material>>,
    slots: Vec<Option<DropSlotNode>>,
}

impl DropVisuals {
    pub(crate) fn new(parent: &mut Node3D) -> Self {
        let root = add_pivot(parent, "Drops", Vector3::ZERO);
        let atlas_sheet = atlas::Sheet::load();
        let atlas_tiles = atlas_sheet.as_ref().map_or(1, atlas::Sheet::tile_count);
        let mut quad_mesh = QuadMesh::new_gd();
        quad_mesh.set_size(Vector2::new(1.0, 1.0));
        let fallback_box_mesh = make_box_mesh(1.0, 1.0, 1.0);
        let mut slots = Vec::with_capacity(MAX_DROPS);
        slots.resize_with(MAX_DROPS, || None);
        Self {
            root,
            atlas_sheet,
            atlas_tiles,
            quad_mesh,
            fallback_box_mesh,
            materials: HashMap::new(),
            slots,
        }
    }

    pub(crate) fn hide_all(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            slot.mesh.set_visible(false);
        }
    }

    fn material_for_item(&mut self, item_id: u16) -> Gd<Material> {
        if let Some(existing) = self.materials.get(&item_id) {
            return existing.clone();
        }
        let material = if let Some(sheet) = self.atlas_sheet.as_ref()
            && item_id > 0
            && item_id < ITEM_ID_MAX
        {
            let texture = sheet.texture();
            let scale_y = 1.0 / (self.atlas_tiles as f32);
            let offset_y = (f32::from(item_id)) * scale_y;
            if let Some(sw_mat) = crate::terrain_resources::make_software_textured_material(
                &texture.clone().upcast::<Texture2D>(),
                Vector2::new(1.0, scale_y),
                Vector2::new(0.0, offset_y),
            ) {
                sw_mat.upcast::<Material>()
            } else {
                let mut mat = StandardMaterial3D::new_gd();
                mat.set_texture(TextureParam::ALBEDO, &texture);
                mat.set_texture_filter(TextureFilter::NEAREST);
                mat.set_transparency(Transparency::ALPHA_SCISSOR);
                mat.set_cull_mode(CullMode::DISABLED);
                mat.set_roughness(0.75);
                mat.set_uv1_scale(Vector3::new(1.0, scale_y, 1.0));
                mat.set_uv1_offset(Vector3::new(0.0, offset_y, 0.0));
                mat.upcast::<Material>()
            }
        } else {
            let [r, g, b] = item_fallback_color(item_id);
            make_material(r, g, b, 0.72)
        };
        self.materials.insert(item_id, material.clone());
        material
    }

    pub(crate) fn sync(&mut self, state: &DropPoolState, viewer_dimension: Option<i64>) {
        if let Some(sheet) = self.atlas_sheet.as_ref() {
            sheet.refresh();
        }
        let has_atlas = self.atlas_sheet.is_some();
        for slot_idx in 0..MAX_DROPS {
            match state.pool().get_slot(slot_idx) {
                Some(entry) if viewer_dimension.is_none_or(|d| d == entry.dimension) => {
                    let needs_material = self.slots[slot_idx]
                        .as_ref()
                        .is_none_or(|node| node.last_item_id != entry.item_id);
                    let mat = if needs_material {
                        Some(self.material_for_item(entry.item_id))
                    } else {
                        None
                    };
                    let node = self.slots[slot_idx].get_or_insert_with(|| {
                        let mut mesh = MeshInstance3D::new_alloc();
                        let name = format!("Drop{slot_idx}");
                        mesh.set_name(&name);
                        mesh.set_scale(Vector3::splat(DROP_SCALE));
                        self.root.add_child(&mesh);
                        DropSlotNode {
                            mesh,
                            last_item_id: u16::MAX,
                        }
                    });
                    if let Some(material) = mat {
                        if has_atlas && entry.item_id > 0 && entry.item_id < ITEM_ID_MAX {
                            node.mesh.set_mesh(&self.quad_mesh);
                        } else {
                            node.mesh.set_mesh(&self.fallback_box_mesh);
                        }
                        node.mesh.set_material_override(&material);
                        node.last_item_id = entry.item_id;
                    }
                    let pos = entry.render_position();
                    node.mesh.set_position(Vector3::new(pos[0], pos[1], pos[2]));
                    node.mesh
                        .set_rotation(Vector3::new(0.0, entry.spin_yaw(), 0.0));
                    node.mesh.set_visible(true);
                }
                _ => {
                    if let Some(node) = self.slots[slot_idx].as_mut() {
                        node.mesh.set_visible(false);
                    }
                }
            }
        }
    }
}
