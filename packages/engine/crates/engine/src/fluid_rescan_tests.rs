use super::test_support::{RescanBox, STONE, decode_positions, decode_summary};
use super::*;
use crate::fluid_eval::{AIR, WATER_SOURCE};

#[test]
fn mfl1_layout_bytes_are_pinned() {
    // 字段和钉位:header 4+4+4+2+2+2+2+1+1+4 = 26;均匀段记录 4B、
    // 密集段记录 2+8192 = 8194B;裙边 68 列 × 384 u16 = 52224B;元数据
    // 9×24×3 = 648B;单条坐标 12B;summary 8B。
    assert_eq!(RESCAN_HEADER_BYTES, 26);
    assert_eq!(UNIFORM_SECTION_BYTES, 4);
    assert_eq!(DENSE_SECTION_BYTES, 8194);
    assert_eq!(SKIRT_COLUMNS * SKIRT_COLUMN_BYTES, 52_224);
    assert_eq!(METADATA_BYTES, 648);
    assert_eq!(RESCAN_POSITION_BYTES, 12);
    assert_eq!(RESCAN_SUMMARY_BYTES, 8);
    // 全均匀盒的最小输入长度。
    let bytes = RescanBox::new(0, 0).build();
    assert_eq!(bytes.len(), 26 + 24 * 4 + 52_224 + 648);
}

#[test]
fn parse_validates_header_contract() {
    let base = RescanBox::new(-3, 2).build();
    let view = parse_rescan_input(&base).expect("合法盒必须通过解析");
    assert_eq!((view.center_x, view.center_z), (-3, 2));
    assert_eq!((view.x0, view.x1, view.z0, view.z1), (1, 16, 1, 16));
    assert_eq!(view.start_section, 0);
    assert_eq!(view.budget, 100_000);

    let mut wrong_version = base.clone();
    wrong_version[0..4].copy_from_slice(&2_u32.to_le_bytes());
    assert!(parse_rescan_input(&wrong_version).is_none());
    let mut reserved = base.clone();
    reserved[21] = 1;
    assert!(parse_rescan_input(&reserved).is_none());
    let mut start = base.clone();
    start[20] = 24;
    assert!(parse_rescan_input(&start).is_none());
    // 区域界:盒内局部列只到 17。
    for (offset, value) in [(12_usize, 18_u16), (14, 18), (16, 18), (18, 18)] {
        let mut bytes = base.clone();
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        assert!(parse_rescan_input(&bytes).is_none(), "offset={offset}");
    }
    // 区间倒挂(x1/z1 比 x0/z0 小)。
    for offset in [14_usize, 18] {
        let mut bytes = base.clone();
        bytes[offset..offset + 2].copy_from_slice(&0_u16.to_le_bytes());
        assert!(parse_rescan_input(&bytes).is_none(), "倒挂 offset={offset}");
    }
    // 裙边列 17 在布局域内:生产只传中心列,但布局不得拒绝。
    let mut skirt_region = base.clone();
    skirt_region[14..16].copy_from_slice(&17_u16.to_le_bytes());
    skirt_region[18..20].copy_from_slice(&17_u16.to_le_bytes());
    assert!(parse_rescan_input(&skirt_region).is_some());
    // 中心区块坐标 ×16 后越出 i32 世界坐标域。
    let mut extreme = base.clone();
    extreme[4..8].copy_from_slice(&i32::MAX.to_le_bytes());
    assert!(parse_rescan_input(&extreme).is_none());
}

#[test]
fn parse_validates_section_records_and_total_length() {
    let base = RescanBox::new(0, 0).build();
    let mut bad_kind = base.clone();
    bad_kind[RESCAN_HEADER_BYTES] = 2;
    assert!(parse_rescan_input(&bad_kind).is_none());
    let mut pad = base.clone();
    pad[RESCAN_HEADER_BYTES + 1] = 1;
    assert!(parse_rescan_input(&pad).is_none());
    assert!(parse_rescan_input(&base[..base.len() - 1]).is_none());
    let mut long = base.clone();
    long.push(0);
    assert!(parse_rescan_input(&long).is_none());

    // 密集段记录:均匀性读作 None,其余段不受影响。
    let mut dense = RescanBox::new(0, 0);
    dense.dense_section(0, |_, _, _| STONE);
    let bytes = dense.build();
    let view = parse_rescan_input(&bytes).expect("密集段盒必须合法");
    assert_eq!(view.section_uniform[0], None);
    assert_eq!(view.section_uniform[1], Some(STONE));
}

