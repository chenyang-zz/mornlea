use super::*;
use crate::presentation::{BoundedText, TextKind};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct FamilyKey {
    pub logical_name: &'static str,
    pub major: u16,
    pub minor: u16,
}

pub const FAMILY_SESSION: &str = "session";
pub const FAMILY_INPUT: &str = "input";
pub const FAMILY_TERRAIN: &str = "terrain";
pub const FAMILY_ACTORS: &str = "actors";
pub const FAMILY_PLAYER_VIEW: &str = "player-view";
pub const FAMILY_INVENTORY_UI: &str = "inventory-ui";
pub const FAMILY_WORLD_UI: &str = "world-ui";
pub const FAMILY_AUDIO_CUES: &str = "audio-cues";
pub const FAMILY_LIFECYCLE: &str = "lifecycle";
pub const FAMILY_DIAGNOSTICS: &str = "diagnostics";

impl FamilyKey {
    /// Publishes a major 1 / minor 0 key under a known logical name.
    pub fn try_new(logical_name: &'static str) -> Result<Self, ClientError> {
        let known = matches!(
            logical_name,
            FAMILY_SESSION
                | FAMILY_INPUT
                | FAMILY_TERRAIN
                | FAMILY_ACTORS
                | FAMILY_PLAYER_VIEW
                | FAMILY_INVENTORY_UI
                | FAMILY_WORLD_UI
                | FAMILY_AUDIO_CUES
                | FAMILY_LIFECYCLE
                | FAMILY_DIAGNOSTICS
        );
        if !known {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            logical_name,
            major: 1,
            minor: 0,
        })
    }
}

/// The per-record operation. Valid packets such as `ForgetChunks` carry no
/// source tick; removal precedes reuse of the same stable id.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FamilyOperation {
    Upsert,
    Remove,
}

/// The owned checked record header every family record carries, even when a
/// frame parent repeats the same epoch and revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecordHeader {
    epoch: SessionEpoch,
    revision: ConfirmedRevision,
    source_tick: Option<u64>,
    operation: FamilyOperation,
}

impl RecordHeader {
    pub fn try_new(
        epoch: SessionEpoch,
        revision: ConfirmedRevision,
        source_tick: Option<u64>,
        operation: FamilyOperation,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            epoch,
            revision,
            source_tick,
            operation,
        })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn revision(&self) -> ConfirmedRevision {
        self.revision
    }

    pub fn source_tick(&self) -> Option<u64> {
        self.source_tick
    }

    pub fn operation(&self) -> FamilyOperation {
        self.operation
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        8 + 8 + 1 + self.source_tick.map_or(0, |_| 8) + 1
    }
}

static BLOCK_DISPLAY_NAMES: [&str; 105] = [
    "空气",
    "屏障",
    "石头",
    "泥土",
    "草方块",
    "基岩",
    "石砖",
    "煤矿石",
    "铁矿石",
    "熔炉",
    "铁块",
    "箱子",
    "发光块",
    "圆石",
    "平滑石",
    "沙子",
    "砾石",
    "橡木原木",
    "橡木木板",
    "树叶",
    "玻璃",
    "砖块",
    "白色羊毛",
    "红色瓦块",
    "黏土",
    "雪块",
    "苔藓圆石",
    "水源",
    "一级流水",
    "二级流水",
    "三级流水",
    "四级流水",
    "五级流水",
    "六级流水",
    "七级流水",
    "干耕地",
    "湿耕地",
    "小麦阶段0",
    "小麦阶段1",
    "小麦阶段2",
    "小麦阶段3",
    "小麦阶段4",
    "小麦阶段5",
    "小麦阶段6",
    "小麦阶段7",
    "工作台",
    "马铃薯阶段0",
    "马铃薯阶段1",
    "马铃薯阶段2",
    "马铃薯阶段3",
    "马铃薯阶段4",
    "马铃薯阶段5",
    "马铃薯阶段6",
    "马铃薯阶段7",
    "胡萝卜阶段0",
    "胡萝卜阶段1",
    "胡萝卜阶段2",
    "胡萝卜阶段3",
    "胡萝卜阶段4",
    "胡萝卜阶段5",
    "胡萝卜阶段6",
    "胡萝卜阶段7",
    "木门下半_南关",
    "木门下半_南开",
    "木门下半_西关",
    "木门下半_西开",
    "木门下半_北关",
    "木门下半_北开",
    "木门下半_东关",
    "木门下半_东开",
    "木门上半",
    "落地火把",
    "墙挂火把+X",
    "墙挂火把-X",
    "墙挂火把+Z",
    "墙挂火把-Z",
    "床尾_南",
    "床尾_西",
    "床尾_北",
    "床尾_东",
    "床头_南",
    "床头_西",
    "床头_北",
    "床头_东",
    "短草",
    "雪层1档",
    "雪层2档",
    "雪层3档",
    "雪层4档",
    "橡树树苗",
    "岩浆源",
    "深板岩",
    "深板岩圆石",
    "铜矿石",
    "金矿石",
    "红石矿石",
    "青金石矿石",
    "钻石矿石",
    "深层煤矿石",
    "深层铁矿石",
    "深层铜矿石",
    "深层金矿石",
    "深层红石矿石",
    "深层青金石矿石",
    "深层钻石矿石",
];

