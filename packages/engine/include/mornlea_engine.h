#ifndef MORNLEA_ENGINE_H
#define MORNLEA_ENGINE_H

#include <stddef.h>
#include <stdint.h>

#define MORNLEA_STATUS_OK 0u
#define MORNLEA_STATUS_INVALID_ARGUMENT 2u
#define MORNLEA_STATUS_INPUT 3u
#define MORNLEA_STATUS_SCRATCH 4u
#define MORNLEA_STATUS_REGISTRY 5u
#define MORNLEA_STATUS_EMISSION 6u
#define MORNLEA_STATUS_OUTPUT_OVERFLOW 7u
#define MORNLEA_STATUS_QUEUE_OVERFLOW 8u
#define MORNLEA_STATUS_PANIC 9u

/* A water entry has nonzero fluid_height and light_attenuation 1.
 * Water ends direct sunlight. Both propagated channels lose one level per cell. */
uint32_t mornlea_mesh_section(
    const uint8_t *input,
    size_t input_len,
    uint8_t *scratch,
    size_t scratch_len,
    uint64_t *output,
    size_t output_capacity,
    size_t *output_len);

uint32_t mornlea_worldgen_chunk(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_len);

uint32_t mornlea_worldgen_probe(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_len);

/*
 * mornlea_tree_blocks:运行时树形几何(无状态纯函数)。
 *
 * 输入 28 字节(LE)= MTB1 magic(4)+ layout u32(4,必须为 1)+ 世界种子
 * i64(8)+ 根坐标 x i32(16)+ y i32(20)+ z i32(24)。
 *
 * 输出 = count u32(0)+ count 条 8 字节记录:dx i8(0)| dy i8(1)| dz i8(2)|
 * 保留 u8(3,恒 0)| block u16 LE(4)| 保留 u16(6,恒 0)。偏移相对根坐标,
 * 根格自身(偏移全零)是树干底第一条记录,顺序固定为 dy → dz → dx。
 * 记录数上限 128,输出静态上界 1028 字节。
 *
 * 几何由独立冻结 salt 从 (世界种子, 根坐标) 确定性派生,限定为普通橡树
 * 家族(高度 5..7、水平半径 ≤ 2、普通与蓬松两档固定树冠、无分杈、无珍异
 * 巨树),不依赖世界生成的 8×8 候选格网格、区块生成顺序或进程级随机源。
 *
 * 根坐标 y 必须落在 [WORLD_MIN_Y, WORLD_MAX_Y - 9]:最坏普通橡树(高 7)
 * 的顶格在 root_y + 8,越界即按输入违约拒绝,而不是返回被截断的几何。
 * 根坐标 x/z 的 ±2 邻域不得越出 i32 值域,否则几何坐标加法会回绕。
 *
 * 指针、范围或重叠违约返回 MORNLEA_STATUS_INVALID_ARGUMENT;输入内容违约(长度、magic、
 * layout、根坐标越界)返回 MORNLEA_STATUS_INPUT;输出容量不足或记录数
 * 超过上限返回 MORNLEA_STATUS_OUTPUT_OVERFLOW;Rust panic 收敛为
 * MORNLEA_STATUS_PANIC。任何失败路径都不写入输出缓冲。
 */
uint32_t mornlea_tree_blocks(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_len);

/*
 * mornlea_lod_shell:确定性远环 LOD 壳生成(无状态纯函数)。
 *
 * 输入 582 字节 = 与 mornlea_worldgen_chunk 完全一致的 MGW1 header(566)
 * + tile_x i32(566)+ tile_z i32(570)+ columns u32(574,必须等于 64)
 * + lod_step u32(578,合法值 2/4/8);tile 覆盖 [tile_x*64, tile_x*64+64)
 * × [tile_z*64, tile_z*64+64) 列。
 *
 * 输出为壳 quad 字节流(LE)。单 quad 20 字节:x i32(0)| z i32(4)|
 * y i32(8)| w u16(12)| d u16(14)| face u8(16,取值见 [`LodFace`])|
 * material u16(17)| shade u8(19)。face 共 5 值:顶面 top + 四向侧裙
 * side(0=top、1=neg_x、2=pos_x、3=neg_z、4=pos_z);着色权重:顶面 255、
 * ±Z 204、±X 153。位布局与 engine crate lod.rs 的 encode_shell 定稿一致。
 *
 * 容量语义(两段式探测):output_capacity 不足时返回
 * MORNLEA_STATUS_OUTPUT_OVERFLOW 并把所需字节数写入 *output_len(输出
 * 缓冲不写入任何字节);调用方扩容(≥所需)后重试即成功,成功时
 * *output_len 为实际写入字节数。其余状态语义与既有导出一致:指针、范围或重叠违约返回
 * MORNLEA_STATUS_INVALID_ARGUMENT;输入内容违约(长度、header、列数、
 * 步长、越界 tile)返回 MORNLEA_STATUS_INPUT;Rust panic 收敛为
 * MORNLEA_STATUS_PANIC。除两段式 overflow 报告所需容量外,失败路径
 * *output_len 恒为 0 且输出缓冲原样。
 */
uint32_t mornlea_lod_shell(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_capacity,
    size_t *output_len);

#endif
