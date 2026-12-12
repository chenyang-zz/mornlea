use super::*;

// ---- render 入口族(client ABI v2)----

use crate::render::{
    BENCHMARK_BATCH_MAX_REPETITIONS, FrameInput, FrameResult, OffscreenRenderer, RenderCreateError,
    weather,
};

/// 本机无可用 GPU 适配器;调用方(测试)应据此跳过而非失败。
pub const MORNLEA_CLIENT_STATUS_ADAPTER: u32 = 5;
/// 渲染资源容量不足(face 池或 origin 槽位耗尽)。
pub const MORNLEA_CLIENT_STATUS_CAPACITY: u32 = 6;
/// 窗口 surface 本帧不可用(遮挡/过期),调用方跳帧后重试。
pub const MORNLEA_CLIENT_STATUS_SKIPPED: u32 = 7;

/// render_frame 输入的固定头部字节数;其后是 visible_count×12 的 section 列表。
pub(super) const FRAME_HEADER_BYTES: usize = 192;
/// MRW1 单批输入的最大字节数。
pub(super) const RENDER_WORLD_MAX_BATCH_BYTES: usize = 4 * 1024 * 1024;

/// 全局渲染器表:与窗口不同,wgpu 对象 Send+Sync,渲染器不受 winit 的
/// 主线程约束;Go 调用方 goroutine 会在 OS 线程间迁移,thread-local 会把
/// 合法句柄误判为失效,因此这里用进程级 Mutex 表。
pub(super) static RENDERERS: std::sync::Mutex<Option<HashMap<u64, OffscreenRenderer>>> =
    std::sync::Mutex::new(None);
/// 渲染器句柄计数;独立于窗口句柄空间,0 保留为无效。
pub(super) static NEXT_RENDER_HANDLE: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);

pub(super) fn with_renderer(
    handle: u64,
    operation: impl FnOnce(&mut OffscreenRenderer) -> u32,
) -> u32 {
    let mut guard = RENDERERS.lock().expect("渲染器表锁中毒");
    match guard.get_or_insert_with(HashMap::new).get_mut(&handle) {
        Some(renderer) => operation(renderer),
        None => MORNLEA_CLIENT_STATUS_WINDOW,
    }
}

pub(super) fn frame_result_status(result: FrameResult) -> u32 {
    match result {
        FrameResult::Rendered => MORNLEA_CLIENT_STATUS_OK,
        FrameResult::Skipped => MORNLEA_CLIENT_STATUS_SKIPPED,
        FrameResult::Invalid => MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT,
        FrameResult::Capacity => MORNLEA_CLIENT_STATUS_CAPACITY,
    }
}

#[path = "render/frame.rs"]
mod frame;
#[path = "render/resources.rs"]
mod resources;
#[path = "render/sections.rs"]
mod sections;

#[cfg(test)]
pub(super) use frame::*;
#[cfg(test)]
pub(super) use resources::*;
#[cfg(test)]
pub(super) use sections::*;
