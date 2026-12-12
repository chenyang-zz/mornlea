use super::*;

// 测试专用钉位:生产规则只按区间判定,Stone/Grass/Workbench 只在测试里充当
// 「非植物实心方块」样本(数值同为 core/block.go 的协议稳定值)。
const STONE: u16 = 2;
const GRASS: u16 = 4;
const WORKBENCH: u16 = 45;

/// 把一条输出项的 12 字节解码回 (槽位, BlockID) 列表(过滤哨兵)。
fn decode_entries(bytes: &[u8; EVAL_ITEM_OUTPUT_BYTES]) -> Vec<(u8, u16)> {
    bytes
        .chunks_exact(3)
        .filter(|entry| entry[0] != SLOT_NO_WRITE)
        .map(|entry| (entry[0], u16::from_le_bytes([entry[1], entry[2]])))
        .collect()
}

/// 断言一项输出恰好是期望写集,且未用槽位是「无写入」哨兵。
fn assert_writes(bytes: &[u8; EVAL_ITEM_OUTPUT_BYTES], want: &[(u8, u16)]) {
    assert_eq!(decode_entries(bytes), want.to_vec());
    for entry in bytes.chunks_exact(3).skip(want.len()) {
        assert_eq!(entry, &[SLOT_NO_WRITE, 0, 0]);
    }
}

fn eval(cells: &[u16; EVAL_SLOTS_PER_ITEM]) -> [u8; EVAL_ITEM_OUTPUT_BYTES] {
    let mut out = [0xFF_u8; EVAL_ITEM_OUTPUT_BYTES];
    crate::ffi::encode_eval_writes(&eval_one(cells), &mut out);
    out
}

/// cells 数组按槽位序拼装:自格、上、下、+x、−x、+z、−z。
fn cells(
    self_id: u16,
    above: u16,
    below: u16,
    pos_x: u16,
    neg_x: u16,
    pos_z: u16,
    neg_z: u16,
) -> [u16; EVAL_SLOTS_PER_ITEM] {
    [self_id, above, below, pos_x, neg_x, pos_z, neg_z]
}

#[test]
fn block_id_constants_match_go_core() {
    // 方块编号钉位:这些数值与 Go `internal/core/block.go` 的 iota 实测值
    // 逐一对应(空气 0、Barrier 1、石头 2、源 27、流动水 28..34、麦
    // 37..44、工作台 45、马铃薯 46..53、胡萝卜 54..61、下半门 62..69、
    // 上半门 70、短草 84、树苗 89)。重排即破坏协议稳定契约,本断言负责在
    // Rust 侧被误改时报警。
    assert_eq!(AIR, 0);
    assert_eq!(BARRIER, 1);
    assert_eq!(WATER_SOURCE, 27);
    assert_eq!(WATER_SOURCE + 1, 28);
    assert_eq!(WATER_LEVEL_7, 34);
    assert_eq!(WATER_LEVEL_7 - WATER_SOURCE, 7);
    assert_eq!((WHEAT_STAGE_0, WHEAT_STAGE_7), (37, 44));
    assert_eq!(WORKBENCH, 45);
    assert_eq!((POTATO_STAGE_0, POTATO_STAGE_7), (46, 53));
    assert_eq!((CARROT_STAGE_0, CARROT_STAGE_7), (54, 61));
    assert_eq!(DOOR_LOWER_SOUTH_CLOSED, 62);
    assert_eq!(DOOR_UPPER, 70);
    assert_eq!(SHORT_GRASS, 84);
    assert_eq!(SAPLING, 89);
    assert_eq!(STONE, 2);
}

