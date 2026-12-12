use super::{InputError, MAX_REGISTRY_ENTRIES, MeshInput};

const BLOCKS_OFFSET: usize = 16;
const HEIGHTS_PRESENT_OFFSET: usize = BLOCKS_OFFSET + 27 * 4096 * 2;
const HEIGHTS_OFFSET: usize = HEIGHTS_PRESENT_OFFSET + 9;
const REGISTRY_OFFSET: usize = HEIGHTS_OFFSET + 9 * 256 * 2;
/// 测试夹具复用生产常量，避免条目布局再扩容时夹具默默错位。
pub(crate) const ENTRY_BYTES: usize = super::REGISTRY_ENTRY_BYTES;

pub(crate) fn valid_input() -> Vec<u8> {
    let mut input = vec![0; REGISTRY_OFFSET + 3 * ENTRY_BYTES + 3 * 8];
    input[0..4].copy_from_slice(b"MGM1");
    input[4..8].copy_from_slice(&(-32_i32).to_le_bytes());
    input[8..10].copy_from_slice(&3_u16.to_le_bytes());
    input[10..12].copy_from_slice(&1_u16.to_le_bytes());
    input[12..14].copy_from_slice(&0_u16.to_le_bytes());
    input[14..16].copy_from_slice(&1_u16.to_le_bytes());

    let center_cell = BLOCKS_OFFSET + (13 * 4096 + ((2 << 8) | (3 << 4) | 1)) * 2;
    input[center_cell..center_cell + 2].copy_from_slice(&0x1234_u16.to_le_bytes());
    input[HEIGHTS_PRESENT_OFFSET + 4] = 1;
    let height = HEIGHTS_OFFSET + (4 * 256 + (5 << 4) + 3) * 2;
    input[height..height + 2].copy_from_slice(&(-33_i16).to_le_bytes());

    for (index, id) in [0_u16, 1, 40000].into_iter().enumerate() {
        let entry = REGISTRY_OFFSET + index * ENTRY_BYTES;
        input[entry..entry + 2].copy_from_slice(&id.to_le_bytes());
        input[entry + 2] = u8::from(id == 1);
        input[entry + 3] = if id == 40000 { 7 } else { 0 };
        for face in 0..6 {
            let material = id.wrapping_add(face as u16);
            input[entry + 4 + face * 2..entry + 6 + face * 2]
                .copy_from_slice(&material.to_le_bytes());
        }
        // id=40000 冒充一格流体：h_raw=9、额外衰减 1，用来证明这两个新字节
        // 真的跨过了 ABI 边界（0 是非流体哨兵，若编码丢失就会读回 None/0）。
        input[entry + 16] = if id == 40000 { 9 } else { 0 };
        input[entry + 17] = u8::from(id == 40000);
    }
    for (index, word) in [2_u64, 5, 1].into_iter().enumerate() {
        let offset = REGISTRY_OFFSET + 3 * ENTRY_BYTES + index * 8;
        input[offset..offset + 8].copy_from_slice(&word.to_le_bytes());
    }
    input
}

/// input_with_registry_entries 造一份除条目数外一切合法的输入,用来把
/// MAX_REGISTRY_ENTRIES 这个纯数字常量钉在可执行断言上——否则它被改动时
/// 没有任何测试会变红。
fn input_with_registry_entries(count: usize) -> Vec<u8> {
    let words_per_row = count.div_ceil(64);
    let mut input = vec![0; REGISTRY_OFFSET + count * ENTRY_BYTES + count * words_per_row * 8];
    input[0..4].copy_from_slice(b"MGM1");
    input[8..10].copy_from_slice(&(count as u16).to_le_bytes());
    input[10..12].copy_from_slice(&(words_per_row as u16).to_le_bytes());
    // air=0、barrier=1,条目 id 取 0..count 保证严格递增。
    input[12..14].copy_from_slice(&0_u16.to_le_bytes());
    input[14..16].copy_from_slice(&1_u16.to_le_bytes());
    for index in 0..count {
        let entry = REGISTRY_OFFSET + index * ENTRY_BYTES;
        input[entry..entry + 2].copy_from_slice(&(index as u16).to_le_bytes());
    }
    input
}

/// registry 条目上限必须正好是 MAX_REGISTRY_ENTRIES:恰好装满要被接受,多
/// 一条要被拒绝。上限少于 Go 侧烘焙的条目数,整批 mesh 调用会被拒绝(水与
/// 作物直接画不出来);多于 Go 侧上限,两侧对输入长度的期望就会分叉。
///
/// 断言直接引用常量而不是把 48 抄成字面量:抄字面量的话,常量被改动时本用例
/// 会跟着一起"正确",变成恒真的空转。真正把数字钉住的是 Go 侧
/// TestNativeAcceptsRegistryAtGoCapacity——它拿 Go 的上限喂进本解析器。
#[test]
fn accepts_exactly_max_registry_entries() {
    assert!(MeshInput::parse(&input_with_registry_entries(MAX_REGISTRY_ENTRIES)).is_ok());
    assert_eq!(
        MeshInput::parse(&input_with_registry_entries(MAX_REGISTRY_ENTRIES + 1)).unwrap_err(),
        InputError::Registry
    );
}

