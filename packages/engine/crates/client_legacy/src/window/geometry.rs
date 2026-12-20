use winit::dpi::{LogicalSize, PhysicalSize};
use winit::window::Window;

/// AppKit 不可用时的保守显示器边距系数。正常 Darwin 路径读取当前 NSWindow
/// 所在 `NSScreen.visibleFrame`；只有句柄、screen 或返回值无效时才退回此值。
pub(super) const DISPLAY_CLAMP_RATIO: f64 = 0.9;

/// AppKit 不可用且 winit 也没有 monitor 时采用的有界 content fallback。
pub(super) const FALLBACK_CONTENT_SIZE: LogicalSize<u32> = LogicalSize::new(640, 360);

/// monitor fallback 无法查询真实标题栏高度，保守预留 64 point；宽度 chrome
/// 通常为零，保留为常量便于纯函数明确职责。
pub(super) const FALLBACK_CHROME_HEIGHT: f64 = 64.0;

/// AppKit 逻辑 point 坐标系中的矩形。与 `NSRect` 分离后，负 origin、位置约束
/// 与 chrome 扣减均可在无窗口单元测试里验证。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LogicalRect {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) width: f64,
    pub(super) height: f64,
}

impl LogicalRect {
    pub(super) const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub(super) fn valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 1.0
            && self.height >= 1.0
    }
}

/// 创建与运行期共用的窗口调整入口。正常路径把 content 请求转换为 AppKit
/// outer frame 并重定位；Cocoa 查询失败才回退到 winit 尺寸请求。
pub(super) fn apply_content_size_to_work_area(window: &Window, requested: LogicalSize<u32>) {
    if apply_appkit_content_frame(window, requested) {
        return;
    }
    let fallback = fallback_content_size(
        requested,
        window.current_monitor().map(|monitor| monitor.size()),
        window.scale_factor(),
    );
    let _ = window.request_inner_size(fallback.to_physical::<u32>(window.scale_factor()));
}

