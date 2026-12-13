use godot::prelude::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", test))]
mod schedule;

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
