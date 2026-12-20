use super::*;
use crate::presentation::{BoundedText, TextKind};

/// The logical family identity. Numeric descriptors are assigned later by the
/// exclusive registry owner; feature workers use these logical keys only.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct FamilyKey {
    pub logical_name: &'static str,
    pub major: u16,
    pub minor: u16,
}

/// The ten logical family names in contract order.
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
    /// Publishes a major 1 / minor 0 key under a known logical name. An
    /// unknown name or a non-1.0 version is a contract drift and rejects.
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

    /// The owned byte charge of the header: epoch, revision, the optional
    /// tick tag and value, and the operation tag.
    pub(crate) fn owned_bytes(&self) -> usize {
        8 + 8 + 1 + self.source_tick.map_or(0, |_| 8) + 1
    }
}

/// The registered block display-name table, ported verbatim from the Go
/// registration data.
///
/// Source: `packages/shared/core/block_name.go` (sha256
/// `bf124b00b577b997a9087059306a7d8149b8ed0a9bf5aabb5f98fce190882ef6`, last
/// touched by source commit `23ae7916f`), indexed by block id in the exact
/// order the Go `blockDisplayNames` array declares. The table is data only:
/// labels outside the registry do not exist and no text is invented here.
/// The bound is the exclusive sentinel the Go `core.RegisteredBlock` gate
/// applies, which the accepted domain crate publishes as
/// `domain::registered_block` (`BLOCK_ID_MAX` = 90); the lookup
/// reuses that accepted rule instead of restating the bound.
static BLOCK_DISPLAY_NAMES: [&str; 90] = [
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
];

/// The registered display label of one block id, or `None` when the id is
/// outside the registry. Unregistered ids have no label: the caller renders
/// no invented text for them.
pub fn registered_label(block: u16) -> Option<&'static str> {
    if !domain::registered_block(block) {
        return None;
    }
    Some(BLOCK_DISPLAY_NAMES[block as usize])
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
