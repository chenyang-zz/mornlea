//! Pure atlas composition, mip generation, alpha validation, and broken-tool derivation.

use std::collections::VecDeque;
use std::fmt;

use super::slots::{
    AlphaRule, BROKEN_TOOL_PAIRS, LAYER_BYTES, LEVEL0_BYTES, SLOTS, TILE_SIDE, slot_by_layer,
    uses_cutout_mip,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PackError {
    pub(crate) pack: String,
    pub(crate) slot: Option<String>,
    pub(crate) reason: String,
}

impl PackError {
    pub(crate) fn manifest(pack: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            pack: pack.into(),
            slot: None,
            reason: reason.into(),
        }
    }

    pub(crate) fn slot(
        pack: impl Into<String>,
        slot: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            pack: pack.into(),
            slot: Some(slot.into()),
            reason: reason.into(),
        }
    }
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.slot {
            Some(slot) => write!(
                f,
                "pack \"{}\" slot \"{}\": {}",
                self.pack, slot, self.reason
            ),
            None => write!(f, "pack \"{}\": {}", self.pack, self.reason),
        }
    }
}

/// Decoded pack textures ready to composite over the base atlas.
#[derive(Clone, Debug)]
pub(crate) struct DecodedPack {
    pub(crate) name: String,
    /// Pairs of `(slot_index_in_SLOTS, rgba8_16x16_pixels)`.
    pub(crate) textures: Vec<(usize, [u8; LEVEL0_BYTES])>,
}

/// Validates that a 16x16 RGBA8 tile satisfies the slot's render-pass alpha rule.
pub(crate) fn validate_alpha(pixels: &[u8; LEVEL0_BYTES], rule: AlphaRule) -> Result<(), String> {
    match rule {
        AlphaRule::Opaque => {
            for (index, chunk) in pixels.chunks_exact(4).enumerate() {
                if chunk[3] != 255 {
                    let x = index % TILE_SIDE;
                    let y = index / TILE_SIDE;
                    return Err(format!(
                        "opaque slot has non-255 alpha {} at ({x}, {y})",
                        chunk[3]
                    ));
                }
            }
            Ok(())
        }
        AlphaRule::Cutout => {
            for (index, chunk) in pixels.chunks_exact(4).enumerate() {
                if chunk[3] != 0 && chunk[3] != 255 {
                    let x = index % TILE_SIDE;
                    let y = index / TILE_SIDE;
                    return Err(format!(
                        "cutout slot has non-binary alpha {} at ({x}, {y})",
                        chunk[3]
                    ));
                }
            }
            Ok(())
        }
        AlphaRule::Any => Ok(()),
    }
}

/// Builds a full 1364-byte layer (mips 16/8/4/2/1) from a 16x16 RGBA8 level-0 image.
///
/// Cutout layers preserve the maximum alpha of each 2x2 parent block so thin silhouettes do not
/// vanish under cutout discard; all other layers box-average RGBA channels equally.
pub(crate) fn build_layer(level0: &[u8; LEVEL0_BYTES], cutout_mip: bool) -> [u8; LAYER_BYTES] {
    let mut out = [0u8; LAYER_BYTES];
    out[..LEVEL0_BYTES].copy_from_slice(level0);

    let mut parent_offset = 0usize;
    let mut child_offset = LEVEL0_BYTES;
    let mut side = TILE_SIDE;
    while side > 1 {
        let next_side = side / 2;
        for y in 0..next_side {
            for x in 0..next_side {
                let p00 = parent_offset + ((2 * y) * side + (2 * x)) * 4;
                let p10 = parent_offset + ((2 * y) * side + (2 * x + 1)) * 4;
                let p01 = parent_offset + ((2 * y + 1) * side + (2 * x)) * 4;
                let p11 = parent_offset + ((2 * y + 1) * side + (2 * x + 1)) * 4;
                let dst = child_offset + (y * next_side + x) * 4;
                for c in 0..3 {
                    let sum = u16::from(out[p00 + c])
                        + u16::from(out[p10 + c])
                        + u16::from(out[p01 + c])
                        + u16::from(out[p11 + c]);
                    out[dst + c] = (sum / 4) as u8;
                }
                out[dst + 3] = if cutout_mip {
                    out[p00 + 3]
                        .max(out[p10 + 3])
                        .max(out[p01 + 3])
                        .max(out[p11 + 3])
                } else {
                    let sum = u16::from(out[p00 + 3])
                        + u16::from(out[p10 + 3])
                        + u16::from(out[p01 + 3])
                        + u16::from(out[p11 + 3]);
                    (sum / 4) as u8
                };
            }
        }
        parent_offset = child_offset;
        child_offset += next_side * next_side * 4;
        side = next_side;
    }
    debug_assert_eq!(child_offset, LAYER_BYTES);
    out
}

