//! Evaluate a seven-cell snapshot without changing the world or scheduling work.

use crate::native::contracts::fluid::{FluidChange, FluidWrites, NeighborSlot};
use crate::worldgen::read_u32;

/// 输入布局版本:输入头部 `layout_version` 字段的唯一合法值。
pub(crate) const EVAL_LAYOUT_VERSION: u32 = 1;
/// 输入头部长度:layout_version + item_count 两个 u32。
pub(crate) const EVAL_HEADER_BYTES: usize = 8;
/// 单项输入字节数:7 个 u16 槽位。
pub(crate) const EVAL_ITEM_BYTES: usize = 14;
/// 单项输出字节数:4 条候选写入 × 3B。
pub(crate) const EVAL_ITEM_OUTPUT_BYTES: usize = 12;
/// 每项槽位数:自格 + 上/下 + 四个水平方向。
pub(crate) const EVAL_SLOTS_PER_ITEM: usize = 7;

const HORIZONTAL_SLOTS: [NeighborSlot; 4] = [
    NeighborSlot::PosX,
    NeighborSlot::NegX,
    NeighborSlot::PosZ,
    NeighborSlot::NegZ,
];

pub(crate) const SLOT_NO_WRITE: u8 = 0xFF;

/// 水平传播下界:等级 7 之外不再产生更弱流动水。
const MAX_FLUID_LEVEL: u8 = 7;

// 方块编号是协议稳定值,与 Go `internal/core/block.go` 的 iota 逐一对应
// (两侧注释互指;该文件明确约定这些编号只能追加、不能重排,故此处固化为
// 字面量是安全的,数值已于实现时用 Go 侧实测钉位):
// Air=0、Barrier=1、Stone=2、WaterSource=27..WaterLevel7=34(流体 8 连号,
// WaterLevelN == WaterSource+N)、WheatStage0..7=37..44、Workbench=45、
// PotatoStage0..7=46..53、CarrotStage0..7=54..61、门下半 62..69
// (南/西/北/东 × 关/开,开态 = 63/65/67/69)、门上半 70、ShortGrass=84、
// Sapling=89(只追加在四档雪层 85..88 之后)。
pub(crate) const AIR: u16 = 0;
/// Barrier:越界/未就绪世界读的替身,重扫 kernel 与 Go `fluidRescanBlockAt`
/// 共用同一语义(Barrier 不可替换,视作密封)。
pub(crate) const BARRIER: u16 = 1;
pub(crate) const WATER_SOURCE: u16 = 27;
const WATER_LEVEL_7: u16 = 34;
const WHEAT_STAGE_0: u16 = 37;
const WHEAT_STAGE_7: u16 = 44;
const POTATO_STAGE_0: u16 = 46;
const POTATO_STAGE_7: u16 = 53;
const CARROT_STAGE_0: u16 = 54;
const CARROT_STAGE_7: u16 = 61;
const DOOR_LOWER_SOUTH_CLOSED: u16 = 62;
const DOOR_LOWER_SOUTH_OPEN: u16 = 63;
const DOOR_LOWER_WEST_OPEN: u16 = 65;
const DOOR_LOWER_NORTH_OPEN: u16 = 67;
const DOOR_LOWER_EAST_OPEN: u16 = 69;
const DOOR_UPPER: u16 = 70;
/// ShortGrass:原创短草的协议稳定编号,被流动水覆盖时零掉落且不受掉落容量
/// 限制——该结算语义在 Go sim 写入侧,这里只参与可替换判定。
pub(crate) const SHORT_GRASS: u16 = 84;
/// Sapling:橡树树苗的协议稳定编号(Go `core.SaplingID`)。树苗是第二个非作物
/// 植物方块(短草是第一个),与作物、短草一样对流动水可替换;被覆盖后的掉落
/// 结算(1 个树苗及其容量原子拒绝)在 Go sim 写入侧,不在作物掉落表上——
/// kernel 只回答「能不能写」,这里只参与可替换判定。
pub(crate) const SAPLING: u16 = 89;

/// 镜像 Go `core.IsFluid`:流体 = 源 + 7 档流动水,共 8 个连续编号。
pub(crate) fn is_fluid(id: u16) -> bool {
    (WATER_SOURCE..=WATER_LEVEL_7).contains(&id)
}