#[test]
fn parse_validates_metadata_table() {
    let base = RescanBox::new(0, 0).build();
    let metadata_offset = base.len() - METADATA_BYTES;
    // flag 只允许 0/1。
    let mut bad_flag = base.clone();
    bad_flag[metadata_offset] = 2;
    assert!(parse_rescan_input(&bad_flag).is_none());
    // flag=0 时 id 必须为 0。
    let mut nonzero = base.clone();
    nonzero[metadata_offset] = 0;
    nonzero[metadata_offset + 1] = 2;
    assert!(parse_rescan_input(&nonzero).is_none());
    // flag=0 + id=0 合法(非均匀元数据)。
    let mut sparse = base.clone();
    sparse[metadata_offset..metadata_offset + 3].copy_from_slice(&[0, 0, 0]);
    assert!(parse_rescan_input(&sparse).is_some());
}

#[test]
fn box_accessor_reads_center_records_and_skirt_columns() {
    let mut box_ = RescanBox::new(0, 0);
    // 中心密集段:每格写入唯一标记(区段内序 x + z*16 + y16*256)。
    box_.dense_section(5, |lx, y16, lz| (1000 + lx + lz * 16 + y16 * 256) as u16);
    // 裙边列:列序 × 全高唯一标记。
    for bx in 0..=17 {
        for bz in 0..=17 {
            if (1..=16).contains(&bx) && (1..=16).contains(&bz) {
                continue;
            }
            let column = skirt_column(bx, bz);
            for y in 0..WORLD_HEIGHT {
                box_.set_skirt_cell(bx, y, bz, (20_000 + column * 384 + y) as u16);
            }
        }
    }
    let bytes = box_.build();
    let view = parse_rescan_input(&bytes).expect("标记盒必须合法");
    // 中心列映射 (lx+1, lz+1),逐段核对采样点。
    for (lx, y16, lz) in [(0, 0, 0), (15, 0, 15), (3, 7, 9), (15, 15, 0)] {
        assert_eq!(
            view.box_cell(lx as i32 + 1, (5 * 16 + y16) as i32, lz as i32 + 1),
            1000 + lx + lz * 16 + y16 * 256,
            "({lx},{y16},{lz})"
        );
    }
    // 非密集段仍是均匀记录。
    assert_eq!(view.box_cell(1, 0, 1), STONE);
    // 全部 18×18 列 × 采样 y 逐格核对(覆盖段界与裙边四边四角)。
    for y in [0_usize, 79, 80, 383] {
        for bx in 0..=17_i32 {
            for bz in 0..=17_i32 {
                let want = if (1..=16).contains(&bx) && (1..=16).contains(&bz) {
                    if y / 16 == 5 {
                        1000 + (bx - 1) + (bz - 1) * 16 + (y % 16) as i32 * 256
                    } else {
                        STONE as i32
                    }
                } else {
                    20_000 + skirt_column(bx, bz) as i32 * 384 + y as i32
                };
                assert_eq!(
                    view.box_cell(bx, y as i32, bz),
                    want as u16,
                    "({bx},{y},{bz})"
                );
            }
        }
    }
    // 世界 y 越界读 Barrier(镜像 Go fluidRescanBlockAt 的越界分支)。
    assert_eq!(view.block_at(3, -1, 3), BARRIER);
    assert_eq!(view.block_at(3, WORLD_HEIGHT as i32, 3), BARRIER);
    assert_eq!(view.block_at(0, -1, 0), BARRIER);
}