/// 读取当前 NSWindow、NSScreen visibleFrame、outer frame 与当前 style 对应的
/// chrome，把 content 等比缩入可用区域，再经 AppKit 位置约束设置 outer frame。
///
/// SAFETY：raw-window-handle 的 NSView 与由它借出的 NSWindow/NSScreen 只在活动
/// winit 窗口生命周期、本次调用栈内使用；`ClientWindow` 的 FFI thread-local
/// 约束保证这些消息在创建窗口的 OS 主线程发出。所有指针逐级判 nil，所有按值
/// `NSRect` 都验证有限性和正尺寸；失败立即进入有界 fallback，不持有 ObjC 借用。
pub(super) fn apply_appkit_content_frame(window: &Window, requested: LogicalSize<u32>) -> bool {
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let handle = handle.as_raw();
    let RawWindowHandle::AppKit(appkit) = handle else {
        return false;
    };
    let ns_view: *mut AnyObject = appkit.ns_view.as_ptr().cast();
    // SAFETY：见函数安全说明；NSView 来自当前活动 winit 窗口。
    let ns_window: *mut AnyObject = unsafe { objc2::msg_send![ns_view, window] };
    if ns_window.is_null() {
        return false;
    }
    // SAFETY：NSWindow 的 `screen` 是借用返回值，只在当前调用栈立即使用。
    let screen: *mut AnyObject = unsafe { objc2::msg_send![ns_window, screen] };
    if screen.is_null() {
        return false;
    }
    // SAFETY：以下 `NSRect` 按值返回 ABI 由与 objc2 0.6 同线的
    // objc2-foundation 0.3 描述，不借用 ObjC 内存。
    let visible: NSRect = unsafe { objc2::msg_send![screen, visibleFrame] };
    let current_outer: NSRect = unsafe { objc2::msg_send![ns_window, frame] };
    let visible = logical_rect_from_ns(visible);
    let current_outer = logical_rect_from_ns(current_outer);
    if !visible.valid() || !current_outer.valid() {
        return false;
    }

    // 显式读取 style mask 以锁定当前 NSWindow chrome 语境；实例方法
    // `frameRectForContentRect:` 会按该当前 style 计算标题栏/边框，而不是使用
    // 固定 magic 高度。
    let _style_mask: usize = unsafe { objc2::msg_send![ns_window, styleMask] };
    let requested_content = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(requested.width as f64, requested.height as f64),
    );
    // SAFETY：按值传入/返回 `NSRect`；receiver 是上方判 nil 的当前 NSWindow。
    let requested_outer: NSRect =
        unsafe { objc2::msg_send![ns_window, frameRectForContentRect: requested_content] };
    let chrome = LogicalSize::new(
        (requested_outer.size.width - requested.width as f64).max(0.0),
        (requested_outer.size.height - requested.height as f64).max(0.0),
    );
    if !chrome.width.is_finite() || !chrome.height.is_finite() {
        return false;
    }
    let fitted_content = fit_content_to_visible_frame(requested, visible, chrome);
    let fitted_content_rect = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(fitted_content.width as f64, fitted_content.height as f64),
    );
    // SAFETY：再次让当前 style 计算缩小后 content 的精确 outer 尺寸。
    let fitted_outer: NSRect =
        unsafe { objc2::msg_send![ns_window, frameRectForContentRect: fitted_content_rect] };
    if !fitted_outer.size.width.is_finite()
        || !fitted_outer.size.height.is_finite()
        || fitted_outer.size.width < 1.0
        || fitted_outer.size.height < 1.0
    {
        return false;
    }
    let desired = constrain_outer_frame(
        LogicalRect::new(
            current_outer.x,
            current_outer.y,
            fitted_outer.size.width,
            fitted_outer.size.height,
        ),
        visible,
    );
    let desired_ns = ns_rect_from_logical(desired);
    // SAFETY：AppKit 的约束方法使用同一个当前 NSScreen，处理多屏菜单栏、Dock
    // 与系统保留边缘。返回位置再过纯函数防御，避免异常系统值把窗口推出区域。
    let system_constrained: NSRect =
        unsafe { objc2::msg_send![ns_window, constrainFrameRect: desired_ns, toScreen: screen] };
    let system = logical_rect_from_ns(system_constrained);
    let final_frame = if system.valid() {
        constrain_outer_frame(
            LogicalRect::new(system.x, system.y, desired.width, desired.height),
            visible,
        )
    } else {
        desired
    };
    // SAFETY：`setFrame:display:` 同步设置当前窗口 outer frame，不转移所有权；
    // bool 由 objc2 按 Objective-C BOOL ABI 转换。此调用不请求聚焦窗口。
    let _: () = unsafe {
        objc2::msg_send![ns_window, setFrame: ns_rect_from_logical(final_frame), display: true]
    };
    true
}

pub(super) fn logical_rect_from_ns(rect: objc2_foundation::NSRect) -> LogicalRect {
    LogicalRect::new(
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    )
}

pub(super) fn ns_rect_from_logical(rect: LogicalRect) -> objc2_foundation::NSRect {
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    NSRect::new(
        NSPoint::new(rect.x, rect.y),
        NSSize::new(rect.width, rect.height),
    )
}

/// 从 visibleFrame 扣除当前 style 的 chrome 后钳制 content；计算只处理逻辑
/// point，不接触 scale factor，因此 Retina 物理像素职责不会混入这里。
pub(super) fn fit_content_to_visible_frame(
    requested: LogicalSize<u32>,
    visible: LogicalRect,
    chrome: LogicalSize<f64>,
) -> LogicalSize<u32> {
    if !visible.valid()
        || !chrome.width.is_finite()
        || !chrome.height.is_finite()
        || chrome.width < 0.0
        || chrome.height < 0.0
    {
        return requested;
    }
    let available_width = (visible.width - chrome.width).floor();
    let available_height = (visible.height - chrome.height).floor();
    if available_width < 1.0 || available_height < 1.0 {
        return requested;
    }
    clamp_logical_to_work_area(
        requested,
        LogicalSize::new(
            available_width.min(u32::MAX as f64) as u32,
            available_height.min(u32::MAX as f64) as u32,
        ),
    )
}

