//! client 的 C ABI 出口。
//!
//! 契约:
//! - 无参数 `mornlea_client_abi_version()` 只报告当前动态库 identity。
//! - 其余 30 个接受 `abi_version` 的入口首先拒绝非当前版本并返回
//!   `MORNLEA_CLIENT_STATUS_ABI_VERSION`;当前版本见 [`CLIENT_ABI_VERSION`]
//!   (v6 起远环 tile 出口加入,v7 起雾 setter 出口加入,v9 起结构化 UI 事件,
//!   v11 起离屏 benchmark batch,v12 起菜单桥出口,v13 起窗口合成捕获,
//!   v14 起 render world update 出口,v15 起 avatar 贴图实例布局,
//!   v16 起相机视图投影查询出口,v17 起帧 viewmodel TLV 段,
//!   v18 起帧天气状态/降水 TLV 段)。
//! - 窗口句柄存放在 thread-local 表中:句柄只在创建线程有效,跨线程调用
//!   查不到句柄而返回 `MORNLEA_CLIENT_STATUS_WINDOW`——这同时兜住了 winit
//!   macOS 的主线程约束(Go 侧已 `LockOSThread`)。
//! - 任何校验失败都不写调用方缓冲;Rust panic 被 catch_unwind 拦截并转为
//!   `MORNLEA_CLIENT_STATUS_PANIC`,不跨 FFI 边界展开。

use std::cell::RefCell;
use std::collections::HashMap;

use crate::input::SNAPSHOT_BYTES;
use crate::window::ClientWindow;

/// 当前 client ABI 版本。
///
/// v15:avatar 实例 80→96 字节(`transform mat4` + `color vec4` +
/// `material u32` + 12B 保留零填充),`avatar.wgsl` 复 terrain atlas 绑定
/// 范式做贴图采样,纯色分支传哨兵材质像素不变;容量 75 具身体(450 实例)
/// 不变。
/// v14:在 v13 窗口合成捕获表面上新增 render world update 入口。
/// v13:新增窗口合成捕获出口 `mornlea_client_window_capture`(窗口句柄域,
/// 两段式 BGRA8 输出,新增溢出与「捕获不可用」两个状态码)。捕获原语
/// 集中在 [`crate::capture`] 模块,弃用的 `CGWindowListCreateImage` 链路
/// 未来整体替换时本出口签名不动。
/// v12:退役菜单出口 `render_upload_ui_font` 与帧 TLV tag 9 UI 段
/// (layout v1–v4 编解码随之作废);新增菜单状态下行出口 `ui_push_state`
/// (窗口句柄域,JSON 字符串);`render_drain_ui_events` 签名不变、字节格式
/// 改为版本化 JSON 事件信封(空队列写 0 字节)。菜单呈现改由进程内
/// WKWebView 承担。新增导出面即 bump,ABI 版本是"同版本 = 同表面"的
/// 不可混装契约(与 engine v3→v4、client v4→5 同一先例)。
/// v9:设置页 layout v2 与结构化事件 batch 取代裸按钮 id，排空改为整批
/// 容量门禁；v8:新增主菜单两条出口 `render_upload_ui_font`/`render_drain_ui_events`
/// 与帧 TLV tag 9(菜单 UI 段)。
/// v7:终审修复波(Ruling 14/16)新增雾参数化 `render_set_lod_fog` 出口;
/// 既有入口签名不变。
/// v6:新增远环 `render_upload_lod_tile`/`render_drop_lod_tile` 出口。
/// 变基重编说明:远环两项出口在旧基线上原编号 v5/v6,main 合并 fluid 系列
/// 后 v5 已被 water pass(`mornlea_client_render_upload_section` 按 material
/// 分成不透明与水面两条流,新增半透明 water pass)占用,故整体顺延一格。
/// 必须与 `packages/engine/include/mornlea_client.h` 的 `MORNLEA_CLIENT_ABI_VERSION`
/// 逐版本一致。
/// v11:新增离屏 benchmark batch prepare/submit 入口。
/// v10:avatar 通道容量扩至 75 具身体(450 实例)并新增敌怪身份域。
/// v15:avatar 实例扩至 96 字节并新增材质槽与 atlas 采样(容量不变)。
/// v16:新增无状态相机视图投影查询出口(位姿→列主序视图投影矩阵＋6 平面视锥)。
/// v17:帧新增 viewmodel TLV 段(tag 11,定长 viewmodel 实例流,与 avatar 同
/// 96 字节/实例布局);v17 surface 完整保留 v16 的全部 versioned exports 与语义。
/// v18:帧新增天气状态段(tag 12,4 字节灰度 f32)与降水实例段(tag 13,定长
/// 降水实例流,与 avatar 同 96 字节/实例布局);空段不编码,晴天帧与 v17 逐字
/// 节一致;v18 surface 完整保留 v17 的全部 versioned exports 与语义。
/// v19:桥下行 uiState 的 hud 分节新增 armor 子分节(护甲点数)。Rust 中继对该
/// 分节零行为:下行状态仍只做相位浅校验,不反序列化 hud 字段;版本槽位随桥
/// schema 演进同步推进。v19 surface 完整保留 v18 的全部 versioned exports
/// 与语义。
pub const CLIENT_ABI_VERSION: u32 = 19;

