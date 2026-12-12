use super::*;

/// 生成整区块的 worldgen 生产入口。
///
/// 输入为 `MGW1` header + chunk 坐标(共 574 字节),输出为 dense
/// `[y−min_y][lz][lx]` 布局的 98304 个 u16 LE(196608 字节)。任何输入
/// 违约返回错误状态且不修改输出缓冲;结果只在完整成功后一次发布。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_worldgen_chunk(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    // SAFETY: C 调用方提供原始缓冲区；helper 会在解引用前验证指针、范围、长度与重叠。
    unsafe { worldgen_chunk_with(abi_version, input, input_len, output, output_len) }
}

/// 单点查询的 worldgen 生产入口(batch,最多 64 条)。
///
/// 输入为 `MGW1` header + record_count + 每条 16 字节的查询记录;输出为
/// 每条 8 字节(height + block + reserved)。输出长度必须与记录数精确
/// 匹配;任何输入违约返回错误状态且不修改输出缓冲。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_worldgen_probe(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    // SAFETY: C 调用方提供原始缓冲区；helper 会在解引用前验证指针、范围、长度与重叠。
    unsafe { worldgen_probe_with(abi_version, input, input_len, output, output_len) }
}

/// 运行时树形几何生产入口(无状态纯函数)。
///
/// 输入 28 字节:`MTB1` magic(4)+ layout u32 LE(4,必须为 1)+ 世界种子
/// i64 LE(8)+ 根坐标 x/y/z i32 LE(12);输出为 `count u32` LE 加每条
/// 8 字节记录(dx i8、dy i8、dz i8、保留 u8 必须为 0、block u16 LE、
/// 保留 u16 必须为 0)。记录是相对根坐标的偏移,根格自身(偏移全零)是
/// 树干底;记录数上限 128。几何由独立冻结 salt 从 (世界种子, 根坐标)
/// 派生,限定为普通橡树家族,与世界生成的 8×8 候选格网格无关。
///
/// 容量语义:`output_len` 必须不小于 `4 + count×8`(调用方按静态上界
/// `worldgen::TREE_BLOCKS_MAX_OUTPUT_BYTES` 预分配);不足时返回
/// `MORNLEA_STATUS_OUTPUT_OVERFLOW` 且不写任何字节。任何输入违约返回
/// 错误状态且不修改输出缓冲;结果只在完整成功后一次发布。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_tree_blocks(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    // SAFETY: C 调用方提供原始缓冲区；helper 会在解引用前验证指针、范围、长度与重叠。
    unsafe { tree_blocks_with(abi_version, input, input_len, output, output_len) }
}

