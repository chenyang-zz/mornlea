use domain::blocks::{
    ANVIL, BARREL, BOOKSHELF, BlockId, BlockState, CAMPFIRE, CHIPPED_ANVIL, COAL_BLOCK, COMPOSTER,
    COPPER_BLOCK, DAMAGED_ANVIL, DIAMOND_BLOCK, DyeColor, ENCHANTING_TABLE, Facing6, GLOWSTONE,
    GOLD_BLOCK, HorizontalFacing, LANTERN, LAPIS_BLOCK, OAK_SIGN, REDSTONE_BLOCK, SANDSTONE,
    WATER_SOURCE, block_id,
};
use domain::items::{
    ITEM_ANVIL, ITEM_BARREL, ITEM_BOOK, ITEM_BOOKSHELF, ITEM_CAMPFIRE, ITEM_CHIPPED_ANVIL,
    ITEM_COAL, ITEM_COAL_BLOCK, ITEM_COMPOSTER, ITEM_COPPER_BLOCK, ITEM_DAMAGED_ANVIL,
    ITEM_DIAMOND_BLOCK, ITEM_ENCHANTING_TABLE, ITEM_GLOWSTONE, ITEM_GLOWSTONE_DUST,
    ITEM_GOLD_BLOCK, ITEM_LANTERN, ITEM_LAPIS_BLOCK, ITEM_OAK_SIGN, ITEM_REDSTONE_BLOCK,
    ITEM_SANDSTONE,
};
use domain::{BlockPos, Dimension, LookAngles, RejectReason};
use engine::native::contracts::raycast::RayFace;
use world::{SupportFace, SupportType};

use super::placement::{PlacementResolveFailure, placement_write};
use super::support::{placement_overlaps_body, placement_support_block};
use super::{BlockDrop, BlockObservation, BlockWrite, ItemPlacement, RuleReject, look_direction};
use crate::core::state::AuthorityReadView;
use crate::rules::harvest;

pub(super) fn item_placement(item: u16) -> Option<ItemPlacement> {
    if let Some(color) = DyeColor::from_wool_item(item) {
        return Some(ItemPlacement::Fixed(color.wool_block().default_state_id()));
    }
    if let Some(color) = DyeColor::from_bed_item(item) {
        return Some(ItemPlacement::Fixed(color.bed_block().default_state_id()));
    }
    match item {
        ITEM_SANDSTONE => Some(ItemPlacement::Fixed(SANDSTONE)),
        ITEM_COAL_BLOCK => Some(ItemPlacement::Fixed(COAL_BLOCK)),
        ITEM_COPPER_BLOCK => Some(ItemPlacement::Fixed(COPPER_BLOCK)),
        ITEM_GOLD_BLOCK => Some(ItemPlacement::Fixed(GOLD_BLOCK)),
        ITEM_REDSTONE_BLOCK => Some(ItemPlacement::Fixed(REDSTONE_BLOCK)),
        ITEM_LAPIS_BLOCK => Some(ItemPlacement::Fixed(LAPIS_BLOCK)),
        ITEM_DIAMOND_BLOCK => Some(ItemPlacement::Fixed(DIAMOND_BLOCK)),
        ITEM_LANTERN => Some(ItemPlacement::Fixed(LANTERN)),
        ITEM_CAMPFIRE => Some(ItemPlacement::Fixed(CAMPFIRE)),
        ITEM_GLOWSTONE => Some(ItemPlacement::Fixed(GLOWSTONE)),
        ITEM_ANVIL => Some(ItemPlacement::Fixed(ANVIL)),
        ITEM_CHIPPED_ANVIL => Some(ItemPlacement::Fixed(CHIPPED_ANVIL)),
        ITEM_DAMAGED_ANVIL => Some(ItemPlacement::Fixed(DAMAGED_ANVIL)),
        ITEM_ENCHANTING_TABLE => Some(ItemPlacement::Fixed(ENCHANTING_TABLE)),
        ITEM_BOOKSHELF => Some(ItemPlacement::Fixed(BOOKSHELF)),
        ITEM_BARREL => Some(ItemPlacement::Fixed(BARREL)),
        ITEM_COMPOSTER => Some(ItemPlacement::Fixed(COMPOSTER)),
        ITEM_OAK_SIGN => Some(ItemPlacement::Fixed(OAK_SIGN)),
        _ => None,
    }
}

