use super::*;

/// 流体单格规则批量求值生产入口(无状态纯函数,输出尺寸是输入的确定函数)。
///
/// 输入为 `u32 layout_version`(当前 1)+ `u32 item_count` + 每项 14 字节
/// (7 个 u16 LE 方块编号,槽位序 0=自格、1=上、2=下、3=+x、4=−x、5=+z、
/// 6=−z);输出为每项 12 字节 = 4 条候选写入 × 3B(目标槽位 u8(0..6;
/// 0xFF=无写入)+ BlockID u16 LE)。位布局与 `fluid_eval` 模块及
/// `packages/engine/include/mornlea_engine.h` 的同步注释三方一致。
///
/// `input_len` 必须等于 8 + item_count×14;输出容量不足返回
/// `MORNLEA_STATUS_INVALID_ARGUMENT`(输出尺寸是输入的确定函数 N×12,
/// 调用方编码输入时即知,无需两段式容量探测);`layout_version` 或
/// `item_count` 违约返回 `MORNLEA_STATUS_INPUT`。成功时 `*output_len` =
/// item_count×12;除成功发布外 `*output_len` 恒为 0 且输出缓冲原样;
/// Rust panic 一律收敛为 status 9。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_fluid_eval_batch(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_capacity: usize,
    output_len: *mut usize,
) -> u32 {
    // SAFETY: C 调用方提供原始缓冲区；helper 会在解引用前验证指针、范围、长度与重叠。
    unsafe {
        fluid_eval_batch_with(
            abi_version,
            input,
            input_len,
            output,
            output_capacity,
            output_len,
        )
    }
}

/// 流体重扫扫描生产入口(两段式容量探测)。
///
/// 输入为 MFL1 布局 v1,四段:26 字节 header(u32 layout_version=1 |
/// i32 center_chunk_x | i32 center_chunk_z | u16 x0/x1/z0/z1(盒内局部列
/// 0..17)| u8 start_section(0..23)| u8 reserved=0 | u32 budget)+ 中心
/// 区块 24 区段记录(u8 kind(0=均匀:u16 uniform_id,记录 4B;1=密集:
/// 4096×u16 LE,区段内序 x + z*16 + y16*256)+ u8 pad=0)+ 裙边 68 列 ×
/// 384 u16 + 元数据 9 区块 × 24 区段 × 3B;位布局与 `fluid_rescan` 模块
/// 及 `packages/engine/include/mornlea_engine.h` 的同步注释三方一致。
///
/// 输出 = 流体格世界坐标流(每条 12 字节:u32 x、u32 y、u32 z LE;世界
/// 坐标可为负,按二进制补码编码,Go 侧以 int32 重读)+ 尾部 summary
/// 8 字节(u32 spent | u8 done | u8[3] pad)。
///
/// 容量语义(两段式探测)同 `mornlea_lod_shell`:`output_capacity` 不足
/// 时返回 `MORNLEA_STATUS_OUTPUT_OVERFLOW` 并把所需字节数写入
/// `*output_len`(不触碰输出缓冲),调用方扩容后重试即成功;成功时
/// `*output_len` 为实际写入字节数。`layout_version`、区段记录或元数据
/// 违约返回 `MORNLEA_STATUS_INPUT`;其余状态语义与既有导出一致;Rust
/// panic 收敛为 status 9。除两段式 overflow 报告所需容量外,失败路径
/// `*output_len` 恒为 0 且输出缓冲原样。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_fluid_rescan(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_capacity: usize,
    output_len: *mut usize,
) -> u32 {
    // SAFETY: C 调用方提供原始缓冲区；helper 会在解引用前验证指针、范围、长度与重叠。
    unsafe {
        fluid_rescan_with(
            abi_version,
            input,
            input_len,
            output,
            output_capacity,
            output_len,
        )
    }
}

/// Largest item count staged through the bounded native core in one call.
/// The legacy ABI admits one more item than the native lane; that
/// compatibility batch is split here so no single native call ever exceeds
/// this bound.
pub(super) const FLUID_EVAL_NATIVE_CHUNK_ITEMS: usize = 4096;

