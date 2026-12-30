use domain::blocks::{BlockId, state_of};
use domain::items::{
    ITEM_ALLIUM, ITEM_AZURE_BLUET, ITEM_BLUE_ORCHID, ITEM_BROWN_MUSHROOM, ITEM_CACTUS, ITEM_CARROT,
    ITEM_CORNFLOWER, ITEM_DANDELION, ITEM_LILY_OF_THE_VALLEY, ITEM_OXEYE_DAISY, ITEM_POPPY,
    ITEM_POTATO, ITEM_RED_MUSHROOM, ITEM_SUGAR_CANE, ITEM_WHEAT, ITEM_WHEAT_SEEDS,
};

use super::*;

pub(crate) fn environment_plant_outputs(
    seed: i64,
    tick: u64,
    dimension: Dimension,
    pos: BlockPos,
    block: u16,
) -> Option<Vec<ItemStack>> {
    let stack = |item, count| ItemStack {
        item,
        count,
        durability: 0,
    };
    let state = state_of(block)?;
    let id = state.block();
    if id.is_sapling() {
        return Some(vec![stack(id.wood_species()?.sapling_item(), 1)]);
    }
    Some(match id {
        BlockId::Wheat => match state.age() {
            Some(7) => {
                let (wheat, seeds) = harvest::wheat(seed, tick, dimension.get().into(), pos);
                vec![stack(ITEM_WHEAT, wheat), stack(ITEM_WHEAT_SEEDS, seeds)]
            }
            _ => vec![stack(ITEM_WHEAT_SEEDS, 1)],
        },
        BlockId::Potato => vec![stack(ITEM_POTATO, 1)],
        BlockId::Carrot => vec![stack(ITEM_CARROT, 1)],
        BlockId::Dandelion => vec![stack(ITEM_DANDELION, 1)],
        BlockId::Poppy => vec![stack(ITEM_POPPY, 1)],
        BlockId::BlueOrchid => vec![stack(ITEM_BLUE_ORCHID, 1)],
        BlockId::Allium => vec![stack(ITEM_ALLIUM, 1)],
        BlockId::AzureBluet => vec![stack(ITEM_AZURE_BLUET, 1)],
        BlockId::OxeyeDaisy => vec![stack(ITEM_OXEYE_DAISY, 1)],
        BlockId::Cornflower => vec![stack(ITEM_CORNFLOWER, 1)],
        BlockId::LilyOfTheValley => vec![stack(ITEM_LILY_OF_THE_VALLEY, 1)],
        BlockId::SugarCane => vec![stack(ITEM_SUGAR_CANE, 1)],
        BlockId::Cactus => vec![stack(ITEM_CACTUS, 1)],
        BlockId::BrownMushroom => vec![stack(ITEM_BROWN_MUSHROOM, 1)],
        BlockId::RedMushroom => vec![stack(ITEM_RED_MUSHROOM, 1)],
        _ => return None,
    })
}
pub(super) fn plant_drop_batch(
    ctx: &TickContext<'_>,
    observed: BlockObservation,
    stacks: Vec<ItemStack>,
) -> Option<DropBatch> {
    let delay = ctx.read().environment()?.tunables.drop_pickup_delay_ticks();
    let pos = observed.pos;
    DropBatch::try_new(
        DropSource::System {
            rule: SystemRule::Footprint,
            tick: ctx.read().tick(),
            target: pos,
        },
        observed.key.dimension,
        FiniteVec3::try_new([
            pos.x() as f32 + 0.5,
            pos.y() as f32 + 0.5,
            pos.z() as f32 + 0.5,
        ])
        .ok()?,
        stacks,
        delay,
    )
    .ok()
}
