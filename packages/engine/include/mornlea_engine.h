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

uint32_t mornlea_collision_resolve(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_len);

uint32_t mornlea_physics_step(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_len);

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

/*
 * mornlea_fluid_eval_batch:流体单格规则批量求值(无状态纯函数)。
 *
 * 输入 = u32 layout_version(当前 1,LE)+ u32 item_count + 每项 14 字节
 * (7 个 u16 LE 方块编号,槽位序:0=自格、1=上、2=下、3=+x、4=−x、5=+z、
 * 6=−z,与 Go internal/fluid 的 sixNeighbors 同序)。方块编号是协议稳定值,
 * 与 Go internal/core/block.go 的 iota 逐一对应。
 *
 * 输出 = 每项 12 字节:4 条候选写入 ×(目标槽位 u8(0..6;0xFF=无写入)+
 * BlockID u16 LE)。同一项内至多 4 条(垂直优先 1 条或水平传播 4 条或
 * 自格消亡 1 条),多余槽位为无写入哨兵。
 *
 * input_len 必须等于 8 + item_count*14,output 容量不足返回
 * MORNLEA_STATUS_INVALID_ARGUMENT(输出尺寸是输入的确定函数,无需两段式
 * 探测);layout_version 或 item_count 违约返回 MORNLEA_STATUS_INPUT;
 * 其余状态语义与既有导出一致。
 */
uint32_t mornlea_fluid_eval_batch(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_capacity,
    size_t *output_len);

/*
 * mornlea_fluid_rescan:确定性流体重扫扫描(无状态纯函数,两段式容量探测)。
 *
 * 输入为 MFL1 布局 v1(LE),四段:
 * 1. header 26 字节:u32 layout_version(当前 1)| i32 center_chunk_x |
 *    i32 center_chunk_z | u16 x0 | u16 x1 | u16 z0 | u16 z1(扫描区域的
 *    盒内局部列闭区间,域 0..17 含裙边;被扫描区块是盒中心区块)| u8
 *    start_section(0..23)| u8 reserved(必须 0)| u32 budget;
 * 2. 中心区块 24 区段记录(按 y 区段 0..23):u8 kind(0=均匀、1=密集)+
 *    u8 pad(必须 0);kind=0 追加 u16 uniform_id(记录共 4 字节),
 *    kind=1 追加 4096×u16(区段内序 x + z*16 + y16*256,与 Go
 *    internal/world 的 blockIndex 一致);
 * 3. 裙边 68 列 × 384 u16,列序固定:(x=-1,z=0..15)、(x=16,z=0..15)、
 *    (z=-1,x=0..15)、(z=16,x=0..15)、四角 (-1,-1)/(16,-1)/(-1,16)/(16,16);
 *    列内 y 0..383(盒内局部列:中心区块局部 (lx,lz) ∈ 0..15 映射盒
 *    (lx+1, lz+1);y 指标 0..383 对应世界 y_base + 0..383,y_base 由
 *    Go 编码方取 core.MinY = -64);
 * 4. 元数据 9 区块 × 24 区段 × 3B(u8 uniform_flag + u16 id;flag=0 时
 *    id 必须 0):区块序 中心、(-1,-1)、(0,-1)、(1,-1)、(-1,0)、(1,0)、
 *    (-1,1)、(0,1)、(1,1)。
 *
 * 扫描语义镜像 Go internal/sim/realm 的 enqueueChunkFluids:区段循环前查
 * 额度(单次调用至多超支一个区段);均匀非流体区段计 1;均匀水源区段且
 * 区段级不动点成立(下方区段 + 四个水平邻区段均匀且不可替换)计 1;
 * 其余区段逐格计 1,流体格产出坐标,水源格过五邻不动点(下方 + 四个
 * 水平邻格不可替换)不产出,越界 y 读 Barrier。
 *
 * 输出 = 流体格世界坐标流(每条 12 字节:u32 x、u32 y、u32 z;世界坐标
 * 可为负,按二进制补码编码,Go 侧以 int32 重读)+ 尾部 summary 8 字节
 * (u32 spent | u8 done | u8[3] pad)。done 表示扫描范围在预算内完成;
 * spent 是本次记账总数,续扫起点由调用方按确定性记账重放推出。
 *
 * 容量语义(两段式探测)同 mornlea_lod_shell:output_capacity 不足时返回
 * MORNLEA_STATUS_OUTPUT_OVERFLOW 并把所需字节数写入 *output_len(输出
 * 缓冲不写入任何字节);调用方扩容(≥所需)后重试即成功,成功时
 * *output_len 为实际写入字节数。layout_version、区段记录或元数据违约
 * 返回 MORNLEA_STATUS_INPUT;其余状态语义与既有导出一致;Rust panic
 * 收敛为 MORNLEA_STATUS_PANIC。除两段式 overflow 报告所需容量外,失败
 * 路径 *output_len 恒为 0 且输出缓冲原样。
 */
uint32_t mornlea_fluid_rescan(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_capacity,
    size_t *output_len);

#endif