/// 镜像 Go `core.FluidLevel`:源读作 0,流动水读作 1..7(数字越大越弱)。
/// 只对 `is_fluid` 为真的编号有流体语义,与 Go 侧约定一致。
fn fluid_level(id: u16) -> u8 {
    if id == WATER_SOURCE {
        0
    } else {
        (id - WATER_SOURCE) as u8
    }
}

/// 镜像 Go `core.IsCrop`:小麦/马铃薯/胡萝卜三段连续区间(工作台 45 把
/// 小麦与马铃薯隔开,因此不能并成一段)。
fn is_crop(id: u16) -> bool {
    (WHEAT_STAGE_0..=WHEAT_STAGE_7).contains(&id)
        || (POTATO_STAGE_0..=POTATO_STAGE_7).contains(&id)
        || (CARROT_STAGE_0..=CARROT_STAGE_7).contains(&id)
}

/// 镜像 Go `core.IsPlant`:作物 ∪ 短草 ∪ 树苗。植物的「可被流动水替换」共有
/// 语义收口在这一个谓词,短草与树苗不得只在编号上特判——否则后续植物消费者
/// 会与作物判定面漂移。农业状态机语义仍只认 `is_crop`。
fn is_plant(id: u16) -> bool {
    is_crop(id) || id == SHORT_GRASS || id == SAPLING
}

/// 镜像 Go `core.IsDoor`:下半 62..69 加上半 70。
fn is_door(id: u16) -> bool {
    (DOOR_LOWER_SOUTH_CLOSED..=DOOR_UPPER).contains(&id)
}

/// 镜像 Go `core.IsDoorOpen` 对四个开启下半门的判定。
fn is_door_open_lower(id: u16) -> bool {
    matches!(
        id,
        DOOR_LOWER_SOUTH_OPEN | DOOR_LOWER_WEST_OPEN | DOOR_LOWER_NORTH_OPEN | DOOR_LOWER_EAST_OPEN
    )
}

/// 镜像 Go `fluid.Replaceable` 的判定表,分支顺序与 Go 侧一致:
/// 空气→真;上半门→假;开启下半门→真;关闭门→假;植物(作物、短草与树苗)→真;
/// 非流体→假;源→假;流体按等级比较(更弱的可被更强的新水替换)。
///
/// `new_level` 由调用方按当前传播算出(垂直恒为 1,水平为 N+1),本函数只做
/// 纯比较;作物与树苗冲毁后的掉落结算是权威写入侧(Go sim)的职责,短草覆盖
/// 零掉落且不预留容量——三者 kernel 都不感知。
/// 重扫 kernel 以 `replaceable(id, 1)` 复用本表做密封(不动点)判定。
pub(crate) fn replaceable(target: u16, new_level: u8) -> bool {
    if target == AIR {
        return true;
    }
    if is_door(target) {
        // 门:开启可流入(视作空气),关闭实心不可流入,上半视作实心。
        if target == DOOR_UPPER {
            return false;
        }
        return is_door_open_lower(target);
    }
    if is_plant(target) {
        return true;
    }
    if !is_fluid(target) {
        // 非空气、非植物、非流体、非可流入开启门:实心方块一律不可替换。
        return false;
    }
    if target == WATER_SOURCE {
        // 源的流体等级读作 0,若不特判会被 0 > new_level 误判;「源永不可
        // 替换」是一条独立规则,显式分支表达而不是靠等级比较凑对。
        return false;
    }
    fluid_level(target) > new_level
}

/// 镜像 Go `fluid.flowingSurvives`:上方是任意流体,或水平邻居中存在
/// 流体等级严格小于自身的流体(源的等级读作 0,天然满足「更小」)。
///
/// 只读槽位切片,不做任何写入——同 tick 内的存活判定全部只看 tick 起始
/// 状态,这是 Go 侧避免振荡的同一约束在 kernel 的体现。
fn flowing_survives(cells: &[u16; EVAL_SLOTS_PER_ITEM], self_id: u16) -> bool {
    let level = fluid_level(self_id);
    if is_fluid(cells[NeighborSlot::Above as usize]) {
        return true;
    }
    HORIZONTAL_SLOTS
        .iter()
        .any(|&slot| is_fluid(cells[slot as usize]) && fluid_level(cells[slot as usize]) < level)
}