#[test]
fn fluid_predicates_match_go_core() {
    assert!(is_fluid(WATER_SOURCE));
    assert!(is_fluid(WATER_LEVEL_7));
    assert!(!is_fluid(WATER_SOURCE - 1));
    assert!(!is_fluid(WATER_LEVEL_7 + 1));
    assert_eq!(fluid_level(WATER_SOURCE), 0);
    assert_eq!(fluid_level(WATER_SOURCE + 3), 3);
    assert_eq!(fluid_level(WATER_LEVEL_7), 7);
    // 作物三族各自覆盖,工作台(45)在麦与马铃薯之间必须不是作物。
    for id in [
        WHEAT_STAGE_0,
        WHEAT_STAGE_7,
        POTATO_STAGE_0,
        POTATO_STAGE_7,
        CARROT_STAGE_0,
        CARROT_STAGE_7,
    ] {
        assert!(is_crop(id));
        assert!(is_plant(id));
    }
    assert!(!is_crop(WORKBENCH));
    assert!(!is_crop(STONE));
    // 短草是植物但不是作物:植物共有语义(可替换、透光、零碰撞)收口在
    // `is_plant`,农业状态机仍只认 `is_crop`(镜像 Go `core.IsPlant`)。
    assert!(is_plant(SHORT_GRASS));
    assert!(!is_crop(SHORT_GRASS));
    // 树苗同理:第二个非作物植物方块(短草是第一个),与短草共用植物放行,
    // 但不进入任何作物分支。
    assert!(is_plant(SAPLING));
    assert!(!is_crop(SAPLING));
    assert!(!is_plant(WORKBENCH));
    assert!(!is_plant(STONE));
    // 门区间与四个开启下半门。
    assert!(is_door(DOOR_LOWER_SOUTH_CLOSED));
    assert!(is_door(DOOR_UPPER));
    assert!(!is_door(DOOR_UPPER + 1));
    assert!(!is_door(DOOR_LOWER_SOUTH_CLOSED - 1));
    for id in [
        DOOR_LOWER_SOUTH_OPEN,
        DOOR_LOWER_WEST_OPEN,
        DOOR_LOWER_NORTH_OPEN,
        DOOR_LOWER_EAST_OPEN,
    ] {
        assert!(is_door_open_lower(id));
    }
    assert!(!is_door_open_lower(DOOR_LOWER_SOUTH_CLOSED));
    assert!(!is_door_open_lower(DOOR_UPPER));
}

#[test]
fn replaceable_table_mirrors_go() {
    // 空气可替换。
    assert!(replaceable(AIR, 1));
    // 作物可替换(水淹即冲毁,掉落结算在权威写入侧)。
    assert!(replaceable(WHEAT_STAGE_0, 3));
    assert!(replaceable(POTATO_STAGE_7, 1));
    assert!(replaceable(CARROT_STAGE_0 + 3, 7));
    // 短草可替换且零掉落:与作物同走植物放行,但 sim 写入侧不为它
    // 产出任何掉落物,也不预留掉落容量。
    assert!(replaceable(SHORT_GRASS, 1));
    assert!(replaceable(SHORT_GRASS, 7));
    // 树苗可替换:水淹即冲毁,掉落 1 个自身与容量原子拒绝都在 sim 写入侧。
    assert!(replaceable(SAPLING, 1));
    assert!(replaceable(SAPLING, 7));
    // 门:开启下半可流入,关闭下半与上半不可。
    assert!(replaceable(DOOR_LOWER_SOUTH_OPEN, 1));
    assert!(!replaceable(DOOR_LOWER_SOUTH_CLOSED, 1));
    assert!(!replaceable(DOOR_UPPER, 1));
    // 非植物实心方块不可替换;短草脚下的草方块(GRASS=4)是「清草不清
    // 草皮」的对照,必须继续挡水。
    assert!(!replaceable(STONE, 1));
    assert!(!replaceable(WORKBENCH, 7));
    assert!(!replaceable(GRASS, 1));
    assert!(!replaceable(GRASS, 7));
    // 源不可替换(显式分支,不靠等级比较凑对)。
    assert!(!replaceable(WATER_SOURCE, 7));
    // 流体按等级比较:更弱(等级更大)可被替换,相等或更强不可。
    assert!(replaceable(WATER_SOURCE + 5, 3));
    assert!(!replaceable(WATER_SOURCE + 3, 3));
    assert!(!replaceable(WATER_SOURCE + 2, 3));
}