/// 调用成功。
pub const MORNLEA_CLIENT_STATUS_OK: u32 = 0;
/// ABI 版本不匹配。
pub const MORNLEA_CLIENT_STATUS_ABI_VERSION: u32 = 1;
/// 指针/长度/参数非法。
pub const MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT: u32 = 2;
/// 窗口句柄无效、已销毁、跨线程访问或窗口系统操作失败。
pub const MORNLEA_CLIENT_STATUS_WINDOW: u32 = 3;
/// Rust 侧 panic 被拦截。
pub const MORNLEA_CLIENT_STATUS_PANIC: u32 = 4;
/// 窗口合成捕获输出缓冲不足(client ABI v13):`*out_required` 已回填所需
/// 字节数,`*out_width`/`*out_height` 已回填合成图尺寸,输出缓冲保持调用前
/// 内容;调用方按两段式协议以足量缓冲重试。
pub const MORNLEA_CLIENT_STATUS_CAPTURE_OVERFLOW: u32 = 8;
/// 窗口合成捕获不可用(client ABI v13):窗口号取不到、系统返回空图、位图
/// 上下文创建失败等运行期预期条件。调用方应映射为可观察的失败(如 503),
/// 不是契约违约,不 panic。
pub const MORNLEA_CLIENT_STATUS_CAPTURE_UNAVAILABLE: u32 = 9;

thread_local! {
    /// 本线程的活动窗口表;key 是对外句柄。thread-local 使句柄天然绑定
    /// 创建线程,跨线程访问表现为"句柄不存在"。
    static WINDOWS: RefCell<HashMap<u64, ClientWindow>> = RefCell::new(HashMap::new());
    /// 句柄分配计数;0 保留为无效句柄。
    static NEXT_HANDLE: RefCell<u64> = const { RefCell::new(1) };
}

/// 把闭包包进 catch_unwind,panic 一律折叠为 PANIC 状态码。
fn catch(operation: impl FnOnce() -> u32) -> u32 {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
        Ok(status) => status,
        Err(_) => MORNLEA_CLIENT_STATUS_PANIC,
    }
}

/// 对句柄指向的窗口执行操作;句柄缺失返回 WINDOW 状态。
fn with_window(handle: u64, operation: impl FnOnce(&mut ClientWindow) -> u32) -> u32 {
    WINDOWS.with(|windows| match windows.borrow_mut().get_mut(&handle) {
        Some(window) => operation(window),
        None => MORNLEA_CLIENT_STATUS_WINDOW,
    })
}

/// 返回当前 client ABI 版本。
#[unsafe(no_mangle)]
pub extern "C" fn mornlea_client_abi_version() -> u32 {
    CLIENT_ABI_VERSION
}

/// 创建窗口并写出句柄。
///
/// `title`/`title_len` 必须是合法 UTF-8;失败时 `out_handle` 不被修改。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_client_window_create(
    abi_version: u32,
    width: u32,
    height: u32,
    title: *const u8,
    title_len: usize,
    out_handle: *mut u64,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if title.is_null() || out_handle.is_null() || width == 0 || height == 0 {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        // SAFETY: title 非空,调用方保证 title_len 字节可读。
        let bytes = unsafe { std::slice::from_raw_parts(title, title_len) };
        let Ok(title) = std::str::from_utf8(bytes) else {
            return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
        };
        let Ok(window) = ClientWindow::create(width, height, title.to_owned()) else {
            return MORNLEA_CLIENT_STATUS_WINDOW;
        };
        let handle = NEXT_HANDLE.with(|next| {
            let mut next = next.borrow_mut();
            let handle = *next;
            *next += 1;
            handle
        });
        WINDOWS.with(|windows| windows.borrow_mut().insert(handle, window));
        // SAFETY: out_handle 已判非空,只在完整成功后写一次。
        unsafe { out_handle.write(handle) };
        MORNLEA_CLIENT_STATUS_OK
    })
}