pub(super) unsafe fn worldgen_chunk_with(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    if abi_version != ABI_VERSION {
        return MORNLEA_STATUS_ABI_VERSION;
    }
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if output_len < WORLDGEN_CHUNK_OUTPUT_BYTES {
        return MORNLEA_STATUS_OUTPUT_OVERFLOW;
    }
    if output_len != WORLDGEN_CHUNK_OUTPUT_BYTES
        || !byte_range_is_valid(input, input_len)
        || !byte_range_is_valid(output, output_len)
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: input 非空，范围不超过 isize::MAX，地址加法不回绕且不与 output 重叠。
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let (params, chunk_x, chunk_z) = parse_chunk_input(bytes).ok_or(MORNLEA_STATUS_INPUT)?;
        // Route the validated input through the shared sampler: `generate_chunk`
        // fills the native `stage` scratch and the adapter encodes from it, so
        // the ABI publishes the reviewed core's bytes with one copy on success.
        let mut stage = Box::new([0u16; CHUNK_VOLUME]);
        params.generate_chunk(chunk_x, chunk_z, &mut stage[..]);
        let mut encoded = vec![0u8; WORLDGEN_CHUNK_OUTPUT_BYTES];
        for (chunk, value) in encoded.chunks_exact_mut(2).zip(stage.iter()) {
            chunk.copy_from_slice(&value.to_le_bytes());
        }
        Ok::<Vec<u8>, u32>(encoded)
    }));
    match result {
        Ok(Ok(encoded)) => {
            // SAFETY: output 非空、范围有效且与 input 不重叠；只在完整成功后一次发布。
            unsafe { std::ptr::copy_nonoverlapping(encoded.as_ptr(), output, encoded.len()) };
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}

pub(super) unsafe fn worldgen_probe_with(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    if abi_version != ABI_VERSION {
        return MORNLEA_STATUS_ABI_VERSION;
    }
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if !byte_range_is_valid(input, input_len) || !byte_range_is_valid(output, output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: input 非空，范围不超过 isize::MAX，地址加法不回绕且不与 output 重叠。
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let (params, records) = parse_probe_input(bytes).ok_or(MORNLEA_STATUS_INPUT)?;
        let needed = records.len() * WORLDGEN_PROBE_OUTPUT_RECORD_BYTES;
        if output_len < needed {
            return Err(MORNLEA_STATUS_OUTPUT_OVERFLOW);
        }
        if output_len != needed {
            return Err(MORNLEA_STATUS_INVALID_ARGUMENT);
        }
        let mut encoded = vec![0u8; needed];
        // Route the parsed records through the shared native sampler: `run_probe`
        // stages the same per-mode heights/blocks the reviewed `NativeWorldProbe`
        // publishes via `as_legacy`, and the ABI encodes from the local staging.
        run_probe(&params, &records, &mut encoded);
        Ok::<Vec<u8>, u32>(encoded)
    }));
    match result {
        Ok(Ok(encoded)) => {
            // SAFETY: output 非空、范围有效且与 input 不重叠；只在完整成功后一次发布。
            unsafe { std::ptr::copy_nonoverlapping(encoded.as_ptr(), output, encoded.len()) };
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}

/// `mornlea_tree_blocks` 的校验与发布核心,校验顺序镜像
/// `mornlea_worldgen_chunk`:ABI 版本 → 空指针 → 输出容量下限 → 指针范围
/// → 两两重叠;生成与编码全部在本地缓冲完成后才一次性拷贝发布,失败路径
/// 不触碰调用方输出。
pub(super) unsafe fn tree_blocks_with(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    if abi_version != ABI_VERSION {
        return MORNLEA_STATUS_ABI_VERSION;
    }
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if output_len < TREE_BLOCKS_COUNT_BYTES {
        return MORNLEA_STATUS_OUTPUT_OVERFLOW;
    }
    if !byte_range_is_valid(input, input_len) || !byte_range_is_valid(output, output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: input 非空，范围不超过 isize::MAX，地址加法不回绕且不与 output 重叠。
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let request = parse_tree_blocks_input(bytes).ok_or(MORNLEA_STATUS_INPUT)?;
        // Route the parsed request through the shared native tree geometry:
        // `tree_blocks` stages the same visitor the reviewed `NativeTree`
        // publishes, and the ABI encodes from the local staging.
        let records = tree_blocks(&request).ok_or(MORNLEA_STATUS_OUTPUT_OVERFLOW)?;
        let needed = TREE_BLOCKS_COUNT_BYTES + records.len() * TREE_BLOCKS_RECORD_BYTES;
        // 调用方按静态上界预分配;几何越过上界即契约违约,与容量不足同一条
        // 显式溢出路径,绝不写出部分结果。
        if needed > TREE_BLOCKS_MAX_OUTPUT_BYTES || output_len < needed {
            return Err(MORNLEA_STATUS_OUTPUT_OVERFLOW);
        }
        // 先在本地缓冲编码，成功后一次拷贝，保证失败路径不触碰调用方输出。
        let mut encoded = vec![0u8; needed];
        encode_tree_blocks(&records, &mut encoded);
        Ok::<Vec<u8>, u32>(encoded)
    }));
    match result {
        Ok(Ok(encoded)) => {
            // SAFETY: output 非空、范围有效且与 input 不重叠；只在完整成功后一次发布。
            unsafe { std::ptr::copy_nonoverlapping(encoded.as_ptr(), output, encoded.len()) };
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}