#[test]
fn source_writes_level_one_down_when_below_replaceable() {
    // 源格、下方空气:垂直优先,只写下方一条等级 1,不再水平传播。
    let out = eval(&cells(WATER_SOURCE, STONE, AIR, STONE, STONE, STONE, STONE));
    assert_writes(&out, &[(2, WATER_SOURCE + 1)]);
}

#[test]
fn flowing_cell_surviving_on_above_fluid_writes_down() {
    // 非源流动格靠上方流体保活;下方为空气 → 同样垂直优先写等级 1
    // (垂直写入恒为最强流动水,与自身等级无关)。
    let out = eval(&cells(
        WATER_SOURCE + 4,
        WATER_SOURCE,
        AIR,
        STONE,
        STONE,
        STONE,
        STONE,
    ));
    assert_writes(&out, &[(2, WATER_SOURCE + 1)]);
}

#[test]
fn horizontal_spread_increments_level() {
    // 下方不可替换时水平扩散:自身等级 2 → 四邻居得到等级 3,
    // 槽位序 +x、−x、+z、−z(上方置源保活,存活判定见下方各测试)。
    let out = eval(&cells(
        WATER_SOURCE + 2,
        WATER_SOURCE,
        STONE,
        AIR,
        AIR,
        AIR,
        AIR,
    ));
    let next = WATER_SOURCE + 3;
    assert_writes(&out, &[(3, next), (4, next), (5, next), (6, next)]);
}

#[test]
fn source_horizontal_spread_is_level_one() {
    // 源的等级读作 0,水平邻居得到等级 1(下方为门上半不可垂直写)。
    let out = eval(&cells(WATER_SOURCE, STONE, DOOR_UPPER, AIR, AIR, AIR, AIR));
    let next = WATER_SOURCE + 1;
    assert_writes(&out, &[(3, next), (4, next), (5, next), (6, next)]);
}

#[test]
fn level_seven_does_not_spread() {
    // 等级 7 是传播下界:靠上方流体保活、下方与水平邻居均不可写 → 空写。
    let out = eval(&cells(
        WATER_LEVEL_7,
        WATER_SOURCE,
        STONE,
        STONE,
        STONE,
        STONE,
        STONE,
    ));
    assert_writes(&out, &[]);
}

#[test]
fn dying_flowing_cell_writes_air_to_self() {
    // 上方非流体、水平邻居无更强流体:非源流动格失去支撑,自格消亡写
    // Air,且不再传播(下方虽为空气也 Must Not 写)。
    let out = eval(&cells(
        WATER_SOURCE + 2,
        STONE,
        AIR,
        STONE,
        STONE,
        STONE,
        STONE,
    ));
    assert_writes(&out, &[(0, AIR)]);
}

#[test]
fn flowing_cell_survives_on_stronger_horizontal_neighbor() {
    // 水平邻居等级更小(更强,含源读 0)即存活;本格等级 3 向空气扩散等级 4。
    let out = eval(&cells(
        WATER_SOURCE + 3,
        STONE,
        STONE,
        WATER_SOURCE,
        AIR,
        AIR,
        AIR,
    ));
    let next = WATER_SOURCE + 4;
    assert_writes(&out, &[(4, next), (5, next), (6, next)]);
}

#[test]
fn equal_level_horizontal_neighbor_does_not_save_cell() {
    // 水平邻居等级相等不算「更强」,本格仍消亡。
    let out = eval(&cells(
        WATER_SOURCE + 2,
        STONE,
        STONE,
        WATER_SOURCE + 2,
        STONE,
        STONE,
        STONE,
    ));
    assert_writes(&out, &[(0, AIR)]);
}

#[test]
fn stale_non_fluid_item_writes_nothing() {
    // 队列陈旧项:自格已变非流体,直接空写(不写 Air——那是消亡,不是陈旧)。
    let out = eval(&cells(STONE, WATER_SOURCE, AIR, AIR, AIR, AIR, AIR));
    assert_writes(&out, &[]);
}