/// 水平四邻中源的数量：无限水升级的唯一判据（≥2 即升源）。
///
/// 只读槽位切片，与 `flowing_survives` 同为 tick 起始状态快照；计数本身不做
/// 写入判定，调用方按自格类型分两处使用（空气自格走陈旧例外，流动自格走
/// 垂直之后、水平之前）。
fn horizontal_source_count(cells: &[u16; EVAL_SLOTS_PER_ITEM]) -> usize {
    HORIZONTAL_SLOTS
        .iter()
        .filter(|&&slot| cells[slot as usize] == WATER_SOURCE)
        .count()
}

pub(crate) fn eval_one(cells: &[u16; EVAL_SLOTS_PER_ITEM]) -> FluidWrites {
    let mut writes = FluidWrites::default();
    let mut push = |slot, block| {
        writes.changes[writes.len] = FluidChange { slot, block };
        writes.len += 1;
    };
    let current = cells[NeighborSlot::SelfCell as usize];
    if !is_fluid(current) {
        if current == AIR && horizontal_source_count(cells) >= 2 {
            push(NeighborSlot::SelfCell, WATER_SOURCE);
        }
    } else if current != WATER_SOURCE && !flowing_survives(cells, current) {
        push(NeighborSlot::SelfCell, AIR);
    } else if replaceable(cells[NeighborSlot::Below as usize], 1) {
        push(NeighborSlot::Below, WATER_SOURCE + 1);
    } else if current != WATER_SOURCE && horizontal_source_count(cells) >= 2 {
        push(NeighborSlot::SelfCell, WATER_SOURCE);
    } else {
        let next = fluid_level(current) + 1;
        if next <= MAX_FLUID_LEVEL {
            for slot in HORIZONTAL_SLOTS {
                if replaceable(cells[slot as usize], next) {
                    push(slot, WATER_SOURCE + u16::from(next));
                }
            }
        }
    }
    writes
}

/// 解析输入头部并校验长度契约:返回 item_count。
///
/// 违约(长度不足 8 字节、`layout_version != 1`、长度 != 8 + item_count×14、
/// 乘法/加法回绕)一律返回 `None`,由 FFI 层转为 `MORNLEA_STATUS_INPUT`。
pub(crate) fn parse_eval_input(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < EVAL_HEADER_BYTES {
        return None;
    }
    if read_u32(bytes, 0) != EVAL_LAYOUT_VERSION {
        return None;
    }
    let item_count = read_u32(bytes, 4) as usize;
    let expected = EVAL_HEADER_BYTES.checked_add(item_count.checked_mul(EVAL_ITEM_BYTES)?)?;
    if expected != bytes.len() {
        return None;
    }
    Some(item_count)
}

/// 读取第 index 项的 7 格槽位(输入已通过 `parse_eval_input` 校验)。
pub(crate) fn read_eval_item(bytes: &[u8], index: usize) -> [u16; EVAL_SLOTS_PER_ITEM] {
    let base = EVAL_HEADER_BYTES + index * EVAL_ITEM_BYTES;
    let mut cells = [0_u16; EVAL_SLOTS_PER_ITEM];
    for (slot, cell) in cells.iter_mut().enumerate() {
        let offset = base + slot * 2;
        *cell = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
    }
    cells
}

/// 测试助手:按布局 v1 编码一项集合为完整输入字节流,供本模块与
/// `ffi.rs` 的 FFI 测试共用(ffi 侧金标准须与逐字节布局一致)。
#[cfg(test)]
pub(crate) fn encode_eval_input(items: &[[u16; EVAL_SLOTS_PER_ITEM]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(EVAL_HEADER_BYTES + items.len() * EVAL_ITEM_BYTES);
    bytes.extend_from_slice(&EVAL_LAYOUT_VERSION.to_le_bytes());
    bytes.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for item in items {
        for cell in item {
            bytes.extend_from_slice(&cell.to_le_bytes());
        }
    }
    bytes
}

#[cfg(test)]
#[path = "fluid_eval_tests.rs"]
mod tests;
