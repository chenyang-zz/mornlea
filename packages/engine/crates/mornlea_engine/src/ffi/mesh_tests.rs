use super::*;

#[test]
fn exported_version_is_eleven() {
    // engine ABI v11:v10(自然短草)之上新增运行时树形几何出口
    // `mornlea_tree_blocks`——输入 28 字节(`MTB1` + layout u32 + 世界
    // 种子 i64 + 根坐标 x/y/z i32),输出 `count u32` + 每条 8 字节记录,
    // 记录上限 128;几何由独立冻结 salt 从 (世界种子, 根坐标) 派生,
    // 限定为普通橡树家族,不依赖世界生成的 8×8 候选格网格,因此
    // `GenerateChunk`/`BaseBlockAt` 逐格不变。详见 ABI_VERSION 的 doc
    // comment 与 packages/engine/include/mornlea_engine.h 的版本史注释。
    // 既有入口签名与语义不变;旧 dylib 与新二进制混装被版本握手拒绝
    // (二者本就是同一不可跨版本混装的 release unit)。
    assert_eq!(mornlea_engine_abi_version(), 11);
}