#[test]
fn crops_are_replaced_by_horizontal_spread() {
    // 水平传播可替换作物(小麦/马铃薯/胡萝卜任意阶段)。
    let out = eval(&cells(
        WATER_SOURCE + 2,
        WATER_SOURCE,
        STONE,
        WHEAT_STAGE_0,
        POTATO_STAGE_7,
        CARROT_STAGE_0 + 3,
        STONE,
    ));
    let next = WATER_SOURCE + 3;
    assert_writes(&out, &[(3, next), (4, next), (5, next)]);
}

#[test]
fn short_grass_is_replaced_vertically_and_horizontally() {
    // 短草与作物同走植物放行:垂直优先命中下方短草,只写下方一条等级 1,
    // 不再向任何水平方向传播。
    let out = eval(&cells(
        WATER_SOURCE,
        STONE,
        SHORT_GRASS,
        STONE,
        STONE,
        STONE,
        STONE,
    ));
    assert_writes(&out, &[(2, WATER_SOURCE + 1)]);
    // 水平分支:+x 与 −z 是短草可写入,−x 是短草脚下的草方块必须挡水,
    // +z 空气照常写入。
    let out = eval(&cells(
        WATER_SOURCE,
        STONE,
        STONE,
        SHORT_GRASS,
        GRASS,
        AIR,
        SHORT_GRASS,
    ));
    let next = WATER_SOURCE + 1;
    assert_writes(&out, &[(3, next), (5, next), (6, next)]);
}

#[test]
fn sapling_is_replaced_vertically_and_horizontally() {
    // 树苗与作物、短草同走植物放行:垂直优先命中下方树苗,只写下方一条
    // 等级 1,不再向任何水平方向传播。
    let out = eval(&cells(
        WATER_SOURCE,
        STONE,
        SAPLING,
        STONE,
        STONE,
        STONE,
        STONE,
    ));
    assert_writes(&out, &[(2, WATER_SOURCE + 1)]);
    // 水平分支:+x 与 −z 是树苗可写入,−x 是树苗脚下的草方块必须挡水,
    // +z 空气照常写入。
    let out = eval(&cells(
        WATER_SOURCE,
        STONE,
        STONE,
        SAPLING,
        GRASS,
        AIR,
        SAPLING,
    ));
    let next = WATER_SOURCE + 1;
    assert_writes(&out, &[(3, next), (5, next), (6, next)]);
}

#[test]
fn door_states_gate_flow() {
    // 开启下半门视作空气可流入;关闭下半门与上半门视作实心不可。
    let out = eval(&cells(
        WATER_SOURCE + 2,
        WATER_SOURCE,
        STONE,
        DOOR_LOWER_SOUTH_OPEN,
        DOOR_LOWER_SOUTH_CLOSED,
        DOOR_UPPER,
        AIR,
    ));
    let next = WATER_SOURCE + 3;
    assert_writes(&out, &[(3, next), (6, next)]);
}

#[test]
fn source_and_stronger_fluid_are_not_replaced() {
    // 水平邻居是源 → 不可替换;更弱流动水(等级更大)→ 可被强水替换。
    let out = eval(&cells(
        WATER_SOURCE + 2,
        STONE,
        STONE,
        WATER_SOURCE,
        WATER_SOURCE + 5,
        STONE,
        STONE,
    ));
    assert_writes(&out, &[(4, WATER_SOURCE + 3)]);
}

#[test]
fn vertical_write_only_when_below_replaceable() {
    // 下方是作物同样触发垂直优先(作物可替换),只写下方一条。
    let out = eval(&cells(
        WATER_SOURCE,
        STONE,
        WHEAT_STAGE_0 + 5,
        AIR,
        AIR,
        AIR,
        AIR,
    ));
    assert_writes(&out, &[(2, WATER_SOURCE + 1)]);
    // 下方是源 → 不可垂直写,转入水平扩散。
    let out = eval(&cells(
        WATER_SOURCE,
        STONE,
        WATER_SOURCE,
        AIR,
        STONE,
        STONE,
        STONE,
    ));
    assert_writes(&out, &[(3, WATER_SOURCE + 1)]);
}