pub(super) fn block_drop(id: BlockId) -> Option<BlockDrop> {
    if let Some(color) = DyeColor::from_wool_block(id) {
        return Some(BlockDrop::Standard(color.wool_item()));
    }
    if let Some(color) = DyeColor::from_bed_block(id) {
        return Some(BlockDrop::Standard(color.bed_item()));
    }
    match id {
        BlockId::Sandstone => Some(BlockDrop::Standard(ITEM_SANDSTONE)),
        BlockId::CoalBlock => Some(BlockDrop::Standard(ITEM_COAL_BLOCK)),
        BlockId::CopperBlock => Some(BlockDrop::Standard(ITEM_COPPER_BLOCK)),
        BlockId::GoldBlock => Some(BlockDrop::Standard(ITEM_GOLD_BLOCK)),
        BlockId::RedstoneBlock => Some(BlockDrop::Standard(ITEM_REDSTONE_BLOCK)),
        BlockId::LapisBlock => Some(BlockDrop::Standard(ITEM_LAPIS_BLOCK)),
        BlockId::DiamondBlock => Some(BlockDrop::Standard(ITEM_DIAMOND_BLOCK)),
        BlockId::Lantern => Some(BlockDrop::Standard(ITEM_LANTERN)),
        BlockId::Campfire => Some(BlockDrop::Standard(ITEM_COAL)),
        BlockId::Glowstone => Some(BlockDrop::Standard(ITEM_GLOWSTONE_DUST)),
        BlockId::Anvil => Some(BlockDrop::Standard(ITEM_ANVIL)),
        BlockId::ChippedAnvil => Some(BlockDrop::Standard(ITEM_CHIPPED_ANVIL)),
        BlockId::DamagedAnvil => Some(BlockDrop::Standard(ITEM_DAMAGED_ANVIL)),
        BlockId::EnchantingTable => Some(BlockDrop::Standard(ITEM_ENCHANTING_TABLE)),
        BlockId::Bookshelf => Some(BlockDrop::Standard(ITEM_BOOK)),
        BlockId::Barrel => Some(BlockDrop::Standard(ITEM_BARREL)),
        BlockId::Composter => Some(BlockDrop::Standard(ITEM_COMPOSTER)),
        BlockId::OakSign | BlockId::OakWallSign => Some(BlockDrop::Standard(ITEM_OAK_SIGN)),
        _ => None,
    }
}

pub(super) fn drop_count(
    id: BlockId,
    seed: i64,
    tick: u64,
    dimension: u32,
    pos: BlockPos,
) -> Option<u8> {
    match id {
        BlockId::Glowstone => Some(harvest::glowstone_dust(seed, tick, dimension, pos)),
        BlockId::Campfire => Some(2),
        BlockId::Bookshelf => Some(3),
        _ => None,
    }
}

pub(super) struct SurvivalPlaceCtx<'a> {
    pub(super) view: &'a AuthorityReadView<'a>,
    pub(super) dimension: Dimension,
    pub(super) hit_observed_block: u16,
    pub(super) hit_face: RayFace,
    pub(super) target: BlockPos,
    pub(super) target_obs: BlockObservation,
    pub(super) look: LookAngles,
    pub(super) facing: HorizontalFacing,
    pub(super) body_pos: [f32; 3],
    pub(super) body_height: f32,
}

const fn horizontal_to_facing6(facing: HorizontalFacing) -> Facing6 {
    match facing {
        HorizontalFacing::North => Facing6::North,
        HorizontalFacing::South => Facing6::South,
        HorizontalFacing::West => Facing6::West,
        HorizontalFacing::East => Facing6::East,
    }
}

fn lantern_can_hang(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    target: BlockPos,
) -> Result<bool, RuleReject> {
    let above_y = target
        .y()
        .checked_add(1)
        .ok_or(RuleReject::Wire(RejectReason::ChunkNotReady))?;
    let above = placement_support_block(
        view,
        dimension,
        BlockPos::new(target.x(), above_y, target.z()),
    )?;
    Ok(world::is_face_sturdy(
        above,
        SupportFace::Down,
        SupportType::Center,
    ))
}

fn lantern_can_stand(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    target: BlockPos,
) -> Result<bool, RuleReject> {
    let below_y = target
        .y()
        .checked_sub(1)
        .ok_or(RuleReject::Wire(RejectReason::ChunkNotReady))?;
    let below = placement_support_block(
        view,
        dimension,
        BlockPos::new(target.x(), below_y, target.z()),
    )?;
    Ok(world::is_face_sturdy(
        below,
        SupportFace::Up,
        SupportType::Center,
    ))
}

