use godot::prelude::*;

#[cfg(any(target_os = "macos", test))]
use godot::classes::display_server::VSyncMode;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", test))]
mod schedule;

#[cfg(any(target_os = "macos", test))]
fn allows_software_pacing(vsync_mode: VSyncMode) -> bool {
    // A synchronized swap can already wait for refresh. Sleeping again
    // after the swap takes time away from rendering the next frame.
    vsync_mode == VSyncMode::DISABLED
}

#[derive(GodotClass)]
#[class(base=Node, init)]
struct MornleaFramePacer {
    #[cfg(target_os = "macos")]
    callback: Option<Callable>,
    base: Base<Node>,
}

#[cfg(target_os = "macos")]
#[godot_api]
impl INode for MornleaFramePacer {
    fn enter_tree(&mut self) {
        use godot::classes::{DisplayServer, Engine, RenderingServer};

        let engine = Engine::singleton();
        if engine.is_editor_hint()
            || engine.is_embedded_in_editor()
            || DisplayServer::singleton().get_name() != "macOS"
            || std::env::var_os("MORNLEA_GODOT_BENCHMARK_OUTPUT").is_some()
            || std::env::args_os()
                .take_while(|arg| arg != "--")
                .any(|arg| {
                    matches!(
                        arg.to_str(),
                        Some(
                            "--fixed-fps"
                                | "--frame-delay"
                                | "--benchmark"
                                | "--benchmark-file"
                                | "--write-movie"
                        )
                    )
                })
        {
            return;
        }

        let mut active = None;
        let callback = self.to_gd().linked_callable("pace_frame", move |_| {
            let Some(display) = macos::internal_panel() else {
                active = None;
                return;
            };
            let panel = active.get_or_insert_with(|| macos::Panel::new(display));
            panel.after_draw();
        });
        if RenderingServer::singleton().connect("frame_post_draw", &callback)
            == godot::global::Error::OK
        {
            self.callback = Some(callback);
        }
    }

    fn exit_tree(&mut self) {
        if let Some(callback) = self.callback.take() {
            godot::classes::RenderingServer::singleton().disconnect("frame_post_draw", &callback);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schedule::{PERIOD_US, Schedule};

    #[test]
    fn blocking_vsync_presents_every_refresh_with_twelve_ms_frames() {
        let mut schedule = Schedule::default();
        let mut wake = PERIOD_US;
        for frame in 2..=8 {
            let swap = wake + 12_000;
            // A blocking swap returns at the first refresh after rendering.
            let presented = ((swap + PERIOD_US - 1) / PERIOD_US) * PERIOD_US;
            assert_eq!(
                presented,
                frame * PERIOD_US,
                "frame {frame} missed a refresh"
            );

            wake = presented;
            if allows_software_pacing(VSyncMode::ENABLED) {
                schedule.after_draw(presented, Some(presented + PERIOD_US), |delay| {
                    wake += i64::from(delay);
                    wake
                });
            }
        }
    }

    #[test]
    fn software_pacing_requires_vsync_disabled() {
        assert!(allows_software_pacing(VSyncMode::DISABLED));
        assert!(!allows_software_pacing(VSyncMode::ADAPTIVE));
        assert!(!allows_software_pacing(VSyncMode::MAILBOX));
    }
}