#[test]
fn output_entries_pack_contiguously_with_sentinels() {
    // 逐字节布局:已用槽位从 entry 0 连续排布,未用槽位为 FF 00 00。
    let out = eval(&cells(
        WATER_SOURCE + 2,
        WATER_SOURCE,
        STONE,
        AIR,
        STONE,
        STONE,
        STONE,
    ));
    assert_eq!(
        out,
        [
            3, 0x1E, 0x00, // +x ← 等级 3 = 27+3 = 30 = 0x001E
            0xFF, 0x00, 0x00, 0xFF, 0x00, 0x00, 0xFF, 0x00, 0x00,
        ]
    );
}

#[test]
fn infinite_water_two_sources_upgrade() {
    // 自格为空气，+x/−x 为源，其余为石头：按无限水应升源而非等级水。
    let out = eval(&cells(
        AIR,
        STONE,
        STONE,
        WATER_SOURCE,
        WATER_SOURCE,
        STONE,
        STONE,
    ));
    assert_writes(&out, &[(0, WATER_SOURCE)]);
}

#[test]
fn infinite_water_flowing_upgrade() {
    // 流动水自格、下方实心时双源夹流水应升源，优先级高于等级水。
    let out = eval(&cells(
        WATER_SOURCE + 3,
        STONE,
        STONE,
        WATER_SOURCE,
        WATER_SOURCE,
        AIR,
        AIR,
    ));
    assert_writes(&out, &[(0, WATER_SOURCE)]);
}

#[test]
fn infinite_water_vertical_priority_preserved() {
    // 下方可替换时流动水仍只向下写等级 1，不升源（垂直优先不被覆盖）。
    let out = eval(&cells(
        WATER_SOURCE + 2,
        STONE,
        AIR,
        WATER_SOURCE,
        WATER_SOURCE,
        STONE,
        STONE,
    ));
    assert_writes(&out, &[(2, WATER_SOURCE + 1)]);
}

#[test]
fn parse_eval_input_validates_layout_and_length() {
    let items = [cells(WATER_SOURCE, STONE, AIR, STONE, STONE, STONE, STONE)];
    let bytes = encode_eval_input(&items);
    assert_eq!(parse_eval_input(&bytes), Some(1));
    assert_eq!(parse_eval_input(&[]), None);
    assert_eq!(parse_eval_input(&bytes[..7]), None);
    // layout_version 违约。
    let mut wrong_version = bytes.clone();
    wrong_version[0..4].copy_from_slice(&2_u32.to_le_bytes());
    assert_eq!(parse_eval_input(&wrong_version), None);
    // 长度与 item_count 不一致(短/长)。
    assert_eq!(parse_eval_input(&bytes[..bytes.len() - 1]), None);
    let mut long = bytes.clone();
    long.push(0);
    assert_eq!(parse_eval_input(&long), None);
    // item_count 巨大到乘法回绕,必须拒绝而不是 panic。
    let mut huge = Vec::new();
    huge.extend_from_slice(&1_u32.to_le_bytes());
    huge.extend_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(parse_eval_input(&huge), None);
}

#[test]
fn read_eval_item_decodes_slots_in_order() {
    let items = [
        cells(WATER_SOURCE, 1, 2, 3, 4, 5, 6),
        cells(WATER_LEVEL_7, 7, 8, 9, 10, 11, 12),
    ];
    let bytes = encode_eval_input(&items);
    assert_eq!(read_eval_item(&bytes, 0), [27, 1, 2, 3, 4, 5, 6]);
    assert_eq!(read_eval_item(&bytes, 1), [34, 7, 8, 9, 10, 11, 12]);
}