fn resolve_lantern(ctx: &SurvivalPlaceCtx<'_>) -> Result<u16, PlacementResolveFailure> {
    let hanging = if ctx.hit_face == RayFace::NegY {
        if lantern_can_hang(ctx.view, ctx.dimension, ctx.target)
            .map_err(PlacementResolveFailure::from_preflight)?
        {
            true
        } else if lantern_can_stand(ctx.view, ctx.dimension, ctx.target)
            .map_err(PlacementResolveFailure::from_preflight)?
        {
            false
        } else {
            return Err(PlacementResolveFailure::Refused(RejectReason::InvalidBlock));
        }
    } else if lantern_can_stand(ctx.view, ctx.dimension, ctx.target)
        .map_err(PlacementResolveFailure::from_preflight)?
    {
        false
    } else if lantern_can_hang(ctx.view, ctx.dimension, ctx.target)
        .map_err(PlacementResolveFailure::from_preflight)?
    {
        true
    } else {
        return Err(PlacementResolveFailure::Refused(RejectReason::InvalidBlock));
    };
    Ok(BlockState::lantern(hanging, ctx.target_obs.block == WATER_SOURCE).id())
}

fn resolve_barrel(ctx: &SurvivalPlaceCtx<'_>) -> u16 {
    let dir = look_direction(ctx.look.yaw(), ctx.look.pitch());
    let barrel_facing = if dir[1].abs() > dir[0].abs().max(dir[2].abs()) {
        if dir[1] > 0.0 {
            Facing6::Down
        } else {
            Facing6::Up
        }
    } else {
        horizontal_to_facing6(ctx.facing.opposite())
    };
    BlockState::barrel(barrel_facing, false).id()
}

fn resolve_oak_sign(ctx: &SurvivalPlaceCtx<'_>) -> Result<u16, PlacementResolveFailure> {
    use PlacementResolveFailure::Refused;
    let water = ctx.target_obs.block == WATER_SOURCE;
    match ctx.hit_face {
        RayFace::NegY => Err(Refused(RejectReason::InvalidBlock)),
        RayFace::PosY => {
            let below_y = ctx
                .target
                .y()
                .checked_sub(1)
                .ok_or(Refused(RejectReason::ChunkNotReady))?;
            let below = placement_support_block(
                ctx.view,
                ctx.dimension,
                BlockPos::new(ctx.target.x(), below_y, ctx.target.z()),
            )
            .map_err(PlacementResolveFailure::from_preflight)?;
            if !world::supports_standing_sign(below) {
                return Err(Refused(RejectReason::InvalidBlock));
            }
            let deg = f64::from(ctx.look.yaw().to_degrees()) + 180.0;
            let rotation = (deg * 16.0 / 360.0 + 0.5).floor().rem_euclid(16.0) as u8;
            Ok(BlockState::oak_sign(rotation, water)
                .expect("valid sign rotation")
                .id())
        }
        horizontal => {
            if !world::supports_wall_sign(ctx.hit_observed_block) {
                return Err(Refused(RejectReason::InvalidBlock));
            }
            let wall_facing = match horizontal {
                RayFace::PosZ => HorizontalFacing::South,
                RayFace::NegZ => HorizontalFacing::North,
                RayFace::PosX => HorizontalFacing::East,
                RayFace::NegX => HorizontalFacing::West,
                _ => unreachable!("handled above"),
            };
            Ok(BlockState::oak_wall_sign(wall_facing, water).id())
        }
    }
}

pub(super) fn try_resolve_survival_placement(
    ctx: &SurvivalPlaceCtx<'_>,
    form: u16,
) -> Result<Option<Vec<BlockWrite>>, PlacementResolveFailure> {
    let Some(id) = block_id(form) else {
        return Ok(None);
    };
    let placed = match id {
        BlockId::Lantern => resolve_lantern(ctx)?,
        BlockId::Campfire => {
            let water = ctx.target_obs.block == WATER_SOURCE;
            BlockState::campfire(ctx.facing, !water, false, water).id()
        }
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => {
            BlockState::anvil(id, ctx.facing.clockwise())
                .expect("anvil state")
                .id()
        }
        BlockId::Barrel => resolve_barrel(ctx),
        BlockId::OakSign => resolve_oak_sign(ctx)?,
        _ => return Ok(None),
    };
    if placement_overlaps_body(placed, ctx.target, ctx.body_pos, ctx.body_height) {
        return Err(PlacementResolveFailure::Refused(RejectReason::Occupied));
    }
    Ok(Some(vec![placement_write(ctx.target_obs, placed)?]))
}