/// 销毁窗口;重复销毁返回 WINDOW 状态。
#[unsafe(no_mangle)]
pub extern "C" fn mornlea_client_window_destroy(abi_version: u32, handle: u64) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    catch(|| {
        WINDOWS.with(|windows| match windows.borrow_mut().remove(&handle) {
            Some(window) => {
                drop(window);
                MORNLEA_CLIENT_STATUS_OK
            }
            None => MORNLEA_CLIENT_STATUS_WINDOW,
        })
    })
}

/// 每帧一次:泵事件并写出输入快照;`out_len` 必须恰为快照字节数,
/// 校验失败不触碰输出缓冲。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_client_window_poll(
    abi_version: u32,
    handle: u64,
    out: *mut u8,
    out_len: usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if out.is_null() || out_len != SNAPSHOT_BYTES {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_window(handle, |window| {
            // SAFETY: out 非空且长度已校验为 SNAPSHOT_BYTES,调用方保证可写。
            let out = unsafe { std::slice::from_raw_parts_mut(out, out_len) };
            window.poll(out);
            MORNLEA_CLIENT_STATUS_OK
        })
    })
}

/// 切换光标捕获;`captured` 只接受 0/1。
#[unsafe(no_mangle)]
pub extern "C" fn mornlea_client_window_set_cursor_captured(
    abi_version: u32,
    handle: u64,
    captured: u8,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if captured > 1 {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_window(handle, |window| {
            window.set_cursor_captured(captured == 1);
            MORNLEA_CLIENT_STATUS_OK
        })
    })
}

/// 请求修改 content 尺寸(逻辑点)。
#[unsafe(no_mangle)]
pub extern "C" fn mornlea_client_window_set_content_size(
    abi_version: u32,
    handle: u64,
    width: u32,
    height: u32,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if width == 0 || height == 0 {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_window(handle, |window| {
            window.set_content_size(width, height);
            MORNLEA_CLIENT_STATUS_OK
        })
    })
}

/// 设置窗口置顶;`floating` 只接受 0/1。
#[unsafe(no_mangle)]
pub extern "C" fn mornlea_client_window_set_floating(
    abi_version: u32,
    handle: u64,
    floating: u8,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if floating > 1 {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_window(handle, |window| {
            window.set_floating(floating == 1);
            MORNLEA_CLIENT_STATUS_OK
        })
    })
}

/// 请求聚焦窗口。
#[unsafe(no_mangle)]
pub extern "C" fn mornlea_client_window_focus(abi_version: u32, handle: u64) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    catch(|| {
        with_window(handle, |window| {
            window.focus();
            MORNLEA_CLIENT_STATUS_OK
        })
    })
}

/// 撤销关闭请求。
#[unsafe(no_mangle)]
pub extern "C" fn mornlea_client_window_cancel_close(abi_version: u32, handle: u64) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    catch(|| {
        with_window(handle, |window| {
            window.cancel_close();
            MORNLEA_CLIENT_STATUS_OK
        })
    })
}

/// 写出 NSWindow 指针供 gfx 创建 Metal surface;失败不触碰输出。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_client_window_ns_window(
    abi_version: u32,
    handle: u64,
    out_ns_window: *mut usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if out_ns_window.is_null() {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_window(handle, |window| match window.ns_window() {
            Some(pointer) => {
                // SAFETY: out_ns_window 已判非空,只在完整成功后写一次。
                unsafe { out_ns_window.write(pointer) };
                MORNLEA_CLIENT_STATUS_OK
            }
            None => MORNLEA_CLIENT_STATUS_WINDOW,
        })
    })
}

/// 下行菜单状态推送(client ABI v12 引入、v14 保留):把 Go 组装的 UI 状态 JSON 转发给
/// 挂在本窗口上的 WebView(`window.mornlea.onState` 求值)。首次调用惰性
/// 挂载 WebView;从未调用的进程(基准/capture)不创建任何 WebView,零参与。
///
/// 入口校验(ABI 版本、`json` 非空)先于句柄查找;JSON 内容合法性
/// (UTF-8、可解析、含 `phase` 字段)由窗口层校验,违约返回
/// `INVALID_ARGUMENT`。推送是幂等的:与上次相同的状态不产生新的 JS 求值。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_client_ui_push_state(
    abi_version: u32,
    handle: u64,
    json: *const u8,
    json_len: usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if json.is_null() || json_len == 0 {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        // SAFETY: json 非空,调用方保证 json_len 字节可读。
        let bytes = unsafe { std::slice::from_raw_parts(json, json_len) };
        with_window(handle, |window| {
            if window.push_ui_state(bytes) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
            }
        })
    })
}

