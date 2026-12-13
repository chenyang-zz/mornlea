//! A user-selected texture root. JARs are indexed once and never extracted.
use std::{
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
};
use zip::{ZipArchive, ZipReadOptions, unstable::read::ZipIterable};

const TEXTURES: &str = "assets/minecraft/textures";
const MAX_PNG: u64 = 256 * 1024;
const MAX_JAR: u64 = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 131_072;
const MAX_VERSIONS: usize = 1024;
const MAX_PROBES: usize = 16;

pub(super) enum Source {
    Pack(PathBuf),
    Jar(ZipArchive<BufReader<File>>),
}

fn child(root: &Path, relative: &str) -> Option<PathBuf> {
    let path = root.join(relative).canonicalize().ok()?;
    path.starts_with(root).then_some(path)
}

fn file(root: &Path, relative: &str, limit: u64) -> Option<File> {
    let path = child(root, relative)?;
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    File::open(path).ok()
}

fn valid_part(part: &str) -> bool {
    !part.is_empty()
        && !part.starts_with('.')
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn texture_name(name: &str) -> bool {
    name.ends_with(".png") && name.split('/').all(valid_part)
}

fn read_exact_size(reader: impl Read, size: u64) -> Option<Vec<u8>> {
    if !(1..=MAX_PNG).contains(&size) {
        return None;
    }
    let mut bytes = Vec::with_capacity(size as usize);
    reader.take(size + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == size).then_some(bytes)
}

impl Source {
    pub(super) fn open(root: &Path, version: Option<&str>) -> Option<Self> {
        let root = root.canonicalize().ok()?;
        if let Some(id) = version {
            return Self::release(&root, id);
        }
        if let Some(path) = child(&root, TEXTURES).filter(|p| p.is_dir()) {
            return Some(Self::Pack(path));
        }
        let versions = fs::read_dir(child(&root, "versions")?).ok()?;
        let mut releases = Vec::new();
        for (i, entry) in versions.enumerate() {
            // Require an explicit selection above this limit. Filesystem order varies.
            if i >= MAX_VERSIONS {
                return None;
            }
            let Some(name) = entry.ok().and_then(|e| e.file_name().into_string().ok()) else {
                continue;
            };
            if let Ok(parts) = name
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
            {
                releases.push((parts, name));
            }
        }
        releases.sort_unstable();
        releases
            .iter()
            .rev()
            .take(MAX_PROBES)
            .find_map(|(_, id)| Self::release(&root, id))
    }

    fn release(root: &Path, id: &str) -> Option<Self> {
        if !valid_part(id) {
            return None;
        }
        let mut jar = BufReader::new(file(root, &format!("versions/{id}/{id}.jar"), MAX_JAR)?);
        // Reject excessive central directories before allocating the full index.
        if ZipIterable::try_new(&mut jar, Default::default())
            .ok()?
            .len()
            > MAX_ENTRIES
        {
            return None;
        }
        let archive = ZipArchive::new(jar).ok()?;
        if archive.has_duplicate_names() {
            return None;
        }
        let modern = archive.file_names_raw().enumerate().any(|(i, name)| {
            name.strip_prefix(b"assets/minecraft/textures/gui/sprites/hud/")
                .is_some_and(|suffix| str::from_utf8(suffix).is_ok_and(texture_name))
                && archive.by_index_data(i).is_ok_and(|entry| {
                    entry.is_file()
                        && !entry.encrypted()
                        && entry.compressed_size() <= MAX_PNG
                        && (1..=MAX_PNG).contains(&entry.size())
                })
        });
        modern.then_some(Self::Jar(archive))
    }

    pub(super) fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        if !texture_name(name) {
            return None;
        }
        match self {
            Self::Pack(root) => {
                let reader = file(root, name, MAX_PNG)?;
                let size = reader.metadata().ok()?.len();
                read_exact_size(reader, size)
            }
            Self::Jar(archive) => {
                // Raw lookup avoids scanning every class on a missing optional sprite.
                let index = archive.index_for_name_raw(format!("{TEXTURES}/{name}").as_bytes())?;
                let options = ZipReadOptions::new().enforce_header_consistency(true);
                let reader = archive.by_index_with_options(index, options).ok()?;
                if !reader.is_file() || reader.compressed_size() > MAX_PNG {
                    return None;
                }
                let size = reader.size();
                read_exact_size(reader, size)
            }
        }
    }
}
