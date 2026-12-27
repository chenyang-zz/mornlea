//! Headless GDExtension probe for validating texture-pack composition over the bundled base atlas.

use std::path::Path;

use godot::prelude::*;

use super::state::probe_pack;

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
struct MornleaTexturePackProbe {
    #[base]
    base: Base<RefCounted>,
}

#[godot_api]
impl MornleaTexturePackProbe {
    #[func]
    fn probe_pack(&self, dir: GString) -> VarDictionary {
        let mut dict = VarDictionary::new();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let text = dir.to_string();
            probe_pack(Path::new(&text))
        }));
        match outcome {
            Ok(result) => {
                dict.set("ok", result.ok);
                dict.set("error", &GString::from(result.error.as_str()));
                dict.set("equal_to_base", result.equal_to_base);
                dict.set("layers", result.layers as i64);
            }
            Err(_) => {
                dict.set("ok", false);
                dict.set("error", "texture pack probe panicked");
                dict.set("equal_to_base", false);
                dict.set("layers", 0_i64);
            }
        }
        dict
    }
}
