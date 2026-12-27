use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::broken::broken_variant;
use super::compose::{DecodedPack, build_layer, compose, validate_alpha};
use super::slots::{
    AlphaRule, BASE_LAYER_COUNT, BROKEN_TOOL_PAIRS, BreakMaterial, LAYER_BYTES, LEVEL0_BYTES,
    SLOTS, ToolShape, uses_cutout_mip,
};
use super::source::{
    PACK_MANIFEST_LIMIT, PACK_TEXTURE_LIMIT, SelectionSaver, discover, discover_with_manifests,
    format_selection, load_selection, parse_selection, read_pack, save_selection,
};

const BASE_ATLAS: &[u8] = include_bytes!("../../../../godot/assets/generated/atlas.rgba8");

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "mornlea_texpack_{tag}_{}_{}",
        std::process::id(),
        nanos
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

struct TempCleanup(PathBuf);

impl Drop for TempCleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn solid_tile(r: u8, g: u8, b: u8, a: u8) -> [u8; LEVEL0_BYTES] {
    let mut tile = [0u8; LEVEL0_BYTES];
    for px in tile.chunks_exact_mut(4) {
        px.copy_from_slice(&[r, g, b, a]);
    }
    tile
}

fn slot_index(name: &str) -> usize {
    SLOTS
        .iter()
        .position(|s| s.name == name)
        .unwrap_or_else(|| panic!("missing slot {name}"))
}

#[test]
fn base_atlas_mips_match_every_layer() {
    assert_eq!(BASE_ATLAS.len(), BASE_LAYER_COUNT * LAYER_BYTES);
    for layer in 0..BASE_LAYER_COUNT {
        let offset = layer * LAYER_BYTES;
        let expected = &BASE_ATLAS[offset..offset + LAYER_BYTES];
        let mut level0 = [0u8; LEVEL0_BYTES];
        level0.copy_from_slice(&expected[..LEVEL0_BYTES]);
        let rebuilt = build_layer(&level0, uses_cutout_mip(layer as u16));
        assert_eq!(&rebuilt[..], expected, "mip mismatch on base layer {layer}");
    }
}

#[test]
fn broken_tool_derivation_matches_shipped_tool_layers() {
    for spec in BROKEN_TOOL_PAIRS {
        let intact_offset = usize::from(spec.intact_layer) * LAYER_BYTES;
        let broken_offset = usize::from(spec.broken_layer) * LAYER_BYTES;
        let mut intact_level0 = [0u8; LEVEL0_BYTES];
        intact_level0.copy_from_slice(&BASE_ATLAS[intact_offset..intact_offset + LEVEL0_BYTES]);
        let derived = broken_variant(&intact_level0, spec.shape, spec.material);
        let expected = &BASE_ATLAS[broken_offset..broken_offset + LEVEL0_BYTES];
        assert_eq!(
            &derived[..],
            expected,
            "broken derivation mismatch for {} -> {}",
            spec.intact_layer,
            spec.broken_layer
        );
        assert_ne!(
            &derived[..],
            &intact_level0[..],
            "broken tool must differ visibly from intact layer {}",
            spec.intact_layer
        );
        assert!(
            derived.chunks_exact(4).any(|px| px[3] > 0),
            "broken tool must remain non-empty for layer {}",
            spec.broken_layer
        );
    }
}

#[test]
fn broken_variant_tailors_each_shape_and_handles_edge_tiles() {
    let empty = [0u8; LEVEL0_BYTES];
    let solid = solid_tile(180, 140, 100, 255);
    let mut outputs = HashSet::new();

    for spec in BROKEN_TOOL_PAIRS {
        assert_eq!(broken_variant(&empty, spec.shape, spec.material), empty);
        let derived = broken_variant(&solid, spec.shape, spec.material);
        assert!(
            derived.chunks_exact(4).any(|px| px[3] > 0),
            "solid tile derivation must stay non-empty for {:?}/{:?}",
            spec.shape,
            spec.material
        );
        assert_ne!(derived, solid, "solid tile must be fractured");
        outputs.insert(derived);
    }

    // Distinct tool families and materials produce multiple distinct fracture profiles rather than
    // one uniform diagonal crop.
    assert!(
        outputs.len() >= 6,
        "expected distinct per-tool fracture silhouettes, got {}",
        outputs.len()
    );
}

#[test]
fn slot_table_is_unique_bounded_and_covers_pastelcraft() {
    let mut names = HashSet::new();
    let mut layers = HashSet::new();
    for slot in SLOTS {
        assert!(names.insert(slot.name), "duplicate slot name {}", slot.name);
        assert!(
            layers.insert(slot.layer),
            "duplicate slot layer {}",
            slot.layer
        );
        assert!(
            usize::from(slot.layer) < BASE_LAYER_COUNT,
            "slot {} layer {} out of bounds",
            slot.name,
            slot.layer
        );
    }
    let tex_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/packs/pastelcraft/textures");
    let mut count = 0usize;
    for entry in fs::read_dir(&tex_dir).expect("read pastelcraft textures") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("png") {
            let stem = path.file_stem().and_then(|s| s.to_str()).expect("stem");
            assert!(
                names.contains(stem),
                "pastelcraft file {stem}.png missing from SLOTS"
            );
            count += 1;
        }
    }
    assert!(
        count >= 56,
        "expected at least 56 pastelcraft PNGs, got {count}"
    );
}