#[test]
fn parses_unaligned_little_endian_input_without_typed_casts() {
    let input = valid_input();
    let mut unaligned = vec![0xff];
    unaligned.extend_from_slice(&input);
    let parsed = MeshInput::parse(&unaligned[1..]).unwrap();

    assert_eq!(parsed.section_origin_y, -32);
    assert_eq!(parsed.air_id, 0);
    assert_eq!(parsed.barrier_id, 1);
    assert_eq!(parsed.block(1, 2, 3), 0x1234);
    assert_eq!(parsed.block(-17, 0, 0), 1);
    assert_eq!(parsed.sky_light(3, 0, 5), 15);
    assert_eq!(parsed.sky_light(3, 0, -17), 0);
    assert!(parsed.registry.opaque(1));
    assert!(!parsed.registry.opaque(30000));
    assert_eq!(parsed.registry.emission(40000), 7);
    assert_eq!(parsed.registry.emission(30000), 0);
    assert_eq!(parsed.registry.material(40000, 5), Some(40005));
    assert_eq!(parsed.registry.material(40000, 6), None);
    assert_eq!(parsed.registry.fluid_height(40000), Some(9));
    assert_eq!(parsed.registry.fluid_height(1), None);
    assert_eq!(parsed.registry.fluid_height(30000), None);
    assert_eq!(parsed.registry.light_attenuation(40000), 1);
    assert_eq!(parsed.registry.light_attenuation(1), 0);
    assert_eq!(parsed.registry.light_attenuation(30000), 0);
    assert!(parsed.registry.face_visible(1, 40000));
    assert!(!parsed.registry.face_visible(30000, 0));
}

/// model tag 的域读回：第 20 字节（offset 19）真的跨过 ABI 边界。
///
/// 夹具刻意不改 `valid_input` 本身——它被 greedy/light/ffi 多个主题共享，
/// 而是把石头（id=1）的 model 改写成 3（火把墙 −X）做局部验证：若编码
/// 丢失会读回 0（默认），与未登记编号的缺省口径一致。
#[test]
fn model_byte_is_parsed_from_offset_nineteen() {
    let mut tagged = valid_input();
    tagged[REGISTRY_OFFSET + ENTRY_BYTES + 19] = 3;
    let parsed = MeshInput::parse(&tagged).unwrap();
    assert_eq!(parsed.registry.model(1), 3);
    assert_eq!(parsed.registry.model(0), 0, "空气条目保持默认 model 0");
    assert_eq!(parsed.registry.model(30000), 0, "未登记编号缺省为默认 0");

    // 边界对照：六个 tag（1..=5 火把五形态与 6=床）全部合法，逐个改写
    // 都要放行。
    for tag in 1_u8..=6 {
        let mut bytes = valid_input();
        bytes[REGISTRY_OFFSET + ENTRY_BYTES + 19] = tag;
        assert!(
            MeshInput::parse(&bytes).is_ok(),
            "火把/床 model tag={tag} 必须合法"
        );
    }
}

/// model tag 的封闭集合：7 起的未知值必须在条目校验就被拒绝（返回
/// Registry 拒绝）——放行会让 mesher 静默回退到默认几何。拒绝发生在
/// parse 期、任何几何产出之前。床 tag 6 已由床功能行消费（见上一条
/// 边界对照），不再属于拒绝集合。
#[test]
fn unknown_model_tags_are_rejected() {
    for tag in [7_u8, 8, 255] {
        let mut bytes = valid_input();
        bytes[REGISTRY_OFFSET + ENTRY_BYTES + 19] = tag;
        assert_eq!(
            MeshInput::parse(&bytes).unwrap_err(),
            InputError::Registry,
            "model tag={tag} 未被拒绝"
        );
    }
}

