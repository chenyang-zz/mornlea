use ::client::CrosshairTarget;
use ::client::input::{ClientIntent, ContainerToken, CraftingViewToken, InputAction};
use domain::blocks::{BlockId, DIRT, GRASS, block_id};
use domain::items::{
    ITEM_ACACIA_LEAVES, ITEM_ACACIA_LOG, ITEM_ACACIA_PLANKS, ITEM_ACACIA_SAPLING, ITEM_ALLIUM,
    ITEM_APPLE, ITEM_AZURE_BLUET, ITEM_BASALT, ITEM_BED, ITEM_BIRCH_LEAVES, ITEM_BIRCH_LOG,
    ITEM_BIRCH_PLANKS, ITEM_BIRCH_SAPLING, ITEM_BLUE_ICE, ITEM_BLUE_ORCHID, ITEM_BONE_MEAL,
    ITEM_BREAD, ITEM_BRICK, ITEM_BROWN_MUSHROOM, ITEM_CACTUS, ITEM_CARROT, ITEM_CHEST, ITEM_CLAY,
    ITEM_COBBLED_DEEPSLATE, ITEM_COBBLESTONE, ITEM_COBBLESTONE_SLAB, ITEM_COBBLESTONE_STAIRS,
    ITEM_COBBLESTONE_WALL, ITEM_COOKED_BEEF, ITEM_CORNFLOWER, ITEM_DANDELION, ITEM_DEEPSLATE,
    ITEM_DIRT, ITEM_DOOR, ITEM_DRAGON_EGG, ITEM_EMPTY_BUCKET, ITEM_FERN, ITEM_FLINT_AND_STEEL,
    ITEM_FURNACE, ITEM_GLASS, ITEM_GLASS_PANE, ITEM_GRASS, ITEM_GRAVEL, ITEM_IRON_BARS,
    ITEM_IRON_BLOCK, ITEM_IRON_HOE, ITEM_JUNGLE_LEAVES, ITEM_JUNGLE_LOG, ITEM_JUNGLE_PLANKS,
    ITEM_JUNGLE_SAPLING, ITEM_LADDER, ITEM_LAVA_BUCKET, ITEM_LEAVES, ITEM_LIGHT_BLOCK,
    ITEM_LILY_OF_THE_VALLEY, ITEM_MELON, ITEM_MELON_SLICE, ITEM_MOSSY_COBBLESTONE, ITEM_NETHERRACK,
    ITEM_NONE, ITEM_OAK_FENCE, ITEM_OAK_FENCE_GATE, ITEM_OAK_LOG, ITEM_OAK_PLANKS, ITEM_OAK_SLAB,
    ITEM_OAK_STAIRS, ITEM_OAK_TRAPDOOR, ITEM_OBSIDIAN, ITEM_OXEYE_DAISY, ITEM_POINTED_DRIPSTONE,
    ITEM_POISONOUS_POTATO, ITEM_POPPY, ITEM_POTATO, ITEM_PUMPKIN, ITEM_RAW_BEEF, ITEM_RED_MUSHROOM,
    ITEM_RED_SAND, ITEM_ROOF_TILE, ITEM_ROTTEN_FLESH, ITEM_SAND, ITEM_SAPLING, ITEM_SMOOTH_STONE,
    ITEM_SNOW_BLOCK, ITEM_SOUL_SOIL, ITEM_SPRUCE_LEAVES, ITEM_SPRUCE_LOG, ITEM_SPRUCE_PLANKS,
    ITEM_SPRUCE_SAPLING, ITEM_STONE, ITEM_STONE_BRICK, ITEM_STONE_HOE, ITEM_SUGAR_CANE, ITEM_TNT,
    ITEM_TORCH, ITEM_WATER_BUCKET, ITEM_WHEAT_SEEDS, ITEM_WHITE_CARPET, ITEM_WHITE_CONCRETE,
    ITEM_WHITE_CONCRETE_POWDER, ITEM_WHITE_WOOL, ITEM_WORKBENCH, ItemStack, armor_slot_for_item,
};
use domain::mining::{is_bed, is_crop, is_door, is_farmland, is_sapling};
use domain::survival::MAX_HUNGER;
use domain::{BlockPos, LookAngles, PlacementIntent};

use crate::host::ui_mode::{DesktopUiMode, EscapeOutcome, InventoryToggleOutcome};

pub(crate) const RIGHT_CLICK_REPEAT_TICKS: u8 = 4;
const MAX_QUEUED_SECONDARY_CLICKS: u8 = 8;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct InteractionTarget {
    pub block: Option<(BlockPos, u16)>,
    pub fluid_source: Option<BlockPos>,
}