/// 窗口合成捕获(client ABI v13):抓取窗口完整合成画面(世界 + wgpu HUD +
/// WKWebView 菜单层),输出自上而下、无行 padding 的 BGRA8 原始字节,
/// 长度恰为 `width×height×4`。
///
/// 线程约束:必须在窗口 poll 线程调用(与全部既有窗口出口一致,窗口句柄
/// 表是 thread-local 的),由 Go 帧循环串行化保证。
///
/// 两段式容量协议:
/// - `out_capacity` 不足时返回 `MORNLEA_CLIENT_STATUS_CAPTURE_OVERFLOW`,
///   `*out_required` 回填所需字节数,`*out_width`/`*out_height` 回填合成图
///   尺寸,输出缓冲保持调用前内容;以足量缓冲重试即得完整像素;
/// - 成功时三个出参同样回填,便于调用方核对;
/// - 捕获不可用(窗口号取不到、系统返回空图、位图上下文创建失败等运行期
///   预期条件)返回 `MORNLEA_CLIENT_STATUS_CAPTURE_UNAVAILABLE`,出参与输出
///   缓冲均保持调用前内容。
///
/// `out_pixels` 允许为 NULL 仅当 `out_capacity` 为 0(零容量查询形态);
/// 捕获在查询形态下仍会真实执行。出参指针为空、空指针配非零容量等违约
/// 返回 `INVALID_ARGUMENT`;校验顺序镜像 `mornlea_client_render_readback`
/// (ABI 版本 → 出参指针 → 句柄 → 容量语义),校验失败不触碰任何调用方
/// 对象,panic 经 `catch_unwind` 拦截为 `PANIC`,不跨 FFI 边界。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_client_window_capture(
    abi_version: u32,
    handle: u64,
    out_pixels: *mut u8,
    out_capacity: u64,
    out_required: *mut u64,
    out_width: *mut u32,
    out_height: *mut u32,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if out_required.is_null()
        || out_width.is_null()
        || out_height.is_null()
        || (out_pixels.is_null() && out_capacity != 0)
    {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_window(handle, |window| {
            let number = match window.window_number() {
                Some(number) => number,
                None => return MORNLEA_CLIENT_STATUS_CAPTURE_UNAVAILABLE,
            };
            let frame = match crate::capture::capture_window(number) {
                Ok(frame) => frame,
                Err(_) => return MORNLEA_CLIENT_STATUS_CAPTURE_UNAVAILABLE,
            };
            let required = frame.pixels.len() as u64;
            // 成功与溢出都回填尺寸与所需字节数;UNAVAILABLE 之前的失败路径
            // 不经过这里,出参保持调用前内容。
            // SAFETY: 三个出参指针已在入口判非空。
            unsafe {
                out_required.write(required);
                out_width.write(frame.width);
                out_height.write(frame.height);
            }
            if out_capacity < required {
                return MORNLEA_CLIENT_STATUS_CAPTURE_OVERFLOW;
            }
            // SAFETY: 走到这里 out_pixels 必非空(空指针只允许零容量,而
            // 非空合成图 required > 0 必然溢出),且容量充足,调用方保证
            // 可写 required 字节。
            unsafe {
                std::ptr::copy_nonoverlapping(frame.pixels.as_ptr(), out_pixels, required as usize);
            }
            MORNLEA_CLIENT_STATUS_OK
        })
    })
}

#[cfg(test)]
#[path = "ffi/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "ffi/capture_ffi_tests.rs"]
mod capture_ffi_tests;

#[cfg(test)]
#[path = "ffi/atlas_ffi_tests.rs"]
mod atlas_ffi_tests;
#[cfg(test)]
#[path = "ffi/camera_viewproj_ffi_tests.rs"]
mod camera_viewproj_ffi_tests;
#[cfg(test)]
#[path = "ffi/frame_v2_tests.rs"]
mod frame_v2_tests;
#[cfg(test)]
#[path = "ffi/lod_ffi_tests.rs"]
mod lod_ffi_tests;
#[cfg(test)]
#[path = "ffi/projectile_ffi_tests.rs"]
mod projectile_ffi_tests;
#[cfg(test)]
#[path = "ffi/render/ffi_tests.rs"]
mod render_ffi_tests;
#[cfg(test)]
#[path = "ffi/ui_ffi_tests.rs"]
mod ui_ffi_tests;
#[cfg(test)]
#[path = "ffi/viewmodel_ffi_tests.rs"]
mod viewmodel_ffi_tests;
#[cfg(test)]
#[path = "ffi/weather_ffi_tests.rs"]
mod weather_ffi_tests;

#[path = "ffi/camera.rs"]
mod camera_ffi;
#[cfg(test)]
use camera_ffi::*;

#[path = "ffi/render.rs"]
mod render_ffi;
#[cfg(test)]
use render_ffi::*;