/// 只移动 outer frame 使四边落入 visibleFrame，不改变尺寸。origin 可为负，
/// 因而多屏排列在主屏左侧或下方时仍使用真实 NSScreen 坐标。
pub(super) fn constrain_outer_frame(outer: LogicalRect, visible: LogicalRect) -> LogicalRect {
    if !outer.valid()
        || !visible.valid()
        || outer.width > visible.width
        || outer.height > visible.height
    {
        return outer;
    }
    LogicalRect::new(
        outer
            .x
            .clamp(visible.x, visible.x + visible.width - outer.width),
        outer
            .y
            .clamp(visible.y, visible.y + visible.height - outer.height),
        outer.width,
        outer.height,
    )
}

/// 在 AppKit 查询失败时，把物理 monitor 尺寸除以 scale factor 后再保守收进
/// 90%。返回单位始终是逻辑 point，Retina 2x 不会误把像素当 point。
pub(super) fn fallback_work_area_points(
    monitor: PhysicalSize<u32>,
    scale_factor: f64,
) -> LogicalSize<u32> {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let logical: LogicalSize<f64> = monitor.to_logical(scale);
    LogicalSize::new(
        (logical.width * DISPLAY_CLAMP_RATIO).round().max(1.0) as u32,
        (logical.height * DISPLAY_CLAMP_RATIO).round().max(1.0) as u32,
    )
}

/// AppKit 失败时的纯 fallback：有 monitor 时从物理像素除 scale 得到 point，
/// 再保守扣除 chrome；无 monitor 时钳到 640×360。两条路径都保持请求比例且
/// 只缩不放大，不会完全跳过限制。
pub(super) fn fallback_content_size(
    requested: LogicalSize<u32>,
    monitor: Option<PhysicalSize<u32>>,
    scale_factor: f64,
) -> LogicalSize<u32> {
    let Some(monitor) = monitor else {
        return clamp_logical_to_work_area(requested, FALLBACK_CONTENT_SIZE);
    };
    let work = fallback_work_area_points(monitor, scale_factor);
    fit_content_to_visible_frame(
        requested,
        LogicalRect::new(0.0, 0.0, work.width as f64, work.height as f64),
        LogicalSize::new(0.0, FALLBACK_CHROME_HEIGHT),
    )
}

/// 把请求的逻辑 point 尺寸钳制到给定上限内:两轴取最小缩放比、保持宽高比,不
/// 超过上限时原样返回(绝不放大)。上限为 0 时返回原尺寸——窗口宁可照常
/// 创建,也不把尺寸吞成 0。
pub(super) fn clamp_logical_to_work_area(
    requested: LogicalSize<u32>,
    work: LogicalSize<u32>,
) -> LogicalSize<u32> {
    if requested.width == 0 || requested.height == 0 || work.width == 0 || work.height == 0 {
        return requested;
    }
    if requested.width <= work.width && requested.height <= work.height {
        return requested;
    }
    // 以最简宽高比的整数倍缩小，避免两个轴分别 round 后产生一像素的比例
    // 漂移。交互窗口的三个预设请求均为 16:9，因此运行期与创建期都保持精确比例。
    let divisor = greatest_common_divisor(requested.width, requested.height);
    let unit_width = requested.width / divisor;
    let unit_height = requested.height / divisor;
    let units = (work.width / unit_width)
        .min(work.height / unit_height)
        .min(divisor);
    if units == 0 {
        return requested;
    }
    LogicalSize::new(unit_width * units, unit_height * units)
}

pub(super) fn greatest_common_divisor(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}