/// Derives a broken tool icon deterministically from the intact 16x16 RGBA8 tile.
pub(crate) fn broken_variant(intact: &[u8; LEVEL0_BYTES]) -> [u8; LEVEL0_BYTES] {
    let mut buf = *intact;
    for y in 0..TILE_SIDE {
        for x in 0..TILE_SIDE {
            if x + (15 - y) >= 21 {
                let off = (y * TILE_SIDE + x) * 4;
                buf[off..off + 4].fill(0);
            }
        }
    }

    // Seed is the opaque pixel with max (y - x), ties broken first in row-major order.
    let mut seed: Option<(usize, usize)> = None;
    let mut best_score: Option<i32> = None;
    for y in 0..TILE_SIDE {
        for x in 0..TILE_SIDE {
            let alpha = buf[(y * TILE_SIDE + x) * 4 + 3];
            if alpha > 0 {
                let score = y as i32 - x as i32;
                if best_score.is_none_or(|best| score > best) {
                    best_score = Some(score);
                    seed = Some((x, y));
                }
            }
        }
    }

    let Some(start) = seed else {
        return [0u8; LEVEL0_BYTES];
    };

    let mut seen = [[false; TILE_SIDE]; TILE_SIDE];
    let mut queue = VecDeque::new();
    seen[start.1][start.0] = true;
    queue.push_back(start);

    while let Some((cx, cy)) = queue.pop_front() {
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = cx as i32 + dx;
                let ny = cy as i32 + dy;
                if !(0..TILE_SIDE as i32).contains(&nx) || !(0..TILE_SIDE as i32).contains(&ny) {
                    continue;
                }
                let (ux, uy) = (nx as usize, ny as usize);
                if !seen[uy][ux] && buf[(uy * TILE_SIDE + ux) * 4 + 3] > 0 {
                    seen[uy][ux] = true;
                    queue.push_back((ux, uy));
                }
            }
        }
    }

    for y in 0..TILE_SIDE {
        for x in 0..TILE_SIDE {
            let off = (y * TILE_SIDE + x) * 4;
            if buf[off + 3] > 0 && !seen[y][x] {
                buf[off..off + 4].fill(0);
            }
        }
    }
    buf
}

/// Composites `stack` (ordered highest-priority first) over `base`.
///
/// The highest-priority pack providing a slot wins; missing slots fall through to lower packs and
/// finally to `base`. When a broken tool slot falls through to `base` while its intact tool slot
/// came from a pack, the broken layer is derived from the composed intact level-0 image.
pub(crate) fn compose(base: &[u8], stack: &[DecodedPack]) -> Result<Vec<u8>, PackError> {
    if base.is_empty() || !base.len().is_multiple_of(LAYER_BYTES) {
        return Err(PackError::manifest(
            "base",
            format!("invalid atlas byte length {}", base.len()),
        ));
    }
    let layer_count = base.len() / LAYER_BYTES;
    let mut out = base.to_vec();
    let mut overridden = vec![false; layer_count];

    // Iterate lowest-to-highest priority so higher packs overwrite lower ones, while validating
    // every texture in every enabled pack so malformed files always fail loudly.
    for pack in stack.iter().rev() {
        for &(slot_idx, ref pixels) in &pack.textures {
            let Some(slot) = SLOTS.get(slot_idx) else {
                return Err(PackError::manifest(
                    &pack.name,
                    format!("unknown slot index {slot_idx}"),
                ));
            };
            let layer = usize::from(slot.layer);
            if layer >= layer_count {
                return Err(PackError::slot(
                    &pack.name,
                    slot.name,
                    format!("layer {layer} out of range ({layer_count})"),
                ));
            }
            if let Err(reason) = validate_alpha(pixels, slot.alpha) {
                return Err(PackError::slot(&pack.name, slot.name, reason));
            }
            let built = build_layer(pixels, uses_cutout_mip(slot.layer));
            let offset = layer * LAYER_BYTES;
            out[offset..offset + LAYER_BYTES].copy_from_slice(&built);
            overridden[layer] = true;
        }
    }

    for &(intact_layer, broken_layer) in BROKEN_TOOL_PAIRS {
        let intact = usize::from(intact_layer);
        let broken = usize::from(broken_layer);
        if intact >= layer_count || broken >= layer_count {
            continue;
        }
        if overridden[intact] && !overridden[broken] {
            let intact_offset = intact * LAYER_BYTES;
            let mut intact_level0 = [0u8; LEVEL0_BYTES];
            intact_level0.copy_from_slice(&out[intact_offset..intact_offset + LEVEL0_BYTES]);
            let derived = broken_variant(&intact_level0);
            if derived.chunks_exact(4).all(|px| px[3] == 0) {
                let name = slot_by_layer(broken_layer).map_or("broken", |s| s.name);
                return Err(PackError::slot(
                    "derived",
                    name,
                    "broken tool derivation produced an empty image",
                ));
            }
            let built = build_layer(&derived, uses_cutout_mip(broken_layer));
            let broken_offset = broken * LAYER_BYTES;
            out[broken_offset..broken_offset + LAYER_BYTES].copy_from_slice(&built);
        }
    }

    Ok(out)
}
