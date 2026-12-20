use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

type Graph = BTreeMap<String, BTreeSet<String>>;

fn production_graph(metadata: &Value) -> Graph {
    metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|package| {
            let name = package["name"].as_str().unwrap();
            let edges = package["dependencies"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|dep| dep["kind"] != "dev")
                .map(|dep| dep["name"].as_str().unwrap().to_owned())
                .collect();
            (name.to_owned(), edges)
        })
        .collect()
}

fn workspace() -> &'static Graph {
    static GRAPH: OnceLock<Graph> = OnceLock::new();
    GRAPH.get_or_init(|| {
        let result = Command::new(env!("CARGO"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args([
                "metadata",
                "--format-version=1",
                "--no-deps",
                "--offline",
                "--locked",
            ])
            .output()
            .expect("read Cargo workspace");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let metadata: Value = serde_json::from_slice(&result.stdout).expect("Cargo metadata");
        for package in metadata["packages"].as_array().unwrap() {
            let name = package["name"].as_str().unwrap();
            let manifest = Path::new(package["manifest_path"].as_str().unwrap());
            assert!(
                manifest.ends_with(Path::new("crates").join(name).join("Cargo.toml")),
                "{name} has a mismatched crate directory: {manifest:?}"
            );
            for target in package["targets"].as_array().unwrap() {
                let source = Path::new(target["src_path"].as_str().unwrap());
                if source.ends_with("src/lib.rs") {
                    assert_eq!(
                        target["name"], name,
                        "{name} must use its package name for imports"
                    );
                }
            }
        }
        production_graph(&metadata)
    })
}

pub fn check(name: &str) {
    let allowed: &[&str] = match name {
        "domain" => &[],
        "engine" => &["sha2"],
        "protocol" | "storage" => &["domain", "zstd"],
        "world" => &["domain", "engine"],
        "client" => &["domain", "engine", "world", "protocol"],
        "server" => &[
            "domain",
            "engine",
            "protocol",
            "storage",
            "world",
            "getrandom",
            "serde",
            "serde_json",
            "libc",
            "windows-sys",
        ],
        "godot" => &[
            "client",
            "domain",
            "protocol",
            "godot",
            "block2",
            "objc2-app-kit",
            "objc2-core-foundation",
            "objc2-core-graphics",
            "objc2-core-video",
            "objc2-foundation",
        ],
        "client_legacy" => &[
            "block2",
            "objc2",
            "objc2-foundation",
            "objc2-web-kit",
            "pollster",
            "raw-window-handle",
            "serde_json",
            "wgpu",
            "winit",
        ],
        _ => panic!("unclassified Rust workspace member {name}"),
    };
    let actual = &workspace()[name];
    for dep in actual {
        assert!(
            allowed.contains(&dep.as_str()),
            "{name} cannot depend on {dep} in production"
        );
    }
    if matches!(name, "server" | "client") {
        assert!(actual.contains("world"), "{name} must share world rules");
    }
    if matches!(name, "storage" | "protocol" | "world") {
        assert_eq!(actual.len(), allowed.len(), "{name} requires {allowed:?}");
    }
}

#[test]
fn workspace_respects_runtime_boundaries() {
    for name in workspace().keys() {
        check(name);
    }
}

#[test]
fn production_edges_use_real_names_and_exclude_only_dev_dependencies() {
    let graph = production_graph(&serde_json::json!({"packages": [{
        "name":"godot", "dependencies":[
            {"name":"engine","rename":"math","kind":"build","target":"cfg(windows)"},
            {"name":"storage","optional":true,"kind":null},
            {"name":"server","kind":"dev"}
        ]
    }]}));
    assert_eq!(
        graph["godot"],
        BTreeSet::from(["engine".into(), "storage".into()])
    );
}