#[test]
fn compose_enforces_priority_fallthrough_and_broken_derivation() {
    let stone_idx = slot_index("stone");
    let dirt_idx = slot_index("dirt");
    let pick_idx = slot_index("stone_pickaxe");
    let broken_pick_idx = slot_index("broken_stone_pickaxe");
    let iron_pick_idx = slot_index("iron_pickaxe");
    let broken_iron_pick_idx = slot_index("broken_iron_pickaxe");

    let high_pack = DecodedPack {
        name: "High".to_string(),
        textures: vec![
            (stone_idx, solid_tile(10, 20, 30, 255)),
            (broken_iron_pick_idx, solid_tile(99, 88, 77, 255)),
        ],
    };
    let low_pack = DecodedPack {
        name: "Low".to_string(),
        textures: vec![
            (stone_idx, solid_tile(1, 2, 3, 255)),
            (dirt_idx, solid_tile(40, 50, 60, 255)),
            (pick_idx, solid_tile(200, 100, 50, 255)),
            (iron_pick_idx, solid_tile(210, 110, 60, 255)),
        ],
    };

    let out = compose(BASE_ATLAS, &[high_pack, low_pack]).expect("compose");
    let stone_layer = usize::from(SLOTS[stone_idx].layer) * LAYER_BYTES;
    let dirt_layer = usize::from(SLOTS[dirt_idx].layer) * LAYER_BYTES;
    let grass_layer = usize::from(SLOTS[slot_index("grass_top")].layer) * LAYER_BYTES;
    let broken_pick_layer = usize::from(SLOTS[broken_pick_idx].layer) * LAYER_BYTES;
    let broken_iron_layer = usize::from(SLOTS[broken_iron_pick_idx].layer) * LAYER_BYTES;

    // Higher pack overrides lower pack for stone.
    assert_eq!(&out[stone_layer..stone_layer + 4], &[10, 20, 30, 255]);
    // Missing slot in high pack falls through to low pack.
    assert_eq!(&out[dirt_layer..dirt_layer + 4], &[40, 50, 60, 255]);
    // Slot missing in both falls through to base.
    assert_eq!(
        &out[grass_layer..grass_layer + LAYER_BYTES],
        &BASE_ATLAS[grass_layer..grass_layer + LAYER_BYTES]
    );
    // Derived broken tool replaces base when intact came from a pack and broken did not.
    let expected_broken = broken_variant(
        &solid_tile(200, 100, 50, 255),
        ToolShape::Pickaxe,
        BreakMaterial::Stone,
    );
    assert_eq!(
        &out[broken_pick_layer..broken_pick_layer + LEVEL0_BYTES],
        &expected_broken[..]
    );
    // Explicit broken PNG from a pack wins over derivation.
    assert_eq!(
        &out[broken_iron_layer..broken_iron_layer + 4],
        &[99, 88, 77, 255]
    );
}

#[test]
fn compose_rejects_invalid_alpha_with_pack_and_slot_names() {
    let cases = [
        ("stone", AlphaRule::Opaque, 128),
        ("leaves", AlphaRule::Cutout, 128),
    ];
    for (slot_name, rule, bad_alpha) in cases {
        let tile = solid_tile(10, 20, 30, bad_alpha);
        assert!(validate_alpha(&tile, rule).is_err());
        let pack = DecodedPack {
            name: "BadAlpha".to_string(),
            textures: vec![(slot_index(slot_name), tile)],
        };
        let err = compose(BASE_ATLAS, &[pack]).unwrap_err().to_string();
        assert!(err.contains("BadAlpha"), "missing pack name in: {err}");
        assert!(err.contains(slot_name), "missing slot name in: {err}");
    }
}

#[test]
fn source_discovers_sorted_packs_and_persists_selection() {
    let root = temp_dir("discover");
    let _guard = TempCleanup(root.clone());

    let p_b = root.join("zeta");
    let p_a = root.join("alpha");
    let p_ws = root.join(" My Pack ");
    let p_skip = root.join("no_manifest");
    fs::create_dir_all(&p_b).unwrap();
    fs::create_dir_all(&p_a).unwrap();
    fs::create_dir_all(&p_ws).unwrap();
    fs::create_dir_all(&p_skip).unwrap();
    fs::write(p_b.join("pack.json"), b"{\"format\":1,\"name\":\"Z\"}").unwrap();
    fs::write(p_a.join("pack.json"), b"{\"format\":1,\"name\":\"A\"}").unwrap();
    fs::write(
        p_ws.join("pack.json"),
        b"{\"format\":1,\"name\":\"Spaced\"}",
    )
    .unwrap();

    let found = discover(&root);
    let names: Vec<_> = found.iter().map(|d| d.dir_name.as_str()).collect();
    assert_eq!(names, vec![" My Pack ", "alpha", "zeta"]);

    // Leading/trailing spaces in real directory names survive persistence verbatim; blank and
    // traversal entries are still ignored.
    let raw_selection = "\nzeta\n   \n My Pack \n\nalpha\nzeta\n../escape\n";
    let parsed = parse_selection(raw_selection);
    assert_eq!(parsed, vec!["zeta", " My Pack ", "alpha"]);
    assert_eq!(format_selection(&parsed), "zeta\n My Pack \nalpha\n");

    save_selection(&root, &parsed).unwrap();
    assert_eq!(load_selection(&root), parsed);
    assert!(read_pack(&root.join(&parsed[1]), &parsed[1]).is_ok());
}

