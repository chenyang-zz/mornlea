use std::ptr::NonNull;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use block2::RcBlock;
use godot::classes::{DisplayServer, Engine, Os, display_server::HandleType};
use godot::prelude::*;
use objc2_app_kit::NSWindow;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGDisplayCopyDisplayMode, CGDisplayIsBuiltin, CGDisplayMode};
use objc2_core_video::{
    CVDisplayLink, CVGetCurrentHostTime, CVGetHostClockFrequency, CVTimeStamp, CVTimeStampFlags,
};
use objc2_foundation::{MainThreadMarker, NSNumber, ns_string};

use super::{
    allows_software_pacing,
    schedule::{PERIOD_US, Schedule},
};

pub(super) fn internal_panel() -> Option<u32> {
    let _main_thread = MainThreadMarker::new()?;
    if Engine::singleton().get_max_fps() != 0 || Os::singleton().is_in_low_processor_usage_mode() {
        return None;
    }
    let display_server = DisplayServer::singleton();
    if !allows_software_pacing(display_server.window_get_vsync_mode()) {
        return None;
    }
    let handle = display_server.window_get_native_handle(HandleType::WINDOW_HANDLE);
    // Godot's macOS main window owns this NSWindow throughout the synchronous
    // main-thread signal. Never cache the borrowed window across frames.
    let screen = unsafe { (handle as *const NSWindow).as_ref()? }.screen()?;
    let number = screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))?;
    let display = number.downcast_ref::<NSNumber>()?.unsignedIntValue();
    if !CGDisplayIsBuiltin(display) {
        return None;
    }
    let mode = CGDisplayCopyDisplayMode(display)?;
    (CGDisplayMode::refresh_rate(Some(&mode)).round() == 60.0).then_some(display)
}

pub(super) struct Panel {
    schedule: Schedule,
    link: Option<CFRetained<CVDisplayLink>>,
    target: Arc<AtomicU64>,
    us_per_tick: f64,
}

impl Panel {
    pub(super) fn new(display: u32) -> Self {
        let target = Arc::new(AtomicU64::new(0));
        Self {
            schedule: Schedule::default(),
            link: start_link(display, target.clone()),
            target,
            us_per_tick: 1_000_000.0 / CVGetHostClockFrequency(),
        }
    }

    pub(super) fn after_draw(&mut self) {
        let us_per_tick = self.us_per_tick;
        let now = || (CVGetCurrentHostTime() as f64 * us_per_tick) as i64;
        let refresh = (self.target.load(Ordering::Relaxed) as f64 * us_per_tick) as i64;
        let start = now();
        let target = refresh_target(
            start,
            refresh,
            DisplayServer::singleton().window_is_focused(),
        );
        let os = Os::singleton();
        self.schedule.after_draw(start, target, |delay| {
            os.delay_usec(delay);
            now()
        });
    }
}

// CoreVideo's callback runs independently of the main event loop, including
// while Godot sleeps.
#[allow(deprecated)]
fn start_link(display: u32, target: Arc<AtomicU64>) -> Option<CFRetained<CVDisplayLink>> {
    let mut raw = std::ptr::null_mut();
    // A successful Create returns one retained link in the out parameter.
    if unsafe { CVDisplayLink::create_with_cg_display(display, NonNull::from(&mut raw)) } != 0 {
        return None;
    }
    let link = unsafe { CFRetained::from_raw(NonNull::new(raw)?) };
    let handler = RcBlock::new(move |_, _, out: NonNull<CVTimeStamp>, _, _| {
        // CoreVideo lends a valid timestamp for the duration of this call.
        let stamp = unsafe { out.as_ref() };
        if stamp.flags & CVTimeStampFlags::HostTimeValid.0 != 0 {
            target.store(stamp.hostTime, Ordering::Relaxed);
        }
        0
    });
    // CoreVideo copies the block before returning.
    if unsafe { link.set_output_handler(RcBlock::as_ptr(&handler)) } != 0 || link.start() != 0 {
        return None;
    }
    Some(link)
}

impl Drop for Panel {
    #[allow(deprecated)]
    fn drop(&mut self) {
        if let Some(link) = &self.link {
            link.stop();
        }
    }
}

fn refresh_target(now: i64, tick: i64, focused: bool) -> Option<i64> {
    (focused && tick > 0 && now.abs_diff(tick) <= 2 * PERIOD_US as u64).then_some(tick)
}

#[test]
fn requires_a_fresh_tick_and_focus() {
    assert_eq!(refresh_target(100_000, 110_000, true), Some(110_000));
    assert_eq!(refresh_target(100_000, 110_000, false), None);
    assert_eq!(refresh_target(100_000, 60_000, true), None);
    assert_eq!(refresh_target(100_000, 140_000, true), None);
    assert_eq!(refresh_target(10_000, 0, true), None);
}