/// block_top_raw 的域读回、fluid 互斥与哨兵语义。
///
/// 夹具刻意不改 `valid_input` 本身——它被 greedy/light/ffi 多个主题共享，
/// 把其中的石头改成短方块会让那些主题的期望集体失真——而是在本用例内
/// 做局部改写。
#[test]
fn block_top_raw_readback_mutex_and_sentinel() {
    // 非流体条目（id=1 的石头）携带 14 合法，且能原样读回：证明第 19 字节
    // 真的跨过了 ABI 边界（若编码丢失会读回 None）。0 是满格哨兵、未登记
    // 编码同样返回 None，与 opaque/emission 的缺省口径一致。
    let mut sinkable = valid_input();
    sinkable[REGISTRY_OFFSET + ENTRY_BYTES + 18] = 14;
    let parsed = MeshInput::parse(&sinkable).unwrap();
    assert_eq!(parsed.registry.block_top_raw(1), Some(14));
    assert_eq!(parsed.registry.block_top_raw(0), None);
    assert_eq!(parsed.registry.block_top_raw(40000), None);
    assert_eq!(parsed.registry.block_top_raw(30000), None);

    // 与 fluid_height 互斥：id=40000 冒充流体（h_raw=9），再塞非零顶面
    // 高度必须整体拒绝——流体的角高度由 mesher 邻域平均现算，两条几何
    // 路径不得叠加在同一条目上。
    let mut conflict = valid_input();
    conflict[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 18] = 1;
    assert_eq!(
        MeshInput::parse(&conflict).unwrap_err(),
        InputError::Registry
    );

    // 边界对照：同一条目把顶面高度写回哨兵 0 后恢复合法，证明拒绝确实
    // 来自互斥规则而不是别的字段。
    let mut fluid_plain = valid_input();
    fluid_plain[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 18] = 0;
    assert!(MeshInput::parse(&fluid_plain).is_ok());
}

#[test]
fn rejects_wrong_length_and_magic_as_input_errors() {
    let input = valid_input();
    assert_eq!(
        MeshInput::parse(&input[..input.len() - 1]).unwrap_err(),
        InputError::Input
    );
    let mut long = input.clone();
    long.push(0);
    assert_eq!(MeshInput::parse(&long).unwrap_err(), InputError::Input);
    let mut magic = input;
    magic[0] = b'X';
    assert_eq!(MeshInput::parse(&magic).unwrap_err(), InputError::Input);
}

#[test]
fn rejects_malformed_registry_and_overbright_emission() {
    let mut unsorted = valid_input();
    unsorted[REGISTRY_OFFSET..REGISTRY_OFFSET + 2].copy_from_slice(&1_u16.to_le_bytes());
    assert_eq!(
        MeshInput::parse(&unsorted).unwrap_err(),
        InputError::Registry
    );

    let mut duplicate = valid_input();
    duplicate[REGISTRY_OFFSET + ENTRY_BYTES..REGISTRY_OFFSET + ENTRY_BYTES + 2]
        .copy_from_slice(&0_u16.to_le_bytes());
    assert_eq!(
        MeshInput::parse(&duplicate).unwrap_err(),
        InputError::Registry
    );

    let mut bad_opaque = valid_input();
    bad_opaque[REGISTRY_OFFSET + 2] = 2;
    assert_eq!(
        MeshInput::parse(&bad_opaque).unwrap_err(),
        InputError::Registry
    );

    let mut emission = valid_input();
    emission[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 3] = 16;
    assert_eq!(
        MeshInput::parse(&emission).unwrap_err(),
        InputError::Emission
    );

    // fluid_height 的合法域是 0..=14：15 被保留给「上方也是流体」的满格情形，
    // 只能由 mesher 现算，出现在条目里就是编码方写错了。
    let mut fluid_height = valid_input();
    fluid_height[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 16] = 15;
    assert_eq!(
        MeshInput::parse(&fluid_height).unwrap_err(),
        InputError::Registry
    );

    // light_attenuation 的合法域是 0..=1，2 就要被拒——这是 light::build_sky 分桶
    // 证明的前提（桶宽 = 1），不是天空光值域。挡在校验层，越界条目根本进不了 BFS。
    let mut attenuation = valid_input();
    attenuation[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 17] = 2;
    assert_eq!(
        MeshInput::parse(&attenuation).unwrap_err(),
        InputError::Registry
    );
    // 1 仍然合法：上面那条不是把整个字段一起否掉。
    let mut attenuation_one = valid_input();
    attenuation_one[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 17] = 1;
    assert!(MeshInput::parse(&attenuation_one).is_ok());

    // block_top_raw 的合法域是 0..=14：0 是「满格」哨兵，非零即短方块；
    // 15 无从表达任何合法几何（满格必须写哨兵 0），放行会破坏 mesher
    // 「非零即短」的单一判定。
    let mut block_top_raw = valid_input();
    block_top_raw[REGISTRY_OFFSET + ENTRY_BYTES + 18] = 15;
    assert_eq!(
        MeshInput::parse(&block_top_raw).unwrap_err(),
        InputError::Registry
    );

    let mut same_air_and_barrier = valid_input();
    same_air_and_barrier[14..16].copy_from_slice(&0_u16.to_le_bytes());
    assert_eq!(
        MeshInput::parse(&same_air_and_barrier).unwrap_err(),
        InputError::Registry
    );
}
