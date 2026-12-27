//! Godot GDExtension adapter, host orchestration, and presentation feature nodes.
//!
//! Owns Godot resource lifetimes and copies checked semantic values from `client` into Godot.
//! Keep `server` and `storage` dependencies confined to tests and examples.
//!
//! # Invariants
//! - `bridge` registers Godot entry points and owns Variant conversion, terrain attachment, and
//!   panic containment, enforcing depth, record, and byte budgets before allocating nested values
//!   and validating complete frames before replacing the last owned copy.
//! - `rust_core` owns `CoreArena` tokens (slot + generation) and retires a slot only after
//!   endpoint close succeeds, preserving the token for retry on failure.
//! - `feature_negotiation` checks explicit producer capabilities; native qualification probes in
//!   `qualification` stay behind the `runtime-qualification` feature.
//! - `terrain_bridge`, `terrain_resources`, and `mesh_worker` own preparation handoff, bounded
//!   Godot resources, and worker retirement; server authority, prediction, and CPU preparation
//!   policy stay in their owning crates.

extern crate godot_api as godot;

mod abi;
mod bridge;
mod feature_negotiation;
mod features;
mod frame_pacing;
mod host;
mod hud;
mod lifecycle;
mod mesh_worker;
mod quad_decode;
#[cfg(feature = "runtime-qualification")]
mod qualification;
mod rust_core;
mod terrain_bridge;
mod terrain_budget;
mod terrain_resources;

use godot::prelude::*;

use crate::lifecycle::{deinitialize_godot_stage, initialize_godot_stage};

pub const GODOT_API_MAJOR: u8 = 4;
pub const GODOT_API_MINOR: u8 = 7;
pub const GODOT_RUST_VERSION: &str = "0.5.5";

struct MornleaGodotExtension;

#[gdextension]
unsafe impl ExtensionLibrary for MornleaGodotExtension {
    fn min_level() -> InitLevel {
        InitLevel::Scene
    }

    fn on_stage_init(stage: InitStage) {
        match initialize_godot_stage(stage) {
            Ok(Some(stage)) => godot_print!("[mornlea-lifecycle] rust-init={}", stage.label()),
            Ok(None) => {}
            Err(error) => godot_error!("mornlea_godot initialization failed: {error}"),
        }
    }