/// Encodes one staged [`FluidWrites`] change list into its 12-byte ABI
/// record: used entries pack from index 0 as slot u8 plus block u16 LE and
/// the remainder carries the no-write sentinel.
pub(crate) fn encode_eval_writes(writes: &FluidWrites, record: &mut [u8; EVAL_ITEM_OUTPUT_BYTES]) {
    for entry in record.chunks_exact_mut(3) {
        entry[0] = SLOT_NO_WRITE;
        entry[1] = 0;
        entry[2] = 0;
    }
    for (index, change) in writes.changes().iter().enumerate() {
        let base = index * 3;
        record[base] = change.slot as u8;
        record[base + 1..base + 3].copy_from_slice(&change.block.to_le_bytes());
    }
}

/// `mornlea_fluid_eval_batch` validation and publish core: parses the request, then evaluates in chunks through the shared native core and encodes.
///
/// Validation order mirrors `mornlea_lod_shell`: the `output_len` metadata
/// pointer is validated by address only, then null-pointer checks, the ABI
/// version handshake, and every range/overlap check run before the metadata
/// word is cleared; evaluation and encoding complete in a local buffer and
/// publish in one copy, so failure paths never touch caller output.
pub(super) unsafe fn fluid_eval_batch_with(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_capacity: usize,
    output_len: *mut usize,
) -> u32 {
    if output_len.is_null()
        || !(output_len as usize).is_multiple_of(align_of::<usize>())
        || output_len.addr().checked_add(size_of::<usize>()).is_none()
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    // The `output_len` pointer itself is validated above by address only; the
    // metadata word stays untouched through every check below, and the clear
    // runs only after the complete range and overlap preflight, so an aliased
    // `output_len` is never stored through.
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if abi_version != ABI_VERSION {
        return MORNLEA_STATUS_ABI_VERSION;
    }
    if !input_range_is_valid(input, input_len) {
        return MORNLEA_STATUS_INPUT;
    }
    if !byte_range_is_valid(output, output_capacity) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_capacity)
        || ranges_overlap(
            input.addr(),
            input_len,
            output_len.addr(),
            size_of::<usize>(),
        )
        || ranges_overlap(
            output.addr(),
            output_capacity,
            output_len.addr(),
            size_of::<usize>(),
        )
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    // The metadata word is cleared here: every range and overlap check above
    // passed, so `output_len` is exclusive for this call, and a valid
    // non-aliased pointer reads zero on every later error path.
    // SAFETY: `output_len` is non-null, aligned, address-valid, and disjoint
    // from every other buffer.
    unsafe { output_len.write(0) };

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: input 非空，范围不超过 isize::MAX 且地址加法不回绕；已验证与 output/output_len 不重叠。
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let item_count = parse_eval_input(bytes).ok_or(MORNLEA_STATUS_INPUT)?;
        let needed = item_count
            .checked_mul(EVAL_ITEM_OUTPUT_BYTES)
            .ok_or(MORNLEA_STATUS_INPUT)?;
        // 容量不足按参数违约拒绝而不是 OUTPUT_OVERFLOW:输出尺寸是输入的
        // 确定函数,没有「探测后扩容重试」的第二段,调用方必须一次给足。
        if output_capacity < needed {
            return Err(MORNLEA_STATUS_INVALID_ARGUMENT);
        }
        // 先在本地缓冲完成全部求值,成功后一次拷贝,保证失败路径不触碰调用方输出。
        // Route the validated items through the shared native core in chunks
        // of at most `FLUID_EVAL_NATIVE_CHUNK_ITEMS`: one native call rejects
        // the legacy 4097-record batch, so the adapter decodes each chunk
        // with `read_eval_item`, stages it through
        // `NativeFluidEval::evaluate`, and encodes each staged
        // `FluidWrites` back to its 12-byte record. The complete stage
        // publishes with one copy only after every chunk succeeds.
        let mut encoded = vec![0_u8; needed];
        let mut staged = 0_usize;
        for chunk in encoded.chunks_mut(FLUID_EVAL_NATIVE_CHUNK_ITEMS * EVAL_ITEM_OUTPUT_BYTES) {
            let chunk_items = chunk.len() / EVAL_ITEM_OUTPUT_BYTES;
            let mut cells = vec![[0_u16; EVAL_SLOTS_PER_ITEM]; chunk_items];
            for (offset, item) in cells.iter_mut().enumerate() {
                *item = read_eval_item(bytes, staged + offset);
            }
            let mut writes = vec![FluidWrites::default(); chunk_items];
            match NativeFluidEval.evaluate(&cells, &mut writes) {
                Ok(written) => {
                    debug_assert_eq!(written, chunk_items);
                    if written != chunk_items {
                        return Err(MORNLEA_STATUS_INPUT);
                    }
                }
                Err(_) => return Err(MORNLEA_STATUS_INPUT),
            }
            for (record, staged_writes) in chunk
                .chunks_exact_mut(EVAL_ITEM_OUTPUT_BYTES)
                .zip(writes.iter())
            {
                // chunks_exact_mut 保证每段恰为 12 字节,转换只做定长收窄。
                let item: &mut [u8; EVAL_ITEM_OUTPUT_BYTES] =
                    record.try_into().expect("exact-size chunk");
                encode_eval_writes(staged_writes, item);
            }
            staged += chunk_items;
        }
        debug_assert_eq!(staged, item_count);
        Ok::<Vec<u8>, u32>(encoded)
    }));
    match result {
        Ok(Ok(encoded)) => {
            let needed = encoded.len();
            // SAFETY: output 非空、范围有效且与 input/output_len 不重叠；只在完整成功后一次发布。
            unsafe {
                std::ptr::copy_nonoverlapping(encoded.as_ptr(), output, needed);
                output_len.write(needed);
            }
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}

/// `mornlea_fluid_rescan` validation and publish core: parses the request, then scans through the shared rescan accounting core and encodes.
///
/// Validation order mirrors `mornlea_lod_shell`: the `output_len` metadata
/// pointer is validated by address only, then null-pointer checks, the ABI
/// version handshake, and every range/overlap check run before the metadata
/// word is cleared; scanning and encoding complete in a local buffer and
/// publish in one copy, so failure paths never touch caller output.
pub(super) unsafe fn fluid_rescan_with(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_capacity: usize,
    output_len: *mut usize,
) -> u32 {
    if output_len.is_null()
        || !(output_len as usize).is_multiple_of(align_of::<usize>())
        || output_len.addr().checked_add(size_of::<usize>()).is_none()
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    // The `output_len` pointer itself is validated above by address only; the
    // metadata word stays untouched through every check below, and the clear
    // runs only after the complete range and overlap preflight, so an aliased
    // `output_len` is never stored through.
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if abi_version != ABI_VERSION {
        return MORNLEA_STATUS_ABI_VERSION;
    }
    if !input_range_is_valid(input, input_len) {
        return MORNLEA_STATUS_INPUT;
    }
    if !byte_range_is_valid(output, output_capacity) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_capacity)
        || ranges_overlap(
            input.addr(),
            input_len,
            output_len.addr(),
            size_of::<usize>(),
        )
        || ranges_overlap(
            output.addr(),
            output_capacity,
            output_len.addr(),
            size_of::<usize>(),
        )
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    // The metadata word is cleared here: every range and overlap check above
    // passed, so `output_len` is exclusive for this call, and a valid
    // non-aliased pointer reads zero on every later error path.
    // SAFETY: `output_len` is non-null, aligned, address-valid, and disjoint
    // from every other buffer.
    unsafe { output_len.write(0) };

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: input 非空，范围不超过 isize::MAX 且地址加法不回绕；已验证与 output/output_len 不重叠。
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let view = parse_rescan_input(bytes).ok_or(MORNLEA_STATUS_INPUT)?;
        // Route the parsed legacy view through the shared `rescan_scan`
        // accounting via `fluid_rescan`, the same core the reviewed
        // `NativeFluidRescan` runs through its halo-safe accessor. The raw
        // 0..17 admission stays: a seal check that actually reads past the
        // owned halo unwinds inside the boundary and converges to status 9
        // below. The scan completes in a local buffer and publishes in one
        // copy, so failure paths never touch caller output.
        Ok::<Vec<u8>, u32>(fluid_rescan(&view))
    }));
    match result {
        Ok(Ok(encoded)) => {
            let needed = encoded.len();
            if output_capacity < needed {
                // 两段式探测第一段:所需容量只有扫描完成后才可知,这里向调用方
                // 报告精确字节数(输出缓冲保持原样);扩容重试即进入第二段。
                // SAFETY: output_len 已验证非空、对齐且地址不回绕。
                unsafe { output_len.write(needed) };
                return MORNLEA_STATUS_OUTPUT_OVERFLOW;
            }
            // SAFETY: output 非空、范围有效且与 input/output_len 不重叠；只在完整成功后一次发布。
            unsafe {
                std::ptr::copy_nonoverlapping(encoded.as_ptr(), output, needed);
                output_len.write(needed);
            }
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}