/// The registered display label of one block id, or `None` when the id is
/// outside the registry. Unregistered ids have no label: the caller renders
/// no invented text for them.
pub fn registered_label(block: u16) -> Option<&'static str> {
    if let Some(&label) = BLOCK_DISPLAY_NAMES.get(block as usize) {
        return Some(label);
    }
    let state = domain::blocks::state_of(block)?;
    use domain::blocks::BlockId;
    Some(match state.block() {
        BlockId::OakLog => "橡木原木",
        BlockId::Furnace => {
            if state.lit() == Some(true) {
                "燃烧中的熔炉"
            } else {
                "熔炉"
            }
        }
        BlockId::Chest => "箱子",
        BlockId::Leaves => "树叶",
        BlockId::Door => {
            if state.door_half() == Some(domain::blocks::DoorHalf::Upper) {
                "木门上半"
            } else {
                "木门下半"
            }
        }
        BlockId::BirchLog => "白桦原木",
        BlockId::SpruceLog => "云杉原木",
        BlockId::JungleLog => "丛林原木",
        BlockId::AcaciaLog => "金合欢原木",
        BlockId::BirchPlanks => "白桦木板",
        BlockId::SprucePlanks => "云杉木板",
        BlockId::JunglePlanks => "丛林木板",
        BlockId::AcaciaPlanks => "金合欢木板",
        BlockId::BirchLeaves => "白桦树叶",
        BlockId::SpruceLeaves => "云杉树叶",
        BlockId::JungleLeaves => "丛林树叶",
        BlockId::AcaciaLeaves => "金合欢树叶",
        BlockId::BirchSapling => "白桦树苗",
        BlockId::SpruceSapling => "云杉树苗",
        BlockId::JungleSapling => "丛林树苗",
        BlockId::AcaciaSapling => "金合欢树苗",
        BlockId::Dandelion => "蒲公英",
        BlockId::Poppy => "虞美人",
        BlockId::BlueOrchid => "兰花",
        BlockId::Allium => "绒球葱",
        BlockId::AzureBluet => "蓝花美耳草",
        BlockId::OxeyeDaisy => "滨菊",
        BlockId::Cornflower => "矢车菊",
        BlockId::LilyOfTheValley => "铃兰",
        BlockId::Fern => "蕨",
        BlockId::TallGrass => "高草丛",
        BlockId::LargeFern => "大型蕨",
        BlockId::SugarCane => "甘蔗",
        BlockId::Cactus => "仙人掌",
        BlockId::BrownMushroom => "棕色蘑菇",
        BlockId::RedMushroom => "红色蘑菇",
        BlockId::Pumpkin => "南瓜",
        BlockId::Melon => "西瓜",
        BlockId::OakStairs => "橡木楼梯",
        BlockId::CobblestoneStairs => "圆石楼梯",
        BlockId::OakSlab => "橡木台阶",
        BlockId::CobblestoneSlab => "圆石台阶",
        BlockId::OakFence => "橡木栅栏",
        BlockId::OakFenceGate => "橡木栅栏门",
        BlockId::OakTrapdoor => "橡木活板门",
        BlockId::Ladder => "梯子",
        BlockId::CobblestoneWall => "圆石墙",
        BlockId::GlassPane => "玻璃板",
        BlockId::IronBars => "铁栏杆",
        BlockId::WhiteCarpet => "白色地毯",
        BlockId::Lava => "岩浆",
        BlockId::Obsidian => "黑曜石",
        BlockId::Basalt => "玄武岩",
        BlockId::SoulSoil => "灵魂土",
        BlockId::BlueIce => "蓝冰",
        BlockId::Fire => "火焰",
        BlockId::SoulFire => "灵魂火",
        BlockId::Netherrack => "下界岩",
        BlockId::RedSand => "红沙",
        BlockId::WhiteConcretePowder => "白色混凝土粉末",
        BlockId::WhiteConcrete => "白色混凝土",
        BlockId::DragonEgg => "龙蛋",
        BlockId::PointedDripstone => "滴水石锥",
        BlockId::Tnt => "TNT",
        _ => return super::survival_labels::survival_block_label(state),
    })
}

/// The registered display label as a checked `Target` bounded text, the form
/// the prompt projection publishes. `None` keeps the unregistered-id absence;
/// a label the checked boundary rejects surfaces as the typed error instead
/// of silently disappearing.
pub fn registered_label_text(block: u16) -> Result<Option<BoundedText>, ClientError> {
    registered_label(block)
        .map(|label| BoundedText::try_new(label.to_string(), TextKind::Target))
        .transpose()
}
