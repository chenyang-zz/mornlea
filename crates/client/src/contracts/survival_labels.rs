use domain::blocks::{BlockId, BlockState, DyeColor};

const fn dye_wool_label(color: DyeColor) -> &'static str {
    match color {
        DyeColor::White => "白色羊毛",
        DyeColor::Orange => "橙色羊毛",
        DyeColor::Magenta => "品红色羊毛",
        DyeColor::LightBlue => "淡蓝色羊毛",
        DyeColor::Yellow => "黄色羊毛",
        DyeColor::Lime => "黄绿色羊毛",
        DyeColor::Pink => "粉红色羊毛",
        DyeColor::Gray => "灰色羊毛",
        DyeColor::LightGray => "淡灰色羊毛",
        DyeColor::Cyan => "青色羊毛",
        DyeColor::Purple => "紫色羊毛",
        DyeColor::Blue => "蓝色羊毛",
        DyeColor::Brown => "棕色羊毛",
        DyeColor::Green => "绿色羊毛",
        DyeColor::Red => "红色羊毛",
        DyeColor::Black => "黑色羊毛",
    }
}

const fn dye_bed_label(color: DyeColor) -> &'static str {
    match color {
        DyeColor::White => "床",
        DyeColor::Orange => "橙色床",
        DyeColor::Magenta => "品红色床",
        DyeColor::LightBlue => "淡蓝色床",
        DyeColor::Yellow => "黄色床",
        DyeColor::Lime => "黄绿色床",
        DyeColor::Pink => "粉红色床",
        DyeColor::Gray => "灰色床",
        DyeColor::LightGray => "淡灰色床",
        DyeColor::Cyan => "青色床",
        DyeColor::Purple => "紫色床",
        DyeColor::Blue => "蓝色床",
        DyeColor::Brown => "棕色床",
        DyeColor::Green => "绿色床",
        DyeColor::Red => "红色床",
        DyeColor::Black => "黑色床",
    }
}

pub(super) const fn survival_block_label(state: BlockState) -> Option<&'static str> {
    let block = state.block();
    if let Some(color) = DyeColor::from_wool_block(block) {
        return Some(dye_wool_label(color));
    }
    if let Some(color) = DyeColor::from_bed_block(block) {
        return Some(dye_bed_label(color));
    }
    Some(match block {
        BlockId::Sandstone => "砂岩",
        BlockId::CoalBlock => "煤炭块",
        BlockId::CopperBlock => "铜块",
        BlockId::GoldBlock => "金块",
        BlockId::RedstoneBlock => "红石块",
        BlockId::LapisBlock => "青金石块",
        BlockId::DiamondBlock => "钻石块",
        BlockId::Glowstone => "萤石",
        BlockId::EnchantingTable => "附魔台",
        BlockId::Bookshelf => "书架",
        BlockId::Lantern => "灯笼",
        BlockId::Campfire => {
            if matches!(state.lit(), Some(true)) {
                "营火"
            } else {
                "熄灭的营火"
            }
        }
        BlockId::Anvil => "铁砧",
        BlockId::ChippedAnvil => "开裂的铁砧",
        BlockId::DamagedAnvil => "损坏的铁砧",
        BlockId::Barrel => "木桶",
        BlockId::Composter => "堆肥桶",
        BlockId::OakSign => "橡木告示牌",
        BlockId::OakWallSign => "墙上的橡木告示牌",
        BlockId::RedstoneTorch => {
            if matches!(state.lit(), Some(true)) {
                "红石火把"
            } else {
                "熄灭的红石火把"
            }
        }
        BlockId::SeaLantern => "海晶灯",
        BlockId::JackOLantern => "南瓜灯",
        BlockId::SoulTorch => "灵魂火把",
        BlockId::SoulLantern => "灵魂灯笼",
        BlockId::SoulCampfire => {
            if matches!(state.lit(), Some(true)) {
                "灵魂营火"
            } else {
                "熄灭的灵魂营火"
            }
        }
        BlockId::RedstoneLamp => {
            if matches!(state.lit(), Some(true)) {
                "点亮的红石灯"
            } else {
                "红石灯"
            }
        }
        BlockId::Shroomlight => "菌光体",
        BlockId::MagmaBlock => "岩浆块",
        BlockId::CryingObsidian => "哭泣的黑曜石",
        _ => return None,
    })
}