impl From<CrosshairTarget> for InteractionTarget {
    fn from(target: CrosshairTarget) -> Self {
        Self {
            block: target.block.map(|hit| (hit.pos, hit.block_id)),
            fluid_source: target.fluid_source,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SecondaryUseContext {
    pub look: LookAngles,
    pub sneaking: bool,
    pub selected_slot: u8,
    pub selected_stack: ItemStack,
    pub hunger: u8,
    pub target: InteractionTarget,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SecondaryUseOutcome {
    Intent(ClientIntent),
    StartEating,
    Pass,
}

pub(crate) const fn is_container_block(block: u16) -> bool {
    matches!(
        block_id(block),
        Some(BlockId::Chest | BlockId::Barrel | BlockId::Furnace | BlockId::Workbench)
    )
}

pub(crate) const fn is_edible_food(item_id: u16) -> bool {
    matches!(
        item_id,
        ITEM_BREAD
            | ITEM_COOKED_BEEF
            | ITEM_RAW_BEEF
            | ITEM_POTATO
            | ITEM_CARROT
            | ITEM_POISONOUS_POTATO
            | ITEM_ROTTEN_FLESH
            | ITEM_MELON_SLICE
            | ITEM_APPLE
    )
}

pub(crate) fn can_eat_stack(stack: &ItemStack, hunger: u8) -> bool {
    stack.count() > 0 && is_edible_food(stack.item()) && hunger < MAX_HUNGER
}

pub(crate) const fn is_placeable_item(item_id: u16, target_block_id: u16) -> bool {
    match item_id {
        ITEM_STONE
        | ITEM_DIRT
        | ITEM_GRASS
        | ITEM_STONE_BRICK
        | ITEM_FURNACE
        | ITEM_IRON_BLOCK
        | ITEM_CHEST
        | ITEM_LIGHT_BLOCK
        | ITEM_COBBLESTONE
        | ITEM_SMOOTH_STONE
        | ITEM_SAND
        | ITEM_GRAVEL
        | ITEM_OAK_LOG
        | ITEM_OAK_PLANKS
        | ITEM_LEAVES
        | ITEM_GLASS
        | ITEM_BRICK
        | ITEM_WHITE_WOOL
        | ITEM_ROOF_TILE
        | ITEM_CLAY
        | ITEM_SNOW_BLOCK
        | ITEM_MOSSY_COBBLESTONE
        | ITEM_WHEAT_SEEDS
        | ITEM_WORKBENCH
        | ITEM_DOOR
        | ITEM_BED
        | ITEM_SAPLING
        | ITEM_TORCH
        | ITEM_DEEPSLATE
        | ITEM_COBBLED_DEEPSLATE
        | ITEM_BIRCH_LOG
        | ITEM_SPRUCE_LOG
        | ITEM_JUNGLE_LOG
        | ITEM_ACACIA_LOG
        | ITEM_BIRCH_PLANKS
        | ITEM_SPRUCE_PLANKS
        | ITEM_JUNGLE_PLANKS
        | ITEM_ACACIA_PLANKS
        | ITEM_BIRCH_LEAVES
        | ITEM_SPRUCE_LEAVES
        | ITEM_JUNGLE_LEAVES
        | ITEM_ACACIA_LEAVES
        | ITEM_BIRCH_SAPLING
        | ITEM_SPRUCE_SAPLING
        | ITEM_JUNGLE_SAPLING
        | ITEM_ACACIA_SAPLING
        | ITEM_DANDELION
        | ITEM_POPPY
        | ITEM_BLUE_ORCHID
        | ITEM_ALLIUM
        | ITEM_AZURE_BLUET
        | ITEM_OXEYE_DAISY
        | ITEM_CORNFLOWER
        | ITEM_LILY_OF_THE_VALLEY
        | ITEM_FERN
        | ITEM_SUGAR_CANE
        | ITEM_CACTUS
        | ITEM_BROWN_MUSHROOM
        | ITEM_RED_MUSHROOM
        | ITEM_PUMPKIN
        | ITEM_MELON
        | ITEM_OAK_STAIRS
        | ITEM_COBBLESTONE_STAIRS
        | ITEM_OAK_SLAB
        | ITEM_COBBLESTONE_SLAB
        | ITEM_OAK_FENCE
        | ITEM_OAK_FENCE_GATE
        | ITEM_OAK_TRAPDOOR
        | ITEM_LADDER
        | ITEM_COBBLESTONE_WALL
        | ITEM_GLASS_PANE
        | ITEM_IRON_BARS
        | ITEM_WHITE_CARPET
        | ITEM_OBSIDIAN
        | ITEM_BASALT
        | ITEM_SOUL_SOIL
        | ITEM_BLUE_ICE
        | ITEM_RED_SAND
        | ITEM_WHITE_CONCRETE_POWDER
        | ITEM_WHITE_CONCRETE
        | ITEM_DRAGON_EGG
        | ITEM_POINTED_DRIPSTONE
        | ITEM_FLINT_AND_STEEL
        | ITEM_NETHERRACK
        | ITEM_TNT => true,
        ITEM_POTATO | ITEM_CARROT => is_farmland(target_block_id),
        _ => super::survival::is_survival_placeable_item(item_id),
    }
}

pub(crate) fn resolve_secondary_use(ctx: &SecondaryUseContext) -> SecondaryUseOutcome {
    let target_block = ctx.target.block;
    if !ctx.sneaking
        && let Some((_, block_id)) = target_block
    {
        if is_container_block(block_id) {
            return SecondaryUseOutcome::Intent(ClientIntent::OpenContainer(ctx.look));
        }
        if is_door(block_id)
            || matches!(
                domain::blocks::block_id(block_id),
                Some(BlockId::OakFenceGate | BlockId::OakTrapdoor)
            )
            || super::survival::should_toggle_survival_block(block_id, &ctx.selected_stack)
        {
            return SecondaryUseOutcome::Intent(ClientIntent::ToggleDoor(ctx.look));
        }
        if is_bed(block_id) {
            return SecondaryUseOutcome::Intent(ClientIntent::SleepBed(ctx.look));
        }
    }

    let held_item = if ctx.selected_stack.count() > 0 {
        ctx.selected_stack.item()
    } else {
        ITEM_NONE
    };
    if held_item == ITEM_NONE {
        return SecondaryUseOutcome::Pass;
    }

    if matches!(held_item, ITEM_STONE_HOE | ITEM_IRON_HOE)
        && target_block.is_some_and(|(_, block_id)| matches!(block_id, DIRT | GRASS))
    {
        return SecondaryUseOutcome::Intent(ClientIntent::TillSoil(ctx.look));
    }
    if held_item == ITEM_BONE_MEAL
        && target_block.is_some_and(|(_, block_id)| is_crop(block_id) || is_sapling(block_id))
    {
        return SecondaryUseOutcome::Intent(ClientIntent::BoneMeal(ctx.look));
    }
    if held_item == ITEM_EMPTY_BUCKET && ctx.target.fluid_source.is_some() {
        return SecondaryUseOutcome::Intent(ClientIntent::CollectWater(ctx.look));
    }
    if matches!(held_item, ITEM_WATER_BUCKET | ITEM_LAVA_BUCKET) && target_block.is_some() {
        return SecondaryUseOutcome::Intent(ClientIntent::PlaceWater(ctx.look));
    }
    if let Some((_, block_id)) = target_block
        && is_placeable_item(held_item, block_id)
        && let Ok(placement) = PlacementIntent::try_new(ctx.look, ctx.selected_slot)
    {
        return SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(placement));
    }
    if armor_slot_for_item(held_item).is_some() {
        return SecondaryUseOutcome::Intent(ClientIntent::EquipArmor);
    }
    if can_eat_stack(&ctx.selected_stack, ctx.hunger) {
        return SecondaryUseOutcome::StartEating;
    }
    SecondaryUseOutcome::Pass
}

#[derive(Debug)]
pub(crate) struct SecondaryUseTracker {
    selected_slot: u8,
    selected_stack: ItemStack,
    hunger: u8,
    queued_clicks: u8,
    repeat_delay: u8,
    using_eat: bool,
}

impl Default for SecondaryUseTracker {
    fn default() -> Self {
        Self {
            selected_slot: 0,
            selected_stack: ItemStack::EMPTY,
            hunger: MAX_HUNGER,
            queued_clicks: 0,
            repeat_delay: 0,
            using_eat: false,
        }
    }
}

impl SecondaryUseTracker {
    pub(crate) fn eating(&self) -> bool {
        self.using_eat
    }

    pub(crate) fn queue_click(&mut self) {
        self.queued_clicks = self
            .queued_clicks
            .saturating_add(1)
            .min(MAX_QUEUED_SECONDARY_CLICKS);
    }

    pub(crate) fn release_active(&mut self) {
        self.queued_clicks = 0;
        self.using_eat = false;
    }

    pub(crate) fn observe_inventory(&mut self, slot: u8, stack: ItemStack) {
        self.selected_slot = slot;
        self.selected_stack = stack;
        if !can_eat_stack(&self.selected_stack, self.hunger) {
            self.using_eat = false;
        }
    }

    pub(crate) fn clear_inventory(&mut self) {
        self.selected_slot = 0;
        self.selected_stack = ItemStack::EMPTY;
        self.using_eat = false;
    }

    pub(crate) fn observe_hunger(&mut self, hunger: u8) {
        self.hunger = hunger;
        if !can_eat_stack(&self.selected_stack, self.hunger) {
            self.using_eat = false;
        }
    }

    pub(crate) fn step<F>(
        &mut self,
        active: bool,
        secondary_down: bool,
        sneaking: bool,
        look: Option<LookAngles>,
        query_target: &mut F,
    ) -> Option<ClientIntent>
    where
        F: FnMut(LookAngles) -> InteractionTarget,
    {
        self.repeat_delay = self.repeat_delay.saturating_sub(1);
        if !active {
            self.release_active();
            return None;
        }
        if self.using_eat {
            self.queued_clicks = 0;
            if !secondary_down || !can_eat_stack(&self.selected_stack, self.hunger) {
                self.using_eat = false;
            }
            return None;
        }

        let pressed = self.queued_clicks > 0;
        if pressed {
            self.queued_clicks -= 1;
        }
        let repeat = !pressed && secondary_down && self.repeat_delay == 0;
        if !pressed && !repeat {
            return None;
        }

        let look = look?;
        self.repeat_delay = RIGHT_CLICK_REPEAT_TICKS;
        let ctx = SecondaryUseContext {
            look,
            sneaking,
            selected_slot: self.selected_slot,
            selected_stack: self.selected_stack.clone(),
            hunger: self.hunger,
            target: query_target(look),
        };
        match resolve_secondary_use(&ctx) {
            SecondaryUseOutcome::Intent(intent) => {
                self.using_eat = false;
                Some(intent)
            }
            SecondaryUseOutcome::StartEating => {
                self.using_eat = secondary_down;
                None
            }
            SecondaryUseOutcome::Pass => {
                self.using_eat = false;
                None
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModalTransition {
    pub capture_cursor: Option<bool>,
    pub close_action: Option<InputAction>,
    pub handled: bool,
}

impl ModalTransition {
    fn ignored() -> Self {
        Self {
            capture_cursor: None,
            close_action: None,
            handled: false,
        }
    }

    fn handled(capture_cursor: Option<bool>, close_action: Option<InputAction>) -> Self {
        Self {
            capture_cursor,
            close_action,
            handled: true,
        }
    }
}

fn close_container_action(token: ContainerToken) -> InputAction {
    InputAction {
        intent: ClientIntent::CloseContainer,
        container: Some(token),
        crafting: None,
    }
}

fn close_workbench_action(token: CraftingViewToken) -> InputAction {
    InputAction {
        intent: ClientIntent::CloseContainer,
        container: None,
        crafting: Some(token),
    }
}

pub(crate) fn apply_escape_key(mode: &mut DesktopUiMode, focused: bool) -> ModalTransition {
    if matches!(mode, DesktopUiMode::TexturePacks) {
        return ModalTransition::ignored();
    }
    match mode.on_escape() {
        EscapeOutcome::OpenedPause | EscapeOutcome::Ignored | EscapeOutcome::ClosedTexturePacks => {
            ModalTransition::handled(Some(false), None)
        }
        EscapeOutcome::ResumedGame | EscapeOutcome::ClosedChat | EscapeOutcome::ClosedInventory => {
            ModalTransition::handled(focused.then_some(true), None)
        }
        EscapeOutcome::ClosedWorkbench(token) => {
            ModalTransition::handled(focused.then_some(true), Some(close_workbench_action(token)))
        }
        EscapeOutcome::ClosedContainer(token) => {
            ModalTransition::handled(focused.then_some(true), Some(close_container_action(token)))
        }
    }
}

pub(crate) fn apply_inventory_key(mode: &mut DesktopUiMode, focused: bool) -> ModalTransition {
    match mode.on_inventory_toggle() {
        InventoryToggleOutcome::OpenedInventory => ModalTransition::handled(Some(false), None),
        InventoryToggleOutcome::ClosedInventory => {
            ModalTransition::handled(focused.then_some(true), None)
        }
        InventoryToggleOutcome::ClosedWorkbench(token) => {
            ModalTransition::handled(focused.then_some(true), Some(close_workbench_action(token)))
        }
        InventoryToggleOutcome::ClosedContainer(token) => {
            ModalTransition::handled(focused.then_some(true), Some(close_container_action(token)))
        }
        InventoryToggleOutcome::Ignored => ModalTransition::ignored(),
    }
}

pub(crate) fn apply_chat_key(mode: &mut DesktopUiMode) -> ModalTransition {
    if mode.open_chat() {
        ModalTransition::handled(Some(false), None)
    } else {
        ModalTransition::ignored()
    }
}