#[test]
fn discover_with_manifests_enforces_size_and_regular_file_bounds() {
    let root = temp_dir("catalog_bounds");
    let _guard = TempCleanup(root.clone());

    let ok_pack = root.join("ok");
    let huge_pack = root.join("huge");
    let dir_manifest = root.join("dir_manifest");
    fs::create_dir_all(&ok_pack).unwrap();
    fs::create_dir_all(&huge_pack).unwrap();
    fs::create_dir_all(dir_manifest.join("pack.json")).unwrap();
    fs::write(ok_pack.join("pack.json"), b"{\"format\":1,\"name\":\"Ok\"}").unwrap();
    fs::write(
        huge_pack.join("pack.json"),
        vec![b' '; PACK_MANIFEST_LIMIT + 1],
    )
    .unwrap();

    let scanned = discover_with_manifests(&root);
    assert_eq!(scanned.len(), 3);
    assert_eq!(scanned[0].dir_name, "dir_manifest");
    assert!(scanned[0].manifest_bytes.is_none());
    assert_eq!(scanned[1].dir_name, "huge");
    assert!(scanned[1].manifest_bytes.is_none());
    assert_eq!(scanned[2].dir_name, "ok");
    assert!(scanned[2].manifest_bytes.is_some());
}

#[test]
fn selection_saver_serializes_burst_writes_in_application_order() {
    let root = temp_dir("saver_order");
    let _guard = TempCleanup(root.clone());

    let errors = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let errors_clone = std::sync::Arc::clone(&errors);
    {
        let saver = SelectionSaver::spawn_with_error_handler(move |err| {
            errors_clone.lock().unwrap().push(err);
        });
        for i in 0..32 {
            let selection = vec![format!("pack_{i}")];
            assert!(saver.enqueue(root.clone(), selection));
        }
    } // Drop flushes and joins the single writer thread.

    assert!(errors.lock().unwrap().is_empty());
    assert_eq!(load_selection(&root), vec!["pack_31".to_string()]);
    assert!(!root.join("texture_packs.txt.tmp").exists());
}

#[test]
fn source_enforces_size_limits_regular_files_and_ignores_unknown_pngs() {
    let root = temp_dir("limits");
    let _guard = TempCleanup(root.clone());

    // Valid pack with an unknown texture file.
    let good = root.join("good");
    fs::create_dir_all(good.join("textures")).unwrap();
    fs::write(good.join("pack.json"), b"{\"format\":1,\"name\":\"Good\"}").unwrap();
    fs::write(good.join("textures/unknown_slot.png"), b"ignored").unwrap();
    fs::write(good.join("textures/stone.png"), b"fake-png").unwrap();
    let raw = read_pack(&good, "good").expect("read valid pack");
    assert_eq!(raw.textures.len(), 1);
    assert_eq!(SLOTS[raw.textures[0].0].name, "stone");

    // Oversized manifest rejected.
    let big_manifest = root.join("big_manifest");
    fs::create_dir_all(&big_manifest).unwrap();
    fs::write(
        big_manifest.join("pack.json"),
        vec![b' '; PACK_MANIFEST_LIMIT + 1],
    )
    .unwrap();
    assert!(read_pack(&big_manifest, "big_manifest").is_err());

    // Oversized known texture rejected.
    let big_tex = root.join("big_tex");
    fs::create_dir_all(big_tex.join("textures")).unwrap();
    fs::write(
        big_tex.join("pack.json"),
        b"{\"format\":1,\"name\":\"Big\"}",
    )
    .unwrap();
    fs::write(
        big_tex.join("textures/stone.png"),
        vec![0u8; PACK_TEXTURE_LIMIT + 1],
    )
    .unwrap();
    let err = read_pack(&big_tex, "big_tex").unwrap_err();
    assert!(err.contains("stone"), "missing slot name in: {err}");

    // Non-regular slot entry (directory named stone.png) rejected.
    let non_reg = root.join("non_reg");
    fs::create_dir_all(non_reg.join("textures/stone.png")).unwrap();
    fs::write(
        non_reg.join("pack.json"),
        b"{\"format\":1,\"name\":\"Dir\"}",
    )
    .unwrap();
    assert!(read_pack(&non_reg, "non_reg").is_err());
}