#[test]
fn uniform_section_accounting_tiers_mirror_go() {
    // 档 1:均匀非流体区段计 1。档 2:均匀水源 + 区段级不动点计 1
    // (下方段 0 均匀石 + 四邻元数据均匀石)。
    let mut sealed = RescanBox::new(0, 0);
    sealed.uniform_section(1, WATER_SOURCE);
    let output = sealed.run();
    assert_eq!(decode_summary(&output), (24, true));
    assert!(decode_positions(&output).is_empty());

    // 元数据 (1,0) 非均匀 → 区段级不动点不成立 → 档 3 逐格 4096;
    // 段内互为水源邻居、边缘邻裙边石,全部密封 → 无产出。
    let mut per_cell = RescanBox::new(0, 0);
    per_cell.uniform_section(2, WATER_SOURCE);
    per_cell.set_meta(1, 0, 2, 0, 0);
    let output = per_cell.run();
    assert_eq!(decode_summary(&output), (2 + 4096 + 21, true));
    assert!(decode_positions(&output).is_empty());

    // 邻区块元数据是均匀空气 → 不可替换性被破坏 → 逐格。
    let mut open_side = RescanBox::new(0, 0);
    open_side.uniform_section(1, WATER_SOURCE);
    open_side.set_meta(0, 1, 1, 1, AIR);
    let output = open_side.run();
    assert_eq!(decode_summary(&output), (1 + 4096 + 22, true));
    assert!(decode_positions(&output).is_empty());
}

#[test]
fn section_fixed_point_below_uses_section_records_over_metadata() {
    // 裁决钉位:下方区段判定用中心区段记录(Go 读同一 chunk 活数据),
    // 不看元数据表中心条目。两个方向各构造一次不一致输入。
    let mut records_dense = RescanBox::new(0, 0);
    records_dense.dense_section(0, |_, _, _| STONE);
    records_dense.uniform_section(1, WATER_SOURCE);
    // 记录说非均匀 → 不动点不成立 → 段 0 与段 1 都逐格。
    let output = records_dense.run();
    assert_eq!(decode_summary(&output), (4096 + 4096 + 22, true));
    assert!(decode_positions(&output).is_empty());

    let mut meta_sparse = RescanBox::new(0, 0);
    meta_sparse.uniform_section(1, WATER_SOURCE);
    meta_sparse.set_meta(0, 0, 0, 0, 0);
    // 记录说均匀石 → 不动点成立 → 段 1 仍计 1。
    let output = meta_sparse.run();
    assert_eq!(decode_summary(&output), (24, true));
}

#[test]
fn uniform_short_grass_neighbor_breaks_section_fixed_point() {
    // 段 1 均匀水源,元数据 (0,1) 同段是均匀短草:短草可替换,区段级
    // 不动点不成立 → 档 3 逐格 4096。段内边缘源的 −x 邻格读裙边(石)
    // 仍密封,五邻不动点全部成立,无产出——本用例钉的是重扫侧与
    // `fluid_eval::replaceable` 共用同一植物谓词,短草不会让水源区段
    // 被误判成不动点而漏扫。
    let mut box_ = RescanBox::new(0, 0);
    box_.uniform_section(1, WATER_SOURCE);
    box_.set_meta(0, 1, 1, 1, crate::fluid_eval::SHORT_GRASS);
    let output = box_.run();
    assert_eq!(decode_summary(&output), (1 + 4096 + 22, true));
    assert!(decode_positions(&output).is_empty());
}

#[test]
fn unsealed_edge_sources_emit_through_skirt_column() {
    // 段 3 均匀水源,元数据 (0,1) 均匀空气破坏区段级不动点;裙边列
    // (bx=0, bz=5) 全高空气 → 中心列 (lx=0, lz=4) 的 16 个源格的 −x
    // 邻格可替换 → 逐 y16 产出;其余格仍全部密封。
    let mut box_ = RescanBox::new(0, 0);
    box_.uniform_section(3, WATER_SOURCE);
    box_.set_meta(0, 1, 3, 1, AIR);
    for y in 0..WORLD_HEIGHT {
        box_.set_skirt_cell(0, y, 5, AIR);
    }
    let output = box_.run();
    let want: Vec<(i32, i32, i32)> = (0..16).map(|y16| (0, 3 * 16 + y16 - 64, 4)).collect();
    assert_eq!(decode_positions(&output), want);
    assert_eq!(decode_summary(&output), (3 + 4096 + 20, true));
}

