use super::{atlas, local, source::Source};
use std::fs::{self, File};
use std::path::PathBuf;
use std::{io::Write, time::SystemTime};
use zip::{ZipWriter, write::SimpleFileOptions};

const TEXTURES: &str = "assets/minecraft/textures";
const BAR: &str = "gui/sprites/hud/hotbar.png";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let time = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("hud-source-{}-{time}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn jar(&self, id: &str, files: &[(&str, &[u8])]) {
        let dir = self.0.join("versions").join(id);
        fs::create_dir_all(&dir).unwrap();
        let mut writer = ZipWriter::new(File::create(dir.join(format!("{id}.jar"))).unwrap());
        for (name, data) in files {
            writer
                .start_file(format!("{TEXTURES}/{name}"), SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn selects_highest_compatible_release_or_exact_pin_without_extracting() {
    let root = Fixture::new();
    root.jar("1.9", &[(BAR, b"old")]);
    root.jar(
        "1.10",
        &[(BAR, b"new"), ("item/large.png", &vec![0; 256 * 1024 + 1])],
    );
    root.jar("1.11", &[("item/coal.png", b"unrelated")]);
    root.jar(
        "1.12",
        &[(BAR, b""), ("gui/sprites/hud/../bad.png", b"escape")],
    );
    root.jar("26.3-snapshot", &[(BAR, b"snapshot")]);
    fs::create_dir(root.0.join("versions/26.4")).unwrap();
    fs::write(root.0.join("versions/26.4/26.4.jar"), b"broken").unwrap();
    let mut source = Source::open(&root.0, None).unwrap();
    assert_eq!(source.read(BAR).unwrap(), b"new");
    assert!(source.read("item/large.png").is_none());
    assert!(source.read("item/coal.png").is_none());
    assert!(!root.0.join("assets").exists());
    let mut pinned = Source::open(&root.0, Some("26.3-snapshot")).unwrap();
    assert_eq!(pinned.read(BAR).unwrap(), b"snapshot");
    assert!(Source::open(&root.0, Some("26.4")).is_none());
    assert!(Source::open(&root.0, Some("../1.9")).is_none());
}

#[test]
fn folder_accepts_only_bounded_textures_within_its_root() {
    let root = Fixture::new();
    let textures = root.0.join(TEXTURES);
    fs::create_dir_all(textures.join("gui/sprites/hud")).unwrap();
    fs::write(textures.join(BAR), b"pack").unwrap();
    fs::write(textures.join("large.png"), vec![1; 256 * 1024 + 1]).unwrap();
    fs::write(textures.join("../outside.png"), b"outside").unwrap();
    let mut source = Source::open(&root.0, None).unwrap();
    assert_eq!(source.read(BAR).unwrap(), b"pack");
    assert!(source.read("large.png").is_none());
    assert!(source.read("../outside.png").is_none());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../outside.png", textures.join("link.png")).unwrap();
        assert!(source.read("link.png").is_none());
    }
}

fn color_png(size: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut bytes = vec![];
    let mut encoder = png::Encoder::new(&mut bytes, size, size);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&rgba.repeat((size * size) as usize))
        .unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn local_pack_overrides_only_valid_cells_in_the_baked_sheet() {
    let root = Fixture::new();
    let gold = [255, 201, 37, 255];
    let icon = color_png(16, gold);
    let mut truncated = icon.clone();
    truncated.truncate(icon.len() / 2);
    root.jar(
        "1.21",
        &[
            (BAR, b"broken"),
            ("gui/sprites/hud/heart/half.png", &color_png(18, gold)),
            (
                "gui/sprites/hud/heart/poisoned_hardcore_full_blinking.png",
                &color_png(9, gold),
            ),
            ("gui/sprites/hud/armor_full.png", &color_png(45, gold)),
            ("gui/sprites/hud/food_full.png", &color_png(9, [0; 4])),
            ("item/coal.png", &icon),
            ("item/raw_iron.png", &truncated),
            ("block/stone.png", &icon),
            ("block/oak_log_top.png", &icon),
        ],
    );
    let mut src = Source::open(&root.0, None).unwrap();
    assert!(local::panel(&mut src, "hotbar", 182, 22).is_none());
    let builtin = vec![42; atlas::TILE_BYTES * atlas::TILES];
    let mut pixels = builtin.clone();
    local::tiles(&mut src, &mut pixels);
    let mut changed = Vec::new();
    for (n, (old, new)) in builtin
        .chunks_exact(atlas::TILE_BYTES)
        .zip(pixels.chunks_exact(atlas::TILE_BYTES))
        .enumerate()
    {
        if new != old {
            changed.push(n);
            assert!(new.chunks_exact(4).any(|p| p == gold));
        }
    }
    assert_eq!(
        changed,
        [1, 5, atlas::HEART + 1, atlas::HARDCORE_HEART_FLASH + 5]
    );
}

#[test]
fn container_and_translucent_fill_compose_before_drawing() {
    let root = Fixture::new();
    root.jar(
        "26.3",
        &[
            (
                "gui/sprites/hud/heart/container.png",
                &color_png(9, [0, 0, 255, 255]),
            ),
            (
                "gui/sprites/hud/heart/full.png",
                &color_png(9, [255, 0, 0, 128]),
            ),
        ],
    );
    let mut sheet = vec![0; atlas::TILE_BYTES * atlas::TILES];
    local::tiles(&mut Source::open(&root.0, None).unwrap(), &mut sheet);
    let first = |tile: usize| &sheet[tile * atlas::TILE_BYTES..][..4];
    assert_eq!(first(atlas::HEART), [0, 0, 255, 255]);
    assert_eq!(first(atlas::HEART + 2), [128, 0, 127, 255]);
    assert_eq!(first(atlas::HEART + 1), [0; 4]);
}