    fn on_stage_deinit(stage: InitStage) {
        match deinitialize_godot_stage(stage) {
            Ok(Some(stage)) => godot_print!("[mornlea-lifecycle] rust-deinit={}", stage.label()),
            Ok(None) => {}
            Err(error) => godot_error!("mornlea_godot deinitialization failed: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{
        GODOT_API_MAJOR, GODOT_API_MINOR, GODOT_RUST_VERSION,
        bridge::{BRIDGE_CLASS_NAME, IDENTITY_METHODS, RUST_FACADE_METHODS},
        lifecycle::{BoundaryFailure, Lifecycle, Stage, catch_boundary, supports_godot_api},
    };

    const PINNED_UNSAFE_SOURCES: [&str; 1] = ["frame_pacing/macos.rs"];

    fn rust_sources_under(directory: &Path, sink: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(directory).expect("read the source directory") {
            let path = entry.expect("source directory entry").path();
            if path.is_dir() {
                rust_sources_under(&path, sink);
                continue;
            }
            if path.extension().is_some_and(|extension| extension == "rs") {
                sink.push(path);
            }
        }
    }

    fn strip_comments_and_string_bodies(source: &str) -> String {
        let characters: Vec<char> = source.chars().collect();
        let mut output = String::with_capacity(source.len());
        let mut index = 0;
        let mut in_string = false;
        let mut in_line_comment = false;
        let mut in_block_comment = false;
        while index < characters.len() {
            let character = characters[index];
            index += 1;
            if in_line_comment {
                if character == '\n' {
                    in_line_comment = false;
                    output.push('\n');
                } else {
                    output.push(' ');
                }
            } else if in_block_comment {
                if character == '*' && characters.get(index) == Some(&'/') {
                    index += 1;
                    in_block_comment = false;
                    output.push_str("  ");
                } else if character == '\n' {
                    output.push('\n');
                } else {
                    output.push(' ');
                }
            } else if in_string {
                output.push(' ');
                if character == '\\' {
                    if index < characters.len() {
                        index += 1;
                        output.push(' ');
                    }
                } else if character == '"' {
                    in_string = false;
                }
            } else if character == 'r' {
                let mut probe = index;
                while characters.get(probe) == Some(&'#') {
                    probe += 1;
                }
                assert!(
                    characters.get(probe) != Some(&'"'),
                    "raw string literals need scanner support"
                );
                output.push(character);
            } else {
                match character {
                    '/' => {
                        if characters.get(index) == Some(&'/') {
                            index += 1;
                            in_line_comment = true;
                            output.push_str("  ");
                        } else if characters.get(index) == Some(&'*') {
                            index += 1;
                            in_block_comment = true;
                            output.push_str("  ");
                        } else {
                            output.push(character);
                        }
                    }
                    '"' => {
                        in_string = true;
                        output.push(' ');
                    }
                    '\'' => {
                        let escaped = characters.get(index) == Some(&'\\');
                        let end = index + 1 + usize::from(escaped);
                        if characters.get(end) == Some(&'\'') {
                            output.extend(std::iter::repeat_n(' ', end - index + 2));
                            index = end + 1;
                        } else {
                            assert!(!escaped, "unsupported escape in character literal");
                            output.push(character);
                        }
                    }
                    _ => output.push(character),
                }
            }
        }
        output
    }

    #[test]
    fn dependency_identity_matches_pinned_versions() {
        assert_eq!((GODOT_API_MAJOR, GODOT_API_MINOR), (4, 7));
        assert_eq!(GODOT_RUST_VERSION, "0.5.5");
    }

    #[test]
    fn lifecycle_registration_is_identity_only() {
        assert_eq!(BRIDGE_CLASS_NAME, "MornleaClientBridge");
        assert_eq!(
            IDENTITY_METHODS,
            [
                "godot_api_major",
                "godot_api_minor",
                "godot_rust_version",
                "lifecycle_stage",
                "supports_godot_api",
            ]
        );
    }

    #[test]
    fn rust_facade_pins_the_eight_method_table() {
        assert_eq!(
            RUST_FACADE_METHODS,
            [
                "open_core",
                "connect_core",
                "submit_typed_input",
                "step",
                "pull_typed_frame",
                "family_table",
                "reset",
                "close",
            ]
        );
    }

    #[test]
    fn unsafe_is_confined_to_allowed_sources() {
        let source_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut sources = Vec::new();
        rust_sources_under(&source_dir, &mut sources);
        sources.sort();
        assert!(
            sources
                .iter()
                .any(|path| path.file_name().is_some_and(|name| name == "lib.rs")),
            "lib.rs is missing from the scan"
        );
        for allowed in PINNED_UNSAFE_SOURCES {
            assert!(
                sources
                    .iter()
                    .any(|path| path.strip_prefix(&source_dir).ok() == Some(Path::new(allowed))),
                "pinned unsafe source {allowed} is missing from the scan"
            );
        }
        for path in &sources {
            let relative = path
                .strip_prefix(&source_dir)
                .expect("source stays below the crate source directory");
            if PINNED_UNSAFE_SOURCES
                .iter()
                .any(|allowed| relative == Path::new(allowed))
            {
                continue;
            }
            let source = fs::read_to_string(path).expect("read the source file");
            let stripped = strip_comments_and_string_bodies(&source);
            for (index, line) in stripped.lines().enumerate() {
                if !line
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|token| token == "unsafe")
                {
                    continue;
                }
                let allowed = relative == Path::new("lib.rs")
                    && line.trim() == "unsafe impl ExtensionLibrary for MornleaGodotExtension {";
                assert!(
                    allowed,
                    "unsafe code outside allowed modules: {} line {}: {}",
                    relative.display(),
                    index + 1,
                    line.trim()
                );
            }
        }
    }

    #[test]
    fn lifecycle_rejects_wrong_versions_and_stage_order() {
        assert!(supports_godot_api(4, 7));
        assert!(!supports_godot_api(4, 6));
        assert!(!supports_godot_api(5, 0));

        let mut lifecycle = Lifecycle::default();
        assert!(lifecycle.initialize(Stage::MainLoop).is_err());
        lifecycle.initialize(Stage::Scene).unwrap();
        lifecycle.initialize(Stage::MainLoop).unwrap();
        assert!(lifecycle.initialize(Stage::MainLoop).is_err());
        assert!(lifecycle.deinitialize(Stage::Scene).is_err());
        lifecycle.deinitialize(Stage::MainLoop).unwrap();
        lifecycle.deinitialize(Stage::Scene).unwrap();
        assert_eq!(lifecycle.stage(), None);
    }

    #[test]
    fn lifecycle_repeats_one_hundred_clean_cycles() {
        let mut lifecycle = Lifecycle::default();
        for _ in 0..100 {
            lifecycle.initialize(Stage::Scene).unwrap();
            lifecycle.initialize(Stage::Editor).unwrap();
            lifecycle.initialize(Stage::MainLoop).unwrap();
            lifecycle.deinitialize(Stage::MainLoop).unwrap();
            lifecycle.deinitialize(Stage::Editor).unwrap();
            lifecycle.deinitialize(Stage::Scene).unwrap();
        }
        assert_eq!(lifecycle.stage(), None);
    }

    #[test]
    fn lifecycle_converts_rust_panics_to_boundary_failures() {
        let failure = catch_boundary(|| -> () { panic!("lifecycle probe") }).unwrap_err();
        assert_eq!(failure, BoundaryFailure::Panic);
    }
}