#[test]
fn mixed_dense_section_emits_in_scan_order_with_world_coords() {
    let mut box_ = RescanBox::new(-3, 2);
    box_.dense_section(2, |_, _, _| STONE);
    // 流动水:不做不动点判定,直接产出。
    box_.set_center_cell(2, 3, 1, 4, WATER_SOURCE + 2);
    // 源格,下方空气 → 未密封 → 产出。
    box_.set_center_cell(2, 5, 2, 6, WATER_SOURCE);
    box_.set_center_cell(2, 5, 1, 6, AIR);
    // 源格,下方与水平邻居均石 → 密封,不产出。
    box_.set_center_cell(2, 8, 3, 9, WATER_SOURCE);
    // 角列源格:水平邻格读裙边(石)→ 密封。
    box_.set_center_cell(2, 0, 5, 0, WATER_SOURCE);
    // 段底源格:下方跨段读段 1(均匀石)→ 密封。
    box_.set_center_cell(2, 15, 0, 7, WATER_SOURCE);
    let output = box_.run();
    assert_eq!(
        decode_positions(&output),
        vec![(-45, -31, 36), (-43, -30, 38)]
    );
    assert_eq!(decode_summary(&output), (2 + 4096 + 21, true));
}

#[test]
fn positions_encode_negative_world_coordinates_as_twos_complement() {
    let mut box_ = RescanBox::new(-3, 2);
    box_.dense_section(0, |_, _, _| STONE);
    box_.set_center_cell(0, 1, 0, 1, WATER_SOURCE + 4);
    let output = box_.run();
    // (−47, −64, 33):x/y 为负,u32 LE 按二进制补码钉位。
    assert_eq!(
        output[..RESCAN_POSITION_BYTES],
        [
            0xD1, 0xFF, 0xFF, 0xFF, // −47
            0xC0, 0xFF, 0xFF, 0xFF, // −64
            0x21, 0x00, 0x00, 0x00, // 33
        ]
    );
    assert_eq!(decode_summary(&output), (4096 + 23, true));
}

#[test]
fn budget_exhaustion_overshoot_and_resume_mirror_go() {
    let mut box_ = RescanBox::new(0, 0);
    // 段 0..4 均匀石(各 1),段 5 密集石(4096),段 6..23 均匀石。
    box_.dense_section(5, |_, _, _| STONE);
    let base = box_.build();

    let run_with = |start: u8, budget: u32| -> Vec<u8> {
        let mut bytes = base.clone();
        bytes[20] = start;
        bytes[22..26].copy_from_slice(&budget.to_le_bytes());
        let view = parse_rescan_input(&bytes).expect("测试盒必须合法");
        fluid_rescan(&view)
    };

    // 段 0..4 计 5 后进入段 5 并整段完成,spent = 5 + 4096 = 4101;
    // 段 6 前的额度检查 4101 ≥ 10 → 未扫完。
    let output = run_with(0, 10);
    let (spent, done) = decode_summary(&output);
    assert_eq!(
        (spent, done, decode_positions(&output).is_empty()),
        (4101, false, true)
    );
    // 单次调用至多超支一个区段:超支量 ≤ 一个区段的满额 4096。
    assert!(spent - 10 <= 4096);

    // 从段 6 续扫:18 个均匀段 → 扫完。
    assert_eq!(decode_summary(&run_with(6, 1000)), (18, true));

    // 精确边界:额度检查发生在每个区段之前,spent == budget 时下一个
    // 区段前的检查立即失败(Go 的 `>=` 语义);完成全部 24 段需要在
    // 末段前的每个检查点都严格小于,即 budget ≥ 4119 才 done。
    assert_eq!(decode_summary(&run_with(0, 4101)), (4101, false));
    assert_eq!(decode_summary(&run_with(0, 4118)), (4118, false));
    assert_eq!(decode_summary(&run_with(0, 4119)), (4119, true));

    // budget=0:第一个区段前即返回,零进度、未扫完。
    assert_eq!(decode_summary(&run_with(0, 0)), (0, false));

    // 起点即末段:一个均匀段计 1 后完成。
    assert_eq!(decode_summary(&run_with(23, 1)), (1, true));
}

#[test]
fn world_bottom_source_reads_barrier_below() {
    // 世界底(y 指标 0,世界 y=−64)的正下方越界读 Barrier:Barrier
    // 不可替换,底部源格天然密封——与 Go `fluidRescanBlockAt` 的越界
    // 分支一致。
    let mut box_ = RescanBox::new(0, 0);
    box_.dense_section(0, |_, _, _| STONE);
    box_.set_center_cell(0, 2, 0, 2, WATER_SOURCE);
    let output = box_.run();
    assert!(decode_positions(&output).is_empty());
    assert_eq!(decode_summary(&output), (4096 + 23, true));
}
