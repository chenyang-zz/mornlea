use std::fmt;

use super::broken::broken_variant;
use super::slots::{
    AlphaRule, BROKEN_TOOL_PAIRS, LAYER_BYTES, LEVEL0_BYTES, MipAlphaMode, SlotDef, TILE_SIDE,
    mip_alpha_for_layer, slot_by_layer,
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

#[derive(Clone, Debug)]
pub(crate) struct DecodedSlotTexture {
    pub(crate) slot: &'static SlotDef,
    pub(crate) rgba: [u8; LEVEL0_BYTES],
}

#[derive(Clone, Debug)]
pub(crate) struct DecodedPack {
    pub(crate) name: String,
    pub(crate) textures: Vec<DecodedSlotTexture>,
}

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

pub(crate) fn build_layer(
    level0: &[u8; LEVEL0_BYTES],
    mip_alpha: MipAlphaMode,
) -> [u8; LAYER_BYTES] {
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
                out[dst + 3] = match mip_alpha {
                    MipAlphaMode::MaxAlpha => out[p00 + 3]
                        .max(out[p10 + 3])
                        .max(out[p01 + 3])
                        .max(out[p11 + 3]),
                    MipAlphaMode::BoxAverage => {
                        let sum = u16::from(out[p00 + 3])
                            + u16::from(out[p10 + 3])
                            + u16::from(out[p01 + 3])
                            + u16::from(out[p11 + 3]);
                        (sum / 4) as u8
                    }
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

fn validate_pack(pack: &DecodedPack, layer_count: usize) -> Result<(), PackError> {
    for entry in &pack.textures {
        let layer = usize::from(entry.slot.layer);
        if layer >= layer_count {
            return Err(PackError::slot(
                &pack.name,
                entry.slot.name,
                format!("layer {layer} out of range ({layer_count})"),
            ));
        }
        if let Err(reason) = validate_alpha(&entry.rgba, entry.slot.alpha) {
            return Err(PackError::slot(&pack.name, entry.slot.name, reason));
        }
    }
    Ok(())
}

fn overlay_pack(pack: &DecodedPack, out: &mut [u8], overridden: &mut [bool]) {
    for entry in &pack.textures {
        let layer = usize::from(entry.slot.layer);
        let built = build_layer(&entry.rgba, entry.slot.mip_alpha);
        let offset = layer * LAYER_BYTES;
        out[offset..offset + LAYER_BYTES].copy_from_slice(&built);
        overridden[layer] = true;
    }
}

pub(crate) fn compose(
    base: &[u8],
    packs_highest_first: &[DecodedPack],
) -> Result<Vec<u8>, PackError> {
    if base.is_empty() || !base.len().is_multiple_of(LAYER_BYTES) {
        return Err(PackError::manifest(
            "base",
            format!("invalid atlas byte length {}", base.len()),
        ));
    }
    let layer_count = base.len() / LAYER_BYTES;
    for pack in packs_highest_first {
        validate_pack(pack, layer_count)?;
    }

    let mut out = base.to_vec();
    let mut overridden = vec![false; layer_count];
    for pack in packs_highest_first.iter().rev() {
        overlay_pack(pack, &mut out, &mut overridden);
    }

    for spec in BROKEN_TOOL_PAIRS {
        let intact = usize::from(spec.intact_layer);
        let broken = usize::from(spec.broken_layer);
        if intact >= layer_count || broken >= layer_count {
            continue;
        }
        if overridden[intact] && !overridden[broken] {
            let intact_offset = intact * LAYER_BYTES;
            let mut intact_level0 = [0u8; LEVEL0_BYTES];
            intact_level0.copy_from_slice(&out[intact_offset..intact_offset + LEVEL0_BYTES]);
            let derived = broken_variant(&intact_level0, spec.shape, spec.material);
            if derived.chunks_exact(4).all(|px| px[3] == 0) {
                let name = slot_by_layer(spec.broken_layer).map_or("broken", |s| s.name);
                return Err(PackError::slot(
                    "derived",
                    name,
                    "broken tool derivation produced an empty image",
                ));
            }
            let built = build_layer(&derived, mip_alpha_for_layer(spec.broken_layer));
            let broken_offset = broken * LAYER_BYTES;
            out[broken_offset..broken_offset + LAYER_BYTES].copy_from_slice(&built);
        }
    }

    Ok(out)
}
